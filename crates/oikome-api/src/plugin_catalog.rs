// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! The plugin catalog (plugin management, PRD 4.6–4.13). The independent
//! plugin repository publishes `catalog.json`: a slim entry per plugin with
//! its recent versions; `downloads.json`; and `status.json`, the plugins no
//! longer maintained, removed or blocked, each with a reason. The data center
//! reads them when it starts and every 12 hours (or when the owner asks) and
//! keeps them, so Browse opens at once and offline. A check also updates
//! installed catalog plugins and turns off blocked ones.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use oikome_connect::network::valid_network_domain;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;

use crate::invites::write_private;
use crate::plugins::{
    field, network_declaration, node_platform, valid_id, valid_language, version_parts, InstallAs,
    Installed,
};
use crate::registry::{categories, download, read_zip, MAX_PACKAGE_BYTES};
use crate::{
    now_ms, Api, ApiError, BrowsePlugins, Caller, CatalogNotice, CatalogPlugin, CatalogPluginRef,
    CatalogPluginText, Empty, Plugin, PluginBrowse, PluginCategory, PluginCheck, PluginKind,
    PluginManagement, PluginOrigin, PluginPlatform, PluginPublisher, PluginSort, PluginSupport,
    PluginSwitch, PluginUpdate, PluginUpdated,
};

const KEPT_FILE: &str = "plugin-catalog.json";
const MAX_CATALOG_BYTES: usize = 16 << 20;
const MAX_SIDE_BYTES: usize = 1 << 20;
const MAX_PLUGINS: usize = 5000;
const MAX_VERSIONS: usize = 20;
const MAX_NOTES: usize = 2000;
const MAX_REASON: usize = 300;
const MAX_LANGUAGES: usize = 40;
/// How often the catalog is read (VS Code and Logseq check this often).
const CHECK_EVERY_MS: u64 = 12 * 60 * 60 * 1000;
/// After a failed read, when to try again.
const RETRY_AFTER_MS: u64 = 60 * 60 * 1000;
/// How long a plugin counts as new.
const NEW_FOR_MS: u64 = 14 * 24 * 60 * 60 * 1000;
const PER_PAGE: u32 = 24;
const MAX_PER_PAGE: u32 = 48;

/// Catalog checks and installs, one at a time; when one was last tried in
/// this process.
#[derive(Clone, Default)]
pub(crate) struct Checks {
    one: Arc<tokio::sync::Mutex<()>>,
    tried_at_ms: Arc<std::sync::Mutex<Option<u64>>>,
}

/// The catalog as last read, kept in `.oikome/plugin-catalog.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Kept {
    #[serde(default)]
    checked_at_ms: Option<u64>,
    #[serde(default)]
    categories: Vec<PluginCategory>,
    #[serde(default)]
    plugins: Vec<Listed>,
    #[serde(default)]
    downloads: BTreeMap<String, u64>,
    #[serde(default)]
    deprecated: Vec<Listing>,
    #[serde(default)]
    removed: Vec<Listing>,
    #[serde(default)]
    blocked: Vec<Listing>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: String,
    name: String,
    by: String,
    description: String,
    category: Option<String>,
    tags: Vec<String>,
    kinds: Vec<PluginKind>,
    reads: Vec<String>,
    official: bool,
    source: String,
    translations: BTreeMap<String, CatalogPluginText>,
    listed_at_ms: u64,
    updated_at_ms: u64,
    /// Newest first.
    versions: Vec<Version>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    version: String,
    min_app_version: Option<String>,
    manifest_version: u32,
    platforms: BTreeMap<PluginPlatform, PluginSupport>,
    domains: Vec<String>,
    notes: String,
    published_at_ms: u64,
    download: String,
    sha256: String,
    bytes: u64,
}

impl Listed {
    /// One of Oikome's own plugins that the catalog doesn't list, so one
    /// removed can be added back from Browse. It comes with Oikome: nothing
    /// is downloaded, and the catalog's dates and counts don't apply.
    fn built_in(plugin: Plugin) -> Self {
        let capabilities = &plugin.capabilities;
        let kinds = [
            (!capabilities.cards.is_empty(), PluginKind::Cards),
            (!capabilities.sources.is_empty(), PluginKind::Sources),
            (!capabilities.preview.is_empty(), PluginKind::Preview),
            (!capabilities.mcp_clients.is_empty(), PluginKind::McpClients),
        ]
        .into_iter()
        .filter_map(|(has, kind)| has.then_some(kind))
        .collect();
        let translations = plugin
            .translations
            .iter()
            .map(|(language, text)| {
                let text = CatalogPluginText {
                    name: text.name.clone(),
                    description: text.description.clone(),
                    reads: None,
                };
                (language.clone(), text)
            })
            .collect();
        let version = Version {
            version: plugin.version.clone(),
            min_app_version: plugin.min_app_version.clone(),
            manifest_version: plugin.manifest_version.unwrap_or(1),
            platforms: plugin.platforms.clone(),
            domains: plugin
                .network
                .as_ref()
                .map(|network| network.domains.clone())
                .unwrap_or_default(),
            notes: String::new(),
            published_at_ms: 0,
            download: String::new(),
            sha256: String::new(),
            bytes: 0,
        };
        Listed {
            reads: capabilities
                .cards
                .iter()
                .map(|card| card.reads.clone())
                .collect(),
            id: plugin.id,
            name: plugin.name,
            by: plugin.by,
            description: plugin.description,
            category: plugin.category,
            tags: plugin.tags,
            kinds,
            official: true,
            source: String::new(),
            translations,
            listed_at_ms: 0,
            updated_at_ms: 0,
            versions: vec![version],
        }
    }
}

/// An entry of `status.json`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    id: String,
    reason: String,
    #[serde(default)]
    translations: BTreeMap<String, String>,
    #[serde(default)]
    replacement: Option<String>,
    /// Blocked: only these versions; none means all.
    #[serde(default)]
    versions: Option<Vec<String>>,
}

impl Listing {
    fn notice(&self) -> CatalogNotice {
        CatalogNotice {
            reason: self.reason.clone(),
            translations: self.translations.clone(),
            replacement: self.replacement.clone(),
        }
    }
}

// What is published. Read leniently: what this Oikome can't read is skipped,
// entry by entry, so a catalog written for a later Oikome still works.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCatalog {
    schema_version: u32,
    #[serde(default)]
    categories: Vec<Value>,
    plugins: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePlugin {
    id: String,
    name: String,
    by: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    kinds: Vec<Value>,
    #[serde(default)]
    reads: Vec<String>,
    #[serde(default)]
    official: bool,
    source: String,
    #[serde(default)]
    translations: BTreeMap<String, Value>,
    listed_at: String,
    versions: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireVersion {
    version: String,
    #[serde(default)]
    min_app_version: Option<String>,
    #[serde(default = "first_interface")]
    manifest_version: u32,
    #[serde(default)]
    platforms: BTreeMap<String, Value>,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    notes: String,
    published_at: String,
    download: String,
    sha256: String,
    bytes: u64,
}

#[derive(Deserialize)]
struct WireStatus {
    #[serde(default)]
    deprecated: Vec<Value>,
    #[serde(default)]
    removed: Vec<Value>,
    #[serde(default)]
    blocked: Vec<Value>,
}

#[derive(Deserialize)]
struct WireDownloads {
    downloads: BTreeMap<String, Value>,
}

fn first_interface() -> u32 {
    1
}

fn invalid(detail: impl Into<String>) -> ApiError {
    ApiError::invalid(detail).because("plugin_catalog_invalid")
}

fn time_ms(value: &str) -> Option<u64> {
    let at = chrono::DateTime::parse_from_rfc3339(value).ok()?;
    u64::try_from(at.timestamp_millis()).ok()
}

/// A file published beside the catalog.
fn beside(catalog: &str, name: &str) -> String {
    match catalog.rsplit_once('/') {
        Some((base, _)) => format!("{base}/{name}"),
        None => name.to_string(),
    }
}

fn one_line(value: &str, max: usize) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control))
        .then(|| value.to_string())
}

/// Whether `download` is a file of the release under `prefix`, with nothing
/// in the rest that could lead elsewhere once the address is resolved.
fn released(download: &str, prefix: &str) -> bool {
    download.strip_prefix(prefix).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
    })
}

fn read_version(value: Value, download_prefix: &str) -> Option<Version> {
    let wire: WireVersion = serde_json::from_value(value).ok()?;
    version_parts(&wire.version)?;
    if wire
        .min_app_version
        .as_deref()
        .is_some_and(|version| version_parts(version).is_none())
        || wire.manifest_version == 0
        || !released(&wire.download, download_prefix)
        || wire.sha256.len() != 64
        || !wire
            .sha256
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        || wire.bytes == 0
        || wire.bytes > MAX_PACKAGE_BYTES
        || wire.domains.len() > 16
        || wire
            .domains
            .iter()
            .any(|domain| !valid_network_domain(domain))
    {
        return None;
    }
    // A system this Oikome doesn't know is left out.
    let platforms = wire
        .platforms
        .into_iter()
        .filter_map(|(name, support)| {
            Some((
                serde_json::from_value(Value::String(name)).ok()?,
                serde_json::from_value(support).ok()?,
            ))
        })
        .collect();
    let mut domains = wire.domains;
    domains.sort();
    domains.dedup();
    Some(Version {
        version: wire.version,
        min_app_version: wire.min_app_version,
        manifest_version: wire.manifest_version,
        platforms,
        domains,
        notes: wire.notes.trim().chars().take(MAX_NOTES).collect(),
        published_at_ms: time_ms(&wire.published_at)?,
        download: wire.download,
        sha256: wire.sha256,
        bytes: wire.bytes,
    })
}

fn read_text(value: Value) -> Option<CatalogPluginText> {
    let text: CatalogPluginText = serde_json::from_value(value).ok()?;
    let name = match text.name {
        Some(name) => Some(one_line(&name, 60)?),
        None => None,
    };
    let description = match text.description {
        Some(description) => Some(field(&description, "description", 300, false).ok()?),
        None => None,
    };
    let reads = match text.reads {
        Some(reads) if reads.len() <= 16 => Some(
            reads
                .iter()
                .map(|read| one_line(read, 200))
                .collect::<Option<Vec<_>>>()?,
        ),
        Some(_) => return None,
        None => None,
    };
    Some(CatalogPluginText {
        name,
        description,
        reads,
    })
}

fn read_plugin(value: Value, download_prefix: &str) -> Option<Listed> {
    let wire: WirePlugin = serde_json::from_value(value).ok()?;
    if !valid_id(&wire.id)
        || wire
            .category
            .as_deref()
            .is_some_and(|category| !valid_id(category))
        || wire.tags.len() > 12
        || wire.reads.len() > 16
        || wire.translations.len() > MAX_LANGUAGES
        || !wire.source.starts_with("https://")
        || one_line(&wire.source, 300).is_none()
    {
        return None;
    }
    let tags = wire
        .tags
        .iter()
        .map(|tag| one_line(tag, 40))
        .collect::<Option<Vec<_>>>()?;
    let reads = wire
        .reads
        .iter()
        .map(|read| one_line(read, 200))
        .collect::<Option<Vec<_>>>()?;
    // A kind of capability this Oikome doesn't know is left out.
    let mut kinds: Vec<PluginKind> = wire
        .kinds
        .into_iter()
        .filter_map(|kind| serde_json::from_value(kind).ok())
        .collect();
    kinds.dedup();
    let mut translations = BTreeMap::new();
    for (language, text) in wire.translations {
        if !valid_language(&language) {
            return None;
        }
        translations.insert(language, read_text(text)?);
    }
    let mut versions: Vec<Version> = wire
        .versions
        .into_iter()
        .filter_map(|value| read_version(value, download_prefix))
        .collect();
    versions.sort_by_key(|version| std::cmp::Reverse(version_parts(&version.version)));
    versions.dedup_by(|a, b| a.version == b.version);
    versions.truncate(MAX_VERSIONS);
    let updated_at_ms = versions.iter().map(|v| v.published_at_ms).max()?;
    Some(Listed {
        name: one_line(&wire.name, 60)?,
        by: one_line(&wire.by, 60)?,
        description: field(&wire.description, "description", 300, false).ok()?,
        category: wire.category,
        tags,
        kinds,
        reads,
        official: wire.official,
        source: wire.source,
        translations,
        listed_at_ms: time_ms(&wire.listed_at)?,
        updated_at_ms,
        versions,
        id: wire.id,
    })
}

fn read_listings(values: Vec<Value>) -> Vec<Listing> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter_map(|value| {
            let listing: Listing = serde_json::from_value(value).ok()?;
            let reason = one_line(&listing.reason, MAX_REASON)?;
            let valid = valid_id(&listing.id)
                && listing.translations.len() <= MAX_LANGUAGES
                && listing.translations.iter().all(|(language, text)| {
                    valid_language(language) && one_line(text, MAX_REASON).is_some()
                })
                && listing.replacement.as_deref().is_none_or(valid_id)
                && listing.versions.as_ref().is_none_or(|versions| {
                    !versions.is_empty()
                        && versions
                            .iter()
                            .all(|version| version_parts(version).is_some())
                });
            (valid && seen.insert(listing.id.clone())).then_some(Listing { reason, ..listing })
        })
        .collect()
}

impl Kept {
    fn plugin(&self, id: &str) -> Option<&Listed> {
        self.plugins.iter().find(|plugin| plugin.id == id)
    }

    fn listed<'a>(list: &'a [Listing], id: &str) -> Option<&'a Listing> {
        list.iter().find(|listing| listing.id == id)
    }

    /// The block list's entry for this version of `id`, if it is blocked.
    fn blocked(&self, id: &str, version: &str) -> Option<&Listing> {
        Self::listed(&self.blocked, id).filter(|listing| {
            listing
                .versions
                .as_ref()
                .is_none_or(|versions| versions.iter().any(|v| v == version))
        })
    }

    /// The version this Oikome would install: the newest that it can run on
    /// this system and that isn't blocked.
    fn installable<'a>(&self, plugin: &'a Listed) -> Option<&'a Version> {
        plugin.versions.iter().find(|version| {
            fits_here(version) && self.blocked(&plugin.id, &version.version).is_none()
        })
    }

    /// Browse doesn't offer what is no longer maintained, removed or blocked.
    fn offered(&self, plugin: &Listed) -> bool {
        Self::listed(&self.deprecated, &plugin.id).is_none()
            && Self::listed(&self.removed, &plugin.id).is_none()
            && self.installable(plugin).is_some()
    }
}

fn fits_here(version: &Version) -> bool {
    let app = version_parts(env!("CARGO_PKG_VERSION"));
    version
        .min_app_version
        .as_deref()
        .and_then(version_parts)
        .is_none_or(|needed| app.is_some_and(|app| needed <= app))
        && oikome_node::PLUGIN_MANIFEST_VERSIONS.contains(&version.manifest_version)
        && node_platform().is_some_and(|platform| version.platforms.contains_key(&platform))
}

fn newer(candidate: &str, installed: &str) -> bool {
    match (version_parts(candidate), version_parts(installed)) {
        (Some(candidate), Some(installed)) => candidate > installed,
        _ => false,
    }
}

fn matches(plugin: &Listed, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let mut text = format!("{} {} {}", plugin.name, plugin.description, plugin.by);
    for translation in plugin.translations.values() {
        for value in [&translation.name, &translation.description]
            .into_iter()
            .flatten()
        {
            text.push(' ');
            text.push_str(value);
        }
    }
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word.as_str()))
}

impl Api {
    fn catalog_path(&self) -> std::path::PathBuf {
        self.catalog.oikome_dir().join(KEPT_FILE)
    }

    /// The catalog as last read; empty before the first time.
    pub(crate) fn kept_catalog(&self) -> Kept {
        match std::fs::read(self.catalog_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "the kept plugin catalog can't be read; reading it again");
                Kept::default()
            }),
            Err(_) => Kept::default(),
        }
    }

    /// Read the catalog and its status list, and keep them. The download
    /// counts are kept from last time if they can't be read now.
    async fn read_catalog(&self) -> Result<Kept, ApiError> {
        let url = self.registry.catalog.clone().ok_or_else(|| {
            ApiError::invalid("this data center doesn't read the plugin catalog")
                .because("plugin_catalog_off")
        })?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("Oikome/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(ApiError::internal)?;
        let bytes = download(&client, &url, MAX_CATALOG_BYTES).await?;
        let wire: WireCatalog = serde_json::from_slice(&bytes)
            .map_err(|e| invalid(format!("the plugin catalog is not valid JSON: {e}")))?;
        if wire.schema_version != 2 {
            return Err(invalid(format!(
                "the plugin catalog has schema version {}; this Oikome reads 2",
                wire.schema_version
            )));
        }
        if wire.plugins.len() > MAX_PLUGINS {
            tracing::warn!(
                plugins = wire.plugins.len(),
                "the plugin catalog lists more plugins than this Oikome reads"
            );
        }
        let mut ids = BTreeSet::new();
        let mut plugins = Vec::new();
        for value in wire.plugins.into_iter().take(MAX_PLUGINS) {
            match read_plugin(value, &self.registry.download_prefix) {
                Some(plugin) if ids.insert(plugin.id.clone()) => plugins.push(plugin),
                Some(plugin) => {
                    tracing::warn!(plugin = %plugin.id, "skipping a repeated catalog plugin");
                }
                None => tracing::warn!("skipping a catalog plugin this Oikome cannot read"),
            }
        }
        // The block list is part of the catalog: without it, nothing is kept.
        let status = download(&client, &beside(&url, "status.json"), MAX_SIDE_BYTES).await?;
        let status: WireStatus = serde_json::from_slice(&status)
            .map_err(|e| invalid(format!("the plugin status list is not valid JSON: {e}")))?;
        let downloads = match download(&client, &beside(&url, "downloads.json"), MAX_SIDE_BYTES)
            .await
            .and_then(|bytes| {
                serde_json::from_slice::<WireDownloads>(&bytes).map_err(|e| invalid(e.to_string()))
            }) {
            Ok(wire) => wire
                .downloads
                .into_iter()
                .filter_map(|(id, count)| Some((id, count.as_u64()?)))
                .collect(),
            Err(error) => {
                tracing::warn!(%error, "plugin download counts can't be read; keeping the last");
                self.kept_catalog().downloads
            }
        };
        let kept = Kept {
            checked_at_ms: Some(now_ms()),
            categories: categories(wire.categories),
            plugins,
            downloads,
            deprecated: read_listings(status.deprecated),
            removed: read_listings(status.removed),
            blocked: read_listings(status.blocked),
        };
        let bytes = serde_json::to_vec(&kept).map_err(ApiError::internal)?;
        write_private(&self.catalog_path(), &bytes)?;
        Ok(kept)
    }

    /// An installed plugin's origin, state and what the catalog says of it.
    pub(crate) fn management(&self, record: &Installed, kept: &Kept) -> PluginManagement {
        // Oikome's own come with it, then update from the catalog like the
        // rest; only a plugin added from a folder is the owner's to update.
        let catalog = record.origin() != PluginOrigin::Folder;
        let notice = |list: &[Listing]| {
            catalog
                .then(|| Kept::listed(list, &record.id).map(Listing::notice))
                .flatten()
        };
        let removed = notice(&kept.removed);
        let update = (catalog && removed.is_none())
            .then(|| kept.plugin(&record.id))
            .flatten()
            .filter(|plugin| plugin.official || record.origin() != PluginOrigin::BuiltIn)
            .and_then(|plugin| kept.installable(plugin))
            .filter(|version| newer(&version.version, &record.version))
            .map(|version| {
                let had: BTreeSet<&String> = record
                    .network()
                    .map(|network| network.domains.iter().collect())
                    .unwrap_or_default();
                let new_domains: Vec<String> = version
                    .domains
                    .iter()
                    .filter(|domain| !had.contains(domain))
                    .cloned()
                    .collect();
                PluginUpdate {
                    version: version.version.clone(),
                    notes: version.notes.clone(),
                    needs_approval: !new_domains.is_empty(),
                    new_domains,
                }
            });
        PluginManagement {
            origin: record.origin(),
            official: record.official,
            enabled: record.enabled,
            auto_update: record.auto_update,
            state: record.state(),
            blocked: record.blocked.clone(),
            deprecated: notice(&kept.deprecated),
            removed,
            update,
            updated: record.updated.clone(),
        }
    }

    /// Download a catalog version, check it against the catalog, install it
    /// through the common lifecycle. Callers hold `plugin_checks.one`.
    async fn install_from_catalog(
        &self,
        kept: &Kept,
        id: &str,
        version: &str,
        allow_network: bool,
    ) -> Result<Option<PluginUpdated>, ApiError> {
        let unknown = || {
            ApiError::not_found(format!("{id} {version} is not in the plugin catalog"))
                .because("plugin_catalog_version_unknown")
                .with("id", id)
        };
        let plugin = kept.plugin(id).ok_or_else(unknown)?;
        let entry = plugin
            .versions
            .iter()
            .find(|entry| entry.version == version)
            .ok_or_else(unknown)?;
        if let Some(listing) = kept.blocked(id, version) {
            return Err(ApiError::invalid(format!(
                "{} {version} is blocked: {}",
                plugin.name, listing.reason
            ))
            .because("plugin_blocked")
            .with("id", id));
        }
        if !oikome_node::PLUGIN_MANIFEST_VERSIONS.contains(&entry.manifest_version) {
            return Err(ApiError::invalid(format!(
                "{} {version} is written for a plugin interface this Oikome doesn't run",
                plugin.name
            ))
            .because("plugin_not_compatible")
            .with("id", id));
        }
        let existing = self.installed_plugin(id).ok();
        let built_in = existing
            .as_ref()
            .is_some_and(|record| record.origin() == PluginOrigin::BuiltIn);
        // One of Oikome's own is updated only by Oikome's own version.
        if built_in && !plugin.official {
            return Err(ApiError::invalid(format!(
                "{} comes with Oikome, and the catalog's {id} isn't Oikome's",
                plugin.name
            ))
            .because("plugin_built_in")
            .with("id", id));
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("Oikome/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(ApiError::internal)?;
        let bytes = download(&client, &entry.download, MAX_PACKAGE_BYTES as usize).await?;
        if bytes.len() as u64 != entry.bytes {
            return Err(invalid("the plugin's size does not match the catalog"));
        }
        if format!("{:x}", sha2::Sha256::digest(&bytes)) != entry.sha256 {
            return Err(invalid("the plugin's SHA-256 does not match the catalog")
                .because("plugin_registry_checksum"));
        }
        let (package, files) = read_zip(&bytes)?;
        let mut domains: Vec<String> = package
            .network
            .as_ref()
            .map(|network| network.domains.clone())
            .unwrap_or_default();
        domains.sort();
        if package.id != id || package.version != version || domains != entry.domains {
            return Err(invalid(
                "the plugin's manifest does not match its catalog entry",
            ));
        }
        // An AI client is set up outside every sandbox, so the catalog
        // offers it only in Oikome's own plugins.
        if !plugin.official && !package.capabilities.mcp_clients.is_empty() {
            return Err(invalid(
                "only Oikome's own plugins in the catalog set up AI clients",
            ));
        }
        self.refresh()?;
        let how = if built_in {
            InstallAs::BUILT_IN
        } else {
            InstallAs::catalog(plugin.official)
        };
        let installed = self.install_package(package, files, how)?;
        let updated = existing
            .filter(|record| record.version != version)
            .map(|record| PluginUpdated {
                id: id.to_string(),
                from: record.version,
                to: version.to_string(),
                at_ms: now_ms(),
                notes: entry.notes.clone(),
            });
        if let Some(updated) = &updated {
            self.change_private(&self.plugins_path(), |all: &mut Vec<Installed>| {
                for record in all.iter_mut().filter(|record| record.id == id) {
                    record.updated = Some(updated.clone());
                }
            })?;
        }
        if allow_network {
            if let Some(declaration) = network_declaration(&installed) {
                let record = self.installed_plugin(id)?;
                self.engines
                    .plugin_network()
                    .grant(id, &record.did, &declaration)?;
            }
        }
        // The version installed now decides whether it is blocked.
        self.apply_block_list(kept)?;
        Ok(updated)
    }

    /// Turn blocked catalog plugins off, and back to the owner's choice
    /// once the list no longer names them.
    fn apply_block_list(&self, kept: &Kept) -> Result<(), ApiError> {
        // Nothing installed yet: writing the record now would make a new
        // data center look like an old one, and Oikome's own plugins would
        // never be installed.
        if !self.plugins_path().exists() {
            return Ok(());
        }
        let newly = self.change_private(&self.plugins_path(), |all: &mut Vec<Installed>| {
            let mut newly = Vec::new();
            for record in all.iter_mut() {
                if record.origin() == PluginOrigin::Folder {
                    continue;
                }
                match kept.blocked(&record.id, &record.version) {
                    Some(listing) => {
                        if record.blocked.is_none() {
                            newly.push(record.id.clone());
                        }
                        record.blocked = Some(listing.notice());
                    }
                    None => record.blocked = None,
                }
            }
            newly
        })?;
        for id in newly {
            tracing::warn!(plugin = %id, "the plugin catalog blocked an installed plugin; it is turned off");
            self.engines.plugin_network().interrupt(&id);
        }
        Ok(())
    }

    /// Install `id`'s waiting update if it can go in by itself: automatic
    /// updates on, turned on by the owner, and no new sites to allow. A
    /// version the block list names is never offered, so a plugin blocked in
    /// one version moves on to a version that isn't.
    async fn update_if_automatic(&self, kept: &Kept, id: &str) -> Option<PluginUpdated> {
        let record = self.installed_plugin(id).ok()?;
        let update = self.management(&record, kept).update?;
        if !record.auto_update || !record.enabled || update.needs_approval {
            return None;
        }
        match self
            .install_from_catalog(kept, id, &update.version, false)
            .await
        {
            Ok(updated) => updated,
            Err(error) => {
                tracing::warn!(plugin = %id, %error, "updating a plugin from the catalog failed");
                None
            }
        }
    }

    /// Read the catalog now, then apply its block list and install the
    /// updates that can go in by themselves.
    async fn check_catalog(&self) -> Result<PluginCheck, ApiError> {
        let _one = self.plugin_checks.one.lock().await;
        *self
            .plugin_checks
            .tried_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(now_ms());
        let kept = self.read_catalog().await?;
        self.apply_block_list(&kept)?;
        let mut updated = Vec::new();
        for record in self.installed()? {
            if let Some(done) = self.update_if_automatic(&kept, &record.id).await {
                updated.push(done);
            }
        }
        let waiting = self
            .installed()?
            .iter()
            .filter(|record| self.management(record, &kept).update.is_some())
            .count() as u32;
        Ok(PluginCheck {
            checked_at_ms: kept.checked_at_ms.unwrap_or_default(),
            updated,
            waiting,
        })
    }

    /// Read the catalog if it is time: when the data center starts, every
    /// 12 hours after, and an hour after a failed read. For the serving
    /// process's schedule.
    pub async fn check_plugins_when_due(&self) {
        if self.registry.catalog.is_none() {
            return;
        }
        let now = now_ms();
        let tried = *self
            .plugin_checks
            .tried_at_ms
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let checked = self.kept_catalog().checked_at_ms.unwrap_or_default();
        let due = tried.is_none_or(|tried| {
            now.saturating_sub(checked) >= CHECK_EVERY_MS
                && now.saturating_sub(tried) >= RETRY_AFTER_MS
        });
        if !due {
            return;
        }
        if let Err(error) = self.check_catalog().await {
            tracing::warn!(%error, "checking the plugin catalog failed");
        }
    }

    /// Check for updates now (Refresh, Check for Updates).
    pub async fn check_plugins(&self, caller: &Caller, _: Empty) -> Result<PluginCheck, ApiError> {
        caller.require_owner()?;
        self.ensure_built_ins()?;
        self.check_catalog().await
    }

    /// One page of the kept catalog. It never reads the network: Browse
    /// opens at once, and offline.
    pub async fn browse_plugins(
        &self,
        caller: &Caller,
        req: BrowsePlugins,
    ) -> Result<PluginBrowse, ApiError> {
        caller.require_owner()?;
        let kept = self.kept_catalog();
        let installed: BTreeMap<String, String> = self
            .installed()?
            .into_iter()
            .map(|record| (record.id, record.version))
            .collect();
        let words: Vec<String> = req
            .query
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let new_since = now_ms().saturating_sub(NEW_FOR_MS);
        let publisher = req.publisher.unwrap_or_default();
        // Oikome's own plugins are offered whether or not the catalog lists
        // them; added from Oikome itself, they are never downloaded.
        let built_ins = Self::built_in_plugins();
        let own: Vec<Listed> = built_ins
            .iter()
            .filter(|plugin| !kept.plugins.iter().any(|listed| listed.id == plugin.id))
            .cloned()
            .map(Listed::built_in)
            .collect();
        let mut found: Vec<(&Listed, &Version)> = kept
            .plugins
            .iter()
            .filter(|plugin| kept.offered(plugin))
            .filter_map(|plugin| Some((plugin, kept.installable(plugin)?)))
            .chain(
                own.iter()
                    .filter_map(|plugin| Some((plugin, plugin.versions.first()?))),
            )
            .filter(|(plugin, _)| req.kind.is_none_or(|kind| plugin.kinds.contains(&kind)))
            .filter(|(plugin, _)| {
                req.category
                    .as_deref()
                    .is_none_or(|category| plugin.category.as_deref() == Some(category))
            })
            .filter(|(plugin, _)| match publisher {
                PluginPublisher::All => true,
                PluginPublisher::Oikome => plugin.official,
                PluginPublisher::Community => !plugin.official,
            })
            .filter(|(plugin, _)| {
                !req.new_only.unwrap_or(false) || plugin.listed_at_ms >= new_since
            })
            .filter(|(plugin, _)| matches(plugin, &words))
            .collect();
        let downloads = |plugin: &Listed| kept.downloads.get(&plugin.id).copied().unwrap_or(0);
        let name = |plugin: &Listed| (plugin.name.to_lowercase(), plugin.id.clone());
        match req.sort.unwrap_or_default() {
            PluginSort::Downloads => found.sort_by(|(a, _), (b, _)| {
                downloads(b)
                    .cmp(&downloads(a))
                    .then_with(|| name(a).cmp(&name(b)))
            }),
            PluginSort::Added => found.sort_by(|(a, _), (b, _)| {
                b.listed_at_ms
                    .cmp(&a.listed_at_ms)
                    .then_with(|| name(a).cmp(&name(b)))
            }),
            PluginSort::Updated => found.sort_by(|(a, _), (b, _)| {
                b.updated_at_ms
                    .cmp(&a.updated_at_ms)
                    .then_with(|| name(a).cmp(&name(b)))
            }),
            PluginSort::Name => found.sort_by_key(|(plugin, _)| name(plugin)),
        }
        let per_page = req.per_page.unwrap_or(PER_PAGE).clamp(1, MAX_PER_PAGE);
        let page = req.page.unwrap_or(1).max(1);
        let total = found.len() as u32;
        let plugins = found
            .into_iter()
            .skip(((page - 1) as usize).saturating_mul(per_page as usize))
            .take(per_page as usize)
            .map(|(plugin, version)| {
                let domains = version.domains.clone();
                CatalogPlugin {
                    id: plugin.id.clone(),
                    name: plugin.name.clone(),
                    by: plugin.by.clone(),
                    description: plugin.description.clone(),
                    category: plugin.category.clone(),
                    tags: plugin.tags.clone(),
                    kinds: plugin.kinds.clone(),
                    reads: plugin.reads.clone(),
                    domains,
                    official: plugin.official,
                    source: plugin.source.clone(),
                    downloads: downloads(plugin),
                    listed_at_ms: plugin.listed_at_ms,
                    updated_at_ms: plugin.updated_at_ms,
                    version: version.version.clone(),
                    min_app_version: version.min_app_version.clone(),
                    notes: version.notes.clone(),
                    bytes: version.bytes,
                    translations: plugin.translations.clone(),
                    installed_version: installed.get(&plugin.id).cloned(),
                    built_in: built_ins.iter().any(|own| own.id == plugin.id),
                }
            })
            .collect();
        Ok(PluginBrowse {
            plugins,
            total,
            page,
            per_page,
            categories: kept.categories,
            checked_at_ms: kept.checked_at_ms,
        })
    }

    /// Add a catalog plugin, or update one, to an exact version. A version
    /// not in the kept catalog has the catalog read again first.
    pub async fn install_catalog_plugin(
        &self,
        caller: &Caller,
        req: CatalogPluginRef,
    ) -> Result<Plugin, ApiError> {
        caller.require_owner()?;
        self.ensure_built_ins()?;
        {
            let _one = self.plugin_checks.one.lock().await;
            let mut kept = self.kept_catalog();
            let known = kept
                .plugin(&req.id)
                .is_some_and(|plugin| plugin.versions.iter().any(|v| v.version == req.version));
            if !known {
                kept = self.read_catalog().await?;
                self.apply_block_list(&kept)?;
            }
            self.install_from_catalog(
                &kept,
                &req.id,
                &req.version,
                req.allow_network.unwrap_or(false),
            )
            .await?;
        }
        self.installed_plugin_view(caller, &req.id).await
    }

    async fn installed_plugin_view(&self, caller: &Caller, id: &str) -> Result<Plugin, ApiError> {
        self.list_plugins(caller, Empty {})
            .await?
            .into_iter()
            .find(|plugin| plugin.id == id && plugin.installed)
            .ok_or_else(|| ApiError::not_found(format!("there is no plugin {id}")))
    }

    /// Turn a plugin off or on. Off, it keeps its grants, sites and
    /// settings; nothing of it runs. A plugin the catalog blocked can't be
    /// turned on. One turned on takes a waiting update if it updates by
    /// itself (as VS Code does with extensions turned off).
    pub async fn set_plugin_enabled(
        &self,
        caller: &Caller,
        req: PluginSwitch,
    ) -> Result<Plugin, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let record = self.installed_plugin(&req.id)?;
        if req.on {
            if let Some(blocked) = &record.blocked {
                return Err(ApiError::invalid(format!(
                    "this plugin is blocked: {}",
                    blocked.reason
                ))
                .because("plugin_blocked")
                .with("id", req.id.as_str()));
            }
        }
        self.change_private(&self.plugins_path(), |all: &mut Vec<Installed>| {
            for record in all.iter_mut().filter(|record| record.id == req.id) {
                record.enabled = req.on;
            }
        })?;
        if req.on {
            let _one = self.plugin_checks.one.lock().await;
            self.update_if_automatic(&self.kept_catalog(), &req.id)
                .await;
        } else {
            self.engines.plugin_network().interrupt(&req.id);
        }
        self.installed_plugin_view(caller, &req.id).await
    }

    /// Turn a plugin's automatic updates off or on. On, a waiting update
    /// that can go in by itself is installed now.
    pub async fn set_plugin_auto_update(
        &self,
        caller: &Caller,
        req: PluginSwitch,
    ) -> Result<Plugin, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        self.installed_plugin(&req.id)?;
        self.change_private(&self.plugins_path(), |all: &mut Vec<Installed>| {
            for record in all.iter_mut().filter(|record| record.id == req.id) {
                record.auto_update = req.on;
            }
        })?;
        if req.on {
            let _one = self.plugin_checks.one.lock().await;
            self.update_if_automatic(&self.kept_catalog(), &req.id)
                .await;
        }
        self.installed_plugin_view(caller, &req.id).await
    }
}
