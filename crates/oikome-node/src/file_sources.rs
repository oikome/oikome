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

//! File connectors (architecture §11): a source owns one folder within a
//! local file collection. Its cursor, owned-path inventory and run history
//! live under `.oikome/file-sources/`, not in the collection. Writes and moves
//! use same-directory temporary files and atomic renames; only paths committed
//! after a successful pull can later be moved or removed. Resolved parents
//! must stay inside the source's destination for every operation.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use oikome_catalog::{LocationFormat, SourceTarget};
use oikome_connect::files::{FileConnector, FileMove, FileProgress, FilePull};
use oikome_connect::SourceConfig;
use oikome_identity::unix_now_ms;
use oikome_plugin_notion::{NotionRoot, NotionSource, NotionSyncSummary};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::SessionError;
use crate::registry::EngineRegistry;
use crate::session::OikomeSession;
use crate::sources::{
    connect_error, token_account, token_env, LastPull, PullReport, PulledTable, SourceRun,
};
use crate::subscribe::lock_location;

const STATE_DIR: &str = "file-sources";
const RUNS_KEPT_MS: u64 = 30 * 24 * 3600 * 1000;
const MAX_RUNS: usize = 50;
const MAX_FAILURE_CHARS: usize = 300;

#[derive(Debug, Default, Serialize, Deserialize)]
struct FileState {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    paths: BTreeSet<String>,
    #[serde(default)]
    pulled_at_ms: Option<u64>,
    #[serde(default)]
    upserted: u64,
    #[serde(default)]
    deleted: u64,
    #[serde(default)]
    runs: Vec<SourceRun>,
}

impl FileState {
    fn record(&mut self, added: u64, updated: u64, deleted: u64, failure: Option<&str>) {
        let now = unix_now_ms();
        let upserted = added + updated;
        let failure = failure.map(|failure| failure.chars().take(MAX_FAILURE_CHARS).collect());
        let alike = upserted == 0
            && deleted == 0
            && self.runs.first().is_some_and(|last| {
                last.upserted == 0 && last.deleted == 0 && last.failure == failure
            });
        if let Some(last) = self.runs.first_mut().filter(|_| alike) {
            last.at_ms = now;
            last.count += 1;
        } else {
            self.runs.insert(
                0,
                SourceRun {
                    first_ms: now,
                    at_ms: now,
                    failure,
                    upserted,
                    deleted,
                    added: Some(added),
                    updated: Some(updated),
                    count: 1,
                },
            );
        }
        self.runs
            .retain(|run| run.at_ms >= now.saturating_sub(RUNS_KEPT_MS));
        self.runs.truncate(MAX_RUNS);
    }
}

pub(crate) struct FileProgressGuard {
    engines: Arc<EngineRegistry>,
    name: String,
}

impl FileProgressGuard {
    pub(crate) fn begin(session: &OikomeSession, name: &str) -> Result<Self, SessionError> {
        let engines = session.engines_arc();
        if !engines.begin_file_progress(name) {
            return Err(SessionError::SyncInProgress(name.to_string()));
        }
        Ok(Self {
            engines,
            name: name.to_string(),
        })
    }
}

impl Drop for FileProgressGuard {
    fn drop(&mut self) {
        self.engines.finish_file_progress(&self.name);
    }
}

struct FileChanges {
    paths: BTreeSet<String>,
    added: u64,
    updated: u64,
    deleted: u64,
}

fn file_changes(previous: &FileState, pull: &FilePull) -> FileChanges {
    let current: BTreeSet<String> = pull.paths.iter().cloned().collect();
    let moved_from: BTreeSet<&str> = pull.moves.iter().map(|item| item.from.as_str()).collect();
    let moved_to: BTreeSet<&str> = pull.moves.iter().map(|item| item.to.as_str()).collect();
    let deleted = if pull.complete {
        previous
            .paths
            .difference(&current)
            .filter(|path| !moved_from.contains(path.as_str()))
            .count() as u64
    } else {
        0
    };
    let paths = if pull.complete {
        current
    } else {
        previous.paths.union(&current).cloned().collect()
    };
    let written: BTreeSet<&str> = pull
        .writes
        .iter()
        .map(|write| write.path.as_str())
        .collect();
    let moved_updates = pull
        .moves
        .iter()
        .filter(|movement| !written.contains(movement.to.as_str()))
        .count() as u64;
    let added = pull
        .writes
        .iter()
        .filter(|write| {
            !previous.paths.contains(&write.path) && !moved_to.contains(write.path.as_str())
        })
        .count() as u64;
    let updated = pull.writes.len() as u64 - added + moved_updates;
    FileChanges {
        paths,
        added,
        updated,
        deleted,
    }
}

fn read_state(path: &Path) -> Result<FileState, SessionError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| SessionError::Metadata(format!("file source state: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FileState::default()),
        Err(e) => Err(SessionError::Metadata(e.to_string())),
    }
}

fn atomic_bytes(target: &Path, bytes: &[u8]) -> Result<(), SessionError> {
    let parent = target
        .parent()
        .ok_or_else(|| SessionError::Metadata("a state file has no parent".into()))?;
    std::fs::create_dir_all(parent).map_err(internal)?;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("state");
    let temporary = target.with_file_name(format!(
        ".oikome-file-source-{}-{n}-{name}.tmp",
        std::process::id()
    ));
    let write = (|| -> Result<(), SessionError> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(internal)?;
        file.write_all(bytes).map_err(internal)?;
        file.sync_all().map_err(internal)?;
        std::fs::rename(&temporary, target).map_err(internal)?;
        Ok(())
    })();
    if write.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    write
}

fn write_state(path: &Path, state: &FileState) -> Result<(), SessionError> {
    let bytes = serde_json::to_vec(state).map_err(|e| SessionError::Metadata(e.to_string()))?;
    atomic_bytes(path, &bytes)
}

fn internal(error: impl std::fmt::Display) -> SessionError {
    SessionError::Metadata(error.to_string())
}

fn checked_relative(path: &str) -> Result<PathBuf, SessionError> {
    let relative = Path::new(path);
    if path.is_empty()
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || relative.is_absolute()
        || path
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        return Err(SessionError::Unsupported(format!(
            "a file connector returned an unsafe path: {path:?}"
        )));
    }
    Ok(relative.to_path_buf())
}

fn safe_target(root: &Path, path: &str) -> Result<PathBuf, SessionError> {
    let relative = checked_relative(path)?;
    let target = root.join(relative);
    let parent = target
        .parent()
        .ok_or_else(|| SessionError::Unsupported("a file has no parent".into()))?;
    std::fs::create_dir_all(parent).map_err(internal)?;
    let parent = std::fs::canonicalize(parent).map_err(internal)?;
    if !parent.starts_with(root) {
        return Err(SessionError::PermissionDenied(
            "a file connector's path resolves outside its destination".into(),
        ));
    }
    if std::fs::symlink_metadata(&target).is_ok_and(|meta| !meta.file_type().is_file()) {
        return Err(SessionError::PermissionDenied(format!(
            "{} is not a regular file",
            target.display()
        )));
    }
    Ok(target)
}

fn owned_file(root: &Path, path: &str) -> Result<Option<PathBuf>, SessionError> {
    let target = root.join(checked_relative(path)?);
    let parent = target
        .parent()
        .ok_or_else(|| SessionError::Unsupported("a file has no parent".into()))?;
    let parent = match std::fs::canonicalize(parent) {
        Ok(parent) => parent,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(internal(e)),
    };
    if !parent.starts_with(root) {
        return Err(SessionError::PermissionDenied(
            "a file connector's path resolves outside its destination".into(),
        ));
    }
    let metadata = match std::fs::symlink_metadata(&target) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(internal(e)),
    };
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(SessionError::PermissionDenied(format!(
            "refusing to use {}, which is no longer a regular file",
            target.display()
        )));
    }
    Ok(Some(target))
}

fn remove_owned(root: &Path, path: &str) -> Result<(), SessionError> {
    let Some(target) = owned_file(root, path)? else {
        return Ok(());
    };
    std::fs::remove_file(&target).map_err(internal)?;
    clean_empty_parents(root, target.parent())
}

fn clean_empty_parents(root: &Path, mut parent: Option<&Path>) -> Result<(), SessionError> {
    while let Some(directory) = parent.filter(|directory| *directory != root) {
        let canonical = match std::fs::canonicalize(directory) {
            Ok(canonical) => canonical,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(internal(e)),
        };
        if !canonical.starts_with(root) {
            return Err(SessionError::PermissionDenied(
                "refusing to clean a folder outside the file source's destination".into(),
            ));
        }
        if std::fs::remove_dir(directory).is_err() {
            break;
        }
        parent = directory.parent();
    }
    Ok(())
}

fn move_owned(root: &Path, moves: &[FileMove]) -> Result<(), SessionError> {
    let plans = moves
        .iter()
        .enumerate()
        .map(|(index, movement)| {
            let from = owned_file(root, &movement.from)?.ok_or_else(|| {
                SessionError::Metadata(format!("{} no longer exists", movement.from))
            })?;
            let to = safe_target(root, &movement.to)?;
            let name = to
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("move");
            let temporary = to.with_file_name(format!(
                ".oikome-file-source-{}-{index}-{name}.tmp",
                std::process::id()
            ));
            Ok((from, to, temporary))
        })
        .collect::<Result<Vec<_>, SessionError>>()?;
    let result = (|| {
        for (from, _, temporary) in &plans {
            let mut source = std::fs::File::open(from).map_err(internal)?;
            let mut target = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(temporary)
                .map_err(internal)?;
            std::io::copy(&mut source, &mut target).map_err(internal)?;
            target.sync_all().map_err(internal)?;
        }
        for (_, to, temporary) in &plans {
            std::fs::rename(temporary, to).map_err(internal)?;
        }
        Ok(())
    })();
    if result.is_err() {
        for (_, _, temporary) in &plans {
            let _ = std::fs::remove_file(temporary);
        }
        return result;
    }
    for (from, _, _) in &plans {
        clean_empty_parents(root, from.parent())?;
    }
    Ok(())
}

impl OikomeSession {
    fn state_path(&self, name: &str) -> PathBuf {
        self.catalog
            .oikome_dir()
            .join(STATE_DIR)
            .join(format!("{name}.json"))
    }

    fn file_config(
        &self,
        name: &str,
    ) -> Result<(oikome_catalog::SourceDef, SourceConfig), SessionError> {
        let def = self.catalog.get_source(name)?;
        let config: SourceConfig = serde_json::from_value(def.config.clone())
            .map_err(|e| SessionError::Metadata(format!("file source settings: {e}")))?;
        Ok((def, config))
    }

    fn file_connector(
        &self,
        name: &str,
        config: &SourceConfig,
    ) -> Result<Box<dyn FileConnector>, SessionError> {
        let SourceConfig::Notion { roots, .. } = config else {
            return Err(SessionError::Unsupported("not a file source".into()));
        };
        let token = self
            .engines()
            .secret(&token_env(name), &token_account(name))?
            .ok_or_else(|| {
                SessionError::Unsupported("Notion needs an internal connection API token".into())
            })?;
        Ok(Box::new(
            NotionSource::new(token, roots.clone()).map_err(|error| connect_error(name, error))?,
        ))
    }

    fn file_root(
        &self,
        def: &oikome_catalog::SourceDef,
        config: &SourceConfig,
    ) -> Result<PathBuf, SessionError> {
        let SourceConfig::Notion { folder, .. } = config else {
            return Err(SessionError::Unsupported("not a file source".into()));
        };
        if !folder.is_empty() {
            checked_relative(folder)?;
        }
        let space = self.catalog.get_space(def.space())?;
        let location = self.catalog.get_location(&space.location)?;
        let LocationFormat::InPlace {
            place: None, path, ..
        } = location.format
        else {
            return Err(SessionError::Unsupported(format!(
                "file source '{}' needs a local file collection",
                def.name
            )));
        };
        let root = std::fs::canonicalize(path).map_err(internal)?;
        let target = std::fs::canonicalize(root.join(folder)).map_err(internal)?;
        if !target.starts_with(&root) || !target.is_dir() {
            return Err(SessionError::PermissionDenied(
                "the file source's folder is outside its collection".into(),
            ));
        }
        Ok(target)
    }

    /// Register a file connector. The API creates the new, source-owned
    /// destination folder before this call and starts its first pull.
    pub async fn add_file_source(
        &self,
        name: &str,
        space: &str,
        target: SourceTarget,
        config: SourceConfig,
        every: Option<Duration>,
        token: Option<Zeroizing<String>>,
    ) -> Result<(), SessionError> {
        self.deny_principal("adding a file source")?;
        if !matches!(config, SourceConfig::Notion { .. }) {
            return Err(SessionError::Unsupported("not a file connector".into()));
        }
        let settings = serde_json::to_value(&config).map_err(internal)?;
        self.catalog.add_source_to_target(
            name,
            space,
            target,
            settings,
            every.map(|every| every.as_secs().max(60)),
        )?;
        let added = token.map_or(Ok(()), |token| {
            self.engines()
                .secret_backend()?
                .set(&token_account(name), &token)
        });
        if added.is_err() {
            let _ = self.catalog.remove_source(name);
            if let Ok(backend) = self.engines().secret_backend() {
                let _ = backend.delete(&token_account(name));
            }
        }
        added
    }

    pub(crate) async fn pull_file_source(&self, name: &str) -> Result<PullReport, SessionError> {
        let progress = FileProgressGuard::begin(self, name)?;
        self.pull_file_source_reserved(name, progress).await
    }

    pub(crate) async fn pull_file_source_reserved(
        &self,
        name: &str,
        _progress: FileProgressGuard,
    ) -> Result<PullReport, SessionError> {
        let (def, config) = self.file_config(name)?;
        let root = self.file_root(&def, &config)?;
        let connector = self.file_connector(name, &config)?;
        self.pull_files_at(name, &root, connector.as_ref()).await?;
        let report = self
            .last_file_pull(name)?
            .map(|last| PullReport {
                source: name.into(),
                tables: vec![PulledTable {
                    table: "files".into(),
                    upserted: last.upserted,
                    deleted: last.deleted,
                }],
            })
            .unwrap_or_else(|| PullReport {
                source: name.into(),
                tables: Vec::new(),
            });
        let mut progress = self.engines().file_progress(name).unwrap_or_default();
        progress.stage = "refreshing".into();
        progress.current = None;
        self.engines().update_file_progress(name, progress);
        self.refresh_in_place(def.space()).await?;
        Ok(report)
    }

    /// Apply one file pull to a source-owned folder. This is public for real
    /// account integration tests and other in-process node callers.
    pub async fn pull_files_at(
        &self,
        name: &str,
        root: &Path,
        connector: &dyn FileConnector,
    ) -> Result<(), SessionError> {
        self.deny_principal("pulling a file source")?;
        let _lock = lock_location(&self.catalog, &format!("source-{name}")).await?;
        let root = std::fs::canonicalize(root).map_err(internal)?;
        if !root.is_dir() {
            return Err(SessionError::Unsupported(
                "the file source's destination is not a folder".into(),
            ));
        }
        let state_path = self.state_path(name);
        let previous = read_state(&state_path)?;
        let engines = self.engines_arc();
        let progress_name = name.to_string();
        let pull = connector
            .pull_files_with_progress(previous.cursor.as_deref(), &move |progress| {
                engines.update_file_progress(&progress_name, progress);
            })
            .await
            .map_err(|error| connect_error(name, error))?;
        let mut progress = self.engines().file_progress(name).unwrap_or_default();
        progress.stage = "writing".into();
        progress.current = None;
        self.engines().update_file_progress(name, progress);
        self.apply_file_pull(&root, &previous, &pull)?;
        let changes = file_changes(&previous, &pull);
        let mut next = FileState {
            cursor: pull.cursor.clone(),
            paths: changes.paths,
            pulled_at_ms: Some(unix_now_ms()),
            upserted: changes.added + changes.updated,
            deleted: changes.deleted,
            runs: previous.runs,
        };
        next.record(changes.added, changes.updated, changes.deleted, None);
        write_state(&state_path, &next)
    }

    fn apply_file_pull(
        &self,
        root: &Path,
        previous: &FileState,
        pull: &FilePull,
    ) -> Result<(), SessionError> {
        let current: BTreeSet<String> = pull.paths.iter().cloned().collect();
        if current.len() != pull.paths.len() {
            return Err(SessionError::Unsupported(
                "a file connector listed the same path twice".into(),
            ));
        }
        for path in &current {
            checked_relative(path)?;
        }
        let mut move_sources = BTreeSet::new();
        let mut move_targets = BTreeSet::new();
        for movement in &pull.moves {
            if !previous.paths.contains(&movement.from)
                || !current.contains(&movement.to)
                || !move_sources.insert(&movement.from)
                || !move_targets.insert(&movement.to)
            {
                return Err(SessionError::Unsupported(
                    "a file connector returned an invalid file move".into(),
                ));
            }
            if std::fs::symlink_metadata(root.join(&movement.to)).is_ok()
                && !previous.paths.contains(&movement.to)
            {
                return Err(SessionError::PermissionDenied(format!(
                    "refusing to replace unowned file {}",
                    movement.to
                )));
            }
        }
        for write in &pull.writes {
            if !current.contains(&write.path) {
                return Err(SessionError::Unsupported(format!(
                    "a file connector wrote {}, which is not in its inventory",
                    write.path
                )));
            }
        }
        for write in &pull.writes {
            let target = safe_target(root, &write.path)?;
            atomic_bytes(&target, &write.bytes)?;
        }
        let written: BTreeSet<&str> = pull
            .writes
            .iter()
            .map(|write| write.path.as_str())
            .collect();
        let physical_moves: Vec<FileMove> = pull
            .moves
            .iter()
            .filter(|movement| !written.contains(movement.to.as_str()))
            .cloned()
            .collect();
        move_owned(root, &physical_moves)?;
        if pull.complete {
            for path in previous.paths.difference(&current) {
                remove_owned(root, path)?;
            }
        }
        Ok(())
    }

    pub fn file_progress(&self, name: &str) -> Option<FileProgress> {
        self.engines().file_progress(name)
    }

    pub fn notion_token(&self, name: &str) -> Result<Zeroizing<String>, SessionError> {
        let (_, config) = self.file_config(name)?;
        if !matches!(config, SourceConfig::Notion { .. }) {
            return Err(SessionError::Unsupported("not a Notion source".into()));
        }
        self.engines()
            .secret(&token_env(name), &token_account(name))?
            .ok_or_else(|| SessionError::Unsupported("the Notion API token is not stored".into()))
    }

    fn write_notion_source(
        &self,
        name: &str,
        roots: Option<Vec<NotionRoot>>,
        token: Option<Zeroizing<String>>,
    ) -> Result<(), SessionError> {
        self.deny_principal("updating a Notion source")?;
        let (_, mut config) = self.file_config(name)?;
        let SourceConfig::Notion { roots: current, .. } = &mut config else {
            return Err(SessionError::Unsupported("not a Notion source".into()));
        };
        if let Some(roots) = roots {
            if roots.is_empty() {
                return Err(SessionError::Unsupported(
                    "choose at least one Notion page or database".into(),
                ));
            }
            *current = roots;
        }
        if token.as_ref().is_some_and(|token| token.trim().is_empty()) {
            return Err(SessionError::Unsupported(
                "the Notion API token is empty".into(),
            ));
        }
        let settings = serde_json::to_value(&config).map_err(internal)?;
        self.catalog.set_source_config(name, settings)?;
        if let Some(token) = &token {
            self.engines()
                .secret_backend()?
                .set(&token_account(name), token)?;
        }
        Ok(())
    }

    /// Reserve the source before changing its settings, then use that same
    /// reservation for the pull so no scheduled pull can slip between them.
    pub fn spawn_notion_update(
        self,
        name: String,
        roots: Option<Vec<NotionRoot>>,
        token: Option<Zeroizing<String>>,
    ) -> Result<(), SessionError> {
        let progress = FileProgressGuard::begin(&self, &name)?;
        self.write_notion_source(&name, roots, token)?;
        tokio::spawn(async move {
            if let Err(error) = self.pull_source_inner(&name, Some(progress)).await {
                tracing::warn!(source = %name, error = %error, "Notion update sync failed");
            }
        });
        Ok(())
    }

    pub fn notion_sync_summary(
        &self,
        name: &str,
    ) -> Result<Option<NotionSyncSummary>, SessionError> {
        read_state(&self.state_path(name))?
            .cursor
            .as_deref()
            .map(NotionSource::sync_summary)
            .transpose()
            .map_err(|error| connect_error(name, error))
    }

    pub(crate) fn last_file_pull(&self, name: &str) -> Result<Option<LastPull>, SessionError> {
        let state = read_state(&self.state_path(name))?;
        Ok(state.pulled_at_ms.map(|pulled_at_ms| LastPull {
            pulled_at_ms,
            upserted: state.upserted,
            deleted: state.deleted,
        }))
    }

    pub(crate) fn file_source_runs(&self, name: &str) -> Result<Vec<SourceRun>, SessionError> {
        Ok(read_state(&self.state_path(name))?.runs)
    }

    pub(crate) fn record_file_failed_run(
        &self,
        name: &str,
        message: &str,
    ) -> Result<(), SessionError> {
        let path = self.state_path(name);
        let mut state = read_state(&path)?;
        state.record(0, 0, 0, Some(message));
        write_state(&path, &state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oikome_connect::files::FileWrite;

    #[test]
    fn only_inventory_paths_can_leave_the_root() {
        for bad in ["../outside", "/absolute", "a\\b", "a/./b", "a//b", "a\0b"] {
            assert!(checked_relative(bad).is_err(), "{bad:?}");
        }
        assert!(checked_relative("folder/Page.md").is_ok());
    }

    #[test]
    fn paths_are_the_only_deletion_authority() {
        let previous = FileState {
            paths: BTreeSet::from(["owned.md".into()]),
            ..Default::default()
        };
        let pull = FilePull {
            writes: vec![FileWrite {
                path: "new.md".into(),
                bytes: b"new".to_vec(),
            }],
            paths: vec!["new.md".into()],
            complete: true,
            ..Default::default()
        };
        assert!(previous.paths.contains("owned.md"));
        assert!(!pull.paths.contains(&"owned.md".to_string()));
        assert!(checked_relative("owned.md").is_ok());
    }

    #[test]
    fn renamed_files_count_as_updates_not_additions_and_deletions() {
        let previous = FileState {
            paths: BTreeSet::from(["Old.md".into(), "Old.assets/picture.png".into()]),
            ..Default::default()
        };
        let pull = FilePull {
            writes: vec![FileWrite {
                path: "New.md".into(),
                bytes: b"new body".to_vec(),
            }],
            moves: vec![
                FileMove {
                    from: "Old.md".into(),
                    to: "New.md".into(),
                },
                FileMove {
                    from: "Old.assets/picture.png".into(),
                    to: "New.assets/picture.png".into(),
                },
            ],
            paths: vec!["New.md".into(), "New.assets/picture.png".into()],
            complete: true,
            ..Default::default()
        };
        let changes = file_changes(&previous, &pull);
        assert_eq!(changes.added, 0);
        assert_eq!(changes.updated, 2);
        assert_eq!(changes.deleted, 0);
    }

    #[cfg(unix)]
    #[test]
    fn deletion_and_moves_refuse_a_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("root");
        let outside = temporary.path().join("outside");
        std::fs::create_dir_all(root.join("linked")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(root.join("linked/owned.md"), "owned").unwrap();
        std::fs::write(outside.join("owned.md"), "outside").unwrap();
        std::fs::remove_file(root.join("linked/owned.md")).unwrap();
        std::fs::remove_dir(root.join("linked")).unwrap();
        symlink(&outside, root.join("linked")).unwrap();
        let root = std::fs::canonicalize(root).unwrap();

        assert!(remove_owned(&root, "linked/owned.md").is_err());
        assert!(move_owned(
            &root,
            &[FileMove {
                from: "linked/owned.md".into(),
                to: "renamed.md".into(),
            }]
        )
        .is_err());
        assert_eq!(
            std::fs::read_to_string(outside.join("owned.md")).unwrap(),
            "outside"
        );
    }

    #[test]
    fn moves_keep_bytes_and_clean_the_old_empty_folder() {
        let temporary = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(temporary.path()).unwrap();
        std::fs::create_dir(root.join("old")).unwrap();
        std::fs::write(root.join("old/page.md"), "body").unwrap();
        move_owned(
            &root,
            &[FileMove {
                from: "old/page.md".into(),
                to: "new/renamed.md".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("new/renamed.md")).unwrap(),
            "body"
        );
        remove_owned(&root, "old/page.md").unwrap();
        assert!(!root.join("old").exists());
    }
}
