// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! Where the plugin catalog is, and reading what it publishes: bounded
//! downloads, its categories, and a package's ZIP, whose files the ordinary
//! installation lifecycle sees only once its digest and manifest match.

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use futures::StreamExt;
use serde::Deserialize;
use serde_json::Value;

use crate::plugins::{read_manifest, safe_path, Files};
use crate::{ApiError, Plugin, PluginCategory};

const DEFAULT_DOWNLOAD: &str = "https://github.com/oikome/oikome-plugins/releases/download/";
/// The catalog Browse and update checks read (schema 2), with `downloads.json`
/// and `status.json` beside it.
const DEFAULT_CATALOG: &str =
    "https://github.com/oikome/oikome-plugins/releases/latest/download/catalog.json";
pub(crate) const MAX_PACKAGE_BYTES: u64 = 9 << 20;
const MAX_FILES: usize = 200;
const MAX_UNPACKED_BYTES: usize = 8 << 20;

#[derive(Clone)]
pub(crate) struct Endpoints {
    /// None: the catalog is never read (`OIKOME_PLUGIN_CATALOG` set empty).
    pub(crate) catalog: Option<String>,
    pub(crate) download_prefix: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            catalog: match std::env::var("OIKOME_PLUGIN_CATALOG") {
                Ok(url) if url.trim().is_empty() => None,
                Ok(url) => Some(url),
                Err(_) => Some(DEFAULT_CATALOG.into()),
            },
            download_prefix: std::env::var("OIKOME_PLUGIN_DOWNLOAD_PREFIX")
                .unwrap_or_else(|_| DEFAULT_DOWNLOAD.into()),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogCategory {
    id: String,
    names: std::collections::BTreeMap<String, String>,
}

fn invalid(detail: impl Into<String>) -> ApiError {
    ApiError::invalid(detail).because("plugin_registry_invalid")
}

pub(crate) async fn download(
    client: &reqwest::Client,
    url: &str,
    max: usize,
) -> Result<Vec<u8>, ApiError> {
    let response = client.get(url).send().await.map_err(|e| {
        ApiError::invalid(format!(
            "the official plugin catalog could not be reached: {e}"
        ))
        .because("plugin_registry_unavailable")
    })?;
    if !response.status().is_success() {
        return Err(ApiError::invalid(format!(
            "the official plugin catalog answered {}",
            response.status()
        ))
        .because("plugin_registry_unavailable"));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max as u64)
    {
        return Err(invalid("the official plugin download is too large"));
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| {
            ApiError::invalid(format!("the official plugin download was interrupted: {e}"))
                .because("plugin_registry_unavailable")
        })?;
        if bytes.len().saturating_add(chunk.len()) > max {
            return Err(invalid("the official plugin download is too large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The catalog's categories this Oikome can read: an id, and names in up to
/// 40 languages including English. Others are skipped.
pub(crate) fn categories(values: Vec<Value>) -> Vec<PluginCategory> {
    let mut category_ids = BTreeSet::new();
    let mut categories = Vec::new();
    for value in values {
        let Ok(category) = serde_json::from_value::<CatalogCategory>(value) else {
            tracing::warn!("skipping an official plugin category this Oikome cannot read");
            continue;
        };
        let names_valid = category.names.contains_key("en")
            && category.names.len() <= 40
            && category.names.iter().all(|(language, name)| {
                crate::plugins::valid_language(language)
                    && !name.trim().is_empty()
                    && name.chars().count() <= 80
                    && !name.chars().any(char::is_control)
            });
        if category.id.is_empty()
            || category.id.len() > 40
            || !category
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || !names_valid
            || !category_ids.insert(category.id.clone())
        {
            tracing::warn!(
                category = %category.id,
                "skipping an official plugin category that is not valid or repeated"
            );
            continue;
        }
        categories.push(PluginCategory {
            id: category.id,
            names: category.names,
        });
    }
    categories
}

pub(crate) fn read_zip(bytes: &[u8]) -> Result<(Plugin, Files), ApiError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| invalid(format!("the official plugin is not a valid ZIP: {e}")))?;
    if archive.len() > MAX_FILES {
        return Err(invalid("the official plugin contains too many files"));
    }
    let mut files = Vec::new();
    let mut names = BTreeSet::new();
    let mut total = 0usize;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(ApiError::internal)?;
        if !entry.is_file() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|e| invalid(format!("a plugin filename is not valid UTF-8: {e}")))?
            .into_owned();
        if !safe_path(&name) || !names.insert(name.clone()) {
            return Err(invalid(format!("{name} is not a safe, unique plugin file")));
        }
        let mut contents = Vec::new();
        entry
            .by_ref()
            .take(MAX_UNPACKED_BYTES as u64 + 1)
            .read_to_end(&mut contents)
            .map_err(ApiError::internal)?;
        total = total.saturating_add(contents.len());
        if total > MAX_UNPACKED_BYTES {
            return Err(invalid(
                "the official plugin's unpacked files are too large",
            ));
        }
        files.push((name, contents));
    }
    let manifest = files
        .iter()
        .find(|(name, _)| name == "oikome-plugin.json")
        .map(|(_, bytes)| bytes.as_slice())
        .ok_or_else(|| invalid("the official plugin ZIP has no manifest"))?;
    let plugin = read_manifest(manifest, false)?;
    for card in &plugin.capabilities.cards {
        if !files.iter().any(|(name, _)| *name == card.entry) {
            return Err(invalid(format!(
                "the official plugin's entry, {}, isn't in its ZIP",
                card.entry
            )));
        }
    }
    Ok((plugin, files))
}
