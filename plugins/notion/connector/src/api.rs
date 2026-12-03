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

use super::*;

/// The current public API version, kept in one place for every request.
pub const NOTION_VERSION: &str = "2026-12-01";
pub const API: &str = "https://api.notion.com/v1";
#[cfg(feature = "native")]
pub(crate) const MAX_ATTACHMENT_BYTES: usize = 64 << 20;
#[cfg(feature = "native")]
pub(crate) const MAX_ERROR_CHARS: usize = 300;

pub(crate) type Progress<'a> = Option<&'a (dyn Fn(FileProgress) + Send + Sync)>;

pub(crate) fn report_progress(progress: Progress<'_>, update: FileProgress) {
    if let Some(report) = progress {
        report(update);
    }
}

/// The selected roots and actual content counts from a completed sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotionSyncSummary {
    pub roots: Vec<NotionRoot>,
    pub pages: u64,
    pub databases: u64,
}

/// Read the summary stored in a cursor, without constructing a client.
pub fn sync_summary(cursor: &str) -> Result<NotionSyncSummary, ConnectError> {
    let cursor: Cursor = serde_json::from_str(cursor)
        .map_err(|e| ConnectError::Format(format!("the Notion cursor is unreadable: {e}")))?;
    Ok(NotionSyncSummary {
        roots: cursor.roots,
        pages: cursor.pages,
        databases: cursor.databases,
    })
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
pub(crate) struct Item {
    pub(crate) root: NotionRoot,
    pub(crate) title: String,
    pub(crate) parent: Option<String>,
    pub(crate) edited: String,
    pub(crate) raw: Value,
}

impl Item {
    pub(crate) fn search_item(&self) -> NotionSearchItem {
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
pub(crate) struct Cursor {
    #[serde(default)]
    pub(crate) items: BTreeMap<String, CursorItem>,
    #[serde(default)]
    pub(crate) folders: BTreeMap<String, CursorFolder>,
    #[serde(default)]
    pub(crate) roots: Vec<NotionRoot>,
    #[serde(default)]
    pub(crate) pages: u64,
    #[serde(default)]
    pub(crate) databases: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CursorFolder {
    pub(crate) path: String,
    pub(crate) title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) number: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct CursorItem {
    pub(crate) path: String,
    pub(crate) edited: String,
    #[serde(default)]
    pub(crate) files: Vec<String>,
    /// Raw Notion Markdown lets path-only changes rewrite links without
    /// fetching the page body again. It stays in the node's hidden state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) markdown: Option<String>,
    #[serde(default)]
    pub(crate) links: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) number: Option<u32>,
}

impl CursorItem {
    pub(crate) fn preferred_number(&self) -> u32 {
        self.number.unwrap_or(1)
    }
}

#[async_trait]
pub trait NotionTransport: Send + Sync {
    /// Make an API request and decode its JSON response.
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ConnectError>;
    /// Read one API endpoint.
    async fn get(&self, path: &str) -> Result<Value, ConnectError> {
        self.request("GET", path, None).await
    }
    /// Post a JSON body to one API endpoint.
    async fn post(&self, path: &str, body: &Value) -> Result<Value, ConnectError> {
        self.request("POST", path, Some(body)).await
    }
    /// Stream an attachment into host-owned output.
    async fn download(
        &self,
        url: &str,
        path: &str,
        output: &mut dyn FileOutput,
    ) -> Result<(), ConnectError>;
    /// Wait between retries, using the host's clock where appropriate.
    async fn sleep(&self, duration: Duration) -> Result<(), ConnectError>;
    /// Whether external images stay as links. The native comparison adapter
    /// keeps the old download behavior; the component preserves them.
    fn preserve_external(&self) -> bool {
        true
    }
}

#[cfg(feature = "native")]
pub struct NotionClient {
    pub(crate) http: reqwest::Client,
    pub(crate) token: Zeroizing<String>,
    pub(crate) base: String,
    pub(crate) next_request: tokio::sync::Mutex<Instant>,
}

#[cfg(feature = "native")]
impl NotionClient {
    pub(crate) fn new(token: Zeroizing<String>) -> Result<Self, ConnectError> {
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

    pub(crate) async fn throttle(&self) {
        let mut next = self.next_request.lock().await;
        let wait = next.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        *next = Instant::now() + Duration::from_millis(340);
    }

    pub(crate) async fn request(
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
            return Err(match status.as_u16() {
                401 => ConnectError::TokenRejected(format!(
                    "Notion rejected the API token (401); update the token in source settings: {message}"
                )),
                403 => ConnectError::Remote(format!(
                    "Notion denied access (403); share the selected content with this connection: {message}"
                )),
                404 => ConnectError::NotFound(format!(
                    "Notion content is not found or not shared (404): {message}"
                )),
                _ => ConnectError::Remote(format!("Notion could not read this content: {message}")),
            });
        }
        unreachable!("the retry loop returns or retries")
    }

    pub(crate) async fn get(&self, path: &str) -> Result<Value, ConnectError> {
        self.request(reqwest::Method::GET, path, None).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value, ConnectError> {
        self.request(reqwest::Method::POST, path, Some(body)).await
    }

    pub(crate) async fn download_response(
        &self,
        url: &str,
    ) -> Result<reqwest::Response, ConnectError> {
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
        Ok(response)
    }
}

#[cfg(feature = "native")]
#[async_trait]
impl NotionTransport for NotionClient {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ConnectError> {
        let method = match method {
            "GET" => reqwest::Method::GET,
            "POST" => reqwest::Method::POST,
            "PATCH" => reqwest::Method::PATCH,
            "DELETE" => reqwest::Method::DELETE,
            "PUT" => reqwest::Method::PUT,
            _ => return Err(ConnectError::Config("unsupported Notion method".into())),
        };
        NotionClient::request(self, method, path, body).await
    }

    async fn download(
        &self,
        url: &str,
        path: &str,
        output: &mut dyn FileOutput,
    ) -> Result<(), ConnectError> {
        let id = output.begin(path)?;
        let response = self.download_response(url).await?;
        let mut stream = response.bytes_stream();
        let mut total = 0usize;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(remote)?;
            total = total.saturating_add(chunk.len());
            if total > MAX_ATTACHMENT_BYTES {
                return Err(ConnectError::Format(
                    "a Notion attachment is larger than 64 MiB".into(),
                ));
            }
            output.append(id, &chunk)?;
        }
        output.finish(id)
    }

    async fn sleep(&self, duration: Duration) -> Result<(), ConnectError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn preserve_external(&self) -> bool {
        false
    }
}

#[cfg(feature = "native")]
pub(crate) fn remote(error: reqwest::Error) -> ConnectError {
    ConnectError::Remote(format!("Notion could not be reached: {error}"))
}

/// A configured Notion source. The token is never part of its cursor or
/// configuration record.
pub struct NotionSource<T: NotionTransport> {
    pub(crate) client: T,
    pub(crate) roots: Vec<NotionRoot>,
}

#[cfg(feature = "native")]
impl NotionSource<NotionClient> {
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

    /// Read every selected root with a candidate token before it is saved.
    /// Authentication failure makes every root unreadable; a 404 only marks
    /// that root. Other API failures abort without authorizing a token change.
    pub async fn unreadable_roots(
        token: Zeroizing<String>,
        roots: &[NotionRoot],
    ) -> Result<Vec<String>, ConnectError> {
        Self::unreadable_roots_at(token, roots, API).await
    }

    pub(crate) async fn unreadable_roots_at(
        token: Zeroizing<String>,
        roots: &[NotionRoot],
        base: &str,
    ) -> Result<Vec<String>, ConnectError> {
        let mut client = NotionClient::new(token)?;
        client.base = base.to_string();
        let titles = || {
            roots
                .iter()
                .map(|root| root.title.clone().unwrap_or_else(|| "Untitled".into()))
                .collect::<Vec<_>>()
        };
        let mut unreadable = Vec::new();
        for root in roots {
            let id = normalize_id(&root.id);
            let endpoint = match root.kind {
                NotionRootKind::Page => format!("/pages/{id}"),
                NotionRootKind::Database => format!("/databases/{id}"),
            };
            match client.get(&endpoint).await {
                Ok(_) => {}
                Err(ConnectError::TokenRejected(_)) => return Ok(titles()),
                Err(error) if is_not_found(&error) => {
                    unreadable.push(root.title.clone().unwrap_or_else(|| "Untitled".into()));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(unreadable)
    }

    pub fn sync_summary(cursor: &str) -> Result<NotionSyncSummary, ConnectError> {
        sync_summary(cursor)
    }
}

impl<T: NotionTransport> NotionSource<T> {
    /// Construct a source with shared logic and a host-specific transport.
    pub fn with_transport(client: T, roots: Vec<NotionRoot>) -> Self {
        Self { client, roots }
    }

    /// List pages and databases through the same discovery code on native and WASM.
    pub async fn search_client(client: T) -> Result<Vec<NotionSearchItem>, ConnectError> {
        let items = inventory(&client).await?;
        Ok(items.into_iter().map(|item| item.search_item()).collect())
    }

    /// Check every selected root with a candidate transport before saving it.
    pub async fn unreadable_roots_client(
        client: T,
        roots: &[NotionRoot],
    ) -> Result<Vec<String>, ConnectError> {
        let titles = || {
            roots
                .iter()
                .map(|root| root.title.clone().unwrap_or_else(|| "Untitled".into()))
                .collect::<Vec<_>>()
        };
        let mut unreadable = Vec::new();
        for root in roots {
            let id = normalize_id(&root.id);
            let endpoint = match root.kind {
                NotionRootKind::Page => format!("/pages/{id}"),
                NotionRootKind::Database => format!("/databases/{id}"),
            };
            match client.get(&endpoint).await {
                Ok(_) => {}
                Err(ConnectError::TokenRejected(_)) => return Ok(titles()),
                Err(error) if is_not_found(&error) => {
                    unreadable.push(root.title.clone().unwrap_or_else(|| "Untitled".into()));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(unreadable)
    }

    pub(crate) async fn markdown(&self, id: &str) -> Result<String, ConnectError> {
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

pub(crate) fn plain_text(value: &Value) -> String {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|text| text.get("plain_text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("")
}

pub(crate) fn page_title(raw: &Value) -> String {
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

pub(crate) fn parent_id(raw: &Value) -> Option<String> {
    let parent = raw.get("parent")?;
    ["page_id", "database_id", "data_source_id", "block_id"]
        .into_iter()
        .find_map(|key| parent.get(key).and_then(Value::as_str))
        .map(normalize_id)
}

pub(crate) fn in_trash(raw: &Value) -> bool {
    ["in_trash", "archived", "is_archived"]
        .into_iter()
        .any(|field| raw.get(field).and_then(Value::as_bool) == Some(true))
}

#[derive(Debug, Clone)]
pub(crate) struct DataSource {
    pub(crate) id: String,
    pub(crate) title: String,
}

pub(crate) fn data_sources(raw: &Value) -> Vec<DataSource> {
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

pub(crate) async fn item_from_raw(
    client: &dyn NotionTransport,
    raw: &Value,
) -> Result<Option<Item>, ConnectError> {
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

pub(crate) async fn inventory(client: &dyn NotionTransport) -> Result<Vec<Item>, ConnectError> {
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

pub(crate) fn is_not_found(error: &ConnectError) -> bool {
    matches!(error, ConnectError::NotFound(_))
}

pub(crate) async fn confirm_missing(
    client: &dyn NotionTransport,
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

pub(crate) fn normalize_id(id: &str) -> String {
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
