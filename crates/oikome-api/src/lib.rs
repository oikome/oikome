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

//! Oikome's API for everything above the node (architecture v3 §13.4):
//! Oikome's own apps (web now; desktop and phone later), plugins and MCP.
//! The peer protocol between nodes is not here (`oikome-protocol`,
//! `oikome-network`).
//!
//! The API has no transport. `oikome serve --web` exposes it over HTTP on
//! loopback; the desktop app will call it in process. Every call names its
//! [`Caller`]: the owner, or a principal (a DID holding a UCAN). Operations
//! that change the node refuse a principal; what a principal reads goes
//! through the semantic layer like a peer's request.
//!
//! The API never builds SQL from request fields: names are checked against
//! the catalog and the operations call the node directly. Only `run_sql`
//! runs SQL, the owner's own; `add_examples` runs this crate's constants.

mod agent_skills;
mod analysis;
mod assistant_config;
mod assistants;
mod backup;
mod borrowing;
mod charts;
mod contact_skills;
mod datasets;
mod devices;
mod dropbox;
mod editing;
pub mod error;
mod examples;
mod file_analysis;
mod filters;
mod google;
mod groups;
mod home_pins;
mod in_place;
mod invites;
mod knowledge;
mod lending;
mod marks;
mod network;
mod places;
mod plugin_catalog;
mod plugins;
mod previews;
mod public;
mod registry;
mod save;
mod search;
mod skill_files;
mod skills;
mod sources;
pub mod types;
mod xmp;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_ipc::writer::StreamWriter;
use arrow_schema::SchemaRef;
use oikome_catalog::{LocationFormat, OikomeCatalog, StorageKind};
use oikome_core::{validate_space_name, AccessMode, CreateSpaceRequest};
use oikome_identity::keys::NODE_KEY_FILE;
use oikome_identity::ucan::{ABILITY_QUERY, ABILITY_READ};
use oikome_identity::{
    decode_recovery_key, encode_recovery_key, unix_now, Did, NodeIdentity, ENV_NODE_KEY,
};
use oikome_node::{
    AccessEntry, AccessLog, AccessLogError, AccessQuery, EngineRegistry, OikomeSession, Outcome,
    QueryResult, SessionConfig, StorageCredentials,
};
use oikome_semantic::rewrite::quote_ident;
use oikome_semantic::{split_statements, IssueUcanRequest};
use serde::{Deserialize, Serialize};

pub use agent_skills::{
    mime_of_path as skill_mime_of, other_skill_uri, owner_skill_uri, McpSkill, McpSkillFile,
    McpSkillResource,
};
pub use backup::apply_pending_restore;
pub use error::{ApiError, ErrorCode};
use home_pins::home_pins_of;
pub use in_place::Original;
pub use plugins::PLUGIN_SDK;
pub use skills::DOWNLOAD_PATH as SKILL_DOWNLOAD_PATH;
pub use types::*;

/// Longest `run_sql` text, in bytes.
pub const MAX_SQL_BYTES: usize = 256 * 1024;
/// Most rows a `run_sql` result carries; the rest is cut off.
pub const MAX_RESULT_ROWS: usize = 10_000;
/// Roughly the most bytes a `run_sql` result carries.
pub const MAX_RESULT_BYTES: usize = 32 * 1024 * 1024;
/// Most rows `read_rows` returns at once.
pub const MAX_PAGE_ROWS: u32 = 1_000;
const DEFAULT_PAGE_ROWS: u32 = 100;
const DEFAULT_ACCESS_ROWS: u32 = 100;
const DEFAULT_SHARE_DAYS: u32 = 365;
const MAX_SHARE_DAYS: u32 = 366;
/// The shares a contact has used (accepted), by id, kept once seen (#37).
const USED_SHARES_FILE: &str = "shares-used.json";
/// The data center's name and whether its recovery key was stored, under
/// `.oikome/`.
const NODE_SETTINGS_FILE: &str = "node.json";
/// Longest data center name, in characters.
const MAX_NODE_NAME_CHARS: usize = 64;

/// What the owner set about the data center itself.
#[derive(Debug, Default, Serialize, Deserialize)]
struct NodeSettings {
    #[serde(default)]
    name: String,
    /// When the owner said they stored the recovery key.
    #[serde(default)]
    recovery_key_saved_at_ms: Option<u64>,
    /// When the examples were added; they are added once, so removing them
    /// is for good.
    #[serde(default)]
    examples_added_at_ms: Option<u64>,
    /// The examples still there.
    #[serde(default)]
    examples: Vec<String>,
    /// Where new collections go; this computer when `None`.
    #[serde(default)]
    default_storage: Option<String>,
    /// What the owner called each storage, by its name.
    #[serde(default)]
    storage_labels: BTreeMap<String, String>,
    /// The cards on Home, in order, once the owner arranged them.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "kept_cards"
    )]
    home_cards: Option<Vec<HomeCard>>,
    /// The setting up of this data center is in Activity.
    #[serde(default)]
    setup_logged: bool,
    /// Whether tags go into the XMP sidecars of RAW files in folders on
    /// this computer. Off until the owner turns it on.
    #[serde(default)]
    xmp_sidecars: bool,
    /// Status issues the owner hid until their condition changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    status_ignores: Vec<StatusIgnore>,
    /// Collections saved from filters (Keep Updated or Only These Files).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) saved_filters: Vec<filters::StoredFilter>,
    /// Collections whose source was removed, by the file or folder it read:
    /// added again, it goes back into its collection.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    removed_sources: BTreeMap<String, String>,
    /// The folders of photos and notes that sources used to copy are viewed
    /// in place now (3.9); done once.
    #[serde(default)]
    folders_in_place: bool,
    /// What to do when something needs this computer reached from outside
    /// its network (3.12).
    #[serde(default)]
    reach_policy: ReachPolicy,
    /// Shares (`share:<id>`) and lending (`lend:<did>`) the owner allowed
    /// to be reached from outside, one at a time; each ends with its share
    /// or lending.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    reach_for: Vec<String>,
    /// The owner turned off helping contacts meet here.
    #[serde(default)]
    help_contacts_off: bool,
    /// Source-save and overwrite confirmations, with their safety fingerprints.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    save_confirmations: Vec<editing::SaveConfirmation>,
    /// Backups: whether on, where they go, when, and how they ended.
    #[serde(default, skip_serializing_if = "backup::BackupState::is_empty")]
    backup: backup::BackupState,
}

/// The owner's own steps in Activity: setting up this data center, adding
/// the examples, saving the recovery key. They are kept with the reads, as
/// "You", through this computer.
pub const OWNER_SETUP: &str = "owner_setup";
pub const OWNER_EXAMPLES: &str = "owner_examples";
pub const OWNER_KEY: &str = "owner_key";

/// A card as `node.json` keeps it: with its width, or an id alone, as
/// Home was kept before cards had widths.
#[derive(Deserialize)]
#[serde(untagged)]
enum KeptCard {
    Card(Box<HomeCard>),
    Id(String),
}

fn kept_cards<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<HomeCard>>, D::Error> {
    let kept = Option::<Vec<KeptCard>>::deserialize(d)?;
    Ok(kept.map(|cards| {
        cards
            .into_iter()
            .map(|card| match card {
                KeptCard::Card(card) => *card,
                KeptCard::Id(id) => HomeCard {
                    id,
                    width: None,
                    chart: None,
                    pin: None,
                },
            })
            .collect()
    }))
}

/// At most this many cards on Home, each id this long, each spanning
/// this many of its twelve columns.
const MAX_HOME_CARDS: usize = 32;
const MAX_CARD_ID: usize = 80;
const CARD_WIDTHS: std::ops::RangeInclusive<u8> = 4..=12;

/// Home has no room for another card.
fn home_full() -> ApiError {
    ApiError::invalid(format!("Home is full: it holds {MAX_HOME_CARDS} cards"))
        .because("home_full")
        .with("max", MAX_HOME_CARDS.to_string())
}

/// A new card id, `<kind>:` and random hex, that no card on Home has.
fn new_card_id(cards: &[HomeCard], kind: &str) -> Result<String, ApiError> {
    loop {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
        let id = format!("{kind}:{}", hex::encode(bytes));
        if !cards.iter().any(|card| card.id == id) {
            return Ok(id);
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Who is calling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// The node's owner: the web app logged in on this machine, the desktop app.
    Owner,
    /// Someone the owner granted access to: an AI tool, a plugin.
    Principal { did: String },
    /// A paired phone or tablet with the device-only read allowlist.
    OwnerDevice { did: String, token_id: String },
}

impl Caller {
    fn require_owner(&self) -> Result<(), ApiError> {
        match self {
            Caller::Owner => Ok(()),
            Caller::Principal { .. } | Caller::OwnerDevice { .. } => Err(
                ApiError::permission_denied("only the node's owner can do this"),
            ),
        }
    }

    fn require_read(&self) -> Result<(), ApiError> {
        match self {
            Caller::Owner | Caller::OwnerDevice { .. } => Ok(()),
            Caller::Principal { .. } => Err(ApiError::permission_denied(
                "only the node's owner or a paired device can do this",
            )),
        }
    }
}

/// Rows, as an Arrow IPC stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rows {
    pub ipc: Vec<u8>,
    /// Whether rows were cut off at [`MAX_RESULT_ROWS`] or [`MAX_RESULT_BYTES`].
    pub truncated: bool,
}

/// What `run_sql` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlResult {
    /// The last statement returned rows.
    Rows(Rows),
    /// It returned none.
    Done(SqlDone),
}

/// Storages' room (free and total bytes, if known) by name, and when it
/// was asked.
type Rooms = HashMap<String, (std::time::Instant, Option<(u64, u64)>)>;

/// The API over one node.
#[derive(Clone)]
pub struct Api {
    catalog: Arc<OikomeCatalog>,
    engines: Arc<EngineRegistry>,
    access_log: Option<AccessLog>,
    flight_url: Option<String>,
    /// One change to the node's own files (settings, invites) at a time,
    /// so two at once (Home arranged while the node is renamed) both land.
    settings_lock: Arc<std::sync::Mutex<()>>,
    /// When each plugin last read each collection, so Activity says it once
    /// in a while rather than at every look at Home.
    plugin_reads: Arc<std::sync::Mutex<HashMap<(String, String), u64>>>,
    /// Summaries worked out on a lent computer, kept for a while.
    totals: Arc<std::sync::Mutex<HashMap<borrowing::KeptKey, borrowing::Kept>>>,
    /// The node's peer-to-peer layer, in the serving process (3.12).
    network: Option<Arc<dyn oikome_network::NodeNetwork>>,
    /// Where Google's sign-in is (3.4c): Google's own, or a test's.
    google_endpoints: oikome_vfs::google::Endpoints,
    /// Google sign-ins under way.
    sign_ins: google::SignIns,
    /// Where Dropbox's sign-in is: Dropbox's own, or a test's.
    dropbox_endpoints: oikome_vfs::dropbox::Endpoints,
    /// Dropbox sign-ins under way.
    dropbox_sign_ins: dropbox::SignIns,
    /// Google Drive's room by storage, and when it was asked.
    rooms: Arc<std::sync::Mutex<Rooms>>,
    /// The independent official plugin catalog, or a test's.
    registry: registry::Endpoints,
    /// One catalog check or catalog install at a time (plugin_catalog.rs).
    plugin_checks: plugin_catalog::Checks,
    public_live: public::LiveState,
    /// The backup or check under way.
    backup_job: backup::Job,
    /// Short-lived QR pairings, in the serving process only.
    device_pairings: devices::Pairings,
    /// Invites of shares with groups on their way (#38).
    group_sends: groups::Sending,
    /// Agents › Skills: digests, download links, contacts' skills staged.
    skills: skills::State,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Api")
            .field("root", &self.catalog.root_path())
            .finish_non_exhaustive()
    }
}

fn encode_rows(
    schema: &SchemaRef,
    batches: &[RecordBatch],
    max_rows: usize,
    max_bytes: usize,
) -> Result<Rows, ApiError> {
    let mut kept = Vec::new();
    let (mut rows, mut bytes, mut truncated) = (0usize, 0usize, false);
    for batch in batches.iter().filter(|b| b.num_rows() > 0) {
        if rows >= max_rows || bytes >= max_bytes {
            truncated = true;
            break;
        }
        let room = max_rows - rows;
        let batch = if batch.num_rows() > room {
            truncated = true;
            batch.slice(0, room)
        } else {
            batch.clone()
        };
        rows += batch.num_rows();
        bytes += batch.get_array_memory_size();
        kept.push(batch);
    }
    let mut ipc = Vec::new();
    {
        let mut writer = StreamWriter::try_new(&mut ipc, schema).map_err(ApiError::internal)?;
        for batch in &kept {
            writer.write(batch).map_err(ApiError::internal)?;
        }
        writer.finish().map_err(ApiError::internal)?;
    }
    Ok(Rows { ipc, truncated })
}

/// The single number a `count(*)` returned.
fn first_count(batches: &[RecordBatch]) -> Option<u64> {
    let batch = batches.iter().find(|b| b.num_rows() > 0)?;
    let column = batch.column(0);
    if let Some(a) = column.as_any().downcast_ref::<arrow_array::Int64Array>() {
        return u64::try_from(a.value(0)).ok();
    }
    column
        .as_any()
        .downcast_ref::<arrow_array::UInt64Array>()
        .map(|a| a.value(0))
}

/// A storage's name as the owner gave it: 1 to [`MAX_NODE_NAME_CHARS`]
/// characters, none of them control characters.
fn storage_label(label: &str) -> Result<&str, ApiError> {
    let label = label.trim();
    if label.is_empty()
        || label.chars().count() > MAX_NODE_NAME_CHARS
        || label.chars().any(char::is_control)
    {
        return Err(ApiError::invalid(format!(
            "a storage's name has 1 to {MAX_NODE_NAME_CHARS} characters"
        )));
    }
    Ok(label)
}

fn parse_did(text: &str) -> Result<String, ApiError> {
    Did::parse(text)
        .map(|d| d.to_string())
        .map_err(|_| ApiError::invalid(format!("'{text}' is not a DID")))
}

fn format_name(format: &LocationFormat) -> &'static str {
    match format {
        LocationFormat::IcebergParquet { .. } => "iceberg",
        LocationFormat::SqliteFile { .. } => "sqlite",
        other => other.name(),
    }
}

fn contact_of(c: oikome_catalog::Contact) -> Contact {
    Contact {
        did: c.did,
        name: c.name,
        added_at_ms: c.added_at_ms,
    }
}

/// The names Activity uses to identify a caller, shared by its list and counts.
struct AccessNames {
    own: String,
    plugins: BTreeMap<String, String>,
    assistants: BTreeMap<String, String>,
    devices: BTreeMap<String, String>,
    people: BTreeMap<String, String>,
    gone: HashMap<String, String>,
}

impl AccessNames {
    fn named(
        known: &BTreeMap<String, String>,
        gone: &HashMap<String, String>,
        did: &str,
    ) -> Option<String> {
        known.get(did).or_else(|| gone.get(did)).cloned()
    }

    fn person_name(&self, did: &str) -> Option<String> {
        Self::named(&self.people, &self.gone, did)
    }

    fn who(&self, caller: Option<&str>, method: &str) -> (AccessWho, Option<String>) {
        match caller {
            _ if method.starts_with("owner_") => (AccessWho::You, None),
            Some(did) if did == self.own => (AccessWho::You, None),
            Some(did) if method == plugins::READ_METHOD || method == "plugin_network" => (
                AccessWho::Plugin,
                Self::named(&self.plugins, &self.gone, did),
            ),
            Some(did) if method.starts_with(assistants::METHOD_PREFIX) => (
                AccessWho::Assistant,
                Self::named(&self.assistants, &self.gone, did),
            ),
            // A phone's requests, and its pairing once it paired.
            Some(did)
                if method.starts_with("device:")
                    || (method == oikome_protocol::METHOD_PAIR_DEVICE
                        && self.devices.contains_key(did)) =>
            {
                (
                    AccessWho::Device,
                    Self::named(&self.devices, &self.gone, did),
                )
            }
            Some(did) => match self.person_name(did) {
                Some(name) => (AccessWho::Person, Some(name)),
                None => (AccessWho::Unknown, None),
            },
            None => (AccessWho::Unknown, None),
        }
    }
}

impl Api {
    /// The API over the node made of `catalog` and `engines`.
    pub fn new(catalog: Arc<OikomeCatalog>, engines: Arc<EngineRegistry>) -> Self {
        Self {
            catalog,
            engines,
            access_log: None,
            flight_url: None,
            settings_lock: Arc::default(),
            plugin_reads: Arc::default(),
            totals: Arc::default(),
            network: None,
            google_endpoints: oikome_vfs::google::Endpoints::default(),
            sign_ins: google::SignIns::default(),
            dropbox_endpoints: oikome_vfs::dropbox::Endpoints::default(),
            dropbox_sign_ins: dropbox::SignIns::default(),
            rooms: Arc::default(),
            registry: registry::Endpoints::default(),
            plugin_checks: plugin_catalog::Checks::default(),
            public_live: public::LiveState::default(),
            backup_job: backup::Job::default(),
            group_sends: groups::Sending::default(),
            device_pairings: devices::Pairings::default(),
            skills: skills::State::default(),
        }
    }

    /// Fetch skills' download addresses through `network` (a test's
    /// boundary) instead of the node's own.
    #[doc(hidden)]
    pub fn with_skill_network(mut self, network: Arc<oikome_node::PluginNetwork>) -> Self {
        self.skills.network = Some(network);
        self
    }

    /// Reach peers and be reached across networks through `network` (the
    /// serving process's peer-to-peer layer).
    pub fn with_network(mut self, network: Arc<dyn oikome_network::NodeNetwork>) -> Self {
        self.network = Some(network);
        self
    }

    /// Read the plugin catalog (`catalog.json`, with `downloads.json` and
    /// `status.json` beside it) from elsewhere in an integration test.
    #[doc(hidden)]
    pub fn with_plugin_catalog(mut self, catalog: String, download_prefix: String) -> Self {
        self.registry.catalog = Some(catalog);
        self.registry.download_prefix = download_prefix;
        self
    }

    /// Read access history from `log`; without one, `list_access` is empty.
    pub fn with_access_log(mut self, log: AccessLog) -> Self {
        self.engines.plugin_network().set_access_log(log.clone());
        self.access_log = Some(log);
        self
    }

    /// Where peers reach this node's Flight service, for `node_info`.
    pub fn with_flight_url(mut self, url: impl Into<String>) -> Self {
        self.flight_url = Some(url.into());
        self
    }

    fn session(&self, default_space: Option<String>) -> OikomeSession {
        OikomeSession::new(
            self.catalog.clone(),
            self.engines.clone(),
            SessionConfig {
                default_space,
                principal: None,
            },
        )
    }

    /// Pick up changes other processes of the node made (`oikome sql`).
    fn refresh(&self) -> Result<(), ApiError> {
        self.catalog.refresh()?;
        Ok(())
    }

    fn node_did(&self) -> Result<String, ApiError> {
        Ok(self.engines.identity()?.did().to_string())
    }

    fn settings_path(&self) -> std::path::PathBuf {
        self.catalog.oikome_dir().join(NODE_SETTINGS_FILE)
    }

    fn settings(&self) -> Result<NodeSettings, ApiError> {
        match std::fs::read(self.settings_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(ApiError::internal),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(NodeSettings::default()),
            Err(e) => Err(ApiError::internal(e)),
        }
    }

    /// Replace the settings file at once (a temporary file of this write's
    /// own, then rename).
    fn save_settings(&self, settings: &NodeSettings) -> Result<(), ApiError> {
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = self.settings_path();
        let bytes = serde_json::to_vec_pretty(settings).map_err(ApiError::internal)?;
        let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.{}-{n}.tmp", std::process::id()));
        std::fs::create_dir_all(self.catalog.oikome_dir()).map_err(ApiError::internal)?;
        std::fs::write(&tmp, bytes).map_err(ApiError::internal)?;
        std::fs::rename(&tmp, &path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            ApiError::internal(e)
        })
    }

    /// Change the settings: read, change and write them as one step.
    fn update_settings<T>(
        &self,
        change: impl FnOnce(&mut NodeSettings) -> T,
    ) -> Result<T, ApiError> {
        let _one = self
            .settings_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut settings = self.settings()?;
        let out = change(&mut settings);
        self.save_settings(&settings)?;
        Ok(out)
    }

    // ----- Node -----

    /// This node: its DID, name, version, data directory and Flight address.
    pub async fn node_info(&self, caller: &Caller, _: Empty) -> Result<NodeInfo, ApiError> {
        let owner = matches!(caller, Caller::Owner);
        let device = matches!(caller, Caller::OwnerDevice { .. });
        let settings = if owner || device {
            self.settings()?
        } else {
            NodeSettings::default()
        };
        if owner {
            // A data center set up before Activity said so says it now.
            self.log_setup(&settings, true)?;
        }
        Ok(NodeInfo {
            did: self.node_did()?,
            name: settings.name,
            version: env!("CARGO_PKG_VERSION").to_string(),
            mobile_protocol: oikome_protocol::DEVICE_PROTOCOL_VERSION,
            platform: std::env::consts::OS.to_string(),
            // Only the owner learns where the data lives.
            data_dir: if owner {
                self.catalog.root_path().to_string()
            } else {
                String::new()
            },
            recovery_key_saved: settings.recovery_key_saved_at_ms.is_some(),
            recovery_key_saved_at_ms: settings.recovery_key_saved_at_ms,
            host: if owner {
                places::host_name()
            } else {
                String::new()
            },
            owner_name: if owner {
                places::owner_name()
            } else {
                String::new()
            },
            home_cards: settings.home_cards.clone(),
            flight_url: if owner { self.flight_url.clone() } else { None },
        })
    }

    /// The issues the owner hid from Status until their condition changes.
    pub async fn list_status_ignores(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<StatusIgnore>, ApiError> {
        caller.require_owner()?;
        Ok(self.settings()?.status_ignores)
    }

    /// Hide one Status issue until the condition its fingerprint names changes.
    pub async fn ignore_status(
        &self,
        caller: &Caller,
        req: StatusIgnore,
    ) -> Result<Vec<StatusIgnore>, ApiError> {
        caller.require_owner()?;
        let id = req.id.trim();
        if id.is_empty()
            || id.chars().count() > 160
            || req.fingerprint.is_empty()
            || req.fingerprint.len() > 4096
        {
            return Err(ApiError::invalid(
                "a Status issue has an id and a condition",
            ));
        }
        self.update_settings(|settings| {
            settings.status_ignores.retain(|entry| entry.id != id);
            settings.status_ignores.push(StatusIgnore {
                id: id.to_string(),
                fingerprint: req.fingerprint,
            });
        })?;
        Ok(self.settings()?.status_ignores)
    }

    /// Put an ignored Status issue back in the list.
    pub async fn unignore_status(
        &self,
        caller: &Caller,
        req: StatusIgnoreRef,
    ) -> Result<Vec<StatusIgnore>, ApiError> {
        caller.require_owner()?;
        self.update_settings(|settings| {
            settings.status_ignores.retain(|entry| entry.id != req.id)
        })?;
        Ok(self.settings()?.status_ignores)
    }

    /// Give the data center a name.
    pub async fn rename_node(&self, caller: &Caller, req: NodeName) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let name = req.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_NODE_NAME_CHARS
            || name.chars().any(char::is_control)
        {
            return Err(ApiError::invalid(format!(
                "a name has 1 to {MAX_NODE_NAME_CHARS} characters"
            )));
        }
        self.update_settings(|settings| settings.name = name.to_string())?;
        self.node_info(caller, Empty {}).await
    }

    pub(crate) fn publish_home_snapshot(
        &self,
        space: &str,
        table: &str,
        view: &AnalysisView,
    ) -> Result<(), ApiError> {
        let outcome = self.update_settings(|settings| {
            let cards = settings.home_cards.get_or_insert_with(Vec::new);
            let existing = cards.iter().position(|card| {
                card.chart.as_ref().is_some_and(|chart| {
                    chart.space == space
                        && chart.table == table
                        && chart.view.as_deref() == Some(view.id.as_str())
                })
            });
            if existing.is_none() && cards.len() >= MAX_HOME_CARDS {
                return Err(home_full());
            }
            let snapshot = HomeChart {
                space: space.to_string(),
                table: table.to_string(),
                view: Some(view.id.clone()),
                name: view.name.clone(),
                config: view.config.clone(),
                by: view.by.clone(),
                saved_at_ms: view.saved_at_ms,
                published_at_ms: now_ms(),
            };
            if let Some(index) = existing {
                cards[index].chart = Some(snapshot);
            } else {
                let id = new_card_id(cards, "chart")?;
                cards.push(HomeCard {
                    id,
                    width: None,
                    chart: Some(snapshot),
                    pin: None,
                });
            }
            Ok(())
        })?;
        outcome
    }

    /// Before anything is written: publishing the chart `view` (none yet
    /// for a chart saved the first time) would add a card, and Home has no
    /// room for one.
    pub(crate) fn check_home_room(
        &self,
        space: &str,
        table: &str,
        view: Option<&str>,
    ) -> Result<(), ApiError> {
        let settings = self.settings()?;
        let cards = settings.home_cards.as_deref().unwrap_or_default();
        let has_card = view.is_some_and(|view| {
            cards.iter().any(|card| {
                card.chart.as_ref().is_some_and(|chart| {
                    chart.space == space
                        && chart.table == table
                        && chart.view.as_deref() == Some(view)
                })
            })
        });
        if !has_card && cards.len() >= MAX_HOME_CARDS {
            return Err(home_full());
        }
        Ok(())
    }

    pub(crate) fn check_home_card_for_save(&self, id: &str) -> Result<(), ApiError> {
        let settings = self.settings()?;
        let card = settings
            .home_cards
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|card| card.id == id)
            .ok_or_else(|| ApiError::invalid("the Home card does not exist"))?;
        if card
            .chart
            .as_ref()
            .is_some_and(|chart| chart.view.is_some())
        {
            return Err(ApiError::invalid("the Home card still has a chart"));
        }
        if card.chart.is_none() {
            return Err(ApiError::invalid("the Home card is not a chart card"));
        }
        Ok(())
    }

    pub(crate) fn attach_home_card(&self, id: &str, view: &AnalysisView) -> Result<(), ApiError> {
        let outcome = self.update_settings(|settings| {
            let card = settings
                .home_cards
                .as_deref_mut()
                .unwrap_or_default()
                .iter_mut()
                .find(|card| card.id == id)
                .ok_or_else(|| ApiError::invalid("the Home card does not exist"))?;
            let chart = card
                .chart
                .as_mut()
                .ok_or_else(|| ApiError::invalid("the Home card is not a chart card"))?;
            if chart.view.is_some() {
                return Err(ApiError::invalid("the Home card still has a chart"));
            }
            chart.view = Some(view.id.clone());
            Ok(())
        })?;
        outcome
    }

    pub(crate) fn remove_home_chart(
        &self,
        space: &str,
        table: &str,
        view: &str,
        from_home: bool,
    ) -> Result<(), ApiError> {
        self.update_settings(|settings| {
            let Some(cards) = &mut settings.home_cards else {
                return;
            };
            if from_home {
                cards.retain(|card| {
                    !card.chart.as_ref().is_some_and(|chart| {
                        chart.space == space
                            && chart.table == table
                            && chart.view.as_deref() == Some(view)
                    })
                });
            } else {
                for chart in cards.iter_mut().filter_map(|card| card.chart.as_mut()) {
                    if chart.space == space
                        && chart.table == table
                        && chart.view.as_deref() == Some(view)
                    {
                        chart.view = None;
                    }
                }
            }
        })
    }

    /// Keep the cards the owner arranged on Home. The ids are the apps'
    /// own; the node only checks their size and characters. A chart's or a
    /// pin's card keeps what publishing or pinning made of it.
    pub async fn set_home_cards(
        &self,
        caller: &Caller,
        req: HomeCards,
    ) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let ok = req.cards.len() <= MAX_HOME_CARDS
            && req.cards.iter().all(|card| {
                !card.id.is_empty()
                    && card.id.len() <= MAX_CARD_ID
                    && card
                        .id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_'))
                    && card.width.is_none_or(|w| CARD_WIDTHS.contains(&w))
            });
        if !ok {
            return Err(ApiError::invalid(format!(
                "up to {MAX_HOME_CARDS} cards, each named with letters, digits, ':', '-' or '_' \
                 and {} to {} columns wide",
                CARD_WIDTHS.start(),
                CARD_WIDTHS.end()
            )));
        }
        let outcome: Result<(), ApiError> = self.update_settings(|settings| {
            let previous = settings.home_cards.clone().unwrap_or_default();
            let mut kept_ids = BTreeSet::new();
            let cards = req
                .cards
                .into_iter()
                .map(|card| {
                    let chart = card.id.starts_with("chart:");
                    if !chart && !card.id.starts_with("pin:") {
                        return Ok(HomeCard {
                            chart: None,
                            pin: None,
                            ..card
                        });
                    }
                    if !kept_ids.insert(card.id.clone()) {
                        return Err(ApiError::invalid(if chart {
                            "a chart appears twice on Home"
                        } else {
                            "a pinned card appears twice on Home"
                        }));
                    }
                    let old = previous.iter().find(|old| old.id == card.id);
                    let (chart, pin) = if chart {
                        let snapshot = old.and_then(|old| old.chart.clone()).ok_or_else(|| {
                            ApiError::invalid("a new chart card must be published first")
                        })?;
                        (Some(snapshot), None)
                    } else {
                        let pin = old.and_then(|old| old.pin.clone()).ok_or_else(|| {
                            ApiError::invalid("a new pinned card must be pinned first")
                        })?;
                        (None, Some(pin))
                    };
                    Ok(HomeCard {
                        id: card.id,
                        width: card.width,
                        chart,
                        pin,
                    })
                })
                .collect::<Result<Vec<_>, ApiError>>()?;
            settings.home_cards = Some(cards);
            Ok(())
        })?;
        outcome?;
        self.node_info(caller, Empty {}).await
    }

    /// Publish a saved chart to Home as the snapshot last saved on the node.
    pub async fn publish_home_chart(
        &self,
        caller: &Caller,
        req: AnalysisViewRef,
    ) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let view = self.analysis_view_for_home(&req.space, &req.table, &req.id)?;
        self.publish_home_snapshot(&req.space, &req.table, &view)?;
        self.node_info(caller, Empty {}).await
    }

    /// The node's recovery key, for the owner to store. It is never logged.
    pub async fn recovery_key(&self, caller: &Caller, _: Empty) -> Result<RecoveryKey, ApiError> {
        caller.require_owner()?;
        let identity = self.engines.identity()?;
        let key = identity.with_seed(encode_recovery_key);
        Ok(RecoveryKey {
            key: key.to_string(),
        })
    }

    /// Record that the owner stored the recovery key.
    pub async fn confirm_recovery_key(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let at = now_ms();
        self.update_settings(|settings| settings.recovery_key_saved_at_ms = Some(at))?;
        self.log_owner(OWNER_KEY, Vec::new(), at);
        self.node_info(caller, Empty {}).await
    }

    /// Put one of the owner's own steps in Activity, at `at_ms`.
    fn log_owner(&self, method: &str, spaces: Vec<String>, at_ms: u64) {
        let (Some(log), Ok(did)) = (&self.access_log, self.node_did()) else {
            return;
        };
        log.record(AccessEntry {
            at_ms,
            caller: Some(did),
            method: method.to_string(),
            spaces,
            token_id: None,
            outcome: Outcome::Allowed,
            reason: None,
            detail: None,
            merge: false,
        });
    }

    /// Put the setting up of this data center in Activity, once: when its
    /// examples are added (the end of the first run), or, for one set up
    /// before Activity said so, at the times its settings kept.
    fn log_setup(&self, settings: &NodeSettings, backfill: bool) -> Result<(), ApiError> {
        let Some(examples_at) = settings.examples_added_at_ms else {
            return Ok(());
        };
        if settings.setup_logged || self.access_log.is_none() {
            return Ok(());
        }
        // Set up before anything else it did: a key saved during the first
        // run comes after.
        let first = settings
            .recovery_key_saved_at_ms
            .map_or(examples_at, |key| key.min(examples_at));
        self.log_owner(OWNER_SETUP, Vec::new(), first.saturating_sub(1));
        self.log_owner(OWNER_EXAMPLES, settings.examples.clone(), examples_at);
        if backfill {
            if let Some(key) = settings.recovery_key_saved_at_ms {
                self.log_owner(OWNER_KEY, Vec::new(), key);
            }
        }
        self.update_settings(|settings| settings.setup_logged = true)
    }

    // ----- Spaces -----

    /// Every Space, ordered by name, with the number of contacts it is shared with.
    pub async fn list_spaces(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<SpaceSummary>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let examples = self.settings()?.examples;
        let mut shared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for share in self.shares()? {
            if share.status == ShareStatus::Active {
                shared.entry(share.space).or_default().insert(share.did);
            }
        }
        // When a source last brought something into its tables: their file changes at every sync.
        let session = self.session(None);
        let mut brought: BTreeMap<String, u64> = BTreeMap::new();
        for source in self.catalog.list_sources() {
            let runs = session.source_runs(&source.name).await.unwrap_or_default();
            let last = runs.iter().find(|r| r.upserted + r.deleted > 0);
            // None of the syncs kept did: before the first of them.
            let Some(at) = last.map(|r| r.at_ms).or(runs.last().map(|r| r.first_ms)) else {
                continue;
            };
            let newest = brought.entry(source.space().to_string()).or_default();
            *newest = at.max(*newest);
        }
        Ok(self
            .catalog
            .list_spaces()
            .into_iter()
            .map(|space| {
                let location = self.catalog.get_location(&space.location).ok();
                let format = location
                    .as_ref()
                    .map(|l| format_name(&l.format))
                    .unwrap_or("unknown");
                let storage = location.and_then(|l| l.storage).map(|b| b.storage);
                // A remote Space: whose it is, and until when it is shared.
                let from_did = (space.kind == oikome_core::SpaceKind::Remote)
                    .then(|| space.uri.as_ref().map(|u| u.owner_did.clone()))
                    .flatten();
                let from_name = from_did
                    .as_deref()
                    .and_then(|did| self.catalog.get_contact(did))
                    .map(|c| c.name);
                let expires_at = from_did
                    .is_some()
                    .then(|| self.catalog.remote_token(&space.name).ok())
                    .flatten()
                    .and_then(|t| oikome_identity::Ucan::decode(t.expose()).ok())
                    .map(|u| u.payload().exp);
                let footprint = self.footprint(&space.location);
                let filled = (space.kind == oikome_core::SpaceKind::Transactional)
                    .then(|| brought.get(&space.name).copied())
                    .flatten();
                SpaceSummary {
                    kind: match space.kind {
                        oikome_core::SpaceKind::Analytical => SpaceKind::Analytical,
                        oikome_core::SpaceKind::Transactional => SpaceKind::Transactional,
                        oikome_core::SpaceKind::Remote => SpaceKind::Remote,
                    },
                    format: format.to_string(),
                    readonly: space.access == AccessMode::ReadOnly
                        || space.kind == oikome_core::SpaceKind::Remote,
                    shared_with: shared.get(&space.name).map_or(0, |d| d.len() as u32),
                    storage,
                    example: examples.contains(&space.name),
                    from_did,
                    from_name,
                    expires_at,
                    in_place: self.in_place_summary(&space.location),
                    size_bytes: footprint.0,
                    changed_at_ms: filled.or(footprint.1),
                    name: space.name,
                }
            })
            .collect())
    }

    /// Create a local Space.
    pub async fn create_space(
        &self,
        caller: &Caller,
        req: NewSpace,
    ) -> Result<SpaceSummary, ApiError> {
        caller.require_owner()?;
        validate_space_name(&req.name)?;
        let kind = match req.kind.unwrap_or(SpaceKind::Analytical) {
            SpaceKind::Analytical => oikome_core::SpaceKind::Analytical,
            SpaceKind::Transactional => oikome_core::SpaceKind::Transactional,
            SpaceKind::Remote => {
                return Err(ApiError::invalid(
                    "a remote space is mounted from a share, not created",
                ))
            }
        };
        self.refresh()?;
        if let Some(storage) = &req.storage {
            self.catalog.get_storage(storage)?;
        }
        // A removed Space leaves its files, and the name with them.
        if self.catalog.get_space(&req.name).is_err()
            && self.catalog.get_location(&req.name).is_ok()
        {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "the files of a removed space named '{}' are still in the data directory",
                    req.name
                ),
            ));
        }
        self.session(None)
            .create_space(CreateSpaceRequest {
                name: req.name.clone(),
                kind: Some(kind),
                storage: req.storage.clone(),
                ..Default::default()
            })
            .await?;
        self.list_spaces(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name == req.name)
            .ok_or_else(|| ApiError::internal("created space is missing"))
    }

    /// Drop a Space. Its active shares are revoked first: a token names the
    /// Space by name, and would work again on a new Space of that name.
    /// With `unpin`, its cards come off Home in the same change; without,
    /// they keep their place and come back with a collection of its name.
    pub async fn drop_space(&self, caller: &Caller, req: DropSpace) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        self.catalog.get_space(&req.space)?;
        let session = self.session(None);
        for share in self.shares()? {
            if share.space == req.space && share.status == ShareStatus::Active {
                session.revoke_token(&share.id)?;
            }
        }
        // Its source stops with it; the files it read stay.
        if self.catalog.get_source(&req.space).is_ok() {
            session.remove_source(&req.space)?;
        }
        self.note_removed_collection(&req.space)?;
        session.drop_space(&req.space).await?;
        // The analysis tables made of its files go with it; its files stay.
        self.forget_file_analysis(&req.space).await?;
        let unpin = req.unpin == Some(true);
        let settings = self.settings()?;
        if settings.examples.contains(&req.space) || unpin && home_pins_of(&settings, &req.space) {
            self.update_settings(|settings| {
                settings.examples.retain(|name| name != &req.space);
                if unpin {
                    if let Some(cards) = &mut settings.home_cards {
                        cards.retain(|card| {
                            card.pin.as_ref().is_none_or(|pin| pin.space != req.space)
                        });
                    }
                }
            })?;
        }
        Ok(Empty {})
    }

    /// Where the examples' files go: `Examples` in the folder new
    /// collections go to when the owner picked one on this computer, or in
    /// the data folder. Also the place they are then viewed on: that
    /// folder's storage, or `None` for the data folder on this computer.
    fn examples_folder(&self, settings: &NodeSettings) -> (Option<String>, std::path::PathBuf) {
        let picked = settings
            .default_storage
            .as_deref()
            .and_then(|name| self.catalog.get_storage(name).ok())
            .and_then(|def| match def.kind {
                StorageKind::Folder { path } => Some((def.name, std::path::PathBuf::from(path))),
                _ => None,
            });
        match picked {
            Some((storage, root)) => (Some(storage), root.join("Examples")),
            None => (
                None,
                std::path::PathBuf::from(self.catalog.root_path()).join("Examples"),
            ),
        }
    }

    /// Add the examples a new data center starts with (examples.rs), once:
    /// their files go into `Examples` where the owner keeps their data (a
    /// folder they picked, or the data folder), and each folder is viewed
    /// in place as the collection of its name. Their analysis tables, kept
    /// with the files, are made from them now; Home shows two of their
    /// charts unless the owner has arranged it already. A name already
    /// taken is left alone, and so is a file already there. Returns the
    /// examples there now.
    pub async fn add_examples(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<SpaceSummary>, ApiError> {
        caller.require_owner()?;
        let settings = self.settings()?;
        if settings.examples_added_at_ms.is_none() {
            let mut added = Vec::new();
            self.refresh()?;
            let session = self.session(None);
            let (storage, folder) = self.examples_folder(&settings);
            for name in examples::COLLECTIONS {
                if self.catalog.get_space(name).is_ok()
                    || self.catalog.get_location(name).is_ok()
                    || self.catalog.get_source(name).is_ok()
                {
                    continue;
                }
                let dir = folder.join(name);
                for (file, bytes) in examples::files_of(name) {
                    let path = dir.join(file);
                    if path.exists() {
                        continue;
                    }
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
                    }
                    std::fs::write(&path, bytes).map_err(ApiError::internal)?;
                }
                let made = examples::file(&format!("analysis/{name}.json"));
                if let Some(made) = made {
                    let path = self.kept_path(name);
                    if !path.exists() {
                        if let Some(parent) = path.parent() {
                            std::fs::create_dir_all(parent).map_err(ApiError::internal)?;
                        }
                        std::fs::write(&path, made).map_err(ApiError::internal)?;
                    }
                }
                // Viewed where they are (§7.7), on the place they are on: a
                // folder the owner picked, such as a NAS share, is named as
                // that place rather than as this computer.
                let (place, path) = match &storage {
                    Some(storage) => (storage.clone(), format!("Examples/{name}")),
                    None => (
                        oikome_catalog::space::PLACE_LOCAL.to_string(),
                        dir.to_string_lossy().into_owned(),
                    ),
                };
                session
                    .create_space(CreateSpaceRequest {
                        name: name.to_string(),
                        place: Some(place),
                        path: Some(path),
                        ..Default::default()
                    })
                    .await?;
                if made.is_some() {
                    // The tables are made of the files where they are now;
                    // one that can't be leaves the example as files.
                    let space = SpaceRef {
                        space: name.to_string(),
                    };
                    if let Err(e) = self.file_analysis(caller, space).await {
                        tracing::warn!(error = %e, example = name, "could not make an example's tables");
                    }
                }
                added.push(name.to_string());
            }
            let home = added
                .iter()
                .any(|name| name == "tiktok-analytics")
                .then(|| examples::file("home.json"))
                .flatten()
                .map(serde_json::from_slice::<Vec<HomeCard>>)
                .transpose()
                .map_err(ApiError::internal)?;
            self.update_settings(|settings| {
                settings.examples.extend(added);
                settings.examples_added_at_ms = Some(now_ms());
                if settings.home_cards.is_none() {
                    settings.home_cards = home;
                }
            })?;
            self.log_setup(&self.settings()?, false)?;
        }
        Ok(self
            .list_spaces(caller, Empty {})
            .await?
            .into_iter()
            .filter(|space| space.example)
            .collect())
    }

    /// Where Spaces can be kept: this computer first, then each registered
    /// storage, with the number of local Spaces on it.
    pub async fn list_storages(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<StorageSummary>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let mut counts: BTreeMap<Option<String>, u32> = BTreeMap::new();
        for space in self.catalog.list_spaces() {
            if space.kind == oikome_core::SpaceKind::Remote {
                continue;
            }
            let storage = self
                .catalog
                .get_location(&space.location)
                .ok()
                .and_then(|l| match l.format {
                    LocationFormat::InPlace { place, .. } => place,
                    _ => l.storage.map(|b| b.storage),
                });
            *counts.entry(storage).or_default() += 1;
        }
        let settings = self.settings()?;
        let default = settings
            .default_storage
            .filter(|name| self.catalog.get_storage(name).is_ok());
        let root = self.catalog.root_path().to_string();
        let room = places::space(std::path::Path::new(&root));
        let mut out = vec![StorageSummary {
            name: None,
            label: String::new(),
            is_default: default.is_none(),
            kind: StorageType::Disk,
            place: root,
            encrypted: false,
            spaces: counts.get(&None).copied().unwrap_or(0),
            free_bytes: room.map(|r| r.0),
            total_bytes: room.map(|r| r.1),
            views_in_place: false,
        }];
        for def in self.catalog.list_storages() {
            let (kind, place) = match &def.kind {
                StorageKind::Webdav { endpoint, .. } => (StorageType::Webdav, endpoint.clone()),
                StorageKind::Folder { path } => (StorageType::Folder, path.clone()),
                StorageKind::Drive { path } => (StorageType::Drive, path.clone()),
                StorageKind::S3 {
                    endpoint, bucket, ..
                } => (StorageType::S3, format!("{bucket} · {endpoint}")),
                StorageKind::Gdrive { .. } => (
                    StorageType::Gdrive,
                    oikome_catalog::OBJECT_STORAGE_FOLDER.to_string(),
                ),
                StorageKind::Dropbox { .. } => (
                    StorageType::Dropbox,
                    oikome_catalog::OBJECT_STORAGE_FOLDER.to_string(),
                ),
            };
            // A cloud drive's folder sits on this disk, but its room is the
            // drive's quota, which the folder doesn't tell; a drive says its own.
            let room = match kind {
                StorageType::Folder => places::space(std::path::Path::new(&place)),
                StorageType::Gdrive | StorageType::Dropbox => self.drive_room(&def.name).await,
                _ => None,
            };
            let views_in_place = match &def.kind {
                StorageKind::Webdav { .. } | StorageKind::S3 { .. } => true,
                StorageKind::Gdrive { reads_all, .. } | StorageKind::Dropbox { reads_all, .. } => {
                    *reads_all
                }
                StorageKind::Folder { .. } | StorageKind::Drive { .. } => false,
            };
            out.push(StorageSummary {
                spaces: counts.get(&Some(def.name.clone())).copied().unwrap_or(0),
                label: settings
                    .storage_labels
                    .get(&def.name)
                    .cloned()
                    .unwrap_or_else(|| def.name.clone()),
                is_default: default.as_deref() == Some(def.name.as_str()),
                name: Some(def.name),
                kind,
                place,
                encrypted: def.encrypted,
                free_bytes: room.map(|r| r.0),
                total_bytes: room.map(|r| r.1),
                views_in_place,
            });
        }
        Ok(out)
    }

    /// Google Drive's room, asked of Google at most every few minutes and
    /// never waited on for long: the list of places doesn't hang on it.
    async fn drive_room(&self, name: &str) -> Option<(u64, u64)> {
        const KEPT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
        const WAIT: std::time::Duration = std::time::Duration::from_secs(5);
        if let Some((at, room)) = self.lock_rooms().get(name) {
            if at.elapsed() < KEPT {
                return *room;
            }
        }
        let room = match tokio::time::timeout(WAIT, self.session(None).storage_room(name)).await {
            Ok(Ok(room)) => room,
            Ok(Err(e)) => {
                tracing::debug!(storage = %name, error = %e, "Google Drive's room is unknown");
                None
            }
            Err(_) => None,
        };
        self.lock_rooms()
            .insert(name.to_string(), (std::time::Instant::now(), room));
        room
    }

    fn lock_rooms(&self) -> std::sync::MutexGuard<'_, Rooms> {
        self.rooms
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Add a place to keep Spaces in, as the owner picked it: a folder (an
    /// `Oikome` folder is made inside), a cloud drive's folder (always
    /// encrypted) or a WebDAV server. The password goes to the system
    /// keychain, and the storage is checked before it is kept.
    pub async fn add_storage(
        &self,
        caller: &Caller,
        req: NewStorage,
    ) -> Result<StorageSummary, ApiError> {
        caller.require_owner()?;
        let label = storage_label(&req.label)?;
        self.refresh()?;
        let home = places::home();
        let (kind, encrypted) = match req.kind {
            StorageType::Disk => {
                return Err(ApiError::invalid("this computer is already a storage"));
            }
            StorageType::Webdav => (
                StorageKind::Webdav {
                    endpoint: req.address.trim().to_string(),
                    username: req.username.clone().filter(|u| !u.is_empty()),
                },
                req.encrypted.unwrap_or(false),
            ),
            StorageType::Folder | StorageType::Drive => {
                let (path, on_drive) = places::data_folder(req.address.trim(), home.as_deref())?;
                if on_drive || req.kind == StorageType::Drive {
                    (StorageKind::Drive { path }, true)
                } else {
                    (StorageKind::Folder { path }, req.encrypted.unwrap_or(false))
                }
            }
            StorageType::Gdrive => {
                return Err(ApiError::invalid(
                    "Google Drive is connected through Google's sign-in (start_google_drive)",
                ));
            }
            StorageType::Dropbox => {
                return Err(ApiError::invalid(
                    "Dropbox is connected through Dropbox's sign-in (start_dropbox)",
                ));
            }
            StorageType::S3 => {
                let given =
                    |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").to_string();
                let (bucket, access_key_id) = (given(&req.bucket), given(&req.username));
                if bucket.is_empty()
                    || access_key_id.is_empty()
                    || req.password.as_deref().unwrap_or("").is_empty()
                {
                    return Err(ApiError::invalid(
                        "RustFS needs its address, bucket, access key and secret key",
                    )
                    .because("storage_s3_incomplete"));
                }
                (
                    StorageKind::S3 {
                        endpoint: req.address.trim().to_string(),
                        bucket,
                        access_key_id,
                    },
                    // Whoever runs the storage could read it otherwise.
                    req.encrypted.unwrap_or(true),
                )
            }
        };
        let taken: Vec<String> = self
            .catalog
            .list_storages()
            .into_iter()
            .map(|d| d.name)
            .collect();
        let name = places::storage_name(label, &taken);
        let credentials = StorageCredentials {
            password: req.password.filter(|p| !p.is_empty()).map(Into::into),
            token: None,
            key: None,
        };
        self.session(None)
            .add_storage(&name, kind, encrypted, credentials)
            .await
            .map_err(|e| match e {
                // It did not answer, or refused the credentials: the owner
                // can fix what they entered.
                oikome_node::SessionError::Store { .. } => ApiError::invalid(e.to_string()),
                other => other.into(),
            })?;
        self.update_settings(|settings| {
            settings
                .storage_labels
                .insert(name.clone(), label.to_string());
            if req.make_default.unwrap_or(false) {
                settings.default_storage = Some(name.clone());
            }
        })?;
        self.list_storages(caller, Empty {})
            .await?
            .into_iter()
            .find(|s| s.name.as_deref() == Some(name.as_str()))
            .ok_or_else(|| ApiError::internal("the added storage is missing"))
    }

    /// Choose where new collections go: a registered storage, or this
    /// computer (`None`).
    pub async fn set_default_storage(
        &self,
        caller: &Caller,
        req: DefaultStorage,
    ) -> Result<Vec<StorageSummary>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        if let Some(name) = &req.storage {
            self.catalog.get_storage(name)?;
        }
        self.update_settings(|settings| settings.default_storage = req.storage)?;
        self.list_storages(caller, Empty {}).await
    }

    /// Stop keeping collections on a place added before. Refused while a
    /// collection is on it; the files there stay where they are. New
    /// collections go to Local when it was the default.
    pub async fn remove_storage(
        &self,
        caller: &Caller,
        req: StorageRef,
    ) -> Result<Vec<StorageSummary>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let storages = self.list_storages(caller, Empty {}).await?;
        let place = storages
            .iter()
            .find(|s| s.name.as_deref() == Some(req.storage.as_str()))
            .ok_or_else(|| ApiError::not_found("there is no such storage"))?;
        if place.spaces > 0 {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "{} still holds {} collection{}; remove {} first",
                    place.label,
                    place.spaces,
                    if place.spaces == 1 { "" } else { "s" },
                    if place.spaces == 1 { "it" } else { "them" },
                ),
            ));
        }
        self.session(None).remove_storage(&req.storage)?;
        self.update_settings(|settings| {
            settings.storage_labels.remove(&req.storage);
            if settings.default_storage.as_deref() == Some(req.storage.as_str()) {
                settings.default_storage = None;
            }
        })?;
        self.list_storages(caller, Empty {}).await
    }

    /// Cloud drives synced on this computer and drives plugged into it,
    /// not yet added.
    pub async fn find_places(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<FoundPlace>, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let added: Vec<String> = self
            .catalog
            .list_storages()
            .into_iter()
            .filter_map(|d| match d.kind {
                StorageKind::Folder { path } | StorageKind::Drive { path } => Some(path),
                StorageKind::Webdav { .. }
                | StorageKind::S3 { .. }
                | StorageKind::Gdrive { .. }
                | StorageKind::Dropbox { .. } => None,
            })
            .collect();
        let home = places::home();
        Ok(places::find_places(home.as_deref(), &places::volumes())
            .into_iter()
            .filter(|p| !added.iter().any(|a| a.starts_with(&p.path)))
            .collect())
    }

    /// The folders in a folder of this computer, to pick one.
    pub async fn list_folders(
        &self,
        caller: &Caller,
        req: FolderRef,
    ) -> Result<FolderListing, ApiError> {
        caller.require_owner()?;
        let Some(storage) = req.place.as_deref() else {
            return places::list_folders(req.path.as_deref());
        };
        self.refresh()?;
        let within = req
            .path
            .as_deref()
            .unwrap_or("")
            .trim_matches('/')
            .to_string();
        let place = oikome_node::inplace::place_on(&self.catalog, &self.engines, storage, &within)?;
        // Names and whether each is a folder, from the disk or the storage.
        let mut entries: Vec<(String, bool)> = match &place {
            oikome_node::inplace::Place::Local(dir) => std::fs::read_dir(dir)
                .map_err(|e| ApiError::not_found(format!("'{within}' can't be opened: {e}")))?
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_str()?.to_string();
                    Some((name, entry.path().is_dir()))
                })
                .collect(),
            oikome_node::inplace::Place::Remote { store, .. } => store
                .list("")
                .await
                .map_err(|e| ApiError::invalid(e.to_string()))?
                .into_iter()
                .map(|entry| (entry.name, entry.is_dir))
                .collect(),
            // A storage's folder is one place, never several.
            oikome_node::inplace::Place::Several { .. } => Vec::new(),
        };
        entries.retain(|(name, _)| !name.starts_with('.') && !name.is_empty());
        entries.sort_by_key(|(name, _)| name.to_lowercase());
        entries.truncate(1000);
        let entry = |name: &String| FolderEntry {
            name: name.clone(),
            path: if within.is_empty() {
                name.clone()
            } else {
                format!("{within}/{name}")
            },
        };
        let kind = |name: &String| oikome_node::inplace::kind_of(name);
        let files = || entries.iter().filter(|(_, dir)| !dir).map(|(name, _)| name);
        Ok(FolderListing {
            parent: (!within.is_empty()).then(|| {
                within
                    .rsplit_once('/')
                    .map(|(up, _)| up.to_string())
                    .unwrap_or_default()
            }),
            folders: entries
                .iter()
                .filter(|(_, dir)| *dir)
                .map(|(name, _)| entry(name))
                .collect(),
            files: files().map(entry).collect(),
            csv_files: files()
                .filter(|name| name.to_ascii_lowercase().ends_with(".csv"))
                .map(entry)
                .collect(),
            photos: files()
                .filter(|name| kind(name) == oikome_node::inplace::IMAGE)
                .count() as u32,
            notes: files()
                .filter(|name| kind(name) == oikome_node::inplace::NOTE)
                .count() as u32,
            path: within.clone(),
        })
    }

    /// Tables and views of a Space.
    pub async fn list_tables(
        &self,
        caller: &Caller,
        req: SpaceRef,
    ) -> Result<Vec<TableSummary>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let views: BTreeSet<String> = self
            .catalog
            .list_views(&req.space)
            .into_iter()
            .map(|v| v.name)
            .collect();
        let local = self.catalog.get_space(&req.space)?.kind != oikome_core::SpaceKind::Remote;
        let session = self.session(None);
        let names = session.readable_relations(&req.space).await?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let rows = if local {
                // Both names were found in the catalog, and are quoted on top.
                let sql = format!(
                    "SELECT count(*) FROM {}.{}",
                    quote_ident(&req.space),
                    quote_ident(&name)
                );
                match session.sql(&sql).await {
                    Ok(QueryResult::Batches { batches, .. }) => first_count(&batches),
                    _ => None,
                }
            } else {
                None
            };
            let key = if local && !views.contains(&name) {
                session.row_key(&req.space, &name).await.unwrap_or_default()
            } else {
                Vec::new()
            };
            out.push(TableSummary {
                key,
                kind: if views.contains(&name) {
                    RelationKind::View
                } else {
                    RelationKind::Table
                },
                name,
                rows,
            });
        }
        Ok(out)
    }

    /// A page of a table or view.
    pub async fn read_rows(&self, caller: &Caller, req: ReadRows) -> Result<Rows, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let limit = req
            .limit
            .unwrap_or(DEFAULT_PAGE_ROWS)
            .clamp(1, MAX_PAGE_ROWS);
        let offset = req.offset.unwrap_or(0);
        let session = self.session(None);
        let relations = session.readable_relations(&req.space).await?;
        if !relations.contains(&req.table) {
            return Err(ApiError::not_found(format!(
                "Table not found: {}.{}",
                req.space, req.table
            )));
        }
        // Both names were found in the catalog, and are quoted on top.
        let sql = format!(
            "SELECT * FROM {}.{} LIMIT {limit} OFFSET {offset}",
            quote_ident(&req.space),
            quote_ident(&req.table)
        );
        match session.sql(&sql).await? {
            QueryResult::Batches { schema, batches } => {
                encode_rows(&schema, &batches, usize::MAX, usize::MAX)
            }
            _ => Err(ApiError::internal("a query returned no rows")),
        }
    }

    /// Run the owner's statements in one session; returns the last result.
    /// A transaction left open is rolled back when the call ends.
    pub async fn run_sql(&self, caller: &Caller, req: RunSql) -> Result<SqlResult, ApiError> {
        caller.require_owner()?;
        if req.sql.len() > MAX_SQL_BYTES {
            return Err(ApiError::invalid(format!(
                "SQL is longer than {} KiB",
                MAX_SQL_BYTES / 1024
            )));
        }
        let statements = split_statements(&req.sql);
        if statements.is_empty() {
            return Err(ApiError::invalid("no statement to run"));
        }
        self.refresh()?;
        if let Some(space) = &req.space {
            self.catalog.get_space(space)?;
        }
        let session = self.session(req.space.clone());
        let mut last = QueryResult::Empty;
        for statement in &statements {
            last = session.sql(statement).await?;
        }
        Ok(match last {
            QueryResult::Batches { schema, batches } => SqlResult::Rows(encode_rows(
                &schema,
                &batches,
                MAX_RESULT_ROWS,
                MAX_RESULT_BYTES,
            )?),
            QueryResult::RowsAffected(n) => SqlResult::Done(SqlDone {
                rows_affected: Some(n),
            }),
            QueryResult::Empty => SqlResult::Done(SqlDone {
                rows_affected: None,
            }),
        })
    }

    // ----- Contacts -----

    /// Every contact, ordered by DID.
    pub async fn list_contacts(&self, caller: &Caller, _: Empty) -> Result<Vec<Contact>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        Ok(self
            .catalog
            .list_contacts()
            .into_iter()
            .map(contact_of)
            .collect())
    }

    /// Add a contact by the DID of their node.
    pub async fn add_contact(
        &self,
        caller: &Caller,
        req: ContactInput,
    ) -> Result<Contact, ApiError> {
        caller.require_owner()?;
        let did = parse_did(&req.did)?;
        if did == self.node_did()? {
            return Err(ApiError::invalid("this is your own node"));
        }
        self.refresh()?;
        if self.catalog.get_contact(&did).is_some() {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("{did} is already a contact"),
            ));
        }
        Ok(contact_of(self.catalog.add_contact(&did, &req.name)?))
    }

    /// Give a contact another name.
    pub async fn rename_contact(
        &self,
        caller: &Caller,
        req: ContactInput,
    ) -> Result<Contact, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        Ok(contact_of(
            self.catalog.rename_contact(&req.did, &req.name)?,
        ))
    }

    /// Remove a contact and stop sharing with them: their active shares are
    /// revoked and their grants on whole Spaces removed.
    pub async fn remove_contact(
        &self,
        caller: &Caller,
        req: DidRef,
    ) -> Result<RemovedContact, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        if self.catalog.get_contact(&req.did).is_none() {
            return Err(ApiError::not_found(format!(
                "Contact not found: {}",
                req.did
            )));
        }
        let session = self.session(None);
        let mut revoked_shares = 0;
        for share in self.shares()? {
            if share.did == req.did && share.status == ShareStatus::Active {
                session.revoke_token(&share.id)?;
                revoked_shares += 1;
            }
        }
        // Lending stops for them too.
        self.stop_lending_to(&req.did)?;
        for grant in self.catalog.list_space_grants() {
            if grant.principal == req.did {
                session.revoke_space(&grant.space, std::slice::from_ref(&req.did))?;
            }
        }
        let contact = self.catalog.remove_contact(&req.did)?;
        self.remember_name(&contact.did, &contact.name);
        self.update_reach();
        Ok(RemovedContact {
            contact: contact_of(contact),
            revoked_shares,
        })
    }

    // ----- Shares -----

    /// Every share this node made: UCANs whose capabilities all name one
    /// Space of this node (tokens issued with SQL for several Spaces or `*`
    /// are not shares), newest first.
    fn shares(&self) -> Result<Vec<Share>, ApiError> {
        let prefix = format!("space://{}/", self.node_did()?);
        let settings = self.settings()?;
        let revoked = self.catalog.revoked_ucans();
        let names: BTreeMap<String, String> = self
            .catalog
            .list_contacts()
            .into_iter()
            .map(|c| (c.did, c.name))
            .collect();
        let groups: HashMap<String, String> = self
            .catalog
            .list_group_shares()
            .into_iter()
            .flat_map(|g| {
                let id = g.id;
                g.members.into_iter().map(move |m| (m.share, id.clone()))
            })
            .collect();
        let now = unix_now();
        let mut shares = Vec::new();
        for ucan in self.catalog.list_issued_ucans() {
            let spaces: Option<BTreeSet<&str>> = ucan
                .capabilities
                .iter()
                .map(|c| c.with.strip_prefix(prefix.as_str()))
                .collect();
            let Some(spaces) = spaces else { continue };
            let abilities_ok = ucan
                .capabilities
                .iter()
                .all(|c| c.can == ABILITY_QUERY || c.can == ABILITY_READ);
            let space = match spaces.into_iter().collect::<Vec<_>>().as_slice() {
                [space] if *space != "*" && abilities_ok => space.to_string(),
                _ => continue,
            };
            let access = if ucan.capabilities.iter().any(|c| c.can == ABILITY_READ) {
                ShareAccess::Copy
            } else {
                ShareAccess::Query
            };
            let status = if revoked.contains(&ucan.id) {
                ShareStatus::Revoked
            } else if ucan.expires_at <= now {
                ShareStatus::Expired
            } else {
                ShareStatus::Active
            };
            let reach_outside = status == ShareStatus::Active
                && network::allowed(&settings, &network::share_key(&ucan.id));
            shares.push(Share {
                waiting: false,
                group_share: groups.get(&ucan.id).cloned(),
                reach_outside,
                contact_name: names.get(&ucan.audience).cloned(),
                id: ucan.id,
                space,
                did: ucan.audience,
                access,
                issued_at_ms: ucan.issued_at_ms,
                expires_at: ucan.expires_at,
                status,
            });
        }
        shares.sort_by(|a, b| b.issued_at_ms.cmp(&a.issued_at_ms).then(a.id.cmp(&b.id)));
        Ok(shares)
    }

    /// Which of the active shares `active` (all of them, each with when it
    /// was made) the contact has used, so has accepted (#37): seen allowed in the
    /// access log once, and kept from then on, so a share stays accepted
    /// after its first use leaves the log. One made before what the log
    /// keeps is taken as used, as is every one when there is no log:
    /// nothing says otherwise.
    async fn shares_in_use(&self, active: &[(String, u64)]) -> BTreeSet<String> {
        let path = self
            .catalog
            .oikome_dir()
            .join("identity")
            .join(USED_SHARES_FILE);
        let kept: BTreeSet<String> = invites::read_private::<String>(&path)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let Some(log) = self.access_log.clone() else {
            return active.iter().map(|(id, _)| id.clone()).collect();
        };
        let kept_from = now_ms().saturating_sub(
            u64::try_from(oikome_node::access_log::RETENTION.as_millis()).unwrap_or(u64::MAX),
        );
        let mut in_use: BTreeSet<String> = active
            .iter()
            .filter(|(id, issued_at_ms)| kept.contains(id) || *issued_at_ms < kept_from)
            .map(|(id, _)| id.clone())
            .collect();
        let unknown: Vec<String> = active
            .iter()
            .filter(|(id, _)| !in_use.contains(id))
            .map(|(id, _)| id.clone())
            .collect();
        let found = tokio::task::spawn_blocking(move || log.used_tokens(&unknown))
            .await
            .map_err(|e| e.to_string())
            .and_then(|read| read.map_err(|e| e.to_string()));
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "could not read which shares are in use");
                return active.iter().map(|(id, _)| id.clone()).collect();
            }
        };
        if !found.is_empty() {
            let live: BTreeSet<&str> = active.iter().map(|(id, _)| id.as_str()).collect();
            let kept = self.change_private(&path, |all: &mut Vec<String>| {
                all.extend(found.iter().cloned());
                all.retain(|id| live.contains(id.as_str()));
                all.sort();
                all.dedup();
            });
            if let Err(e) = kept {
                tracing::warn!(error = %e, "could not keep which shares are in use");
            }
            in_use.extend(found);
        }
        in_use
    }

    /// Whether a Space can be shared so: it exists, and a copy is kept only
    /// of an analytical Space not viewed in place.
    fn check_shareable(&self, space: &str, allow_copy: bool) -> Result<(), ApiError> {
        let found = self.catalog.get_space(space)?;
        if allow_copy && self.session(None).in_place_location(space)?.is_some() {
            return Err(ApiError::invalid(
                "a folder viewed in place can be shared to view, not to keep a copy of; \
                 save it as a collection of its own to share a copy",
            ));
        }
        if allow_copy && found.kind != oikome_core::SpaceKind::Analytical {
            return Err(ApiError::invalid(
                "only analytical spaces can be copied; publish a transactional space and share the publication",
            ));
        }
        Ok(())
    }

    /// Share a whole Space with a contact: grant them every table of it
    /// (now and later) and issue the token they mount it with.
    pub async fn share_space(
        &self,
        caller: &Caller,
        req: ShareSpace,
    ) -> Result<NewShare, ApiError> {
        caller.require_owner()?;
        let did = parse_did(&req.did)?;
        let days = req.expires_in_days.unwrap_or(DEFAULT_SHARE_DAYS);
        if !(1..=MAX_SHARE_DAYS).contains(&days) {
            return Err(ApiError::invalid(format!(
                "a share lasts 1 to {MAX_SHARE_DAYS} days"
            )));
        }
        self.refresh()?;
        if self.catalog.get_contact(&did).is_none() {
            return Err(ApiError::not_found(format!(
                "{did} is not a contact; add it before sharing with it"
            )));
        }
        let allow_copy = req.allow_copy.unwrap_or(false);
        self.check_shareable(&req.space, allow_copy)?;
        let session = self.session(None);
        let had_grant = self.catalog.has_space_grant(&did, &req.space);
        session.grant_space(&req.space, std::slice::from_ref(&did))?;
        let issued = session.issue_token(&IssueUcanRequest {
            spaces: vec![req.space.clone()],
            audience: did.clone(),
            ability: if allow_copy {
                ABILITY_READ
            } else {
                ABILITY_QUERY
            }
            .to_string(),
            lifetime_secs: u64::from(days) * 86_400,
        });
        let issued = match issued {
            Ok(issued) => issued,
            Err(e) => {
                if !had_grant {
                    let _ = session.revoke_space(&req.space, std::slice::from_ref(&did));
                }
                return Err(e.into());
            }
        };
        self.reach_for(req.reach, &[network::share_key(&issued.id)])
            .await?;
        let invite = invites::invite_code(
            &issued.token,
            self.flight_url.as_deref(),
            &self.settings()?.name,
            None,
            self.address_record(),
        );
        // Handed to the contact's node when it can be reached (#37).
        let delivery = self.deliver_invite(&did, &issued.token, &invite).await;
        Ok(NewShare {
            id: issued.id,
            space: req.space,
            did,
            access: if allow_copy {
                ShareAccess::Copy
            } else {
                ShareAccess::Query
            },
            expires_at: issued.expires_at,
            delivered: delivery == invites::Delivery::Delivered,
            full: delivery == invites::Delivery::Full,
            invite,
            token: issued.token,
        })
    }

    /// Shares, newest first, optionally of one Space.
    pub async fn list_shares(
        &self,
        caller: &Caller,
        req: ListShares,
    ) -> Result<Vec<Share>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        Ok(self
            .listed_shares()
            .await?
            .into_iter()
            .filter(|s| req.space.as_ref().is_none_or(|space| &s.space == space))
            .collect())
    }

    /// Every share, newest first, with whether the contact has accepted it.
    async fn listed_shares(&self) -> Result<Vec<Share>, ApiError> {
        // Over every share, so what is kept of the others stays.
        let mut shares = self.shares()?;
        let active: Vec<(String, u64)> = shares
            .iter()
            .filter(|s| s.status == ShareStatus::Active)
            .map(|s| (s.id.clone(), s.issued_at_ms))
            .collect();
        let in_use = self.shares_in_use(&active).await;
        for share in &mut shares {
            share.waiting = share.status == ShareStatus::Active && !in_use.contains(&share.id);
        }
        Ok(shares)
    }

    /// Revoke a share. When it was the contact's last active share of the
    /// Space, their grant on the Space is removed too.
    pub async fn revoke_share(
        &self,
        caller: &Caller,
        req: ShareRef,
    ) -> Result<RevokedShare, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let shares = self.shares()?;
        let share = shares
            .iter()
            .find(|s| s.id == req.id)
            .ok_or_else(|| ApiError::not_found(format!("Share not found: {}", req.id)))?;
        let session = self.session(None);
        session.revoke_token(&share.id)?;
        let others = shares.iter().any(|s| {
            s.id != share.id
                && s.did == share.did
                && s.space == share.space
                && s.status == ShareStatus::Active
        });
        let grant_removed = !others && self.catalog.has_space_grant(&share.did, &share.space);
        if grant_removed {
            session.revoke_space(&share.space, std::slice::from_ref(&share.did))?;
        }
        self.update_reach();
        Ok(RevokedShare {
            id: share.id.clone(),
            grant_removed,
        })
    }

    // ----- Access log -----

    /// Keep the name of a caller that is no longer a contact or a plugin
    /// here, so its lines in Activity still say who it was.
    fn remember_name(&self, did: &str, name: &str) {
        if let Some(log) = &self.access_log {
            if let Err(e) = log.remember_name(did, name) {
                tracing::warn!(error = %e, "could not keep a name for the access log");
            }
        }
    }

    fn access_names(&self, gone: HashMap<String, String>) -> Result<AccessNames, ApiError> {
        let mut people: BTreeMap<String, String> = self
            .invite_names()
            .into_iter()
            .chain(self.lender_names())
            .collect();
        people.extend(
            self.catalog
                .list_contacts()
                .into_iter()
                .map(|c| (c.did, c.name)),
        );
        Ok(AccessNames {
            own: self.node_did()?,
            plugins: self.plugin_names().into_iter().collect(),
            assistants: self.assistant_names().into_iter().collect(),
            devices: self.device_names().into_iter().collect(),
            people,
            gone,
        })
    }

    /// Requests peers and browsers sent this node, newest first.
    pub async fn list_access(
        &self,
        caller: &Caller,
        req: ListAccess,
    ) -> Result<Vec<AccessItem>, ApiError> {
        caller.require_read()?;
        let Some(log) = self.access_log.clone() else {
            return Ok(Vec::new());
        };
        if let Some(space) = &req.space {
            validate_space_name(space)?;
        }
        let query = AccessQuery {
            before_id: req.before_id,
            limit: req.limit.unwrap_or(DEFAULT_ACCESS_ROWS),
            caller: req.did,
            space: req.space,
        };
        let (records, gone) = tokio::task::spawn_blocking(move || {
            Ok::<_, AccessLogError>((log.list(&query)?, log.names()?))
        })
        .await
        .map_err(ApiError::internal)??;
        let names = self.access_names(gone)?;
        Ok(records
            .into_iter()
            .map(|r| {
                let (who, name) = names.who(r.caller.as_deref(), &r.method);
                // A task sent: the computer's owner, by name.
                let detail = match r.detail {
                    Some(d) if r.method == borrowing::COMPUTED_ON => borrowing::sent_to(&d)
                        .map(|did| names.person_name(did).unwrap_or_else(|| did.to_string())),
                    other => other,
                };
                let organizing =
                    if r.method == assistants::ORGANIZE_METHOD && r.outcome == Outcome::Allowed {
                        r.caller.as_deref().and_then(|did| {
                            r.spaces
                                .first()
                                .and_then(|space| self.organizing_summary(did, space, r.at_ms))
                        })
                    } else {
                        None
                    };
                AccessItem {
                    who,
                    name,
                    id: r.id,
                    at_ms: r.at_ms,
                    did: r.caller,
                    method: r.method,
                    spaces: r.spaces,
                    share_id: r.token_id,
                    outcome: match r.outcome {
                        Outcome::Allowed => AccessOutcome::Allowed,
                        Outcome::Denied => AccessOutcome::Denied,
                        Outcome::Failed => AccessOutcome::Failed,
                    },
                    reason: r.reason,
                    count: r.count,
                    detail,
                    organizing,
                }
            })
            .collect())
    }

    /// Allowed reads by anyone other than the owner and the owner's devices.
    pub async fn count_reads_by_others(
        &self,
        caller: &Caller,
        req: CountReadsByOthers,
    ) -> Result<ReadsByOthers, ApiError> {
        caller.require_read()?;
        let days = req.days.unwrap_or(7);
        if !(1..=90).contains(&days) {
            return Err(ApiError::invalid("days must be between 1 and 90"));
        }
        let since_ms = now_ms().saturating_sub(u64::from(days) * 24 * 60 * 60 * 1000);
        let Some(log) = self.access_log.clone() else {
            return Ok(ReadsByOthers { count: 0, since_ms });
        };
        let (groups, gone) = tokio::task::spawn_blocking(move || {
            Ok::<_, AccessLogError>((log.count_allowed_by_caller(since_ms)?, log.names()?))
        })
        .await
        .map_err(ApiError::internal)??;
        let names = self.access_names(gone)?;
        let count = groups
            .into_iter()
            .filter(|group| {
                !matches!(
                    names.who(group.caller.as_deref(), &group.method).0,
                    AccessWho::You | AccessWho::Device
                )
            })
            .map(|group| group.count)
            .sum();
        Ok(ReadsByOthers { count, since_ms })
    }
}

/// Restore a node's identity from its recovery key (`oikome identity
/// restore`): write the seed as the node key of `catalog`'s data directory.
/// Only a node that holds nothing yet (no Spaces, contacts or issued tokens)
/// can take another identity; a running node keeps its old one until it is
/// restarted. Returns the restored DID.
pub fn restore_identity(catalog: &OikomeCatalog, recovery_key: &str) -> Result<String, ApiError> {
    if std::env::var_os(ENV_NODE_KEY).is_some_and(|v| !v.is_empty()) {
        return Err(ApiError::invalid(format!(
            "{ENV_NODE_KEY} is set and overrides the key file; unset it to restore"
        )));
    }
    let seed = decode_recovery_key(recovery_key).map_err(|e| ApiError::invalid(e.to_string()))?;
    catalog.refresh()?;
    let busy = !catalog.list_spaces().is_empty()
        || !catalog.list_contacts().is_empty()
        || !catalog.list_issued_ucans().is_empty();
    if busy {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this node already holds data; restore into a new, empty data directory",
        ));
    }
    let path = catalog.oikome_dir().join("identity").join(NODE_KEY_FILE);
    let identity = NodeIdentity::write_key_file(&path, &seed).map_err(ApiError::internal)?;
    Ok(identity.did().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow_array::Int64Array;
    use arrow_ipc::reader::StreamReader;
    use arrow_schema::{DataType, Field, Schema};

    fn batch(n: i64) -> (SchemaRef, RecordBatch) {
        let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int64, false)]));
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![Arc::new(Int64Array::from_iter_values(0..n))],
        )
        .unwrap();
        (schema, batch)
    }

    fn rows_in(rows: &Rows) -> usize {
        StreamReader::try_new(rows.ipc.as_slice(), None)
            .unwrap()
            .map(|b| b.unwrap().num_rows())
            .sum()
    }

    #[test]
    fn results_are_cut_at_the_row_limit() {
        let (schema, b) = batch(600);
        let rows = encode_rows(&schema, &[b.clone(), b.clone()], 1000, usize::MAX).unwrap();
        assert!(rows.truncated);
        assert_eq!(rows_in(&rows), 1000);

        let rows = encode_rows(&schema, std::slice::from_ref(&b), 1000, usize::MAX).unwrap();
        assert!(!rows.truncated);
        assert_eq!(rows_in(&rows), 600);

        // Empty batches after the limit do not count as cut-off rows.
        let (_, empty) = batch(0);
        let rows = encode_rows(&schema, &[b, empty], 600, usize::MAX).unwrap();
        assert!(!rows.truncated);
    }

    #[test]
    fn results_are_cut_at_the_byte_limit() {
        let (schema, b) = batch(1000);
        let rows = encode_rows(&schema, &[b.clone(), b.clone(), b], usize::MAX, 1).unwrap();
        assert!(rows.truncated);
        assert_eq!(rows_in(&rows), 1000);
    }

    #[test]
    fn empty_results_keep_their_schema() {
        let (schema, _) = batch(0);
        let rows = encode_rows(&schema, &[], 10, 10).unwrap();
        let reader = StreamReader::try_new(rows.ipc.as_slice(), None).unwrap();
        assert_eq!(reader.schema().field(0).name(), "n");
    }
}
