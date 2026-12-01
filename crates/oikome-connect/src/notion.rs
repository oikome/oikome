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

//! Notion pages and databases as ordinary GitHub-flavored Markdown, their
//! attachments, and one CSV per data source. Selected roots are traversed
//! through page-body child references rather than search. Cached Markdown
//! discovers unchanged children and rewrites relative links after moves.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::future::BoxFuture;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::files::{FileConnector, FileMove, FileProgress, FilePull, FileWrite};
use crate::ConnectError;

pub const KIND: &str = "notion";
/// The current public API version, kept in one place for every request.
pub const NOTION_VERSION: &str = "2026-12-01";
const API: &str = "https://api.notion.com/v1";
const MAX_ATTACHMENT_BYTES: usize = 64 << 20;
const MAX_ERROR_CHARS: usize = 300;

type Progress<'a> = Option<&'a (dyn Fn(FileProgress) + Send + Sync)>;

fn report_progress(progress: Progress<'_>, update: FileProgress) {
    if let Some(report) = progress {
        report(update);
    }
}

/// The kind of Notion content selected for synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotionRootKind {
    Page,
    Database,
}

/// A selected page or database. A database also records the data source used
/// to query its rows on Notion API version 2026-03-11 and later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotionRoot {
    pub id: String,
    pub kind: NotionRootKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The selected roots and actual content counts from a completed sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionSyncSummary {
    pub roots: Vec<NotionRoot>,
    pub pages: u64,
    pub databases: u64,
}

/// One page or database the connection can see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotionSearchItem {
    pub root: NotionRoot,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub last_edited_time: String,
}

#[derive(Debug, Clone)]
struct Item {
    root: NotionRoot,
    title: String,
    parent: Option<String>,
    edited: String,
    raw: Value,
}

impl Item {
    fn search_item(&self) -> NotionSearchItem {
        let mut root = self.root.clone();
        root.title = Some(self.title.clone());
        NotionSearchItem {
            root,
            title: self.title.clone(),
            parent: self.parent.clone(),
            last_edited_time: self.edited.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Cursor {
    #[serde(default)]
    items: BTreeMap<String, CursorItem>,
    #[serde(default)]
    folders: BTreeMap<String, CursorFolder>,
    #[serde(default)]
    roots: Vec<NotionRoot>,
    #[serde(default)]
    pages: u64,
    #[serde(default)]
    databases: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CursorFolder {
    path: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CursorItem {
    path: String,
    edited: String,
    #[serde(default)]
    files: Vec<String>,
    /// Raw Notion Markdown lets path-only changes rewrite links without
    /// fetching the page body again. It stays in the node's hidden state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    markdown: Option<String>,
    #[serde(default)]
    links: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<u32>,
}

impl CursorItem {
    fn preferred_number(&self) -> u32 {
        self.number.unwrap_or(1)
    }
}

struct NotionClient {
    http: reqwest::Client,
    token: Zeroizing<String>,
    base: String,
    next_request: tokio::sync::Mutex<Instant>,
}

impl NotionClient {
    fn new(token: Zeroizing<String>) -> Result<Self, ConnectError> {
        if token.trim().is_empty() {
            return Err(ConnectError::Config(
                "Notion needs an internal connection API token".into(),
            ));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("Oikome/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| ConnectError::Config(e.to_string()))?;
        Ok(Self {
            http,
            token,
            base: API.into(),
            next_request: tokio::sync::Mutex::new(Instant::now()),
        })
    }

    async fn throttle(&self) {
        let mut next = self.next_request.lock().await;
        let wait = next.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        *next = Instant::now() + Duration::from_millis(340);
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ConnectError> {
        for attempt in 0..4 {
            self.throttle().await;
            let mut request = self
                .http
                .request(method.clone(), format!("{}{path}", self.base))
                .header("Notion-Version", NOTION_VERSION)
                .bearer_auth(self.token.as_str());
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(_) if method == reqwest::Method::GET && attempt < 3 => {
                    tokio::time::sleep(Duration::from_secs(attempt + 1)).await;
                    continue;
                }
                Err(error) => return Err(remote(error)),
            };
            let status = response.status();
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(1)
                .min(10);
            let bytes = response.bytes().await.map_err(remote)?;
            if status.is_success() {
                return serde_json::from_slice(&bytes).map_err(|e| {
                    ConnectError::Format(format!("Notion returned invalid JSON: {e}"))
                });
            }
            if matches!(status.as_u16(), 429 | 503) && attempt < 3 {
                tokio::time::sleep(Duration::from_secs(retry_after)).await;
                continue;
            }
            let detail: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let message = detail
                .get("message")
                .and_then(Value::as_str)
                .map(|message| message.chars().take(MAX_ERROR_CHARS).collect::<String>())
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(ConnectError::Remote(match status.as_u16() {
                401 => format!(
                    "Notion rejected the API token (401); update the token in source settings: {message}"
                ),
                403 => format!(
                    "Notion denied access (403); share the selected content with this connection: {message}"
                ),
                404 => format!("Notion content is not found or not shared (404): {message}"),
                _ => format!("Notion could not read this content: {message}"),
            }));
        }
        unreachable!("the retry loop returns or retries")
    }

    async fn get(&self, path: &str) -> Result<Value, ConnectError> {
        self.request(reqwest::Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, ConnectError> {
        self.request(reqwest::Method::POST, path, Some(body)).await
    }

    async fn download(&self, url: &str) -> Result<Vec<u8>, ConnectError> {
        if !url.starts_with("https://") {
            return Err(ConnectError::Remote(
                "a Notion attachment did not have an HTTPS address".into(),
            ));
        }
        // Attachment signatures belong to their object store. Never send the
        // connection API token to an attachment host.
        let response = self.http.get(url).send().await.map_err(remote)?;
        if !response.status().is_success() {
            return Err(ConnectError::Remote(format!(
                "a Notion attachment could not be downloaded ({})",
                response.status()
            )));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_ATTACHMENT_BYTES as u64)
        {
            return Err(ConnectError::Format(
                "a Notion attachment is larger than 64 MiB".into(),
            ));
        }
        let mut bytes = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(remote)?;
            if bytes.len().saturating_add(chunk.len()) > MAX_ATTACHMENT_BYTES {
                return Err(ConnectError::Format(
                    "a Notion attachment is larger than 64 MiB".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

fn remote(error: reqwest::Error) -> ConnectError {
    ConnectError::Remote(format!("Notion could not be reached: {error}"))
}

/// A configured Notion source. The token is never part of its cursor or
/// configuration record.
pub struct NotionSource {
    client: NotionClient,
    roots: Vec<NotionRoot>,
}

impl NotionSource {
    pub fn new(token: Zeroizing<String>, roots: Vec<NotionRoot>) -> Result<Self, ConnectError> {
        Ok(Self {
            client: NotionClient::new(token)?,
            roots,
        })
    }

    /// List pages and databases visible to a connection, with pagination.
    pub async fn search(token: Zeroizing<String>) -> Result<Vec<NotionSearchItem>, ConnectError> {
        let client = NotionClient::new(token)?;
        let items = inventory(&client).await?;
        Ok(items.into_iter().map(|item| item.search_item()).collect())
    }

    pub fn sync_summary(cursor: &str) -> Result<NotionSyncSummary, ConnectError> {
        let cursor: Cursor = serde_json::from_str(cursor)
            .map_err(|e| ConnectError::Format(format!("the Notion cursor is unreadable: {e}")))?;
        Ok(NotionSyncSummary {
            roots: cursor.roots,
            pages: cursor.pages,
            databases: cursor.databases,
        })
    }

    async fn markdown(&self, id: &str) -> Result<String, ConnectError> {
        let mut pending = vec![id.to_string()];
        let mut seen = HashSet::new();
        let mut result = String::new();
        while let Some(block) = pending.pop() {
            let normalized = normalize_id(&block);
            if !seen.insert(normalized) {
                continue;
            }
            let value = self
                .client
                .get(&format!("/pages/{block}/markdown?markdown_version=v2"))
                .await?;
            let markdown = value
                .get("markdown")
                .and_then(Value::as_str)
                .unwrap_or_default();
            result.push_str(markdown);
            if value.get("truncated").and_then(Value::as_bool) == Some(true) {
                let unknown: Vec<String> = value
                    .get("unknown_block_ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                for id in unknown {
                    match self
                        .client
                        .get(&format!("/pages/{id}/markdown?markdown_version=v2"))
                        .await
                    {
                        Ok(extra) => {
                            if extra.get("truncated").and_then(Value::as_bool) == Some(true) {
                                pending.extend(
                                    extra
                                        .get("unknown_block_ids")
                                        .and_then(Value::as_array)
                                        .into_iter()
                                        .flatten()
                                        .filter_map(Value::as_str)
                                        .map(str::to_string),
                                );
                            }
                            result.push_str("\n\n");
                            result.push_str(
                                extra
                                    .get("markdown")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default(),
                            );
                        }
                        // An unknown block can simply be one the connection
                        // may not see. Notion returns 404 in that case.
                        Err(ConnectError::Remote(message)) if message.contains("404") => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        }
        Ok(result)
    }
}

fn plain_text(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|text| text.get("plain_text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

fn page_title(raw: &Value) -> String {
    raw.get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .find_map(|(_, property)| {
            (property.get("type").and_then(Value::as_str) == Some("title"))
                .then(|| plain_text(&property["title"]))
        })
        .or_else(|| raw.get("title").map(plain_text))
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "Untitled".into())
}

fn parent_id(raw: &Value) -> Option<String> {
    let parent = raw.get("parent")?;
    ["page_id", "database_id", "data_source_id", "block_id"]
        .into_iter()
        .find_map(|key| parent.get(key).and_then(Value::as_str))
        .map(normalize_id)
}

fn in_trash(raw: &Value) -> bool {
    ["in_trash", "archived", "is_archived"]
        .into_iter()
        .any(|field| raw.get(field).and_then(Value::as_bool) == Some(true))
}

#[derive(Debug, Clone)]
struct DataSource {
    id: String,
    title: String,
}

fn data_sources(raw: &Value) -> Vec<DataSource> {
    raw.get("data_sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|source| {
            let id = source.get("id").and_then(Value::as_str).map(normalize_id)?;
            let title = source
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .filter(|title| !title.trim().is_empty())
                .or_else(|| {
                    source
                        .get("title")
                        .map(plain_text)
                        .filter(|title| !title.trim().is_empty())
                })
                .unwrap_or_else(|| "Data source".into());
            Some(DataSource { id, title })
        })
        .collect()
}

async fn item_from_raw(client: &NotionClient, raw: &Value) -> Result<Option<Item>, ConnectError> {
    if in_trash(raw) {
        return Ok(None);
    }
    let object = raw
        .get("object")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let id = raw.get("id").and_then(Value::as_str).map(normalize_id);
    let Some(id) = id else { return Ok(None) };
    match object {
        "page" => Ok(Some(Item {
            root: NotionRoot {
                id,
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: page_title(raw),
            parent: parent_id(raw),
            edited: raw
                .get("last_edited_time")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
            raw: raw.clone(),
        })),
        "data_source" | "database" => {
            let database_id = if object == "database" {
                id
            } else {
                raw.get("parent")
                    .and_then(|parent| parent.get("database_id"))
                    .or_else(|| raw.get("database_id"))
                    .and_then(Value::as_str)
                    .map(normalize_id)
                    .unwrap_or(id)
            };
            let database = if object == "database" {
                raw.clone()
            } else {
                client.get(&format!("/databases/{database_id}")).await?
            };
            if in_trash(&database) {
                return Ok(None);
            }
            let data_source_id = data_sources(&database)
                .first()
                .map(|source| source.id.clone());
            Ok(Some(Item {
                root: NotionRoot {
                    id: database_id,
                    kind: NotionRootKind::Database,
                    data_source_id,
                    title: None,
                },
                title: page_title(&database),
                parent: parent_id(&database).or_else(|| parent_id(raw)),
                edited: database
                    .get("last_edited_time")
                    .or_else(|| raw.get("last_edited_time"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                raw: database,
            }))
        }
        _ => Ok(None),
    }
}

async fn inventory(client: &NotionClient) -> Result<Vec<Item>, ConnectError> {
    let mut cursor: Option<String> = None;
    let mut items = HashMap::new();
    loop {
        let mut body = json!({
            "page_size": 100,
            "sort": {"direction": "descending", "timestamp": "last_edited_time"}
        });
        if let Some(cursor) = &cursor {
            body["start_cursor"] = json!(cursor);
        }
        let page = client.post("/search", &body).await?;
        for raw in page
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(item) = item_from_raw(client, raw).await? {
                items.insert(item.root.id.clone(), item);
            }
        }
        cursor = page
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if page.get("has_more").and_then(Value::as_bool) != Some(true) || cursor.is_none() {
            break;
        }
    }
    Ok(items.into_values().collect())
}

fn is_not_found(error: &ConnectError) -> bool {
    matches!(error, ConnectError::Remote(message) if message.contains("404"))
}

async fn confirm_missing(
    client: &NotionClient,
    previous: &Cursor,
    by_id: &HashMap<String, Item>,
) -> Result<(), ConnectError> {
    let missing: BTreeMap<String, NotionRootKind> = previous
        .items
        .iter()
        .filter(|(id, _)| !by_id.contains_key(*id))
        .map(|(id, item)| {
            (
                id.clone(),
                if item.path.ends_with(".csv") {
                    NotionRootKind::Database
                } else {
                    NotionRootKind::Page
                },
            )
        })
        .collect();
    for (id, kind) in missing {
        let endpoint = match kind {
            NotionRootKind::Page => format!("/pages/{id}"),
            NotionRootKind::Database => format!("/databases/{id}"),
        };
        match client.get(&endpoint).await {
            Ok(raw) => {
                // A readable object outside the selected tree is deliberately
                // removed locally. Trash is removed locally as well.
                let _ = item_from_raw(client, &raw).await?;
            }
            Err(error) if is_not_found(&error) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn normalize_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// A filename stem that cannot escape its destination or replace a special
/// operating-system file. Page titles never become path components directly.
pub fn safe_stem(title: &str) -> String {
    let mut stem = String::new();
    let mut spaced = false;
    for c in title.trim().chars() {
        if c.is_control()
            || c.is_whitespace()
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        {
            if !spaced && !stem.is_empty() {
                stem.push(' ');
                spaced = true;
            }
        } else {
            stem.push(c);
            spaced = false;
        }
    }
    let stem = stem.replace("..", "");
    let stem = stem.trim_matches([' ', '.']).trim();
    let mut stem: String = stem.chars().take(96).collect();
    if stem.is_empty() {
        stem = "Untitled".into();
    }
    let reserved = matches!(
        stem.split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase()
            .as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if reserved {
        stem.insert(0, '_');
    }
    stem
}

fn without_extension(path: &str) -> &str {
    path.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(path)
}

fn parent_path(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

fn relative_link(from: &str, to: &str) -> String {
    let from: Vec<&str> = parent_path(from)
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let to: Vec<&str> = to.split('/').filter(|p| !p.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - common];
    parts.extend(to[common..].iter().copied());
    let path = parts.join("/");
    path.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F")
}

fn url_id(url: &str) -> Option<String> {
    let compact = normalize_id(url);
    (compact.len() >= 32).then(|| compact[compact.len() - 32..].to_string())
}

fn markdown_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

fn tag_parts(tag: &str) -> (&str, &str, bool) {
    let inner = tag
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    let inner = inner.trim_start_matches('/').trim();
    let self_closing = inner.ends_with('/');
    let inner = inner.trim_end_matches('/').trim();
    let split = inner.find(char::is_whitespace).unwrap_or(inner.len());
    (&inner[..split], &inner[split..], self_closing)
}

fn attributes(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'=' {
            at += 1;
        }
        let key = &text[start..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= bytes.len() || bytes[at] != b'=' {
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        let quote = bytes[at];
        let value = if matches!(quote, b'\'' | b'"') {
            at += 1;
            let start = at;
            while at < bytes.len() && bytes[at] != quote {
                at += 1;
            }
            let value = &text[start..at];
            at = (at + 1).min(bytes.len());
            value
        } else {
            let start = at;
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            &text[start..at]
        };
        out.insert(
            key.to_string(),
            value
                .replace("&amp;", "&")
                .replace("&quot;", "\"")
                .replace("&lt;", "<")
                .replace("&gt;", ">"),
        );
    }
    out
}

fn matching_tag<'a>(
    input: &'a str,
    content_start: usize,
    name: &str,
    self_closing: bool,
) -> (&'a str, &'a str) {
    if self_closing {
        return ("", &input[content_start..]);
    }
    let close = format!("</{name}>");
    let open = format!("<{name}");
    let mut depth = 1usize;
    let mut cursor = content_start;
    while let Some(relative_close) = input[cursor..].find(&close) {
        let close_at = cursor + relative_close;
        let mut open_at = input[cursor..close_at].find(&open).map(|at| cursor + at);
        while let Some(at) = open_at {
            let valid = input[at + open.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '>' | '/'));
            if valid {
                break;
            }
            open_at = input[at + open.len()..close_at]
                .find(&open)
                .map(|next| at + open.len() + next);
        }
        if let Some(at) = open_at {
            depth += 1;
            cursor = at + open.len();
            continue;
        }
        depth -= 1;
        if depth == 0 {
            return (
                &input[content_start..close_at],
                &input[close_at + close.len()..],
            );
        }
        cursor = close_at + close.len();
    }
    ("", &input[content_start..])
}

fn fenced_code_end(input: &str) -> Option<usize> {
    let marker = input.chars().next()?;
    let count = input.chars().take_while(|c| *c == marker).count();
    let first_line = input.find('\n').unwrap_or(input.len());
    let mut at = first_line;
    for line in input[first_line..].split_inclusive('\n') {
        at += line.len();
        let closing = line.trim();
        if closing.chars().all(|c| c == marker) && closing.chars().count() >= count {
            return Some(at);
        }
    }
    None
}

fn markdown_link(input: &str, image: bool) -> Option<(&str, &str, &str)> {
    let prefix = if image { "![" } else { "[" };
    if !input.starts_with(prefix) {
        return None;
    }
    let middle = input.find("](")?;
    let end = input[middle + 2..].find(')').map(|end| middle + 2 + end)?;
    Some((
        &input[prefix.len()..middle],
        &input[middle + 2..end],
        &input[end + 1..],
    ))
}

fn plain_title(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find('>').map(|end| start + end + 1) {
            rest = &rest[end..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out.replace("**", "")
        .replace("~~", "")
        .replace(['*', '\\'], "")
}

struct MarkdownConverter<'a> {
    client: &'a NotionClient,
    paths: &'a HashMap<String, String>,
    titles: &'a HashMap<String, String>,
    page_path: &'a str,
    previous: Option<&'a CursorItem>,
    reuse_assets: bool,
    files: Vec<FileWrite>,
    moves: Vec<FileMove>,
    links: BTreeSet<String>,
    asset_names: HashSet<String>,
}

impl<'a> MarkdownConverter<'a> {
    fn link(&mut self, url: &str, title: &str, database: bool) -> String {
        if let Some((id, path)) = url_id(url).and_then(|id| {
            self.paths
                .get_key_value(&id)
                .map(|(id, path)| (id.clone(), path.clone()))
        }) {
            let title = self
                .titles
                .get(&id)
                .filter(|current| plain_title(title) != plain_title(current))
                .map(String::as_str)
                .unwrap_or(title);
            let title = markdown_text(title);
            self.links.insert(id);
            let target = if database && !path.ends_with(".csv") {
                format!("{}.csv", without_extension(&path))
            } else {
                path
            };
            return format!("[{title}]({})", relative_link(self.page_path, &target));
        }
        let title = markdown_text(title);
        if url.starts_with("https://") || url.starts_with("http://") {
            format!("[{title}]({url})")
        } else {
            title
        }
    }

    async fn attachment(
        &mut self,
        source: &str,
        caption: &str,
        image: bool,
    ) -> Result<String, ConnectError> {
        let fallback = if image { "image" } else { "attachment" };
        let name = source
            .split('?')
            .next()
            .and_then(|url| url.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or(fallback);
        let name = std::path::Path::new(&name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(fallback);
        let name = safe_stem(name);
        let extension = PathExtension::of(source);
        let mut candidate = format!("{name}{extension}");
        let mut number = 2;
        while !self.asset_names.insert(candidate.clone()) {
            candidate = format!("{name} {number}{extension}");
            number += 1;
        }
        let folder = format!("{}.assets", without_extension(self.page_path));
        let path = format!("{folder}/{candidate}");
        let old_path = self
            .previous
            .map(|previous| format!("{}.assets/{candidate}", without_extension(&previous.path)));
        if let Some(old_path) = old_path.filter(|old| {
            self.reuse_assets
                && self
                    .previous
                    .is_some_and(|previous| previous.files.contains(old))
        }) {
            if old_path != path {
                self.moves.push(FileMove {
                    from: old_path,
                    to: path.clone(),
                });
            }
        } else {
            let bytes = self.client.download(source).await?;
            self.files.push(FileWrite {
                path: path.clone(),
                bytes,
            });
        }
        let label = markdown_text(if caption.is_empty() {
            &candidate
        } else {
            caption
        });
        let link = relative_link(self.page_path, &path);
        Ok(if image {
            format!("![{label}]({link})")
        } else {
            format!("[{label}]({link})")
        })
    }

    fn convert_list_item<'b>(
        &'b mut self,
        inner: &'b str,
        prefix: &'b str,
    ) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let (title, body) = inner.split_once("\n\n").unwrap_or((inner, ""));
            let mut out = format!("{prefix}{}", self.convert(title.trim()).await?);
            let body = self.convert(body.trim()).await?;
            if !body.is_empty() {
                out.push('\n');
                for line in body.lines() {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
            Ok(out)
        })
    }

    fn convert_list<'b>(
        &'b mut self,
        input: &'b str,
        ordered: bool,
    ) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let mut out = String::new();
            let mut rest = input;
            let mut index = 1usize;
            while let Some(start) = rest.find("<li") {
                let item = &rest[start..];
                let Some(end) = item.find('>') else {
                    break;
                };
                let (inner, after) = matching_tag(item, end + 1, "li", false);
                let prefix = if ordered {
                    format!("{index}. ")
                } else {
                    "- ".to_string()
                };
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&self.convert_list_item(inner, &prefix).await?);
                index += 1;
                rest = after;
            }
            Ok(out)
        })
    }

    fn convert<'b>(&'b mut self, input: &'b str) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let mut out = String::new();
            let mut rest = input;
            while !rest.is_empty() {
                let Some((start, _)) = rest
                    .char_indices()
                    .find(|(_, c)| matches!(c, '<' | '`' | '[' | '!'))
                else {
                    out.push_str(rest);
                    break;
                };
                out.push_str(&rest[..start]);
                rest = &rest[start..];
                if rest.starts_with('`') {
                    let ticks = rest.chars().take_while(|c| *c == '`').count();
                    if ticks >= 3 {
                        let end = fenced_code_end(rest).unwrap_or(rest.len());
                        out.push_str(&rest[..end]);
                        rest = &rest[end..];
                        continue;
                    }
                    let marker = "`".repeat(ticks);
                    if let Some(end) = rest[ticks..].find(&marker) {
                        let end = ticks + end + ticks;
                        out.push_str(&rest[..end]);
                        rest = &rest[end..];
                    } else {
                        out.push_str(&marker);
                        rest = &rest[ticks..];
                    }
                    continue;
                }
                if rest.starts_with("![") {
                    if let Some((caption, source, after)) = markdown_link(rest, true) {
                        if source.starts_with("https://") {
                            out.push_str(&self.attachment(source, caption, true).await?);
                        } else {
                            out.push_str(&rest[..rest.len() - after.len()]);
                        }
                        rest = after;
                        continue;
                    }
                }
                if rest.starts_with("[^") {
                    if let Some(end) = rest.find(']') {
                        let url = &rest[2..end];
                        if url.starts_with("https://") || url.starts_with("http://") {
                            out.push_str(&self.link(url, url, false));
                            rest = &rest[end + 1..];
                            continue;
                        }
                    }
                }
                if rest.starts_with('[') {
                    if let Some((title, url, after)) = markdown_link(rest, false) {
                        out.push_str(&self.link(url, title, false));
                        rest = after;
                        continue;
                    }
                }
                if !rest.starts_with('<') {
                    let c = rest.chars().next().unwrap_or('!');
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                    continue;
                }
                let Some(end) = rest.find('>') else {
                    out.push_str(rest);
                    break;
                };
                let tag = &rest[..=end];
                if tag.starts_with("</") {
                    out.push_str(tag);
                    rest = &rest[end + 1..];
                    continue;
                }
                let (name, attribute_text, self_closing) = tag_parts(tag);
                let lower = name.to_ascii_lowercase();
                let known = matches!(
                    lower.as_str(),
                    "page"
                        | "database"
                        | "image"
                        | "file"
                        | "pdf"
                        | "audio"
                        | "video"
                        | "bookmark"
                        | "embed"
                        | "link-preview"
                        | "mention"
                        | "toggle"
                        | "callout"
                        | "columns"
                        | "column"
                        | "tabs"
                        | "tab"
                        | "equation"
                        | "date"
                        | "table-of-contents"
                        | "unknown"
                        | "custom-block"
                        | "folder"
                        | "external_object_instance"
                        | "p"
                        | "br"
                        | "b"
                        | "i"
                        | "s"
                        | "u"
                        | "span"
                        | "quote"
                        | "todo"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "ul"
                        | "ol"
                        | "li"
                        | "synced-block"
                        | "synced-block-reference"
                        | "meeting-notes"
                        | "meeting-notes-section-notes"
                        | "meeting-notes-section-summary"
                        | "meeting-notes-section-transcript"
                        | "mail"
                        | "table"
                        | "colgroup"
                        | "col"
                        | "tr"
                        | "th"
                        | "td"
                );
                if !known {
                    out.push_str(tag);
                    rest = &rest[end + 1..];
                    continue;
                }
                let attrs = attributes(attribute_text);
                let (inner, after) = matching_tag(rest, end + 1, name, self_closing);
                match lower.as_str() {
                    "page" | "database" | "folder" => {
                        let title = self.convert(inner.trim()).await?;
                        out.push_str(&self.link(
                            attrs.get("url").map(String::as_str).unwrap_or_default(),
                            &title,
                            lower == "database",
                        ));
                    }
                    "mention" => {
                        let title = if inner.trim().is_empty() {
                            attrs.get("url").cloned().unwrap_or_default()
                        } else {
                            self.convert(inner.trim()).await?
                        };
                        out.push_str(&self.link(
                            attrs.get("url").map(String::as_str).unwrap_or_default(),
                            &title,
                            attrs.get("type").is_some_and(|kind| kind == "database"),
                        ));
                    }
                    "image" | "file" | "pdf" | "audio" | "video" => {
                        let source = attrs.get("source").map(String::as_str).unwrap_or_default();
                        if source.starts_with("https://") {
                            out.push_str(
                                &self
                                    .attachment(source, inner.trim(), lower == "image")
                                    .await?,
                            );
                        } else {
                            out.push_str(&markdown_text(inner.trim()));
                        }
                    }
                    "bookmark" | "embed" | "link-preview" => {
                        let url = attrs
                            .get("url")
                            .or_else(|| attrs.get("source"))
                            .map(String::as_str)
                            .unwrap_or_default();
                        let title = if inner.is_empty() {
                            url.to_string()
                        } else {
                            self.convert(inner.trim()).await?
                        };
                        out.push_str(&self.link(url, &title, false));
                    }
                    "toggle" => {
                        let (summary, body) = inner.split_once("\n\n").unwrap_or((inner, ""));
                        out.push_str("<details><summary>");
                        out.push_str(&self.convert(summary.trim()).await?);
                        out.push_str("</summary>\n\n");
                        out.push_str(&self.convert(body).await?);
                        out.push_str("\n\n</details>");
                    }
                    "callout" => {
                        out.push_str("> [!note]");
                        let body = self.convert(inner.trim()).await?;
                        for line in body.lines() {
                            out.push_str("\n> ");
                            out.push_str(line);
                        }
                    }
                    "columns"
                    | "column"
                    | "tabs"
                    | "tab"
                    | "synced-block"
                    | "synced-block-reference"
                    | "meeting-notes"
                    | "meeting-notes-section-notes"
                    | "meeting-notes-section-summary"
                    | "meeting-notes-section-transcript"
                    | "mail" => out.push_str(&self.convert(inner).await?),
                    "equation" => out.push_str(&format!("$$\n{}\n$$", inner.trim())),
                    "date" => {
                        let start = attrs.get("start").map(String::as_str).unwrap_or_default();
                        out.push_str(start);
                        if let Some(time) = attrs.get("start-time") {
                            out.push_str(&format!(" {time}"));
                        }
                        if let Some(end) = attrs.get("end") {
                            out.push_str(&format!(" → {end}"));
                            if let Some(time) = attrs.get("end-time") {
                                out.push_str(&format!(" {time}"));
                            }
                        }
                        if let Some(zone) = attrs.get("time-zone") {
                            out.push_str(&format!(" ({zone})"));
                        }
                    }
                    "quote" => {
                        let body = self.convert(inner.trim()).await?;
                        for line in body.lines() {
                            out.push_str("> ");
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                    "todo" => {
                        let prefix = if attrs.get("checked").is_some_and(|v| v == "true") {
                            "- [x] "
                        } else {
                            "- [ ] "
                        };
                        out.push_str(&self.convert_list_item(inner, prefix).await?);
                    }
                    "h1" | "h2" | "h3" | "h4" => {
                        out.push_str(&"#".repeat(lower[1..].parse().unwrap_or(1)));
                        out.push(' ');
                        out.push_str(&self.convert(inner.trim()).await?);
                    }
                    "li" => out.push_str(&self.convert_list_item(inner, "- ").await?),
                    "ul" | "ol" => out.push_str(&self.convert_list(inner, lower == "ol").await?),
                    "table" => {
                        for (index, row) in html_table_rows(inner).into_iter().enumerate() {
                            let mut cells = Vec::new();
                            for cell in row {
                                let cell = cell.replace("<br />", " ").replace("<br/>", " ");
                                cells.push(
                                    self.convert(cell.trim())
                                        .await?
                                        .replace('|', "\\|")
                                        .replace('\n', " "),
                                );
                            }
                            out.push_str(&format!("| {} |\n", cells.join(" | ")));
                            if index == 0 {
                                out.push_str(&format!(
                                    "| {} |\n",
                                    vec!["---"; cells.len()].join(" | ")
                                ));
                            }
                        }
                    }
                    "tr" | "th" | "td" => out.push_str(&self.convert(inner).await?),
                    "colgroup" | "col" => {}
                    "b" => out.push_str(&format!("**{}**", self.convert(inner).await?)),
                    "i" => out.push_str(&format!("*{}*", self.convert(inner).await?)),
                    "s" => out.push_str(&format!("~~{}~~", self.convert(inner).await?)),
                    "u" | "span" => out.push_str(&self.convert(inner).await?),
                    "br" => out.push_str("\\\n"),
                    "p" => {
                        if self_closing {
                            out.push('\n');
                        } else {
                            out.push_str(&self.convert(inner).await?);
                        }
                    }
                    "external_object_instance" => out.push_str(&markdown_text(inner.trim())),
                    "table-of-contents" | "unknown" | "custom-block" => {}
                    _ => {}
                }
                rest = after;
            }
            Ok(out)
        })
    }
}

struct PathExtension;
impl PathExtension {
    fn of(url: &str) -> String {
        let path = url.split('?').next().unwrap_or_default();
        std::path::Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| !extension.is_empty() && extension.len() <= 12)
            .map(|extension| format!(".{extension}"))
            .unwrap_or_default()
    }
}

fn html_table_rows(table: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut rest = table;
    while let Some(start) = rest.find("<tr") {
        let Some(end) = rest[start..].find("</tr>").map(|end| start + end) else {
            break;
        };
        let row = &rest[start..end];
        let mut cells = Vec::new();
        let mut cell_rest = row;
        while let Some(cell_start) = cell_rest.find(['<']) {
            let cell = &cell_rest[cell_start..];
            if !(cell.starts_with("<th") || cell.starts_with("<td")) {
                cell_rest = &cell[1..];
                continue;
            }
            let Some(open_end) = cell.find('>') else {
                break;
            };
            let name = if cell.starts_with("<th") { "th" } else { "td" };
            let close = format!("</{name}>");
            let Some(cell_end) = cell[open_end + 1..]
                .find(&close)
                .map(|at| open_end + 1 + at)
            else {
                break;
            };
            let text = cell[open_end + 1..cell_end].to_string();
            cells.push(text.trim().to_string());
            cell_rest = &cell[cell_end + close.len()..];
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &rest[end + 5..];
    }
    rows
}

fn property_value(property: &Value) -> Value {
    let Some(kind) = property.get("type").and_then(Value::as_str) else {
        return Value::Null;
    };
    let value = property.get(kind).unwrap_or(&Value::Null);
    match kind {
        "title" | "rich_text" => json!(plain_text(value)),
        "number" => value.clone(),
        "select" | "status" => value.get("name").cloned().unwrap_or(Value::Null),
        "multi_select" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option.get("name").cloned())
            .collect::<Vec<_>>()),
        "checkbox" => value.clone(),
        "date" => json!(value.get("start").and_then(Value::as_str).map(|start| value
            .get("end")
            .and_then(Value::as_str)
            .map(|end| format!("{start}/{end}"))
            .unwrap_or_else(|| start.to_string()))),
        "people" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|person| person.get("name").cloned())
            .collect::<Vec<_>>()),
        "files" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .map(|file| file.get("name").cloned().unwrap_or(Value::Null))
            .collect::<Vec<_>>()),
        "relation" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|page| page.get("id").and_then(Value::as_str))
            .collect::<Vec<_>>()),
        "formula" => property_value(value),
        "rollup" => {
            if value.get("type").and_then(Value::as_str) == Some("array") {
                json!(value
                    .get("array")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(property_value)
                    .collect::<Vec<_>>())
            } else {
                property_value(value)
            }
        }
        "unique_id" => json!(format!(
            "{}{}",
            value
                .get("prefix")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            value
                .get("number")
                .and_then(Value::as_i64)
                .unwrap_or_default()
        )),
        "created_by" | "last_edited_by" => value
            .get("name")
            .or_else(|| value.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
        _ => value
            .as_str()
            .map(|text| json!(text))
            .unwrap_or_else(|| value.clone()),
    }
}

fn csv_cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(csv_cell).collect::<Vec<_>>().join("; "),
        _ => value.to_string(),
    }
}

fn csv_escape(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// YAML front matter and CSV rows use the same property values. JSON strings
/// and arrays are valid YAML flow values, so no second serializer is needed.
fn row_properties(raw: &Value) -> BTreeMap<String, Value> {
    raw.get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, property)| (name.clone(), property_value(property)))
        .collect()
}

fn front_matter(properties: &BTreeMap<String, Value>) -> String {
    let mut out = String::from("---\n");
    for (name, value) in properties {
        out.push_str(&serde_json::to_string(name).unwrap_or_else(|_| "\"property\"".into()));
        out.push_str(": ");
        out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".into()));
        out.push('\n');
    }
    out.push_str("---\n\n");
    out
}

fn database_csv(properties: &BTreeMap<String, Value>, rows: &[&Item]) -> String {
    let mut names = BTreeSet::new();
    for name in properties.keys() {
        names.insert(name.clone());
    }
    for row in rows {
        for name in row_properties(&row.raw).keys() {
            names.insert(name.clone());
        }
    }
    let names: Vec<String> = names.into_iter().collect();
    let mut out = names
        .iter()
        .map(|name| csv_escape(name))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for row in rows {
        let values = row_properties(&row.raw);
        out.push_str(
            &names
                .iter()
                .map(|name| csv_escape(&csv_cell(values.get(name).unwrap_or(&Value::Null))))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    out
}

struct DatabaseExport {
    source_id: String,
    path: String,
    properties: BTreeMap<String, Value>,
    rows: Vec<Item>,
}

fn parent_item<'a>(item: &Item, by_id: &'a HashMap<String, Item>) -> Option<&'a Item> {
    item.parent.as_ref().and_then(|parent| {
        by_id.get(parent).or_else(|| {
            by_id.values().find(|candidate| {
                candidate.root.kind == NotionRootKind::Database
                    && data_sources(&candidate.raw)
                        .iter()
                        .any(|source| &source.id == parent)
            })
        })
    })
}

fn source_paths(container: &str, sources: &[DataSource]) -> Vec<(String, String)> {
    let mut numbers: HashMap<String, u32> = HashMap::new();
    sources
        .iter()
        .map(|source| {
            let stem = safe_stem(&source.title);
            let number = numbers.entry(stem.to_ascii_lowercase()).or_insert(0);
            *number += 1;
            let suffix = if *number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            (source.id.clone(), format!("{container}/{stem}{suffix}.csv"))
        })
        .collect()
}

fn export_path(database: &Item, primary_path: &str, source_id: &str) -> String {
    let sources = data_sources(&database.raw);
    if sources.len() <= 1 {
        return primary_path.to_string();
    }
    let container = parent_path(primary_path);
    source_paths(container, &sources)
        .into_iter()
        .find(|(id, _)| id == source_id)
        .map(|(_, path)| path)
        .unwrap_or_else(|| primary_path.to_string())
}

struct PathAllocator<'a> {
    by_id: &'a HashMap<String, Item>,
    selected: &'a HashSet<String>,
    ancestors: &'a HashMap<String, Vec<Item>>,
    previous: &'a Cursor,
    paths: HashMap<String, String>,
    numbers: HashMap<String, u32>,
    folders: BTreeMap<String, CursorFolder>,
    used: HashSet<String>,
    assigning: HashSet<String>,
}

impl PathAllocator<'_> {
    fn assign_folder(&mut self, item: &Item, base: String) -> String {
        if let Some(existing) = self.folders.get(&item.root.id) {
            return format!("{}/", existing.path);
        }
        let previous = self.previous.folders.get(&item.root.id);
        let mut number = previous
            .filter(|old| old.title == item.title)
            .and_then(|old| old.number)
            .unwrap_or(1);
        let stem = safe_stem(&item.title);
        let path = loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            let candidate = format!("{base}{stem}{suffix}");
            let folder = format!("{candidate}/").to_ascii_lowercase();
            if !self.used.contains(&candidate.to_ascii_lowercase())
                && !self.used.iter().any(|path| path.starts_with(&folder))
            {
                break candidate;
            }
            number += 1;
        };
        self.used.insert(path.to_ascii_lowercase());
        self.folders.insert(
            item.root.id.clone(),
            CursorFolder {
                path: path.clone(),
                title: item.title.clone(),
                number: Some(number),
            },
        );
        format!("{path}/")
    }

    fn assign(&mut self, id: &str) {
        if self.paths.contains_key(id) || !self.assigning.insert(id.to_string()) {
            return;
        }
        let Some(item) = self.by_id.get(id).cloned() else {
            return;
        };
        let parent = parent_item(&item, self.by_id).cloned();
        let base = parent
            .filter(|parent| self.selected.contains(&parent.root.id))
            .and_then(|parent| {
                self.assign(&parent.root.id);
                let primary = self.paths.get(&parent.root.id)?.clone();
                if parent.root.kind == NotionRootKind::Database
                    && data_sources(&parent.raw).len() > 1
                {
                    let container = parent_path(&primary);
                    let source_id = item.parent.as_deref().unwrap_or_default();
                    source_paths(container, &data_sources(&parent.raw))
                        .into_iter()
                        .find(|(id, _)| id == source_id)
                        .map(|(_, path)| format!("{}/", without_extension(&path)))
                        .or_else(|| {
                            source_paths(container, &data_sources(&parent.raw))
                                .first()
                                .map(|(_, path)| format!("{}/", without_extension(path)))
                        })
                } else {
                    Some(format!("{}/", without_extension(&primary)))
                }
            })
            .unwrap_or_else(|| {
                let mut base = String::new();
                for ancestor in self.ancestors.get(id).into_iter().flatten() {
                    if self.selected.contains(&ancestor.root.id) {
                        self.assign(&ancestor.root.id);
                        base = self
                            .paths
                            .get(&ancestor.root.id)
                            .map(|path| format!("{}/", without_extension(path)))
                            .unwrap_or_default();
                    } else {
                        base = self.assign_folder(ancestor, base);
                    }
                }
                base
            });
        let stem = safe_stem(&item.title);
        let extension = match item.root.kind {
            NotionRootKind::Page => ".md",
            NotionRootKind::Database => ".csv",
        };
        let mut number = self
            .previous
            .items
            .get(id)
            .map(CursorItem::preferred_number)
            .unwrap_or(1);
        let nominal = loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            let candidate = format!("{base}{stem}{suffix}{extension}");
            let folder = format!("{base}{stem}{suffix}/").to_ascii_lowercase();
            let collision = self
                .used
                .contains(&without_extension(&candidate).to_ascii_lowercase())
                || self.used.iter().any(|path| path.starts_with(&folder));
            if !collision {
                break candidate;
            }
            number += 1;
        };
        self.used
            .insert(without_extension(&nominal).to_ascii_lowercase());
        let path =
            if item.root.kind == NotionRootKind::Database && data_sources(&item.raw).len() > 1 {
                let container = without_extension(&nominal);
                let paths = source_paths(container, &data_sources(&item.raw));
                for (_, path) in &paths {
                    self.used
                        .insert(without_extension(path).to_ascii_lowercase());
                }
                paths
                    .first()
                    .map(|(_, path)| path.clone())
                    .unwrap_or(nominal)
            } else {
                nominal
            };
        self.numbers.insert(id.to_string(), number);
        self.assigning.remove(id);
        self.paths.insert(id.to_string(), path);
    }
}

fn allocate_paths(
    by_id: &HashMap<String, Item>,
    selected: &HashSet<String>,
    ancestors: &HashMap<String, Vec<Item>>,
    previous: &Cursor,
) -> (
    HashMap<String, String>,
    HashMap<String, u32>,
    BTreeMap<String, CursorFolder>,
) {
    let mut allocator = PathAllocator {
        by_id,
        selected,
        ancestors,
        previous,
        paths: HashMap::new(),
        numbers: HashMap::new(),
        folders: BTreeMap::new(),
        used: HashSet::new(),
        assigning: HashSet::new(),
    };
    let mut ids: Vec<&String> = selected.iter().collect();
    ids.sort_by_key(|id| {
        (
            !previous.items.contains_key(*id),
            previous
                .items
                .get(*id)
                .map(CursorItem::preferred_number)
                .unwrap_or(1),
            (*id).clone(),
        )
    });
    for id in ids {
        allocator.assign(id);
    }
    (allocator.paths, allocator.numbers, allocator.folders)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiscoveryKind {
    Page,
    Database,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChildReference {
    id: String,
    kind: DiscoveryKind,
}

struct DiscoveryTask {
    id: String,
    kind: DiscoveryKind,
    parent: Option<String>,
    item: Option<Item>,
}

#[derive(Default)]
struct Discovery {
    by_id: HashMap<String, Item>,
    bodies: HashMap<String, String>,
    exports: HashMap<String, Vec<DatabaseExport>>,
    ancestors: HashMap<String, Vec<Item>>,
}

fn without_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
        let marker = "`".repeat(ticks);
        let after = &rest[start + ticks..];
        if let Some(end) = after.find(&marker) {
            rest = &after[end + ticks..];
        } else {
            out.push_str(&rest[start..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn child_references(markdown: &str) -> Vec<ChildReference> {
    let mut references = Vec::new();
    let mut fence = None;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let fence_marker = marker.filter(|marker| trimmed.chars().take(3).all(|c| c == *marker));
        if let Some(active) = fence {
            if fence_marker == Some(active) {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = fence_marker {
            fence = Some(marker);
            continue;
        }
        let line = without_inline_code(line);
        let mut rest = line.as_str();
        while let Some(start) = rest.find('<') {
            let Some(end) = rest[start..].find('>').map(|end| start + end + 1) else {
                break;
            };
            let tag = &rest[start..end];
            rest = &rest[end..];
            if tag.starts_with("</") {
                continue;
            }
            let (name, attribute_text, _) = tag_parts(tag);
            let kind = match name {
                "page" => DiscoveryKind::Page,
                "database" => DiscoveryKind::Database,
                "folder" => DiscoveryKind::Folder,
                _ => continue,
            };
            let attrs = attributes(attribute_text);
            if let Some(id) = attrs.get("url").and_then(|url| url_id(url)) {
                references.push(ChildReference { id, kind });
            }
        }
    }
    references
}

async fn child_blocks(
    client: &NotionClient,
    id: &str,
) -> Result<(Vec<ChildReference>, bool), ConnectError> {
    let mut cursor: Option<String> = None;
    let mut references = Vec::new();
    let mut needs_markdown = false;
    loop {
        let mut path = format!("/blocks/{id}/children?page_size=100");
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&start_cursor={cursor}"));
        }
        let page = client.get(&path).await?;
        for raw in page
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = raw.get("type").and_then(Value::as_str);
            if kind == Some("unsupported")
                && raw.get("has_children").and_then(Value::as_bool) == Some(true)
            {
                needs_markdown = true;
            }
            let kind = match kind {
                Some("child_page") => DiscoveryKind::Page,
                Some("child_database") => DiscoveryKind::Database,
                Some("folder") => DiscoveryKind::Folder,
                _ => continue,
            };
            if let Some(id) = raw.get("id").and_then(Value::as_str).map(normalize_id) {
                references.push(ChildReference { id, kind });
            }
        }
        cursor = page
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if page.get("has_more").and_then(Value::as_bool) != Some(true) || cursor.is_none() {
            break;
        }
    }
    Ok((references, needs_markdown))
}

async fn readable_ancestors(client: &NotionClient, item: &Item) -> Result<Vec<Item>, ConnectError> {
    let mut ancestors = Vec::new();
    let mut parent = item.parent.clone();
    let mut seen = HashSet::from([item.root.id.clone()]);
    'ancestors: while let Some(id) = parent {
        if !seen.insert(id.clone()) {
            break;
        }
        let mut found = None;
        for endpoint in [
            format!("/pages/{id}"),
            format!("/databases/{id}"),
            format!("/data_sources/{id}"),
            format!("/blocks/{id}"),
        ] {
            match client.get(&endpoint).await {
                Ok(raw) => {
                    if raw.get("object").and_then(Value::as_str) == Some("block") {
                        parent = parent_id(&raw);
                        continue 'ancestors;
                    }
                    found = item_from_raw(client, &raw).await?;
                    if found.is_some() {
                        break;
                    }
                }
                Err(error) if is_not_found(&error) => {}
                Err(error) => return Err(error),
            }
        }
        let Some(ancestor) = found else { break };
        parent = ancestor.parent.clone();
        ancestors.push(ancestor);
    }
    ancestors.reverse();
    Ok(ancestors)
}

impl NotionSource {
    async fn discover(
        &self,
        previous: &Cursor,
        progress: Progress<'_>,
    ) -> Result<Discovery, ConnectError> {
        let metadata = inventory(&self.client)
            .await?
            .into_iter()
            .map(|item| (item.root.id.clone(), item))
            .collect::<HashMap<_, _>>();
        let mut pending = VecDeque::new();
        let mut discovery = Discovery::default();
        let mut discovered = 0u64;
        for root in &self.roots {
            let id = normalize_id(&root.id);
            let endpoint = match root.kind {
                NotionRootKind::Page => format!("/pages/{id}"),
                NotionRootKind::Database => format!("/databases/{id}"),
            };
            let raw = match self.client.get(&endpoint).await {
                Ok(raw) => raw,
                Err(error) if is_not_found(&error) => continue,
                Err(error) => return Err(error),
            };
            let kind = match root.kind {
                NotionRootKind::Page => DiscoveryKind::Page,
                NotionRootKind::Database => DiscoveryKind::Database,
            };
            let item = item_from_raw(&self.client, &raw).await?;
            if let Some(item) = &item {
                discovery
                    .ancestors
                    .insert(id.clone(), readable_ancestors(&self.client, item).await?);
            }
            discovered += 1;
            report_progress(
                progress,
                FileProgress {
                    discovered,
                    total: Some(discovered),
                    stage: "discovering".into(),
                    current: item
                        .as_ref()
                        .map(|item| item.title.clone())
                        .or_else(|| root.title.clone()),
                    ..Default::default()
                },
            );
            pending.push_back(DiscoveryTask {
                id,
                kind,
                parent: None,
                item,
            });
        }

        let mut folders = HashSet::new();
        while let Some(task) = pending.pop_front() {
            if task.kind == DiscoveryKind::Folder {
                if !folders.insert(task.id.clone()) {
                    continue;
                }
                let markdown = match self.markdown(&task.id).await {
                    Ok(markdown) => markdown,
                    Err(error) if is_not_found(&error) => continue,
                    Err(error) => return Err(error),
                };
                for child in child_references(&markdown) {
                    discovered += 1;
                    report_progress(
                        progress,
                        FileProgress {
                            discovered,
                            total: Some(discovered),
                            stage: "discovering".into(),
                            current: Some(task.id.clone()),
                            ..Default::default()
                        },
                    );
                    pending.push_back(DiscoveryTask {
                        id: child.id,
                        kind: child.kind,
                        parent: task.parent.clone(),
                        item: None,
                    });
                }
                continue;
            }
            if discovery.by_id.contains_key(&task.id) {
                continue;
            }
            let expected = match task.kind {
                DiscoveryKind::Page => NotionRootKind::Page,
                DiscoveryKind::Database => NotionRootKind::Database,
                DiscoveryKind::Folder => unreachable!(),
            };
            let item = match task.item {
                Some(item) => Some(item),
                None => {
                    let endpoint = match expected {
                        NotionRootKind::Page => format!("/pages/{}", task.id),
                        NotionRootKind::Database => format!("/databases/{}", task.id),
                    };
                    match self.client.get(&endpoint).await {
                        Ok(raw) => item_from_raw(&self.client, &raw).await?,
                        Err(error) if is_not_found(&error) => None,
                        Err(error) => return Err(error),
                    }
                }
            };
            let Some(mut item) = item else {
                continue;
            };
            if item.edited.is_empty() {
                if let Some(hint) = metadata.get(&task.id) {
                    item.edited = hint.edited.clone();
                }
            }
            if item.root.kind != expected {
                continue;
            }
            item.parent = task.parent;
            let id = item.root.id.clone();
            discovery.by_id.insert(id.clone(), item.clone());
            match expected {
                NotionRootKind::Page => {
                    let (mut references, mut needs_markdown) =
                        match child_blocks(&self.client, &id).await {
                            Ok(references) => references,
                            Err(error) if is_not_found(&error) => {
                                discovery.by_id.remove(&id);
                                continue;
                            }
                            Err(error) => return Err(error),
                        };
                    let old = previous.items.get(&id);
                    let cached_children = old
                        .and_then(|old| old.markdown.as_deref())
                        .map(child_references);
                    needs_markdown |= cached_children.as_ref().is_some_and(|children| {
                        children
                            .iter()
                            .any(|child| child.kind == DiscoveryKind::Folder)
                    });
                    let structure_changed =
                        needs_markdown || cached_children.as_ref() != Some(&references);
                    let cached = old
                        .filter(|old| old.edited == item.edited && !structure_changed)
                        .and_then(|old| old.markdown.clone());
                    let markdown = match cached {
                        Some(markdown) => markdown,
                        None => match self.markdown(&id).await {
                            Ok(markdown) => markdown,
                            Err(error) if is_not_found(&error) => {
                                discovery.by_id.remove(&id);
                                continue;
                            }
                            Err(error) => return Err(error),
                        },
                    };
                    for child in child_references(&markdown)
                        .into_iter()
                        .filter(|child| child.kind == DiscoveryKind::Folder)
                    {
                        if !references.contains(&child) {
                            references.push(child);
                        }
                    }
                    for child in references {
                        discovered += 1;
                        report_progress(
                            progress,
                            FileProgress {
                                discovered,
                                total: Some(discovered),
                                stage: "discovering".into(),
                                current: Some(item.title.clone()),
                                ..Default::default()
                            },
                        );
                        pending.push_back(DiscoveryTask {
                            id: child.id,
                            kind: child.kind,
                            parent: Some(id.clone()),
                            item: None,
                        });
                    }
                    discovery.bodies.insert(id, markdown);
                }
                NotionRootKind::Database => {
                    for source in data_sources(&item.raw) {
                        let schema = self
                            .client
                            .get(&format!("/data_sources/{}", source.id))
                            .await?;
                        let properties = schema
                            .get("properties")
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        let properties = properties
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(name, value)| (name.clone(), value.clone()))
                            .collect();
                        let mut rows = Vec::new();
                        for raw in query_rows(&self.client, &source.id).await? {
                            if let Some(row) = item_from_raw(&self.client, &raw).await? {
                                discovered += 1;
                                report_progress(
                                    progress,
                                    FileProgress {
                                        discovered,
                                        total: Some(discovered),
                                        stage: "discovering".into(),
                                        current: Some(row.title.clone()),
                                        ..Default::default()
                                    },
                                );
                                pending.push_back(DiscoveryTask {
                                    id: row.root.id.clone(),
                                    kind: DiscoveryKind::Page,
                                    parent: Some(source.id.clone()),
                                    item: Some(row.clone()),
                                });
                                rows.push(row);
                            }
                        }
                        discovery
                            .exports
                            .entry(id.clone())
                            .or_default()
                            .push(DatabaseExport {
                                source_id: source.id,
                                path: String::new(),
                                properties,
                                rows,
                            });
                    }
                }
            }
        }
        for exports in discovery.exports.values_mut() {
            for export in exports {
                export
                    .rows
                    .retain(|row| discovery.by_id.contains_key(&row.root.id));
            }
        }
        Ok(discovery)
    }
}

#[async_trait]
impl FileConnector for NotionSource {
    fn kind(&self) -> &'static str {
        KIND
    }

    async fn pull_files(&self, cursor: Option<&str>) -> Result<FilePull, ConnectError> {
        self.pull_files_with_progress(cursor, &|_| {}).await
    }

    async fn pull_files_with_progress(
        &self,
        cursor: Option<&str>,
        progress: &(dyn Fn(FileProgress) + Send + Sync),
    ) -> Result<FilePull, ConnectError> {
        let progress = Some(progress);
        if self.roots.is_empty() {
            return Err(ConnectError::Config("choose Notion content to sync".into()));
        }
        let previous: Cursor = cursor
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| ConnectError::Format(format!("the Notion cursor is unreadable: {e}")))?
            .unwrap_or_default();
        let Discovery {
            by_id,
            bodies,
            mut exports,
            ancestors,
        } = self.discover(&previous, progress).await?;
        if by_id.is_empty() {
            return Err(ConnectError::Remote(
                "none of the selected Notion pages or databases can be read; nothing was deleted"
                    .into(),
            ));
        }
        confirm_missing(&self.client, &previous, &by_id).await?;
        let selected: HashSet<String> = by_id.keys().cloned().collect();
        let (paths, numbers, folders) = allocate_paths(&by_id, &selected, &ancestors, &previous);
        let path_changed: HashSet<String> = previous
            .items
            .iter()
            .filter(|(id, old)| paths.get(*id).is_some_and(|path| path != &old.path))
            .map(|(id, _)| id.clone())
            .collect();
        for (database_id, database_exports) in &mut exports {
            let database = &by_id[database_id];
            for export in database_exports {
                export.path = export_path(database, &paths[database_id], &export.source_id);
            }
        }

        let titles: HashMap<String, String> = by_id
            .iter()
            .map(|(id, item)| (id.clone(), item.title.clone()))
            .collect();
        let mut writes = Vec::new();
        let mut moves = Vec::new();
        let mut next = Cursor {
            folders,
            roots: self
                .roots
                .iter()
                .map(|root| {
                    let mut root = root.clone();
                    if let Some(item) = by_id.get(&normalize_id(&root.id)) {
                        root.title = Some(item.title.clone());
                    }
                    root
                })
                .collect(),
            pages: by_id
                .values()
                .filter(|item| item.root.kind == NotionRootKind::Page)
                .count() as u64,
            databases: by_id
                .values()
                .filter(|item| item.root.kind == NotionRootKind::Database)
                .count() as u64,
            ..Default::default()
        };
        let mut readable = 0usize;
        let mut ids: Vec<&String> = selected.iter().collect();
        ids.sort();
        for id in ids {
            let item = &by_id[id];
            report_progress(
                progress,
                FileProgress {
                    discovered: selected.len() as u64,
                    processed: readable as u64,
                    total: Some(selected.len() as u64),
                    stage: "processing".into(),
                    current: Some(item.title.clone()),
                },
            );
            let path = paths[id].clone();
            let old = previous.items.get(id);
            let unchanged = old.is_some_and(|old| old.edited == item.edited);
            let links_changed =
                old.is_some_and(|old| old.links.iter().any(|linked| path_changed.contains(linked)));
            let legacy_refresh = unchanged && old.is_some_and(|old| old.markdown.is_none());
            if unchanged
                && item.root.kind == NotionRootKind::Page
                && old.is_some_and(|old| old.path == path)
                && !links_changed
                && !legacy_refresh
            {
                let mut carried = old.cloned().unwrap_or_default();
                carried.number = numbers.get(id).copied();
                next.items.insert(id.clone(), carried);
                readable += 1;
                report_progress(
                    progress,
                    FileProgress {
                        discovered: selected.len() as u64,
                        processed: readable as u64,
                        total: Some(selected.len() as u64),
                        stage: "processing".into(),
                        current: Some(item.title.clone()),
                    },
                );
                continue;
            }
            match item.root.kind {
                NotionRootKind::Page => {
                    let reuse_assets = unchanged && old.is_some_and(|old| old.markdown.is_some());
                    let markdown = bodies.get(id).cloned().unwrap_or_default();
                    let mut converter = MarkdownConverter {
                        client: &self.client,
                        paths: &paths,
                        titles: &titles,
                        page_path: &path,
                        previous: if reuse_assets { old } else { None },
                        reuse_assets,
                        files: Vec::new(),
                        moves: Vec::new(),
                        links: BTreeSet::new(),
                        asset_names: HashSet::new(),
                    };
                    let body = converter.convert(&markdown).await?;
                    let properties = if parent_item(item, &by_id)
                        .is_some_and(|parent| parent.root.kind == NotionRootKind::Database)
                    {
                        row_properties(&item.raw)
                    } else {
                        Default::default()
                    };
                    let contents = if properties.is_empty() {
                        body
                    } else {
                        format!("{}{body}", front_matter(&properties))
                    };
                    if let Some(old) = old.filter(|old| old.path != path) {
                        moves.push(FileMove {
                            from: old.path.clone(),
                            to: path.clone(),
                        });
                    }
                    let moved_assets: Vec<String> = converter
                        .moves
                        .iter()
                        .map(|movement| movement.to.clone())
                        .collect();
                    moves.extend(converter.moves);
                    let mut files = vec![FileWrite {
                        path: path.clone(),
                        bytes: contents.into_bytes(),
                    }];
                    files.extend(converter.files);
                    writes.extend(files.iter().cloned());
                    next.items.insert(
                        id.clone(),
                        CursorItem {
                            path: path.clone(),
                            edited: item.edited.clone(),
                            files: files
                                .into_iter()
                                .map(|file| file.path)
                                .chain(moved_assets)
                                .collect(),
                            markdown: Some(markdown),
                            links: converter.links,
                            number: numbers.get(id).copied(),
                        },
                    );
                    readable += 1;
                }
                NotionRootKind::Database => {
                    let database_exports = exports.get(id).map(Vec::as_slice).unwrap_or_default();
                    let mut files = Vec::new();
                    for (index, export) in database_exports.iter().enumerate() {
                        files.push(export.path.clone());
                        if let Some(old_path) = old
                            .and_then(|old| old.files.get(index))
                            .filter(|old_path| *old_path != &export.path)
                        {
                            moves.push(FileMove {
                                from: old_path.clone(),
                                to: export.path.clone(),
                            });
                        }
                        let current_rows: HashSet<&str> =
                            export.rows.iter().map(|row| row.root.id.as_str()).collect();
                        let rows_changed = export.rows.iter().any(|row| {
                            previous.items.get(&row.root.id).is_none_or(|old| {
                                old.edited != row.edited || paths[&row.root.id] != old.path
                            })
                        }) || previous.items.iter().any(|(old_id, old)| {
                            old_id != id
                                && !current_rows.contains(old_id.as_str())
                                && parent_path(&old.path) == without_extension(&export.path)
                        });
                        let changed = old.is_none_or(|old| {
                            old.edited != item.edited
                                || old.path != path
                                || !old.files.contains(&export.path)
                        }) || rows_changed;
                        if changed {
                            let mut rows: Vec<&Item> = export.rows.iter().collect();
                            rows.sort_by(|a, b| a.root.id.cmp(&b.root.id));
                            writes.push(FileWrite {
                                path: export.path.clone(),
                                bytes: database_csv(&export.properties, &rows).into_bytes(),
                            });
                        }
                    }
                    next.items.insert(
                        id.clone(),
                        CursorItem {
                            path,
                            edited: item.edited.clone(),
                            files,
                            markdown: None,
                            links: BTreeSet::new(),
                            number: numbers.get(id).copied(),
                        },
                    );
                    readable += 1;
                }
            }
            report_progress(
                progress,
                FileProgress {
                    discovered: selected.len() as u64,
                    processed: readable as u64,
                    total: Some(selected.len() as u64),
                    stage: "processing".into(),
                    current: Some(item.title.clone()),
                },
            );
        }
        if readable == 0 {
            return Err(ConnectError::Remote(
                "Notion returned none of the selected content; nothing was deleted".into(),
            ));
        }
        let paths = next
            .items
            .values()
            .flat_map(|item| item.files.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(FilePull {
            writes,
            moves,
            paths,
            cursor: Some(
                serde_json::to_string(&next).map_err(|e| ConnectError::Format(e.to_string()))?,
            ),
            complete: true,
        })
    }
}

async fn query_rows(client: &NotionClient, source: &str) -> Result<Vec<Value>, ConnectError> {
    let mut cursor: Option<String> = None;
    let mut rows = Vec::new();
    loop {
        let mut body = json!({"page_size": 100, "result_type": "page"});
        if let Some(cursor) = &cursor {
            body["start_cursor"] = json!(cursor);
        }
        let page = client
            .post(&format!("/data_sources/{source}/query"), &body)
            .await?;
        if page
            .get("request_status")
            .and_then(|status| status.get("type"))
            .and_then(Value::as_str)
            == Some("incomplete")
        {
            return Err(ConnectError::Remote(
                "this Notion database has more than 10,000 rows; its query was incomplete".into(),
            ));
        }
        rows.extend(
            page.get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .cloned(),
        );
        cursor = page
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if page.get("has_more").and_then(Value::as_bool) != Some(true) || cursor.is_none() {
            break;
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_cannot_escape_or_name_special_files() {
        for title in [
            "../outside",
            "..\\..\\outside",
            "a/b\\c",
            "CON",
            "CON.txt",
            "NUL",
            "...",
            "\0\n",
        ] {
            let stem = safe_stem(title);
            assert!(!stem.contains(['/', '\\']));
            assert!(!stem.contains(".."));
            assert!(!stem.chars().any(char::is_control));
            assert!(matches!(
                safe_stem(title).as_str(),
                "_" | "_CON"
                    | "_CON.txt"
                    | "_NUL"
                    | "Untitled"
                    | "a b c"
                    | "outside"
                    | "outside outside"
            ));
        }
        assert_eq!(safe_stem("Notes / 2026"), "Notes 2026");
        assert_eq!(safe_stem("CON"), "_CON");
    }

    #[test]
    fn links_stay_relative_to_the_exported_page() {
        assert_eq!(relative_link("Root/Page.md", "Root/Child.md"), "Child.md");
        assert_eq!(
            relative_link("Root/Page.md", "Other/A file.md"),
            "../Other/A%20file.md"
        );
        assert_eq!(
            relative_link("Page.md", "Page.assets/a#b.png"),
            "Page.assets/a%23b.png"
        );
    }

    #[test]
    fn properties_become_yaml_and_csv_without_injection() {
        let raw = json!({"properties": {
            "Name": {"type": "title", "title": [{"plain_text": "A, \"quoted\"\nline"}]},
            "Done": {"type": "checkbox", "checkbox": true},
            "Tags": {"type": "multi_select", "multi_select": [{"name": "one"}, {"name": "two"}]},
            "Day": {"type": "date", "date": {"start": "2026-11-30", "end": null}}
        }});
        let properties = row_properties(&raw);
        let yaml = front_matter(&properties);
        assert!(yaml.contains("\"Done\": true"));
        assert!(yaml.contains("\"Tags\": [\"one\",\"two\"]"));
        let item = Item {
            root: NotionRoot {
                id: "1".repeat(32),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: "Row".into(),
            parent: None,
            edited: String::new(),
            raw,
        };
        let csv = database_csv(&BTreeMap::new(), &[&item]);
        assert!(csv.contains("\"A, \"\"quoted\"\"\nline\""));
        assert!(csv.contains("one; two"));
    }

    #[test]
    fn pages_and_databases_do_not_share_a_child_folder() {
        let root = |id: &str, kind| NotionRoot {
            id: id.into(),
            kind,
            data_source_id: None,
            title: None,
        };
        let page = Item {
            root: root("page", NotionRootKind::Page),
            title: "Same".into(),
            parent: None,
            edited: String::new(),
            raw: Value::Null,
        };
        let database = Item {
            root: root("database", NotionRootKind::Database),
            title: "Same".into(),
            parent: None,
            edited: String::new(),
            raw: Value::Null,
        };
        let by_id = HashMap::from([
            (page.root.id.clone(), page.clone()),
            (database.root.id.clone(), database.clone()),
        ]);
        let selected = HashSet::from(["page".to_string(), "database".to_string()]);
        let (paths, _, _) =
            allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
        assert_eq!(paths["page"], "Same 2.md");
        assert_eq!(paths["database"], "Same.csv");
    }

    #[tokio::test]
    async fn notion_tags_become_portable_markdown() {
        let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
        let page = "Root/Page.md".to_string();
        let child = "1".repeat(32);
        let paths = HashMap::from([(child.clone(), "Root/Child.md".to_string())]);
        let titles = HashMap::from([(child.clone(), "Child".to_string())]);
        let mut converter = MarkdownConverter {
            client: &client,
            paths: &paths,
            titles: &titles,
            page_path: &page,
            previous: None,
            reuse_assets: false,
            files: Vec::new(),
            moves: Vec::new(),
            links: BTreeSet::new(),
            asset_names: HashSet::new(),
        };
        let markdown = converter
            .convert(&format!(
                "<toggle>Summary\n\nBody</toggle>\n\n<callout>Remember</callout>\n\n<columns><column>One</column><column>Two</column></columns>\n\n<page url=\"https://www.notion.so/{child}\"><b>Child</b></page>"
            ))
            .await
            .unwrap();
        assert!(markdown.contains("<details><summary>Summary</summary>"));
        assert!(markdown.contains("> [!note]\n> Remember"));
        assert!(markdown.contains("One") && markdown.contains("Two"));
        assert!(markdown.contains("[**Child**](Child.md)"));
        assert!(!markdown.contains("<page") && !markdown.contains("<columns>"));
    }

    #[tokio::test]
    async fn inline_formatting_citations_and_container_tags_survive() {
        let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
        let paths = HashMap::new();
        let mut converter = MarkdownConverter {
            client: &client,
            paths: &paths,
            titles: &HashMap::new(),
            page_path: "Root.md",
            previous: None,
            reuse_assets: false,
            files: Vec::new(),
            moves: Vec::new(),
            links: BTreeSet::new(),
            asset_names: HashSet::new(),
        };
        let markdown = converter
            .convert(
                "<p>Paragraph <b>bold <i>both</i></b> <i>italic</i> <s>gone</s> <u>under</u> <span color=\"orange\">color</span> $x + y$</p>\n\n\
                 [^https://example.com/source]\n\n\
                 <date start=\"2026-12-01\" end=\"2026-12-02\" start-time=\"09:30\" end-time=\"10:30\" time-zone=\"Asia/Shanghai\" />\n\n\
                 <ol><li>First</li><li>Second</li></ol>\n\n\
                 <ul><li>Parent\n\n<ul><li>Nested</li></ul></li></ul>\n\n\
                 `<b>inline code</b>`\n\n```html\n<b>fenced code</b>\n```\n\n\
                 <table><tr><th><b>Head</b></th></tr><tr><td>Cell</td></tr></table>\n\n\
                 <div>literal</div>",
            )
            .await
            .unwrap();
        assert!(
            markdown.contains("Paragraph **bold *both*** *italic* ~~gone~~ under color $x + y$")
        );
        assert!(markdown.contains("[https://example.com/source](https://example.com/source)"));
        assert!(markdown.contains("2026-12-01 09:30 → 2026-12-02 10:30 (Asia/Shanghai)"));
        assert!(markdown.contains("1. First\n2. Second"));
        assert!(markdown.contains("- Parent\n  - Nested"));
        assert!(markdown.contains("`<b>inline code</b>`"));
        assert!(markdown.contains("```html\n<b>fenced code</b>\n```"));
        assert!(markdown.contains("| **Head** |"));
        assert!(markdown.contains("<div>literal</div>"));
    }

    #[test]
    fn child_references_come_from_page_bodies_not_search_or_mentions() {
        let page = "a".repeat(32);
        let database = "b".repeat(32);
        let folder = "c".repeat(32);
        let mentioned = "d".repeat(32);
        let markdown = format!(
            "<page url=\"https://www.notion.so/{page}\">Page</page>\n\n\
             <database url=\"https://www.notion.so/{database}\">Database</database>\n\n\
             <folder url=\"https://www.notion.so/{folder}\">Folder</folder>\n\n\
             <mention url=\"https://www.notion.so/{mentioned}\">Mention</mention>\n\n\
             `<page url=\"https://www.notion.so/{mentioned}\">Inline code</page>`\n\n\
             ```html\n<page url=\"https://www.notion.so/{mentioned}\">Code</page>\n```"
        );
        assert_eq!(
            child_references(&markdown),
            vec![
                ChildReference {
                    id: page,
                    kind: DiscoveryKind::Page,
                },
                ChildReference {
                    id: database,
                    kind: DiscoveryKind::Database,
                },
                ChildReference {
                    id: folder,
                    kind: DiscoveryKind::Folder,
                },
            ]
        );
    }

    #[test]
    fn renamed_and_moved_pages_get_new_paths_without_suffix_jitter() {
        let item = |id: &str, title: &str, parent: Option<&str>| Item {
            root: NotionRoot {
                id: id.into(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: title.into(),
            parent: parent.map(str::to_string),
            edited: String::new(),
            raw: Value::Null,
        };
        let root = item("root", "Root", None);
        let parent = item("parent", "Parent", Some("root"));
        let child = item("child", "Renamed", Some("parent"));
        let by_id = HashMap::from([
            ("root".into(), root),
            ("parent".into(), parent),
            ("child".into(), child),
        ]);
        let selected = HashSet::from(["root".into(), "parent".into(), "child".into()]);
        let previous = Cursor {
            items: BTreeMap::from([(
                "child".into(),
                CursorItem {
                    path: "Root/Old.md".into(),
                    number: Some(1),
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };
        let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &previous);
        assert_eq!(paths["child"], "Root/Parent/Renamed.md");

        let first = item("first", "Same", None);
        let second = item("second", "Same", None);
        let added = item("added", "Same", None);
        let by_id = HashMap::from([
            ("first".into(), first),
            ("second".into(), second),
            ("added".into(), added),
        ]);
        let selected = HashSet::from(["first".into(), "second".into(), "added".into()]);
        let previous = Cursor {
            items: BTreeMap::from([
                (
                    "first".into(),
                    CursorItem {
                        path: "Same.md".into(),
                        number: Some(1),
                        ..Default::default()
                    },
                ),
                (
                    "second".into(),
                    CursorItem {
                        path: "Same 2.md".into(),
                        number: Some(2),
                        ..Default::default()
                    },
                ),
            ]),
            ..Default::default()
        };
        let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &previous);
        assert_eq!(paths["first"], "Same.md");
        assert_eq!(paths["second"], "Same 2.md");
        assert_eq!(paths["added"], "Same 3.md");
    }

    #[test]
    fn unselected_ancestors_become_folders_with_stable_names() {
        let item = |id: &str, title: &str, parent: Option<&str>| Item {
            root: NotionRoot {
                id: id.into(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: title.into(),
            parent: parent.map(str::to_string),
            edited: String::new(),
            raw: Value::Null,
        };
        let workspace = item("workspace", "Workspace", None);
        let section = item("section", "Section", Some("workspace"));
        let selected = item("selected", "Selected", Some("section"));
        let other = item("other", "Other", Some("workspace"));
        let by_id = HashMap::from([("selected".into(), selected), ("other".into(), other)]);
        let selected_ids = HashSet::from(["selected".into(), "other".into()]);
        let ancestors = HashMap::from([
            ("selected".into(), vec![workspace.clone(), section.clone()]),
            ("other".into(), vec![workspace.clone()]),
        ]);
        let (paths, _, folders) =
            allocate_paths(&by_id, &selected_ids, &ancestors, &Cursor::default());
        assert_eq!(paths["selected"], "Workspace/Section/Selected.md");
        assert_eq!(paths["other"], "Workspace/Other.md");
        assert!(!by_id.contains_key("workspace"));
        assert_eq!(folders["workspace"].path, "Workspace");
        assert_eq!(folders["section"].path, "Workspace/Section");

        let previous = Cursor {
            folders,
            ..Default::default()
        };
        let ancestors = HashMap::from([
            (
                "selected".into(),
                vec![item("workspace", "Renamed", None), section],
            ),
            ("other".into(), vec![item("workspace", "Renamed", None)]),
        ]);
        let (paths, _, _) = allocate_paths(&by_id, &selected_ids, &ancestors, &previous);
        assert_eq!(paths["selected"], "Renamed/Section/Selected.md");
        assert_eq!(paths["other"], "Renamed/Other.md");
    }

    #[test]
    fn multiple_data_sources_have_separate_csvs_and_row_folders() {
        let database_id = "d".repeat(32);
        let first_source = "a".repeat(32);
        let second_source = "b".repeat(32);
        let first_row = "1".repeat(32);
        let second_row = "2".repeat(32);
        let database = Item {
            root: NotionRoot {
                id: database_id.clone(),
                kind: NotionRootKind::Database,
                data_source_id: Some(first_source.clone()),
                title: None,
            },
            title: "Records".into(),
            parent: None,
            edited: String::new(),
            raw: json!({"data_sources": [
                {"id": first_source, "name": "First"},
                {"id": second_source, "name": "Second"}
            ]}),
        };
        let row = |id: &str, source: &str, title: &str| Item {
            root: NotionRoot {
                id: id.into(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: title.into(),
            parent: Some(source.into()),
            edited: String::new(),
            raw: Value::Null,
        };
        let by_id = HashMap::from([
            (database_id.clone(), database.clone()),
            (first_row.clone(), row(&first_row, &first_source, "One")),
            (second_row.clone(), row(&second_row, &second_source, "Two")),
        ]);
        let selected = HashSet::from([database_id.clone(), first_row.clone(), second_row.clone()]);
        let (paths, _, _) =
            allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
        assert_eq!(paths[&database_id], "Records/First.csv");
        assert_eq!(paths[&first_row], "Records/First/One.md");
        assert_eq!(paths[&second_row], "Records/Second/Two.md");
        assert_eq!(
            export_path(&database, &paths[&database_id], &second_source),
            "Records/Second.csv"
        );

        let mut single = database.clone();
        single.raw = json!({"data_sources": [{"id": first_source, "name": "First"}]});
        let by_id = HashMap::from([
            (database_id.clone(), single.clone()),
            (first_row.clone(), row(&first_row, &first_source, "One")),
        ]);
        let selected = HashSet::from([database_id.clone(), first_row.clone()]);
        let (paths, _, _) =
            allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
        assert_eq!(paths[&database_id], "Records.csv");
        assert_eq!(paths[&first_row], "Records/One.md");
        assert_eq!(
            export_path(&single, &paths[&database_id], &first_source),
            "Records.csv"
        );
    }

    #[tokio::test]
    async fn ancestors_cross_blocks_and_stop_at_the_highest_readable_page() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let block = "b".repeat(32);
        let parent = "a".repeat(32);
        let workspace = "c".repeat(32);
        let server_block = block.clone();
        let server_parent = parent.clone();
        let server = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0; 4096];
                let read = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..read]);
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                let (status, body) = if path == format!("/blocks/{server_block}") {
                    (
                        "200 OK",
                        json!({"object": "block", "id": server_block, "parent": {"block_id": server_parent}}),
                    )
                } else if path == format!("/pages/{server_parent}") {
                    (
                        "200 OK",
                        json!({
                            "object": "page", "id": server_parent,
                            "parent": {"page_id": workspace},
                            "properties": {"title": {"type": "title", "title": [{"plain_text": "Readable"}]}},
                            "last_edited_time": "2026-01-01T00:00:00Z"
                        }),
                    )
                } else {
                    ("404 Not Found", json!({"message": "not shared"}))
                };
                let body = body.to_string();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let mut client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
        client.base = format!("http://{address}");
        let child = Item {
            root: NotionRoot {
                id: "d".repeat(32),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            },
            title: "Child".into(),
            parent: Some(block),
            edited: String::new(),
            raw: Value::Null,
        };
        let ancestors = readable_ancestors(&client, &child).await.unwrap();
        server.abort();
        assert_eq!(ancestors.len(), 1);
        assert_eq!(ancestors[0].root.id, parent);
        assert_eq!(ancestors[0].title, "Readable");
    }

    #[tokio::test]
    async fn cached_markdown_moves_assets_and_rewrites_links_without_downloading() {
        let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
        let child = "c".repeat(32);
        let paths = HashMap::from([(child.clone(), "Root/Moved/Child.md".to_string())]);
        let previous = CursorItem {
            path: "Root/Old.md".into(),
            files: vec!["Root/Old.md".into(), "Root/Old.assets/picture.png".into()],
            ..Default::default()
        };
        let page_path = "Root/Moved/Renamed.md".to_string();
        let mut converter = MarkdownConverter {
            client: &client,
            paths: &paths,
            titles: &HashMap::new(),
            page_path: &page_path,
            previous: Some(&previous),
            reuse_assets: true,
            files: Vec::new(),
            moves: Vec::new(),
            links: BTreeSet::new(),
            asset_names: HashSet::new(),
        };
        let markdown = converter
            .convert(&format!(
                "<page url=\"https://www.notion.so/{child}\">Child</page>\n\n<image source=\"https://example.com/picture.png\">Picture</image>"
            ))
            .await
            .unwrap();
        assert!(markdown.contains("[Child](Child.md)"));
        assert!(markdown.contains("Renamed.assets/picture.png"));
        assert!(converter.files.is_empty());
        assert_eq!(
            converter.moves,
            vec![FileMove {
                from: "Root/Old.assets/picture.png".into(),
                to: "Root/Moved/Renamed.assets/picture.png".into(),
            }]
        );
        assert!(converter.links.contains(&child));
    }

    fn check(condition: bool, message: &str) -> Result<(), ConnectError> {
        if condition {
            Ok(())
        } else {
            Err(ConnectError::Format(message.into()))
        }
    }

    async fn create_page(
        client: &NotionClient,
        parent: &str,
        title: &str,
        markdown: &str,
    ) -> Result<String, ConnectError> {
        let page = client
            .post(
                "/pages",
                &json!({
                    "parent": {"page_id": parent},
                    "properties": {"title": [{"text": {"content": title}}]},
                    "markdown_version": "v2",
                    "markdown": markdown
                }),
            )
            .await?;
        page.get("id")
            .and_then(Value::as_str)
            .map(normalize_id)
            .ok_or_else(|| ConnectError::Format("a created Notion page had no id".into()))
    }

    async fn insert_markdown(
        client: &NotionClient,
        page: &str,
        markdown: &str,
    ) -> Result<(), ConnectError> {
        client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{page}/markdown"),
                Some(&json!({
                    "markdown_version": "v2",
                    "type": "insert_content",
                    "insert_content": {"content": markdown}
                })),
            )
            .await?;
        Ok(())
    }

    /// Uses the real Notion account only when explicitly configured. Every
    /// object is created beneath the designated sandbox page and the fixture
    /// root is moved to trash at the end. No other workspace content is touched.
    #[tokio::test]
    async fn real_notion_sync_reconciles_pages_databases_and_attachments() {
        let (Ok(token), Ok(sandbox)) = (
            std::env::var("OIKOME_TEST_NOTION_TOKEN"),
            std::env::var("OIKOME_TEST_NOTION_PAGE"),
        ) else {
            eprintln!("skipping real Notion test: OIKOME_TEST_NOTION_TOKEN or OIKOME_TEST_NOTION_PAGE is not set");
            return;
        };
        let client = NotionClient::new(Zeroizing::new(token)).unwrap();
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let root = create_page(
            &client,
            &sandbox,
            &format!("Oikome PR37 {suffix}"),
            "# PR 37 fixture\n\nInline <b>bold</b> <i>italic</i> <s>removed</s> <u>under</u> <span color=\"orange\">color</span> $x + y$ [^https://example.com/source]\n\n<ol><li>One</li><li>Two</li></ol>\n\n<ul><li>Parent\n\n<ul><li>Nested item</li></ul></li></ul>\n\n<bookmark source=\"https://example.com\">Bookmark title</bookmark>\n\n<toggle>Folded\n\nInside the fold.</toggle>\n\n<callout>Note text</callout>\n\n<columns><column>First</column><column>Second</column></columns>\n\n```rust\nlet answer = 42;\n```\n\n$$\nx + y = z\n$$\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n<image source=\"https://www.notion.so/images/meta/default.png\">Image</image>\n\n<file source=\"https://www.notion.so/images/meta/default.png\">Attachment</file>",
        )
        .await
        .unwrap();
        let mut moved_outside = None;
        let result: Result<(), ConnectError> = async {
            let dangerous = create_page(
                &client,
                &root,
                "../CON / unsafe",
                "Dangerous title\n\n<image source=\"https://www.notion.so/images/meta/default.png\">Attached image</image>",
            )
            .await?;
            let nested = create_page(&client, &dangerous, "Nested", "Nested body").await?;
            let destination = create_page(&client, &root, "Destination", "Destination body").await?;
            let referrer_id = create_page(
                &client,
                &root,
                "Referrer",
                // A link to another page is a mention; `<page>` would make it a subpage here.
                &format!("<mention url=\"https://www.notion.so/{dangerous}\">Dangerous</mention>\n\n<mention url=\"https://www.notion.so/{nested}\">Nested</mention>"),
            )
            .await?;
            let database = client
                .post(
                    "/databases",
                    &json!({
                        "parent": {"type": "page_id", "page_id": root},
                        "title": [{"text": {"content": "Records"}}],
                        "is_inline": true,
                        // Since 2025-09-03 a database's columns belong to its first data source.
                        "initial_data_source": {
                            "properties": {
                                "Name": {"title": {}},
                                "Amount": {"number": {}},
                                "Day": {"date": {}},
                                "Choice": {"select": {"options": [{"name": "One"}]}},
                                "Tags": {"multi_select": {"options": [{"name": "A"}, {"name": "B"}]}},
                                "Done": {"checkbox": {}}
                            }
                        }
                    }),
                )
                .await?;
            let database_id = database
                .get("id")
                .and_then(Value::as_str)
                .map(normalize_id)
                .ok_or_else(|| ConnectError::Format("a created database had no id".into()))?;
            let data_source_id = database
                .get("data_sources")
                .and_then(Value::as_array)
                .and_then(|sources| sources.first())
                .and_then(|source| source.get("id"))
                .and_then(Value::as_str)
                .map(normalize_id)
                .ok_or_else(|| {
                    ConnectError::Format("a created database had no data source".into())
                })?;
            for (name, amount, done) in [("First", 12.5, true), ("Second", -3.0, false)] {
                client
                    .post(
                        "/pages",
                        &json!({
                            "parent": {"data_source_id": data_source_id},
                            "properties": {
                                "Name": {"title": [{"text": {"content": name}}]},
                                "Amount": {"number": amount},
                                "Day": {"date": {"start": "2026-11-30"}},
                                "Choice": {"select": {"name": "One"}},
                                "Tags": {"multi_select": [{"name": "A"}, {"name": "B"}]},
                                "Done": {"checkbox": done}
                            },
                            "markdown_version": "v2",
                            "markdown": "Database row body"
                        }),
                    )
                    .await?;
            }
            let source = NotionSource {
                client: NotionClient::new(Zeroizing::new(
                    std::env::var("OIKOME_TEST_NOTION_TOKEN").unwrap(),
                ))?,
                roots: vec![NotionRoot {
                    id: root.clone(),
                    kind: NotionRootKind::Page,
                    data_source_id: None,
                    title: None,
                }],
            };
            let first = source.pull_files(None).await?;
            check(
                first.paths.iter().any(|path| path.ends_with(".csv")),
                &format!("database CSV missing from {:?}", first.paths),
            )?;
            check(
                first.paths.iter().any(|path| path.contains(".assets/")),
                "attachments missing",
            )?;
            check(
                first
                    .paths
                    .iter()
                    .all(|path| !path.contains("..") && !path.starts_with('/')),
                "unsafe exported path",
            )?;
            check(first.paths.len() >= 9, "pages or database rows missing")?;
            let root_markdown = first
                .writes
                .iter()
                .find(|write| {
                    write.path.ends_with(&format!("/Oikome PR37 {suffix}.md"))
                })
                .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
                .unwrap_or_default();
            check(
                root_markdown.contains("**bold**")
                    && root_markdown.contains("*italic*")
                    && root_markdown.contains("~~removed~~")
                    && root_markdown.contains("under color")
                    && root_markdown.contains("$x + y$")
                    && root_markdown.contains("](https://example.com/source)")
                    && root_markdown.contains("1. One\n2. Two")
                    && root_markdown.contains("- Parent\n  - Nested item")
                    && root_markdown.contains("[Bookmark title](https://example.com)"),
                &format!(
                    "inline formatting, citations, lists or bookmark titles were lost: {root_markdown}"
                ),
            )?;
            check(
                first.paths.iter().any(|path| path.ends_with("/Nested.md")),
                "a child missing from the search index was not discovered from its parent",
            )?;
            let cursor = first.cursor.as_deref();
            let second = source.pull_files(cursor).await?;
            check(
                second.writes.is_empty(),
                "unchanged pages were pulled again",
            )?;

            insert_markdown(&client, &nested, "Changed once").await?;
            let third = source.pull_files(second.cursor.as_deref()).await?;
            check(
                third
                    .writes
                    .iter()
                    .all(|write| write.path.ends_with("Nested.md")),
                "more than the changed page was pulled",
            )?;
            client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{dangerous}"),
                    Some(&json!({
                        "properties": {"title": [{"text": {"content": "Renamed / Safe"}}]}
                    })),
                )
                .await?;
            let renamed = source.pull_files(third.cursor.as_deref()).await?;
            check(
                renamed.paths.iter().any(|path| path.ends_with("/Renamed Safe.md"))
                    && renamed
                        .paths
                        .iter()
                        .any(|path| path.contains("Renamed Safe.assets/")),
                &format!("renamed page or attachment did not move: {:?}", renamed.paths),
            )?;
            check(
                renamed.paths.iter().all(|path| !path.contains("_CON unsafe")),
                "the old renamed-page paths remain",
            )?;
            let referrer = renamed
                .writes
                .iter()
                .find(|write| write.path.ends_with("/Referrer.md"))
                .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
                .unwrap_or_default();
            check(
                referrer.contains("Renamed%20Safe.md"),
                "a link was not rewritten after rename",
            )?;

            client
                .post(
                    &format!("/pages/{dangerous}/move"),
                    &json!({"parent": {"type": "page_id", "page_id": destination}}),
                )
                .await?;
            let moved = source.pull_files(renamed.cursor.as_deref()).await?;
            check(
                moved
                    .paths
                    .iter()
                    .any(|path| path.ends_with("/Destination/Renamed Safe.md"))
                    && moved.paths.iter().any(|path| {
                        path.ends_with("/Destination/Renamed Safe/Nested.md")
                    })
                    && moved.paths.iter().any(|path| {
                        path.contains("/Destination/Renamed Safe.assets/")
                    }),
                &format!(
                    "moved page, child or attachment did not follow its parent: {:?}",
                    moved.paths
                ),
            )?;
            let referrer = moved
                .writes
                .iter()
                .find(|write| write.path.ends_with("/Referrer.md"))
                .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
                .unwrap_or_default();
            check(
                referrer.contains("Destination/Renamed%20Safe.md"),
                "a link was not rewritten after move",
            )?;

            let sandbox_raw = client.get(&format!("/pages/{sandbox}")).await?;
            let sandbox_title = safe_stem(&page_title(&sandbox_raw));
            let nested_root = NotionRoot {
                id: nested.clone(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: Some("Nested".into()),
            };
            let referrer_root = NotionRoot {
                id: referrer_id.clone(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: Some("Referrer".into()),
            };
            let mut selection = NotionSource {
                client: NotionClient::new(Zeroizing::new(
                    std::env::var("OIKOME_TEST_NOTION_TOKEN").unwrap(),
                ))?,
                roots: vec![nested_root.clone(), referrer_root],
            };
            let updates = std::sync::Mutex::new(Vec::new());
            let selected = selection
                .pull_files_with_progress(None, &|progress| {
                    updates.lock().unwrap().push(progress);
                })
                .await?;
            let old_nested = format!(
                "{sandbox_title}/Oikome PR37 {suffix}/Destination/Renamed Safe/Nested.md"
            );
            check(
                selected.paths.iter().any(|path| path == &old_nested),
                &format!("a deep selection lost its readable ancestors: {:?}", selected.paths),
            )?;
            check(
                !selected.paths.iter().any(|path| path.ends_with("/Renamed Safe.md")),
                "an unselected ancestor exported its own body",
            )?;
            check(
                selected.paths.iter().any(|path| path.ends_with("/Referrer.md")),
                "the second selected root is missing",
            )?;
            let summary = NotionSource::sync_summary(selected.cursor.as_deref().unwrap())?;
            check(
                summary.pages == 2 && summary.databases == 0 && summary.roots.len() == 2,
                "the completed Notion summary has the wrong roots or counts",
            )?;
            {
                let updates = updates.lock().unwrap();
                check(
                    updates.iter().any(|update| update.stage == "discovering")
                        && updates.iter().any(|update| {
                            update.stage == "processing" && update.processed == 2 && update.total == Some(2)
                        }),
                    "live Notion progress did not report discovery and processing",
                )?;
            }

            client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{dangerous}"),
                    Some(&json!({
                        "properties": {"title": [{"text": {"content": "Ancestor Renamed"}}]}
                    })),
                )
                .await?;
            let ancestor_renamed = selection.pull_files(selected.cursor.as_deref()).await?;
            let new_nested = format!(
                "{sandbox_title}/Oikome PR37 {suffix}/Destination/Ancestor Renamed/Nested.md"
            );
            check(
                ancestor_renamed.paths.iter().any(|path| path == &new_nested)
                    && ancestor_renamed.moves.iter().any(|movement| {
                        movement.from == old_nested && movement.to == new_nested
                    }),
                &format!(
                    "renaming an unselected ancestor did not move the deep selection: paths={:?}, moves={:?}",
                    ancestor_renamed.paths, ancestor_renamed.moves
                ),
            )?;
            let linked = ancestor_renamed
                .writes
                .iter()
                .find(|write| write.path.ends_with("/Referrer.md"))
                .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
                .unwrap_or_default();
            check(
                linked.contains("Destination/Ancestor%20Renamed/Nested.md"),
                &format!("an ancestor rename did not rewrite a relative link: {linked}"),
            )?;

            selection.roots.retain(|root| root.id == nested_root.id);
            let narrowed = selection.pull_files(ancestor_renamed.cursor.as_deref()).await?;
            check(
                narrowed.paths.iter().any(|path| path == &new_nested)
                    && !narrowed.paths.iter().any(|path| path.ends_with("/Referrer.md")),
                "changing selected roots did not reconcile the owned-file inventory",
            )?;

            let second_source = client
                .post(
                    "/data_sources",
                    &json!({
                        "parent": {"database_id": database_id},
                        "title": [{"text": {"content": "Second"}}],
                        "properties": {
                            "Name": {"title": {}},
                            "Amount": {"number": {}}
                        }
                    }),
                )
                .await?;
            let second_source_id = second_source
                .get("id")
                .and_then(Value::as_str)
                .map(normalize_id)
                .ok_or_else(|| ConnectError::Format("second data source had no id".into()))?;
            client
                .post(
                    "/pages",
                    &json!({
                        "parent": {"data_source_id": second_source_id},
                        "properties": {
                            "Name": {"title": [{"text": {"content": "Other"}}]},
                            "Amount": {"number": 7}
                        },
                        "markdown_version": "v2",
                        "markdown": "Second data source row"
                    }),
                )
                .await?;
            let with_sources = source.pull_files(moved.cursor.as_deref()).await?;
            check(
                with_sources
                    .paths
                    .iter()
                    .any(|path| path.ends_with("/Second.csv"))
                    && with_sources
                        .paths
                        .iter()
                        .any(|path| path.ends_with("/Second/Other.md")),
                &format!(
                    "multiple data sources did not export separately: {:?}",
                    with_sources.paths
                ),
            )?;
            check(
                with_sources
                    .paths
                    .iter()
                    .filter(|path| path.ends_with(".csv"))
                    .count()
                    == 2,
                "multi-source database did not replace the single-source export with two CSVs",
            )?;

            let added = create_page(&client, &root, "Added", "Added body").await?;
            let fourth = source.pull_files(with_sources.cursor.as_deref()).await?;
            check(
                fourth.paths.iter().any(|path| path.ends_with("Added.md")),
                "new page missing",
            )?;
            client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{added}"),
                    Some(&json!({"in_trash": true})),
                )
                .await?;
            let fifth = source.pull_files(fourth.cursor.as_deref()).await?;
            check(
                !fifth.paths.iter().any(|path| path.ends_with("Added.md")),
                "deleted page remains",
            )?;

            let outside = create_page(&client, &root, "Outside", "Outside body").await?;
            moved_outside = Some(outside.clone());
            let sixth = source.pull_files(fifth.cursor.as_deref()).await?;
            check(
                sixth.paths.iter().any(|path| path.ends_with("Outside.md")),
                &format!(
                    "the page later moved outside was not initially synced: {:?}",
                    sixth.paths
                ),
            )?;
            client
                .post(
                    &format!("/pages/{outside}/move"),
                    &json!({"parent": {"type": "page_id", "page_id": sandbox}}),
                )
                .await?;
            let seventh = source.pull_files(sixth.cursor.as_deref()).await?;
            check(
                !seventh.paths.iter().any(|path| path.ends_with("Outside.md")),
                "a readable page moved outside the selected root remains synced",
            )?;

            client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{root}"),
                    Some(&json!({"in_trash": true})),
                )
                .await?;
            let failed = source.pull_files(seventh.cursor.as_deref()).await;
            check(
                failed.is_err(),
                "an unreadable root was treated as an empty sync",
            )?;
            check(
                seventh.paths.len() >= 9,
                "the unreadable-root check lost its previous inventory",
            )?;
            Ok(())
        }
        .await;
        if let Some(outside) = moved_outside {
            let _ = client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{outside}"),
                    Some(&json!({"in_trash": true})),
                )
                .await;
        }
        if result.is_err() {
            let _ = client
                .request(
                    reqwest::Method::PATCH,
                    &format!("/pages/{root}"),
                    Some(&json!({"in_trash": true})),
                )
                .await;
        }
        result.unwrap();
    }

    /// Reads past Notion's retrieval limit of about 20,000 blocks: a page of
    /// 20,100 paragraphs comes back truncated, and the blocks left out are
    /// read from `unknown_block_ids`. Building the page takes Notion about a
    /// quarter of an hour, so this runs only when asked, with the same
    /// sandbox: `cargo t --lib real_notion -- --ignored`.
    #[tokio::test]
    #[ignore = "builds a 20,100-paragraph page in the Notion sandbox, about 15 minutes"]
    async fn real_notion_long_page_is_read_past_truncation() {
        let (Ok(token), Ok(sandbox)) = (
            std::env::var("OIKOME_TEST_NOTION_TOKEN"),
            std::env::var("OIKOME_TEST_NOTION_PAGE"),
        ) else {
            eprintln!("skipping real Notion test: OIKOME_TEST_NOTION_TOKEN or OIKOME_TEST_NOTION_PAGE is not set");
            return;
        };
        let client = NotionClient::new(Zeroizing::new(token.clone())).unwrap();
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let root = create_page(
            &client,
            &sandbox,
            &format!("Oikome PR37 long {suffix}"),
            "Paragraph start.",
        )
        .await
        .unwrap();
        let result: Result<(), ConnectError> = async {
            // More than the retrieval limit; each request stays below
            // Notion's per-call content limit, and the client its rate limit.
            for start in (0..20_100).step_by(100) {
                let markdown = (start..start + 100)
                    .map(|n| format!("Paragraph {n}."))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                insert_markdown(&client, &root, &markdown).await?;
            }
            let source = NotionSource {
                client: NotionClient::new(Zeroizing::new(token))?,
                roots: vec![NotionRoot {
                    id: root.clone(),
                    kind: NotionRootKind::Page,
                    data_source_id: None,
                    title: None,
                }],
            };
            let pulled = source.pull_files(None).await?;
            let markdown = pulled
                .writes
                .iter()
                .find(|write| write.path.ends_with(".md"))
                .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
                .unwrap_or_default();
            check(
                markdown.contains("Paragraph 0.") && markdown.contains("Paragraph 20099."),
                "the truncated page was not completed",
            )
        }
        .await;
        // Trashed whatever happened: the sandbox keeps nothing of it.
        let _ = client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{root}"),
                Some(&json!({"in_trash": true})),
            )
            .await;
        result.unwrap();
    }
}
