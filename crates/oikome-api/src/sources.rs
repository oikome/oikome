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

//! Sources (architecture v3 §11) in the owner's API: where a collection's
//! data comes from. Table connectors write an existing transactional
//! collection. File connectors own one local folder; Notion files are
//! read-only here because the next scheduled pull replaces them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use oikome_catalog::{SourceDef, SourceTarget};
use oikome_connect::csv::CsvSource;
use oikome_connect::notion::{
    NotionRoot as ConnectNotionRoot, NotionRootKind as ConnectNotionKind,
};
use oikome_connect::{Connector, SourceConfig, Value};
use oikome_node::SessionError;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectSearchItem {
    root: ConnectNotionRoot,
    title: String,
    #[serde(default)]
    parent: Option<String>,
    last_edited_time: String,
}

use crate::{
    Api, ApiError, Caller, ConvertSource, ConvertedSource, Empty, ErrorCode, NewNotionSource,
    NewSource, NotionItemKind, NotionRoot, NotionSearch, NotionSearchItem, NotionSourceSummary,
    PauseSource, SetSourceEvery, SourceKind, SourceProgress, SourceRef, SourceRun, SourceSummary,
    UpdateNotionSource,
};

/// Sources are read again this often while the node runs.
pub(crate) const EVERY: Duration = Duration::from_secs(60);
/// How often the owner can have a source read, in seconds.
const EVERY_CHOICES: [u64; 5] = [60, 300, 1800, 3600, 86_400];

/// What the owner sees of a source's settings.
fn kind_and_place(config: &SourceConfig) -> (SourceKind, String) {
    match config {
        SourceConfig::Csv { path, .. } => (SourceKind::Csv, path.clone()),
        SourceConfig::FlomoExport { path } => (SourceKind::FlomoExport, path.clone()),
        SourceConfig::FlomoMcp { endpoint, .. } => (SourceKind::FlomoMcp, endpoint.clone()),
        SourceConfig::PhotosFolder { path } => (SourceKind::Photos, path.clone()),
        SourceConfig::NotesFolder { path } => (SourceKind::Notes, path.clone()),
        SourceConfig::Notion { .. } => (SourceKind::Notion, "Notion".to_string()),
    }
}

/// A source's file or folder as its removed collection is kept by: the
/// real path, so `/var/x` and `/private/var/x` are one place.
fn place_key(place: &str) -> String {
    oikome_core::paths::canonical(place)
        .map_or_else(|_| place.to_string(), |p| p.display().to_string())
}

fn summary(
    def: &SourceDef,
    config: &SourceConfig,
    pulled_at_ms: Option<u64>,
    notion: Option<NotionSourceSummary>,
) -> SourceSummary {
    let (kind, place) = kind_and_place(config);
    let table = def.target.table.clone().or_else(|| match config {
        SourceConfig::Csv { table, .. } => Some(table.name.clone()),
        _ => None,
    });
    SourceSummary {
        name: def.name.clone(),
        space: def.space().to_string(),
        table,
        plugin: def.target.plugin.clone(),
        capability: def.target.capability.clone(),
        kind,
        place,
        every_secs: def.every_secs,
        paused: def.paused,
        network_required: false,
        plugin_off: false,
        pulled_at_ms,
        failed_at_ms: def.failure.as_ref().map(|f| f.at_ms),
        failure: def.failure.as_ref().map(|f| f.message.clone()),
        failure_reason: def.failure.as_ref().and_then(|f| f.reason.clone()),
        progress: None,
        notion,
    }
}

/// A collection name made from a file or folder name: `Bank Export 2025`
/// reads `bank-export-2025`.
pub(crate) fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    let out = &out[..out.len().min(48)];
    out.trim_end_matches('-').to_string()
}

/// A table name for a CSV file's rows.
fn table_name(stem: &str) -> String {
    let name = slug(stem).replace('-', "_");
    if oikome_connect::csv::is_table_name(&name) {
        name
    } else {
        "rows".to_string()
    }
}

/// The source of a CSV file, its rows told apart by its first column; a
/// file whose first column repeats is refused, since its rows would merge.
pub(crate) async fn csv_config(path: &Path, table: &str) -> Result<SourceConfig, ApiError> {
    let file = path.display();
    let header = CsvSource::header(path).map_err(|e| ApiError::invalid(e.to_string()))?;
    let first = header
        .first()
        .filter(|c| !c.is_empty())
        .ok_or_else(|| ApiError::invalid(format!("{file} has no header row")))?;
    let def = CsvSource::inspect(path, table, std::slice::from_ref(first))
        .map_err(|e| ApiError::invalid(e.to_string()))?;
    let source = CsvSource::new(path.to_path_buf(), def.clone());
    let pull = source
        .pull(None)
        .await
        .map_err(|e| ApiError::invalid(e.to_string()))?;
    let rows = pull
        .upserts
        .first()
        .map(|(_, rows)| rows.as_slice())
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let key = match &row[0] {
            Value::Text(t) => t.clone(),
            Value::Int64(n) => n.to_string(),
            Value::Float64(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Null | Value::Blob(_) => String::new(),
        };
        if !seen.insert(key) {
            return Err(ApiError::invalid(format!(
                "the first column of {file} repeats, so its rows can't be told apart; \
                 put a column that names each row first"
            )));
        }
    }
    Ok(SourceConfig::Csv {
        path: path.to_string_lossy().into_owned(),
        table: def,
    })
}

/// Start an operating-system opener with its output detached from the node.
fn launch(mut command: Command) -> std::io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap it when it exits.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Show a folder, or a file in its folder, in this computer's file
/// manager. The path is passed as an argument, never through a shell.
pub(crate) fn reveal(path: &Path, folder: bool) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let command = {
        let mut c = Command::new("open");
        if !folder {
            c.arg("-R");
        }
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let command = {
        let mut c = Command::new("explorer");
        if folder {
            c.arg(path);
        } else {
            c.arg(format!("/select,{}", path.display()));
        }
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = {
        let mut c = Command::new("xdg-open");
        c.arg(if folder {
            path
        } else {
            path.parent().unwrap_or(path)
        });
        c
    };
    launch(command)
}

/// Open a local file with its default application, passing the path as one
/// argument directly to the operating system, never through a shell.
pub(crate) fn open(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let command = {
        let mut c = Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let command = {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler").arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let command = {
        let mut c = Command::new("xdg-open");
        c.arg(path);
        c
    };
    launch(command)
}

fn connect_root(root: &NotionRoot) -> Result<ConnectNotionRoot, ApiError> {
    let valid = |id: &str| {
        let normalized: String = id.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        normalized.len() == 32
    };
    if !valid(&root.id) || root.data_source_id.as_deref().is_some_and(|id| !valid(id)) {
        return Err(ApiError::invalid(
            "a Notion page or database id is not valid",
        ));
    }
    Ok(ConnectNotionRoot {
        id: root.id.clone(),
        kind: match root.kind {
            NotionItemKind::Page => ConnectNotionKind::Page,
            NotionItemKind::Database => ConnectNotionKind::Database,
        },
        data_source_id: root.data_source_id.clone(),
        title: root.title.clone(),
    })
}

fn api_root(root: ConnectNotionRoot) -> NotionRoot {
    NotionRoot {
        id: root.id,
        kind: match root.kind {
            ConnectNotionKind::Page => NotionItemKind::Page,
            ConnectNotionKind::Database => NotionItemKind::Database,
        },
        data_source_id: root.data_source_id,
        title: root.title,
    }
}

fn notion_items(text: &str) -> Result<Vec<NotionSearchItem>, ApiError> {
    let items: Vec<ConnectSearchItem> = serde_json::from_str(text).map_err(ApiError::internal)?;
    Ok(items
        .into_iter()
        .map(|item| NotionSearchItem {
            root: api_root(item.root),
            title: item.title,
            parent: item.parent,
            last_edited_time: item.last_edited_time,
        })
        .collect())
}

impl Api {
    fn spawn_source_pull(&self, name: &str) {
        let session = self.session(None);
        if let Err(error) = session.spawn_source_pull(name.to_string()) {
            tracing::debug!(source = %name, error = %error, "background source sync did not start");
        }
    }

    /// Whether this path belongs to a Notion source and is therefore replaced
    /// by the next sync rather than edited in Oikome.
    pub(crate) fn notion_owns(&self, space: &str, path: &str) -> bool {
        self.catalog.list_sources().into_iter().any(|def| {
            def.space() == space
                && match serde_json::from_value::<SourceConfig>(def.config) {
                    Ok(SourceConfig::Notion { folder, .. }) => {
                        folder.is_empty()
                            || path == folder
                            || path
                                .strip_prefix(&folder)
                                .is_some_and(|rest| rest.starts_with('/'))
                    }
                    _ => false,
                }
        })
    }

    /// The sources, by name, with how their last read went.
    pub async fn list_sources(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<SourceSummary>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let session = self.session(None);
        let mut out = Vec::new();
        for def in self.catalog.list_sources() {
            let Ok(config) = serde_json::from_value::<SourceConfig>(def.config.clone()) else {
                continue;
            };
            let pulled = session
                .last_pull(&def.name)
                .await
                .ok()
                .flatten()
                .map(|p| p.pulled_at_ms);
            let progress = session
                .file_progress(&def.name)
                .map(|progress| SourceProgress {
                    discovered: progress.discovered,
                    processed: progress.processed,
                    total: progress.total,
                    stage: progress.stage,
                    current: progress.current,
                });
            let notion = if let SourceConfig::Notion { roots, .. } = &config {
                let completed = session.notion_sync_summary(&def.name).await.ok().flatten();
                let completed_roots = completed
                    .as_ref()
                    .map(|done| done.roots.clone())
                    .filter(|roots| !roots.is_empty());
                let has_counts = completed_roots.is_some();
                Some(NotionSourceSummary {
                    roots: completed_roots
                        .unwrap_or_else(|| roots.clone())
                        .into_iter()
                        .map(api_root)
                        .collect(),
                    pages: completed
                        .as_ref()
                        .filter(|_| has_counts)
                        .map(|done| done.pages),
                    databases: completed
                        .as_ref()
                        .filter(|_| has_counts)
                        .map(|done| done.databases),
                    progress: progress.clone(),
                })
            } else {
                None
            };
            let network_required = session.network_required(&def).unwrap_or(true);
            let plugin_off = def
                .target
                .plugin
                .as_deref()
                .is_some_and(|plugin| !session.plugin_runs(plugin).unwrap_or(true));
            let mut summary = summary(&def, &config, pulled, notion);
            summary.network_required = network_required;
            summary.plugin_off = plugin_off;
            summary.paused |= network_required || plugin_off;
            out.push(SourceSummary {
                progress,
                ..summary
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// List the pages and databases an internal connection can see. The
    /// API token is kept only when the owner finishes adding the source.
    pub async fn search_notion(
        &self,
        caller: &Caller,
        req: NotionSearch,
    ) -> Result<Vec<NotionSearchItem>, ApiError> {
        caller.require_owner()?;
        let items = self
            .session(None)
            .discover_notion("notion-search", Some(zeroize::Zeroizing::new(req.token)))
            .await?;
        notion_items(&items)
    }

    /// Search with the token already kept by the node for this source.
    pub async fn search_notion_source(
        &self,
        caller: &Caller,
        req: SourceRef,
    ) -> Result<Vec<NotionSearchItem>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let items = self
            .session(None)
            .discover_notion(&req.source, None)
            .await?;
        notion_items(&items)
    }

    /// Keep selected Notion pages and databases in a source-owned local
    /// folder. A new collection lives under Imports; an existing collection
    /// requires confirmation and a new subfolder.
    pub async fn add_notion_source(
        &self,
        caller: &Caller,
        req: NewNotionSource,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        if req.roots.is_empty() || req.roots.len() > 100 {
            return Err(ApiError::invalid(
                "choose 1 to 100 Notion pages or databases",
            ));
        }
        let roots = req
            .roots
            .iter()
            .map(connect_root)
            .collect::<Result<Vec<_>, _>>()?;
        let (plugin, capability) = self
            .source_plugin(SourceKind::Notion)?
            .ok_or_else(|| ApiError::invalid("install the Notion plugin first"))?;
        let package = self.installed_plugin(&plugin)?.plugin();
        let declaration = crate::plugins::network_declaration(&package)
            .ok_or_else(|| ApiError::invalid("the Notion plugin declares no network access"))?;
        if !self
            .engines
            .plugin_network()
            .allows(&plugin, &declaration)?
        {
            return Err(SessionError::PluginNetworkRequired(plugin).into());
        }
        let base = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("notion");
        let name = std::iter::once(base.to_string())
            .chain((2..).map(|n| format!("{base}-{n}")))
            .find(|name| self.catalog.get_source(name).is_err())
            .unwrap_or_else(|| base.to_string());
        oikome_catalog::source::validate_source_name(&name)?;

        let new_space = req
            .new_space
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let existing = req
            .space
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if new_space.is_some() == existing.is_some() {
            return Err(ApiError::invalid(
                "choose either a new collection or an existing collection",
            ));
        }
        let folder = req.folder.unwrap_or_else(|| {
            if existing.is_some() {
                "Notion".to_string()
            } else {
                String::new()
            }
        });
        if existing.is_some() && !req.confirm_existing {
            return Err(ApiError::invalid(
                "confirm that Oikome may write a new folder in this collection",
            ));
        }
        if new_space.is_some() && !folder.is_empty() {
            return Err(ApiError::invalid(
                "a new Notion collection needs no subfolder",
            ));
        }
        if existing.is_some()
            && (folder.is_empty()
                || folder.contains(['/', '\\'])
                || folder.starts_with('.')
                || matches!(folder.as_str(), "." | "..")
                || folder.chars().any(char::is_control))
        {
            return Err(ApiError::invalid("choose one new subfolder name"));
        }
        let (space, root, created_space) = if let Some(space) = new_space {
            oikome_core::validate_space_name(space)?;
            if self.catalog.get_space(space).is_ok() || self.catalog.get_location(space).is_ok() {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("{space} is taken; choose another name"),
                ));
            }
            let root = PathBuf::from(self.catalog.root_path())
                .join("Imports")
                .join(space);
            (space.to_string(), root, true)
        } else {
            let space = existing.unwrap_or_default();
            let location = self.in_place_of(space)?;
            let oikome_catalog::LocationFormat::InPlace {
                place: None, path, ..
            } = location.format
            else {
                return Err(ApiError::invalid(
                    "Notion can write only into a local file collection",
                ));
            };
            (space.to_string(), PathBuf::from(path).join(&folder), false)
        };
        if root.exists() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("the destination folder {} already exists", root.display()),
            ));
        }
        if self.catalog.list_sources().into_iter().any(|def| {
            def.space() == space
                && matches!(
                    serde_json::from_value::<SourceConfig>(def.config),
                    Ok(SourceConfig::Notion { folder: existing, .. }) if existing == folder
                )
        }) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "a Notion source already writes this folder",
            ));
        }

        let result: Result<(), ApiError> = async {
            if let Some(parent) = root.parent() {
                std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
            }
            std::fs::create_dir(&root).map_err(ApiError::internal)?;
            if created_space {
                self.session(None)
                    .create_space(oikome_core::CreateSpaceRequest {
                        name: space.clone(),
                        place: Some(oikome_catalog::space::PLACE_LOCAL.to_string()),
                        path: Some(root.to_string_lossy().into_owned()),
                        ..Default::default()
                    })
                    .await?;
            }
            self.session(None)
                .add_file_source(
                    &name,
                    &space,
                    SourceTarget {
                        table: None,
                        plugin: Some(plugin),
                        capability: Some(capability),
                    },
                    SourceConfig::Notion { roots, folder },
                    Some(Duration::from_secs(3600)),
                    Some(zeroize::Zeroizing::new(req.token)),
                )
                .await?;
            self.spawn_source_pull(&name);
            Ok(())
        }
        .await;
        if let Err(error) = result {
            if created_space {
                let _ = self.session(None).drop_space(&space).await;
            }
            // This exact folder did not exist before this operation. No user
            // file can be inside it unless the operation itself wrote it.
            let _ = std::fs::remove_dir_all(&root);
            return Err(error);
        }
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|source| source.name == name)
            .ok_or_else(|| ApiError::internal("the added Notion source is missing"))
    }

    /// Bring a CSV file into an existing collection and table chosen by the
    /// owner, read once now and again every minute while the node runs.
    pub async fn add_source(
        &self,
        caller: &Caller,
        req: NewSource,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let space = req
            .space
            .as_deref()
            .map(str::trim)
            .filter(|space| !space.is_empty())
            .ok_or_else(|| ApiError::invalid("choose an existing collection for this source"))?;
        oikome_core::validate_space_name(space)?;
        let destination = self
            .catalog
            .get_space(space)
            .map_err(|_| ApiError::invalid(format!("{space} is not an existing collection")))?;
        if destination.kind != oikome_core::SpaceKind::Transactional {
            return Err(ApiError::invalid(format!(
                "{space} is not a collection a connector can write"
            )));
        }
        let given = Path::new(req.path.trim());
        if !given.is_absolute() {
            return Err(ApiError::invalid(
                "choose a folder or file on this computer",
            ));
        }
        let path: PathBuf = oikome_core::paths::canonical(given)
            .map_err(|_| ApiError::invalid(format!("{} is not there", given.display())))?;
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let table = req
            .table
            .as_deref()
            .map(str::trim)
            .filter(|table| !table.is_empty())
            .map(table_name)
            .unwrap_or_else(|| table_name(&stem));
        let config = match req.kind {
            SourceKind::Files
            | SourceKind::Rustfs
            | SourceKind::Photos
            | SourceKind::Notes
            | SourceKind::Notion => {
                return Err(ApiError::invalid(
                    "folders and files go into a collection as its files: use view_in_place, \
                     add_in_place_folder or add_in_place_files",
                ));
            }
            SourceKind::Csv => {
                let csv = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("csv"));
                if !path.is_file() || !csv {
                    return Err(ApiError::invalid(format!(
                        "{} is not a CSV file",
                        path.display()
                    )));
                }
                csv_config(&path, &table).await?
            }
            SourceKind::FlomoExport => {
                if !path.is_file() {
                    return Err(ApiError::invalid(format!(
                        "{} is not a flomo HTML or ZIP export",
                        path.display()
                    )));
                }
                SourceConfig::FlomoExport {
                    path: path.to_string_lossy().into_owned(),
                }
            }
            SourceKind::FlomoMcp => {
                return Err(ApiError::invalid(
                    "flomo MCP needs its endpoint and token; use `oikome source add`",
                ));
            }
        };
        let writes = match &config {
            SourceConfig::Csv { .. } => table.as_str(),
            SourceConfig::FlomoExport { .. } | SourceConfig::FlomoMcp { .. } => "memos",
            _ => return Err(ApiError::internal("a connector has no destination table")),
        };
        if self.catalog.list_sources().into_iter().any(|def| {
            def.space() == space
                && match serde_json::from_value::<SourceConfig>(def.config.clone()) {
                    Ok(SourceConfig::Csv {
                        table: existing, ..
                    }) => existing.name == writes,
                    Ok(SourceConfig::FlomoExport { .. } | SourceConfig::FlomoMcp { .. }) => {
                        writes == "memos"
                    }
                    _ => false,
                }
        }) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("a source already writes {space}.{writes}"),
            ));
        }

        let base = match slug(&stem) {
            s if s.starts_with(|c: char| c.is_ascii_alphabetic()) => s,
            s if s.is_empty() => "source".to_string(),
            s => format!("source-{s}"),
        };
        if let Some(name) = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            oikome_catalog::source::validate_source_name(name)?;
            if self.catalog.get_source(name).is_ok() {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    format!("source '{name}' is already registered"),
                ));
            }
        }
        let place = place_key(&kind_and_place(&config).1);
        let back = req
            .name
            .is_none()
            .then(|| {
                self.settings()
                    .ok()?
                    .removed_sources
                    .get(&place)
                    .filter(|name| *name == space && self.catalog.get_source(name).is_err())
                    .cloned()
            })
            .flatten();
        let name = back.or(req.name).unwrap_or_else(|| {
            std::iter::once(base.clone())
                .chain((2..).map(|i| format!("{base}-{i}")))
                .find(|name| self.catalog.get_source(name).is_err())
                .unwrap_or(base)
        });
        let (plugin, capability) = self.source_plugin(req.kind)?.unzip();
        let target = SourceTarget {
            table: Some(writes.to_string()),
            plugin,
            capability,
        };
        self.session(None)
            .add_source_to_target(&name, space, target, config, Some(EVERY), None)
            .await?;
        self.update_settings(|s| s.removed_sources.remove(&place))?;
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| ApiError::internal("the added source is missing"))
    }

    /// Change selected Notion content or replace its token, then sync in the
    /// background. Files from roots no longer selected are removed by the
    /// source-owned inventory after a successful pull.
    pub async fn update_notion_source(
        &self,
        caller: &Caller,
        req: UpdateNotionSource,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        if req.roots.is_none() && req.token.is_none() {
            return Err(ApiError::invalid(
                "choose new Notion content or enter a new token",
            ));
        }
        if req
            .roots
            .as_ref()
            .is_some_and(|roots| roots.is_empty() || roots.len() > 100)
        {
            return Err(ApiError::invalid(
                "choose 1 to 100 Notion pages or databases",
            ));
        }
        let roots = req
            .roots
            .as_ref()
            .map(|roots| {
                roots
                    .iter()
                    .map(connect_root)
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        if let Some(token) = &req.token {
            let def = self.catalog.get_source(&req.source)?;
            let SourceConfig::Notion { roots: current, .. } =
                serde_json::from_value::<SourceConfig>(def.config).map_err(ApiError::internal)?
            else {
                return Err(ApiError::invalid("not a Notion source"));
            };
            let unreadable: Vec<String> = serde_json::from_str(
                &self
                    .session(None)
                    .check_notion(
                        &req.source,
                        roots.as_deref().unwrap_or(&current),
                        Some(zeroize::Zeroizing::new(token.clone())),
                    )
                    .await?,
            )
            .map_err(ApiError::internal)?;
            if !unreadable.is_empty() {
                let titles = unreadable.join(", ");
                return Err(ApiError::invalid(format!(
                    "this token cannot read: {titles}. Connect those pages to this integration in Notion, or remove them in Change Pages"
                ))
                .because("notion_roots_unreadable")
                .with("titles", titles));
            }
        }
        self.session(None).spawn_notion_update(
            req.source.clone(),
            roots,
            req.token.map(zeroize::Zeroizing::new),
        )?;
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|source| source.name == req.source)
            .ok_or_else(|| ApiError::not_found("there is no such source"))
    }

    /// Read a source again now.
    pub async fn pull_source(
        &self,
        caller: &Caller,
        req: SourceRef,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let def = self.catalog.get_source(&req.source)?;
        if let Some(plugin) = def.target.plugin.as_deref() {
            if !self.session(None).plugin_runs(plugin)? {
                return Err(SessionError::PluginDisabled(plugin.to_string()).into());
            }
        }
        if self.session(None).network_required(&def)? {
            return Err(SessionError::PluginNetworkRequired(
                def.target.plugin.clone().unwrap_or_default(),
            )
            .into());
        }
        if matches!(
            serde_json::from_value::<SourceConfig>(def.config),
            Ok(SourceConfig::Notion { .. })
        ) {
            if self.session(None).file_progress(&req.source).is_none() {
                self.spawn_source_pull(&req.source);
            }
        } else {
            self.session(None).pull_source(&req.source).await?;
        }
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name == req.source)
            .ok_or_else(|| ApiError::not_found("there is no such source"))
    }

    /// How often a source is read, from the choices the apps offer.
    pub async fn set_source_every(
        &self,
        caller: &Caller,
        req: SetSourceEvery,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        if req.every_secs.is_some_and(|s| !EVERY_CHOICES.contains(&s)) {
            return Err(ApiError::invalid(
                "read it every minute, 5 or 30 minutes, hour or day, or only when asked",
            ));
        }
        self.catalog.get_source(&req.source)?;
        self.catalog.set_source_every(&req.source, req.every_secs)?;
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name == req.source)
            .ok_or_else(|| ApiError::not_found("there is no such source"))
    }

    /// A source's recent syncs, newest first.
    pub async fn list_source_runs(
        &self,
        caller: &Caller,
        req: SourceRef,
    ) -> Result<Vec<SourceRun>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        self.catalog.get_source(&req.source)?;
        Ok(self
            .session(None)
            .source_runs(&req.source)
            .await?
            .into_iter()
            .map(|r| SourceRun {
                first_ms: r.first_ms,
                at_ms: r.at_ms,
                failure: r.failure,
                upserted: r.upserted,
                deleted: r.deleted,
                added: r.added,
                updated: r.updated,
                count: r.count,
            })
            .collect())
    }

    /// Pause a source, or resume it. Paused, it isn't read on its schedule
    /// (Sync Now still reads it); its collection stays as it is.
    pub async fn pause_source(
        &self,
        caller: &Caller,
        req: PauseSource,
    ) -> Result<SourceSummary, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        self.catalog.get_source(&req.source)?;
        self.catalog.set_source_paused(&req.source, req.paused)?;
        self.list_sources(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name == req.source)
            .ok_or_else(|| ApiError::not_found("there is no such source"))
    }

    /// Stop reading a source; its collection stays as it is, and so do the
    /// files it read. Added again, they go back into that collection.
    pub async fn remove_source(
        &self,
        caller: &Caller,
        req: SourceRef,
    ) -> Result<Vec<SourceSummary>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let def = self.catalog.get_source(&req.source)?;
        self.session(None).remove_source(&req.source)?;
        if let Ok(config) = serde_json::from_value::<SourceConfig>(def.config.clone()) {
            let place = place_key(&kind_and_place(&config).1);
            self.update_settings(|s| s.removed_sources.insert(place, def.space().to_string()))?;
        }
        self.list_sources(caller, Empty {}).await
    }

    /// Turn a CSV source into its file: the file joins a file collection
    /// (an existing one at its top under its own name, or a new one), read
    /// where it is; its analysis table is made; then the source stops. The
    /// collection the source wrote stays as it is, with its shares and
    /// grants, until the owner removes it.
    pub async fn convert_source_to_file(
        &self,
        caller: &Caller,
        req: ConvertSource,
    ) -> Result<ConvertedSource, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let def = self.catalog.get_source(&req.source)?;
        let Ok(SourceConfig::Csv { path, .. }) = serde_json::from_value(def.config.clone()) else {
            return Err(ApiError::invalid("only a CSV source can become its file"));
        };
        let file = oikome_core::paths::canonical(&path)
            .ok()
            .filter(|file| file.is_file())
            .ok_or_else(|| ApiError::invalid(format!("{path} is not there any more")))?;
        let previous = def.space().to_string();
        // A file is a file: it joins a collection, it does not become one.
        let space = req.space.trim().to_string();
        if space.is_empty() {
            return Err(ApiError::invalid("choose a file collection"));
        }
        if space == previous {
            return Err(ApiError::invalid(
                "choose a file collection; this is the collection the source writes",
            ));
        }
        let at = self.add_file_by_reference(&space, &file).await?;
        // The file's own analysis table, as its source's table was; the
        // other files of the collection stay as the owner left them.
        let found = self
            .file_analysis(
                caller,
                crate::SpaceRef {
                    space: space.clone(),
                },
            )
            .await?;
        let analysis = match found.sources.iter().find(|s| s.files.contains(&at)) {
            Some(source) => {
                self.build_analysis(
                    caller,
                    crate::BuildAnalysis {
                        space: space.clone(),
                        tables: vec![source.name.clone()],
                    },
                )
                .await?
            }
            None => found,
        };
        let table = analysis
            .tables
            .iter()
            .find(|table| table.files.contains(&at))
            .map(|table| table.name.clone());
        self.remove_source(caller, SourceRef { source: req.source })
            .await?;

        Ok(ConvertedSource {
            space: self.summary_of(caller, &space).await?,
            path: at,
            table,
            previous,
        })
    }

    /// Open the folder a source reads, or show its file, in this computer's
    /// file manager. Only a registered source's own path is opened.
    pub async fn show_source_files(
        &self,
        caller: &Caller,
        req: SourceRef,
    ) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let def = self.catalog.get_source(&req.source)?;
        let config: SourceConfig = serde_json::from_value(def.config.clone())
            .map_err(|e| ApiError::internal(format!("source settings: {e}")))?;
        let (path, folder) = match &config {
            SourceConfig::PhotosFolder { path } | SourceConfig::NotesFolder { path } => {
                (PathBuf::from(path), true)
            }
            SourceConfig::Csv { path, .. } | SourceConfig::FlomoExport { path } => {
                (PathBuf::from(path), false)
            }
            SourceConfig::FlomoMcp { .. } => {
                return Err(ApiError::new(
                    ErrorCode::Invalid,
                    "this source is a service, not files",
                ))
            }
            SourceConfig::Notion { .. } => {
                let location = self.in_place_of(def.space())?;
                let oikome_catalog::LocationFormat::InPlace {
                    place: None, path, ..
                } = location.format
                else {
                    return Err(ApiError::invalid("this Notion collection is not local"));
                };
                let folder = match &config {
                    SourceConfig::Notion { folder, .. } => folder,
                    _ => unreachable!(),
                };
                (PathBuf::from(path).join(folder), true)
            }
        };
        if !path.exists() {
            return Err(ApiError::invalid(format!(
                "{} is not there any more",
                path.display()
            )));
        }
        reveal(&path, folder).map_err(ApiError::internal)?;
        Ok(Empty {})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_files() {
        assert_eq!(slug("Bank Export 2025"), "bank-export-2025");
        assert_eq!(slug("  photos/"), "photos");
        assert_eq!(slug("Pastéis"), "past-is");
        assert_eq!(table_name("2025 export"), "rows");
        assert_eq!(table_name("Bank export"), "bank_export");
    }
}
