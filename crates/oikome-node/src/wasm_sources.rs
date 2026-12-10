// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Run installed source components and commit their staged files. Native
//! connectors remain only as the comparison path for tests and older sources.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use oikome_catalog::SourceDef;
use oikome_connect::files::{FileMove, FileProgress, FilePull, FileWrite};
use oikome_connect::network::NetworkDeclaration;
use oikome_connect::notion::NotionRoot;
use oikome_identity::unix_now_ms;
use oikome_sandbox::source::{
    FileProgress as WitProgress, HttpRequest, HttpResponse, PullResult, SourceHost, SourceLimits,
    SourcePlugin,
};
use oikome_sandbox::{Sandbox, SandboxError};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::SessionError;
use crate::file_sources::{
    checked_relative, file_changes, move_owned, read_state, remove_owned, safe_target, write_state,
    FileState,
};
use crate::plugin_network::{PluginHttp, PluginSecrets};
use crate::registry::EngineRegistry;
use crate::session::OikomeSession;
use crate::sources::{token_account, token_env};
use crate::subscribe::lock_location;

/// The summary exposed by a completed Notion component pull.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotionSummary {
    pub roots: Vec<NotionRoot>,
    pub pages: u64,
    pub databases: u64,
}

#[derive(Deserialize)]
struct PackageManifest {
    #[serde(default)]
    network: Option<NetworkDeclaration>,
    capabilities: PackageCapabilities,
}

#[derive(Deserialize)]
struct PackageCapabilities {
    sources: Vec<PackageSource>,
}

#[derive(Deserialize)]
struct PackageSource {
    id: String,
    #[serde(default)]
    entry: Option<String>,
}

/// The plugin interfaces this Oikome runs packages for: a package names its
/// own as `manifestVersion` (1 when it doesn't). One written for any other
/// is not compatible: it is kept but never run.
pub const PLUGIN_MANIFEST_VERSIONS: std::ops::RangeInclusive<u32> = 1..=1;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
struct PackageIdentity {
    id: String,
    did: String,
    /// The owner turned it off.
    #[serde(default = "turned_on")]
    enabled: bool,
    /// The catalog's block list turned it off.
    #[serde(default)]
    blocked: Option<serde_json::Value>,
    #[serde(default = "first_interface")]
    manifest_version: u32,
}

fn turned_on() -> bool {
    true
}

fn first_interface() -> u32 {
    1
}

struct SourcePackage {
    id: String,
    did: String,
    declaration: Option<NetworkDeclaration>,
    entry: String,
}

fn metadata(error: impl std::fmt::Display) -> SessionError {
    SessionError::Metadata(error.to_string())
}

fn sandbox(error: SandboxError) -> SessionError {
    SessionError::Unsupported(error.to_string())
}

impl OikomeSession {
    fn package(&self, plugin: &str, capability: &str) -> Result<SourcePackage, SessionError> {
        let directory = self.catalog.oikome_dir().join("plugins").join(plugin);
        let manifest: PackageManifest = serde_json::from_slice(
            &std::fs::read(directory.join("oikome-plugin.json")).map_err(metadata)?,
        )
        .map_err(metadata)?;
        let source = manifest
            .capabilities
            .sources
            .iter()
            .find(|source| source.id == capability)
            .ok_or_else(|| {
                SessionError::Unsupported(format!("plugin '{plugin}' has no source '{capability}'"))
            })?;
        let entry = source.entry.clone().ok_or_else(|| {
            SessionError::Unsupported(format!("plugin '{plugin}' has no component"))
        })?;
        let identities: Vec<PackageIdentity> = serde_json::from_slice(
            &std::fs::read(self.catalog.oikome_dir().join("plugins.json")).map_err(metadata)?,
        )
        .map_err(metadata)?;
        let did = identities
            .into_iter()
            .find(|identity| identity.id == plugin)
            .map(|identity| identity.did)
            .ok_or_else(|| SessionError::Metadata(format!("plugin '{plugin}' has no identity")))?;
        Ok(SourcePackage {
            id: plugin.to_string(),
            did,
            declaration: manifest.network,
            entry,
        })
    }

    /// Whether the installed plugin `plugin` may run: not turned off by its
    /// owner or the catalog's block list, and written for a plugin interface
    /// this Oikome supports. A plugin no longer installed is not asked about:
    /// sources it made stay as they were.
    pub fn plugin_runs(&self, plugin: &str) -> Result<bool, SessionError> {
        let identities: Vec<PackageIdentity> =
            match std::fs::read(self.catalog.oikome_dir().join("plugins.json")) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(metadata)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
                Err(e) => return Err(metadata(e)),
            };
        Ok(identities
            .into_iter()
            .find(|identity| identity.id == plugin)
            .is_none_or(|identity| {
                identity.enabled
                    && identity.blocked.is_none()
                    && PLUGIN_MANIFEST_VERSIONS.contains(&identity.manifest_version)
            }))
    }

    fn notion_package(&self) -> Result<SourcePackage, SessionError> {
        self.package("notion", "notion")
    }

    /// Whether a source declaration points to a component.
    pub(crate) fn has_wasm_source(&self, def: &SourceDef) -> bool {
        let (Some(plugin), Some(capability)) = (&def.target.plugin, &def.target.capability) else {
            return false;
        };
        self.package(plugin, capability).is_ok()
    }

    /// Whether this source must wait for the owner's network consent.
    pub fn network_required(&self, def: &SourceDef) -> Result<bool, SessionError> {
        let (Some(plugin), Some(capability)) = (&def.target.plugin, &def.target.capability) else {
            return Ok(false);
        };
        let package = self.package(plugin, capability)?;
        let Some(declaration) = &package.declaration else {
            return Ok(false);
        };
        Ok(!self
            .engines()
            .plugin_network()
            .allows(&package.id, declaration)?)
    }

    fn component(&self, package: &SourcePackage) -> Result<SourcePlugin, SessionError> {
        let path = self
            .catalog
            .oikome_dir()
            .join("plugins")
            .join(&package.id)
            .join(&package.entry);
        let wasm = std::fs::read(path).map_err(metadata)?;
        Sandbox::shared()
            .map_err(sandbox)?
            .source_plugin(&wasm)
            .map_err(sandbox)
    }

    fn require_network(&self, package: &SourcePackage) -> Result<(), SessionError> {
        let Some(declaration) = &package.declaration else {
            return Ok(());
        };
        if self
            .engines()
            .plugin_network()
            .allows(&package.id, declaration)?
        {
            Ok(())
        } else {
            Err(SessionError::PluginNetworkRequired(package.id.clone()))
        }
    }

    fn host(
        &self,
        package: &SourcePackage,
        source: &str,
        token: Option<Zeroizing<String>>,
        progress: bool,
    ) -> Result<NodeSourceHost, SessionError> {
        let network = self.engines().plugin_network().host(
            &package.id,
            &package.did,
            package.declaration.clone().unwrap_or_default(),
            Box::new(SourceSecrets {
                engines: self.engines_arc(),
                source: source.to_string(),
                provided: token,
            }),
        );
        Ok(NodeSourceHost {
            network,
            staging: Arc::new(Mutex::new(Staging::new(
                &self.catalog.oikome_dir(),
                source,
            )?)),
            engines: self.engines_arc(),
            progress_name: progress.then(|| source.to_string()),
        })
    }

    /// Discover Notion choices with a candidate or stored token.
    pub async fn discover_notion(
        &self,
        source: &str,
        token: Option<Zeroizing<String>>,
    ) -> Result<String, SessionError> {
        let package = self.notion_package()?;
        self.require_network(&package)?;
        let component = self.component(&package)?;
        let host = self.host(&package, source, token, false)?;
        tokio::task::spawn_blocking(move || {
            component.discover(Box::new(host), "{}", SourceLimits::default())
        })
        .await
        .map_err(metadata)?
        .map_err(sandbox)
    }

    /// Check every selected Notion root with a candidate or stored token.
    pub async fn check_notion(
        &self,
        source: &str,
        roots: &[NotionRoot],
        token: Option<Zeroizing<String>>,
    ) -> Result<String, SessionError> {
        let package = self.notion_package()?;
        self.require_network(&package)?;
        let component = self.component(&package)?;
        let host = self.host(&package, source, token, false)?;
        let config =
            serde_json::to_string(&serde_json::json!({"roots": roots})).map_err(metadata)?;
        tokio::task::spawn_blocking(move || {
            component.check(Box::new(host), &config, SourceLimits::default())
        })
        .await
        .map_err(metadata)?
        .map_err(sandbox)
    }

    /// Summarize an old Notion cursor through the component, not native code.
    pub async fn summarize_notion(&self, cursor: &str) -> Result<NotionSummary, SessionError> {
        let package = self.notion_package()?;
        let component = self.component(&package)?;
        let host = self.host(&package, "notion-summary", None, false)?;
        let cursor = cursor.to_string();
        let summary = tokio::task::spawn_blocking(move || {
            component.summarize(Box::new(host), &cursor, SourceLimits::default())
        })
        .await
        .map_err(metadata)?
        .map_err(sandbox)?;
        serde_json::from_str(&summary).map_err(metadata)
    }

    /// Pull a source through its installed WebAssembly component.
    pub async fn pull_wasm_at(&self, name: &str, root: &Path) -> Result<(), SessionError> {
        self.deny_principal("pulling a file source")?;
        let _lock = lock_location(&self.catalog, &format!("source-{name}")).await?;
        let def = self.catalog.get_source(name)?;
        let (Some(plugin), Some(capability)) = (&def.target.plugin, &def.target.capability) else {
            return Err(SessionError::Unsupported("not a component source".into()));
        };
        let package = self.package(plugin, capability)?;
        self.require_network(&package)?;
        let component = self.component(&package)?;
        let previous = read_state(&self.state_path(name))?;
        let config = serde_json::to_string(&def.config).map_err(metadata)?;
        let host = self.host(&package, name, None, true)?;
        let staging = host.staging.clone();
        let cursor = previous.cursor.clone();
        let result = tokio::task::spawn_blocking(move || {
            component.pull(
                Box::new(host),
                &config,
                cursor.as_deref(),
                SourceLimits::default(),
            )
        })
        .await
        .map_err(metadata)?
        .map_err(sandbox)?;
        self.apply_wasm_pull(name, root, previous, result, staging)
            .await
    }

    async fn apply_wasm_pull(
        &self,
        name: &str,
        root: &Path,
        previous: FileState,
        result: PullResult,
        staging: Arc<std::sync::Mutex<Staging>>,
    ) -> Result<(), SessionError> {
        let root = oikome_core::paths::canonical(root).map_err(metadata)?;
        let files = staging.lock().unwrap_or_else(|e| e.into_inner());
        for write in &result.writes {
            let Some(file) = files.files.get(&write.id) else {
                return Err(SessionError::Unsupported(
                    "a component returned an unknown file handle".into(),
                ));
            };
            if !file.done {
                return Err(SessionError::Unsupported(
                    "a component did not finish a file".into(),
                ));
            }
        }
        let metadata_pull = FilePull {
            writes: result
                .writes
                .iter()
                .map(|write| FileWrite {
                    path: write.path.clone(),
                    bytes: Vec::new(),
                })
                .collect(),
            moves: result
                .moves
                .iter()
                .map(|movement| FileMove {
                    from: movement.old_path.clone(),
                    to: movement.new_path.clone(),
                })
                .collect(),
            paths: result.paths.clone(),
            cursor: result.cursor.clone(),
            complete: result.complete,
        };
        apply_staged(&root, &previous, &result, &files.files)?;
        let changes = file_changes(&previous, &metadata_pull);
        let mut next = FileState {
            cursor: result.cursor.clone(),
            paths: changes.paths,
            pulled_at_ms: Some(unix_now_ms()),
            upserted: changes.added + changes.updated,
            deleted: changes.deleted,
            runs: previous.runs,
            summary: result
                .summary
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(metadata)?
                .or(previous.summary),
        };
        next.record(changes.added, changes.updated, changes.deleted, None);
        write_state(&self.state_path(name), &next)
    }
}

struct SourceSecrets {
    engines: Arc<EngineRegistry>,
    source: String,
    provided: Option<Zeroizing<String>>,
}

impl PluginSecrets for SourceSecrets {
    fn secret(&mut self, id: &str) -> Result<Option<Zeroizing<String>>, String> {
        if id != "token" {
            return Ok(None);
        }
        if let Some(token) = &self.provided {
            return Ok(Some(token.clone()));
        }
        self.engines
            .secret(&token_env(&self.source), &token_account(&self.source))
            .map_err(|e| e.to_string())
    }
}

struct StagedFile {
    file: std::fs::File,
    path: PathBuf,
    size: usize,
    done: bool,
}

struct Staging {
    root: PathBuf,
    files: HashMap<u32, StagedFile>,
    next: u32,
}

impl Staging {
    fn new(oikome_dir: &Path, source: &str) -> Result<Self, SessionError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let root = oikome_dir
            .join("file-sources")
            .join("staging")
            .join(format!(
                "{source}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        std::fs::create_dir_all(&root).map_err(metadata)?;
        let root = oikome_core::paths::canonical(root).map_err(metadata)?;
        Ok(Self {
            root,
            files: HashMap::new(),
            next: 1,
        })
    }

    fn begin(&mut self, path: &str) -> Result<u32, String> {
        let target = safe_target(&self.root, path).map_err(|e| e.to_string())?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|e| e.to_string())?;
        if self.files.values().any(|file| file.path == target) {
            return Err("a component wrote the same path twice".into());
        }
        let id = self.next;
        self.next += 1;
        self.files.insert(
            id,
            StagedFile {
                file,
                path: target,
                size: 0,
                done: false,
            },
        );
        Ok(id)
    }

    fn append(&mut self, id: u32, bytes: &[u8]) -> Result<(), String> {
        let file = self
            .files
            .get_mut(&id)
            .ok_or_else(|| "unknown file handle".to_string())?;
        file.size = file.size.saturating_add(bytes.len());
        if file.size > 64 * 1024 * 1024 {
            return Err("a staged file is larger than 64 MiB".into());
        }
        file.file.write_all(bytes).map_err(|e| e.to_string())
    }

    fn finish(&mut self, id: u32) -> Result<(), String> {
        let file = self
            .files
            .get_mut(&id)
            .ok_or_else(|| "unknown file handle".to_string())?;
        file.file.sync_all().map_err(|e| e.to_string())?;
        file.done = true;
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct NodeSourceHost {
    network: PluginHttp,
    staging: Arc<std::sync::Mutex<Staging>>,
    engines: Arc<EngineRegistry>,
    progress_name: Option<String>,
}

impl SourceHost for NodeSourceHost {
    fn request(&mut self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.network.request(request)
    }

    fn read(&mut self, id: u32, max_len: u32) -> Result<Option<Vec<u8>>, String> {
        self.network.read(id, max_len)
    }

    fn close(&mut self, id: u32) {
        self.network.close(id);
    }

    fn sleep(&mut self, ms: u64) -> Result<(), String> {
        self.network.sleep(ms)
    }

    fn progress(&mut self, update: WitProgress) {
        if let Some(name) = &self.progress_name {
            self.engines.update_file_progress(
                name,
                FileProgress {
                    discovered: update.discovered,
                    processed: update.processed,
                    total: update.total,
                    stage: update.stage,
                    current: update.current,
                },
            );
        }
    }

    fn begin_file(&mut self, path: &str) -> Result<u32, String> {
        self.staging
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(path)
    }

    fn append_file(&mut self, id: u32, bytes: &[u8]) -> Result<(), String> {
        self.staging
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .append(id, bytes)
    }

    fn finish_file(&mut self, id: u32) -> Result<(), String> {
        self.staging
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .finish(id)
    }

    fn abort_file(&mut self, id: u32) {
        if let Some(file) = self
            .staging
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .files
            .remove(&id)
        {
            let _ = std::fs::remove_file(file.path);
        }
    }
}

fn atomic_copy(source: &Path, target: &Path) -> Result<(), SessionError> {
    let parent = target
        .parent()
        .ok_or_else(|| SessionError::Metadata("a file has no parent".into()))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temporary = target.with_file_name(format!(
        ".oikome-file-source-{}-{name}.tmp",
        std::process::id()
    ));
    let result = (|| -> Result<(), SessionError> {
        let mut input = std::fs::File::open(source).map_err(metadata)?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(metadata)?;
        std::io::copy(&mut input, &mut output).map_err(metadata)?;
        output.sync_all().map_err(metadata)?;
        std::fs::rename(&temporary, target).map_err(metadata)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    let _ = parent;
    result
}

fn apply_staged(
    root: &Path,
    previous: &FileState,
    result: &PullResult,
    files: &HashMap<u32, StagedFile>,
) -> Result<(), SessionError> {
    let current: BTreeSet<String> = result.paths.iter().cloned().collect();
    if current.len() != result.paths.len() {
        return Err(SessionError::Unsupported(
            "a component listed the same path twice".into(),
        ));
    }
    for path in &current {
        checked_relative(path)?;
    }
    let mut move_sources = BTreeSet::new();
    let mut move_targets = BTreeSet::new();
    for movement in &result.moves {
        if !previous.paths.contains(&movement.old_path)
            || !current.contains(&movement.new_path)
            || !move_sources.insert(&movement.old_path)
            || !move_targets.insert(&movement.new_path)
        {
            return Err(SessionError::Unsupported(
                "a component returned an invalid move".into(),
            ));
        }
        if std::fs::symlink_metadata(root.join(&movement.new_path)).is_ok()
            && !previous.paths.contains(&movement.new_path)
        {
            return Err(SessionError::PermissionDenied(format!(
                "refusing to replace unowned file {}",
                movement.new_path
            )));
        }
    }
    for write in &result.writes {
        if !current.contains(&write.path) {
            return Err(SessionError::Unsupported(format!(
                "a component wrote {}, which is not in its inventory",
                write.path
            )));
        }
        let staged = files
            .get(&write.id)
            .ok_or_else(|| SessionError::Unsupported("an unknown file handle".into()))?;
        let target = safe_target(root, &write.path)?;
        atomic_copy(&staged.path, &target)?;
    }
    let written: BTreeSet<&str> = result
        .writes
        .iter()
        .map(|write| write.path.as_str())
        .collect();
    let physical_moves: Vec<FileMove> = result
        .moves
        .iter()
        .filter(|movement| !written.contains(movement.new_path.as_str()))
        .map(|movement| FileMove {
            from: movement.old_path.clone(),
            to: movement.new_path.clone(),
        })
        .collect();
    move_owned(root, &physical_moves)?;
    if result.complete {
        for path in previous.paths.difference(&current) {
            remove_owned(root, path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oikome_sandbox::source::FileMove as WitMove;

    #[test]
    fn staged_files_have_size_and_unique_path_limits() {
        let dir = tempfile::tempdir().unwrap();
        let mut staging = Staging::new(dir.path(), "test").unwrap();
        let id = staging.begin("same.bin").unwrap();
        assert!(staging.begin("same.bin").is_err());
        assert!(staging.append(id, &vec![0; 64 * 1024 * 1024 + 1]).is_err());
    }

    #[test]
    fn an_inventory_path_must_stay_inside_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = oikome_core::paths::canonical(dir.path()).unwrap();
        for path in ["../outside.md", "/etc/hosts", "a/../../outside.md"] {
            let result = PullResult {
                writes: Vec::new(),
                moves: Vec::new(),
                paths: vec![path.into()],
                cursor: None,
                complete: true,
                summary: None,
            };
            assert!(
                apply_staged(&root, &FileState::default(), &result, &HashMap::new()).is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn a_move_cannot_replace_an_unowned_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = oikome_core::paths::canonical(dir.path()).unwrap();
        std::fs::write(root.join("old.md"), "old").unwrap();
        std::fs::write(root.join("new.md"), "not this source's file").unwrap();
        let previous = FileState {
            paths: BTreeSet::from(["old.md".into()]),
            ..Default::default()
        };
        let result = PullResult {
            writes: Vec::new(),
            moves: vec![WitMove {
                old_path: "old.md".into(),
                new_path: "new.md".into(),
            }],
            paths: vec!["new.md".into()],
            cursor: None,
            complete: true,
            summary: None,
        };
        let failed = apply_staged(&root, &previous, &result, &HashMap::new());
        assert!(failed.is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("new.md")).unwrap(),
            "not this source's file"
        );
    }
}
