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

//! MCP over HTTP for the owner's AI assistants (M3e): `POST /mcp` on the
//! web API's loopback port, MCP's Streamable HTTP transport answered with
//! plain JSON.
//!
//! - **Who.** Every request carries an assistant's token
//!   (`Authorization: Bearer oik_…`); it acts as that assistant, through the
//!   API's assistant calls, so its grants decide what it reads. A request
//!   without a token that works is refused and is a refusal in Activity, by
//!   someone unknown. A request with an `Origin` is refused (a web page has
//!   no business here: DNS rebinding), as is one whose `Host` isn't this
//!   server (checked before).
//! - **What.** Ten tools: `list_collections`, `search`, `read` (a passage
//!   or lines of a document prepared for AI), `read_row`, `describe_table`
//!   (the columns and types a caller may read), `list_skills` and
//!   `get_skill` (Oikome's own skill and those in its collections), and for
//!   the analysis tables of its collections `list_charts`, `chart` (a chart
//!   described, computed as the assistant) and `save_chart`, the one tool
//!   that changes anything: it keeps a chart with its table, marked as the
//!   assistant's, for the owner to open, change or remove. None of the
//!   owner's own operations is offered.
//! - **Which protocol.** Both eras on one endpoint: a request carrying
//!   per-request `_meta` is served as revision 2026-07-28 (its headers
//!   checked against its body, `server/discover` answered); `initialize`
//!   and what follows it as 2025-11-25 and earlier, without sessions. No
//!   GET stream: GET and DELETE are 405.
//! - **How much.** Each assistant may send [`MAX_CALLS`] requests a minute.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use arrow_array::cast::AsArray;
use arrow_array::{Array, RecordBatch};
use arrow_cast::display::{ArrayFormatter, FormatOptions};
use arrow_schema::DataType;
use axum::body::{to_bytes, Body};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::Response;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use oikome_api::{
    Api, ApiError, AssistantChart, AssistantSaveChart, Caller, ChartSpec, EditTags, ErrorCode,
    FileKind, GetSkill, ListSkills, ReadKnowledge, ReadRow, SaveFilter, Search, SetFavorite,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// The MCP endpoint's path.
pub const PATH: &str = "/mcp";
/// Revisions served per request (`_meta`), newest first.
const MODERN: [&str; 1] = ["2026-07-28"];
/// Revisions served after `initialize`, newest first.
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const MAX_BODY_BYTES: usize = 64 * 1024;
/// Requests an assistant may send in [`CALL_WINDOW`].
const MAX_CALLS: u32 = 120;
const CALL_WINDOW: Duration = Duration::from_secs(60);
/// A picture in a row read is sent as an image up to this size.
const MAX_IMAGE_BYTES: usize = 4 << 20;
/// The MCP Skills extension's identifier.
const SKILLS_EXTENSION: &str = "io.modelcontextprotocol/skills";
/// How long a skills listing or a skill file may be kept.
const SKILLS_TTL_MS: u64 = 300_000;

const INSTRUCTIONS: &str = "Oikome is the owner's personal data center on this computer. \
You may read only the collections the owner gave you. Call list_collections to see them, \
search to find rows and passages of documents by their words, read_row to open a row by its key, \
and read to open a passage with what is around it, or lines of its document. \
When you answer from a passage, name its document and lines. \
describe_table gives the type, format, columns and column types you may read in a table. \
list_skills and get_skill give skills: instructions for tasks, Oikome's own first, then the owner's; \
download_skill gives a whole skill as a ZIP to install where your client keeps skills; \
a skill's scripts are files to read, not run here. \
For totals and trends, list_charts gives the analysis tables of your collections and their columns; \
chart computes a chart you describe (dimensions, metrics, filters), never SQL; \
save_chart keeps one with its table for the owner, marked as yours. \
Where the owner allowed organizing a collection, tag_files adds or removes tags on its files, \
set_favorite marks favorites, and save_collection saves a filter or files as a collection. \
They change only the owner's marks, never a file's content, and the owner sees each run in \
Activity with an Undo. list_collections names the collections you may organize and the \
collections you saved. \
Every search, read and chart shows up in the owner's Activity.";

// JSON-RPC and MCP error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;
/// Not authenticated (an implementation-defined server error).
const UNAUTHORIZED: i64 = -32001;
/// Too many requests (an implementation-defined server error).
const RATE_LIMITED: i64 = -32002;

/// Requests per assistant in the current window.
#[derive(Default)]
pub struct Calls(Mutex<HashMap<String, (Instant, u32)>>);

impl Calls {
    /// Count a request by `who`; false once it is over [`MAX_CALLS`].
    fn allow(&self, who: &str) -> bool {
        let mut calls = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        calls.retain(|_, (start, _)| now.duration_since(*start) < CALL_WINDOW);
        let (_, count) = calls.entry(who.to_string()).or_insert((now, 0));
        *count += 1;
        *count <= MAX_CALLS
    }
}

/// Which era a request is served in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Era {
    Modern,
    Legacy,
}

/// A JSON-RPC reply: its HTTP status and body (`None`: 202, no body).
struct Reply {
    status: StatusCode,
    body: Option<Value>,
}

impl Reply {
    fn result(id: &Value, era: Era, mut result: Value) -> Self {
        if era == Era::Modern {
            if let Some(object) = result.as_object_mut() {
                object.insert("resultType".to_string(), json!("complete"));
            }
        }
        Self {
            status: StatusCode::OK,
            body: Some(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
        }
    }

    fn error(
        status: StatusCode,
        id: Option<&Value>,
        code: i64,
        message: &str,
        data: Option<Value>,
    ) -> Self {
        let mut error = json!({ "code": code, "message": message });
        if let Some(data) = data {
            error["data"] = data;
        }
        let mut body = json!({ "jsonrpc": "2.0", "error": error });
        if let Some(id) = id {
            body["id"] = id.clone();
        }
        Self {
            status,
            body: Some(body),
        }
    }

    fn into_response(self) -> Response {
        let body = self
            .body
            .map(|b| serde_json::to_vec(&b).unwrap_or_default())
            .unwrap_or_default();
        let empty = body.is_empty();
        let mut response = Response::new(Body::from(body));
        *response.status_mut() = self.status;
        let headers = response.headers_mut();
        if !empty {
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
        }
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        response
    }
}

/// Answer one request to [`PATH`]. The caller has checked its `Host`.
pub async fn handle(
    api: &Api,
    calls: &Calls,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
) -> Response {
    if method != Method::POST {
        let mut response = Reply::error(
            StatusCode::METHOD_NOT_ALLOWED,
            None,
            INVALID_REQUEST,
            "MCP here is POST only; there is no stream to open",
            None,
        )
        .into_response();
        response
            .headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("POST"));
        return response;
    }
    serve(api, calls, headers, body).await.into_response()
}

async fn serve(api: &Api, calls: &Calls, headers: &HeaderMap, body: Body) -> Reply {
    if headers.contains_key(header::ORIGIN) {
        return Reply::error(
            StatusCode::FORBIDDEN,
            None,
            INVALID_REQUEST,
            "requests from web pages are refused",
            None,
        );
    }
    let token = bearer(headers);
    let (Some(token), Some(caller)) = (token, api.assistant_by_token(token)) else {
        return Reply::error(
            StatusCode::UNAUTHORIZED,
            None,
            UNAUTHORIZED,
            "this agent isn't connected to Oikome: connect it again on the MCP page",
            None,
        );
    };
    // Counted by the token's hash: the token itself is kept nowhere.
    if !calls.allow(blake3::hash(token.as_bytes()).to_hex().as_str()) {
        return Reply::error(
            StatusCode::TOO_MANY_REQUESTS,
            None,
            RATE_LIMITED,
            &format!("at most {MAX_CALLS} requests a minute; wait a moment"),
            None,
        );
    }
    let Ok(body) = to_bytes(body, MAX_BODY_BYTES).await else {
        return Reply::error(
            StatusCode::PAYLOAD_TOO_LARGE,
            None,
            INVALID_REQUEST,
            &format!("requests are limited to {} KiB", MAX_BODY_BYTES / 1024),
            None,
        );
    };
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return Reply::error(
            StatusCode::BAD_REQUEST,
            None,
            PARSE_ERROR,
            "the body isn't JSON",
            None,
        );
    };
    let Some(message) = message.as_object() else {
        return Reply::error(
            StatusCode::BAD_REQUEST,
            None,
            INVALID_REQUEST,
            "send one JSON-RPC message per request",
            None,
        );
    };
    let Some(name) = message.get("method").and_then(Value::as_str) else {
        // A response, or nothing: clients send neither.
        return Reply::error(
            StatusCode::BAD_REQUEST,
            None,
            INVALID_REQUEST,
            "no method",
            None,
        );
    };
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let Some(id) = message.get("id") else {
        // A notification (`notifications/initialized`, `…/cancelled`).
        return Reply {
            status: StatusCode::ACCEPTED,
            body: None,
        };
    };
    let era = match era_of(headers, name, &params) {
        Ok(era) => era,
        Err(reply) => return reply.with_id(id),
    };
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("127.0.0.1");
    match name {
        "initialize" => initialize(id, &params),
        "server/discover" => Reply::result(
            id,
            era,
            json!({
                "supportedVersions": supported(),
                "capabilities": capabilities(),
                "_meta": { "io.modelcontextprotocol/serverInfo": server_info() },
                "instructions": INSTRUCTIONS,
            }),
        ),
        "ping" => Reply::result(id, era, json!({})),
        "tools/list" => Reply::result(id, era, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match call(api, &caller, host, name, arguments).await {
                Some(result) => Reply::result(id, era, result),
                None => Reply::error(
                    StatusCode::OK,
                    Some(id),
                    INVALID_PARAMS,
                    &format!("there is no tool named {}", clip(name)),
                    None,
                ),
            }
        }
        "resources/list" => match api
            .assistant_list_skills(&caller, ListSkills { collection: None })
            .await
        {
            Ok(skills) => Reply::result(
                id,
                era,
                cacheable(json!({ "resources": skill_resources(&skills) })),
            ),
            Err(e) => skill_error(id, e),
        },
        "resources/templates/list" => {
            Reply::result(id, era, cacheable(json!({ "resourceTemplates": [] })))
        }
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match api.assistant_read_skill_uri(&caller, uri).await {
                Ok(file) => {
                    let mut content = json!({ "uri": file.uri, "mimeType": file.mime_type });
                    match (file.text, file.base64) {
                        (Some(text), _) => content["text"] = json!(text),
                        (None, Some(blob)) => content["blob"] = json!(blob),
                        (None, None) => content["text"] = json!(""),
                    }
                    Reply::result(id, era, cacheable(json!({ "contents": [content] })))
                }
                Err(e) => skill_error(id, e),
            }
        }
        "skills/list" => match api.assistant_skill_entries(&caller).await {
            Ok(skills) => Reply::result(
                id,
                era,
                cacheable(json!({ "skills": skills.iter().map(skill_entry).collect::<Vec<_>>() })),
            ),
            Err(e) => skill_error(id, e),
        },
        "skills/get" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            match api.assistant_skill_entries(&caller).await {
                Ok(skills) => match skills.iter().find(|s| s.uri == uri) {
                    Some(skill) => {
                        Reply::result(id, era, cacheable(json!({ "skill": skill_entry(skill) })))
                    }
                    None => Reply::error(
                        StatusCode::OK,
                        Some(id),
                        INVALID_PARAMS,
                        &format!("No skill is served at {}", clip(uri)),
                        None,
                    ),
                },
                Err(e) => skill_error(id, e),
            }
        }
        _ => Reply::error(
            // A modern server says so with 404, so a client tells it from
            // an old endpoint; within a legacy session it is an ordinary error.
            if era == Era::Modern {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::OK
            },
            Some(id),
            METHOD_NOT_FOUND,
            "method not found",
            None,
        ),
    }
}

impl Reply {
    fn with_id(mut self, id: &Value) -> Self {
        if let Some(body) = self.body.as_mut() {
            body["id"] = id.clone();
        }
        self
    }
}

/// The bearer token of `Authorization`, if it has one.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|t| !t.is_empty())
}

/// Every revision served, newest first.
fn supported() -> Vec<&'static str> {
    MODERN.iter().chain(LEGACY.iter()).copied().collect()
}

fn server_info() -> Value {
    json!({ "name": "oikome", "title": "Oikome", "version": env!("CARGO_PKG_VERSION") })
}

/// Which era `method` is served in, checking what the request's headers
/// say against its body; a refusal as an error reply (its id added later).
fn era_of(headers: &HeaderMap, method: &str, params: &Value) -> Result<Era, Reply> {
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let mismatch = |what: &str| {
        Reply::error(
            StatusCode::BAD_REQUEST,
            None,
            HEADER_MISMATCH,
            &format!("header mismatch: {what}"),
            None,
        )
    };
    let declared = params
        .get("_meta")
        .and_then(|m| m.get(META_VERSION))
        .and_then(Value::as_str);
    let Some(version) = declared else {
        // Legacy: `initialize`, and the requests after it.
        return match header("mcp-protocol-version") {
            None => Ok(Era::Legacy),
            Some(v) if LEGACY.contains(&v) || method == "initialize" => Ok(Era::Legacy),
            Some(v) if MODERN.contains(&v) => {
                Err(mismatch("the request has no protocol version in _meta"))
            }
            Some(v) => Err(unsupported(v)),
        };
    };
    if header("mcp-protocol-version") != Some(version) {
        return Err(mismatch("MCP-Protocol-Version differs from the body's"));
    }
    if !MODERN.contains(&version) {
        return Err(unsupported(version));
    }
    if header("mcp-method") != Some(method) {
        return Err(mismatch("Mcp-Method differs from the body's method"));
    }
    if method == "tools/call" {
        let named = params.get("name").and_then(Value::as_str);
        let sent = header("mcp-name").and_then(decode_header);
        if named.is_none() || sent.as_deref() != named {
            return Err(mismatch("Mcp-Name differs from the tool called"));
        }
    }
    Ok(Era::Modern)
}

fn unsupported(requested: &str) -> Reply {
    Reply::error(
        StatusCode::BAD_REQUEST,
        None,
        UNSUPPORTED_VERSION,
        "Unsupported protocol version",
        Some(json!({ "supported": supported(), "requested": clip(requested) })),
    )
}

/// A header value as sent: plain, or `=?base64?…?=` for one that isn't.
fn decode_header(value: &str) -> Option<String> {
    match value
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        Some(encoded) => String::from_utf8(STANDARD.decode(encoded).ok()?).ok(),
        None => Some(value.to_string()),
    }
}

/// The legacy handshake: the client's revision when it is one served here,
/// else the newest legacy one; no session is kept.
fn initialize(id: &Value, params: &Value) -> Reply {
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = LEGACY
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(LEGACY[0]);
    Reply::result(
        id,
        Era::Legacy,
        json!({
            "protocolVersion": version,
            "capabilities": capabilities(),
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        }),
    )
}

/// What this server offers: tools, skill files as resources, and the
/// MCP Skills extension (`skills/list`, `skills/get`).
fn capabilities() -> Value {
    json!({
        "tools": { "listChanged": false },
        "resources": { "subscribe": false, "listChanged": false },
        "extensions": { SKILLS_EXTENSION: {} },
    })
}

/// A listing or read: how long it may be kept, by this agent only.
fn cacheable(mut result: Value) -> Value {
    result["ttlMs"] = json!(SKILLS_TTL_MS);
    result["cacheScope"] = json!("private");
    result
}

/// Every file of every skill, as MCP resources.
fn skill_resources(skills: &[oikome_api::SkillInfo]) -> Vec<Value> {
    let mut out = Vec::new();
    for skill in skills {
        for file in &skill.files {
            let uri = match skill.source {
                oikome_api::SkillSource::Owner => {
                    oikome_api::owner_skill_uri(&skill.name, &file.path)
                }
                _ => oikome_api::other_skill_uri(
                    skill.collection.as_deref(),
                    &skill.name,
                    &file.path,
                ),
            };
            let main = file.path == "SKILL.md";
            let mut resource = json!({
                "uri": uri,
                "name": if main { skill.name.clone() } else { format!("{}/{}", skill.name, file.path) },
                "mimeType": oikome_api::skill_mime_of(&file.path),
                "size": file.size,
            });
            if main {
                resource["description"] = json!(skill.description);
            }
            out.push(resource);
        }
    }
    out
}

/// A skill entry as the MCP Skills extension writes it.
fn skill_entry(skill: &oikome_api::McpSkill) -> Value {
    json!({
        "uri": skill.uri,
        "frontmatter": skill.frontmatter,
        "resources": match &skill.resources {
            Some(files) => json!(files),
            None => json!("dynamic"),
        },
    })
}

/// A failure of a skills method as a JSON-RPC error.
fn skill_error(id: &Value, e: ApiError) -> Reply {
    let code = match e.code {
        ErrorCode::NotFound | ErrorCode::Invalid | ErrorCode::PermissionDenied => INVALID_PARAMS,
        _ => INTERNAL_ERROR,
    };
    Reply::error(StatusCode::OK, Some(id), code, &e.message, None)
}

/// The tools an assistant has: reading only.
fn tools() -> Value {
    let read_only =
        json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false });
    json!([
        {
            "name": "list_collections",
            "title": "List collections",
            "description": "The collections in the owner's Oikome data center that you may read: each table's columns, how many rows it has, and the key columns that name one of its rows (for read_row).",
            "inputSchema": { "type": "object", "additionalProperties": false },
            "annotations": read_only,
        },
        {
            "name": "search",
            "title": "Search collections",
            "description": "Find rows with every word of the query in their text: words of three or more characters match inside words, case and accents aside, in any language (Chinese and Japanese too). Searches all the collections you may read, or one. Each hit names its collection, table and key (to open it with read_row), the column that matched, and an excerpt. Collections the owner prepared for AI also give passages of their documents (Markdown, text, code, PDF), best first: each names its document, headings, page and lines, with a chunkId to open it with read.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Plain words, up to 200 characters.", "maxLength": 200 },
                    "collection": { "type": "string", "description": "Only this collection." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "At most this many hits; 30 when left out." }
                },
                "required": ["query"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "read",
            "title": "Read a document",
            "description": "Read a document of a collection prepared for AI: a passage by its chunkId (from search) with `around` passages on either side, or lines (from 1, both inclusive) or characters of the document, on `page` for a PDF. At most 20,000 characters; totalChars says how long the whole text is.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "path": { "type": "string", "description": "The document's path in the collection, as search gives it." },
                    "chunkId": { "type": "string" },
                    "around": { "type": "integer", "minimum": 0, "maximum": 5, "description": "Passages on either side of the chunk; 1 when left out." },
                    "page": { "type": "integer", "minimum": 1 },
                    "lines": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 2, "maxItems": 2 },
                    "chars": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 2, "maxItems": 2 }
                },
                "required": ["collection", "path"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "read_row",
            "title": "Read a row",
            "description": "One row of a table, by its key: the values of the table's key columns, in order, as list_collections and search give them. Text, numbers and dates come as fields; a photo comes as an image.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "table": { "type": "string" },
                    "key": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 8 }
                },
                "required": ["collection", "table", "key"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "describe_table",
            "title": "Describe a table",
            "description": "The type, format and columns you may read in one table of a collection: managed, external, foreign or view; the data-source format when known; and each column's physical type, whether it can be empty, and the type charts read it as. Use this before chart when the table's columns are not already known.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "table": { "type": "string" }
                },
                "required": ["collection", "table"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "list_skills",
            "title": "List skills",
            "description": "Skills you may use: Oikome's own (how to answer from this data center and cite it), the owner's own skills (source owner), then folders with SKILL.md in your collections prepared for AI (source collection). Each has its collection, name, description, URI and files with SHA-256 digests. Read one with get_skill when its description fits the task, or install it with download_skill.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string", "description": "Only this collection's skills." }
                },
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "list_charts",
            "title": "List analysis tables",
            "description": "The analysis tables of the collections you may read (tables Oikome made of a folder's CSV, Parquet, JSON Lines and spreadsheet files, and datasets read where they are): each one's columns with what they hold (number, time, text), its rows, and the charts kept with it. Chart one with chart.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string", "description": "Only this collection's tables." }
                },
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "chart",
            "title": "Compute a chart",
            "description": "What a chart of an analysis table shows, computed by Oikome from its description (never SQL). The rows are grouped by the time at its grain and every dimension together; within each group, every value of the pivots is a series (a table's column); each metric is totalled for every group and series. The answer names what the groups are keyed by (columns: the time with its grain, then the dimensions), lists the series (a value of the pivots and a metric, by its place) and the groups (a value of each column and a total for each series; with the time alone, periods with no rows keep their place), how many rows the filters keep, whether more groups were found than given, and the DuckDB query it ran. With no time, dimension, pivot or metric, it gives the rows themselves (up to 200).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "table": { "type": "string" },
                    "spec": chart_spec_schema()
                },
                "required": ["collection", "table", "spec"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "save_chart",
            "title": "Save a chart",
            "description": "Keep a chart with an analysis table, under a name, for the owner: it appears in the table's Analysis view beside the others, marked as made by you, and the owner can change or remove it. It must be a chart chart can compute. Saved again under the same name, your own chart is replaced; a name another chart has is refused. Save only what the owner asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "table": { "type": "string" },
                    "name": { "type": "string", "description": "What the owner will see it called, up to 80 characters.", "maxLength": 80 },
                    "spec": chart_spec_schema()
                },
                "required": ["collection", "table", "name", "spec"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "get_skill",
            "title": "Get a skill",
            "description": "A skill's SKILL.md (its instructions), or another of its files by path (up to 1 MB), with its size and SHA-256: text when it is UTF-8, else base64. Leave collection out for Oikome's own skill and the owner's skills. Scripts are returned as files; nothing is run.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "name": { "type": "string" },
                    "file": { "type": "string", "description": "A path from the skill's files; SKILL.md when left out." }
                },
                "required": ["name"],
                "additionalProperties": false
            },
            "annotations": read_only,
        },
        {
            "name": "download_skill",
            "title": "Download a skill",
            "description": "A link to a ZIP of a whole skill, for installing it where your client keeps skills. The ZIP holds one folder named after the skill, with SKILL.md and its files. Fetch it on this computer within 10 minutes; it works once (for example: curl -fsS -o skill.zip '<url>'). Unzip it into your skills folder: ~/.agents/skills for Codex, Gemini CLI, Kimi Code, OpenCode and Cursor, ~/.claude/skills for Claude Code, ~/.copilot/skills for GitHub Copilot. Leave collection out for Oikome's own skill and the owner's skills. Install only what the owner asked for; nothing is run.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "name": { "type": "string" }
                },
                "required": ["name"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
        },
        {
            "name": "tag_files",
            "title": "Tag files",
            "description": "Add or remove tags on files of a collection the owner allowed you to organize. Changes only the owner's tags, never a file's content, name or place. Call list_collections first to see the collections and whether you may organize them. The owner sees each run in Activity and can undo it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Files of the collection, by their relative path." },
                    "add": { "type": "array", "items": { "type": "string" }, "description": "Tags to add." },
                    "remove": { "type": "array", "items": { "type": "string" }, "description": "Tags to take away." }
                },
                "required": ["collection", "paths"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "set_favorite",
            "title": "Mark favorites",
            "description": "Mark files of a collection the owner allowed you to organize as favorites, or take the mark away. The owner sees each run in Activity and can undo it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Files of the collection, by their relative path." },
                    "favorite": { "type": "boolean", "description": "True to mark them, false to take the mark away." }
                },
                "required": ["collection", "paths", "favorite"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "save_collection",
            "title": "Save a collection",
            "description": "Save files of a collection the owner allowed you to organize as a collection of their own: keep it updated as files match its conditions, or keep only the files it has now (or the explicit paths). Nothing is copied from the files. The owner sees each run in Activity and can undo it. Save only what the owner asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "collection": { "type": "string", "description": "The collection whose files the new collection draws from." },
                    "name": { "type": "string", "description": "What the owner will see the new collection called, up to 64 characters.", "maxLength": 64 },
                    "folder": { "type": "string", "description": "Only files in this folder." },
                    "tags": { "type": "array", "items": { "type": "string" }, "description": "Only files that have all these tags." },
                    "favorite": { "type": "boolean", "description": "Only favorites when true." },
                    "kind": { "type": "string", "enum": ["image", "note", "table", "dataset", "other"], "description": "Only files of this kind." },
                    "updated": { "type": "boolean", "description": "True: keep updated as files change. False: only the files it has now." },
                    "paths": { "type": "array", "items": { "type": "string" }, "description": "Only these files, by relative path; with updated false only." }
                },
                "required": ["collection", "name", "updated"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
        }
    ])
}

/// A chart's description, as the tools take it (`ChartSpec`).
fn chart_spec_schema() -> Value {
    let dimension = json!({
        "type": "object",
        "properties": { "column": { "type": "string", "description": "Any column but the chart's time: text, a number by its values, a date by its days." } },
        "required": ["column"],
        "additionalProperties": false
    });
    json!({
        "type": "object",
        "description": "A chart, described. The rows are grouped by the time at its grain and every dimension together; the groups are in the time's own order unless sort orders them (by metrics or columns along, rule by rule), and limit (1000 when left out) cuts them. To look into a period, filter on it (period) and choose a finer grain; to break a group down, filter on its values and group by another column.",
        "properties": {
            "chart": { "enum": ["table", "column", "bar", "line", "area", "pie", "treemap", "funnel"], "description": "How the owner sees it drawn. A funnel's stages are the values of its one dimension (its first metric, the largest first) or, with no dimension, its metrics in their order." },
            "time": {
                "type": "object",
                "description": "The chart's time: a column of time (a date or a timestamp), at a grain, over a range. Its grain is how finely time is seen, not another dimension.",
                "properties": {
                    "column": { "type": "string" },
                    "grain": { "enum": ["year", "quarter", "month", "week", "day", "hour", "minute", "second"], "description": "hour, minute and second for a timestamp only." },
                    "range": { "enum": ["all", "today", "yesterday", "last7Days", "last30Days", "last90Days", "last365Days", "thisWeek", "lastWeek", "thisMonth", "lastMonth", "thisQuarter", "lastQuarter", "thisYear", "lastYear", "last", "custom"], "description": "all when left out. Recent days include today; this/last week, month, quarter and year are whole calendar periods; last is the last count of unit, today included; custom is from from to to." },
                    "from": { "type": "string", "description": "The first day of a custom range: 2026-08-01, or a moment of a timestamp: 2026-08-01 18:30. Either end may be left out." },
                    "to": { "type": "string", "description": "The last day of a custom range, itself included, or a moment." },
                    "count": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "With last: how many of unit." },
                    "unit": { "enum": ["day", "week", "month", "year"], "description": "With last." },
                    "latest": { "type": "boolean", "description": "Count a relative range back from the latest day in the data instead of today." }
                },
                "required": ["column", "grain"],
                "additionalProperties": false
            },
            "dimensions": { "type": "array", "items": dimension, "maxItems": 4, "description": "Columns the rows are grouped by, all together, with the time." },
            "pivots": { "type": "array", "items": dimension, "maxItems": 2, "description": "Dimensions laid across each group, as a BI tool's pivot: each value is a series of a chart (its colour) or a column of a table." },
            "metrics": {
                "type": "array",
                "maxItems": 8,
                "description": "What is totalled; the same column may be totalled several ways. Grouped with no metric, rows are counted.",
                "items": {
                    "type": "object",
                    "properties": {
                        "column": { "type": "string", "description": "Left out to count rows." },
                        "aggregate": { "enum": ["sum", "average", "median", "min", "max", "count", "distinct"], "description": "count and distinct work on any column; the others on numbers." },
                        "show": {
                            "enum": ["shareOfAll", "shareOfRow", "shareOfColumn", "valueOfPrevious", "changeFromPrevious", "growthFromPrevious", "valueOfWeekBefore", "changeFromWeekBefore", "growthFromWeekBefore", "valueOfMonthBefore", "changeFromMonthBefore", "growthFromMonthBefore", "valueOfYearBefore", "changeFromYearBefore", "growthFromYearBefore", "runningTotal", "movingAverage", "rank"],
                            "description": "How the total is shown beside the others on the chart: a share of all, of its row or of its column (a fraction, 0.25 for a quarter); compared with an earlier period, as that period's value (valueOf…), the difference (changeFrom…) or the difference as a fraction of it (growthFrom…), against the period before at the time's grain (…Previous), the same day a week or a month before (…WeekBefore, …MonthBefore; by the day only) or the same period a year before (…YearBefore) (these need a time by the day or coarser); a running total; a moving average of three; its rank, largest first. Left out, the total as it is."
                        }
                    },
                    "required": ["aggregate"],
                    "additionalProperties": false
                }
            },
            "filters": {
                "type": "array",
                "maxItems": 12,
                "description": "Which rows count, one kind each: values to keep (as text), or with exclude the values to leave out; a range of a number (min, max); text that matches (text); the empty values or the others (empty); days of a column of time (dates); or one period of a column of time (period).",
                "items": {
                    "type": "object",
                    "properties": {
                        "column": { "type": "string" },
                        "values": { "type": "array", "items": { "type": "string" }, "maxItems": 500 },
                        "exclude": { "type": "boolean", "description": "With values: keep the rows whose value is none of them (empty ones too). With min and max: the rows outside them (min = max = v with exclude is ≠ v)." },
                        "min": { "type": "string" },
                        "max": { "type": "string" },
                        "minExclusive": { "type": "boolean", "description": "min itself left out: > instead of ≥." },
                        "maxExclusive": { "type": "boolean", "description": "max itself left out: < instead of ≤." },
                        "text": {
                            "type": "object",
                            "description": "Text that matches, whatever its case; a text column only.",
                            "properties": { "match": { "enum": ["contains", "notContains", "startsWith", "endsWith"] }, "value": { "type": "string" } },
                            "required": ["match", "value"],
                            "additionalProperties": false
                        },
                        "empty": { "type": "boolean", "description": "true for the empty values (and empty text), false for the others." },
                        "dates": {
                            "type": "object",
                            "description": "Days of a column of time, as the time's range has them; from and to only with custom.",
                            "properties": {
                                "range": { "enum": ["all", "today", "yesterday", "last7Days", "last30Days", "last90Days", "last365Days", "thisWeek", "lastWeek", "thisMonth", "lastMonth", "thisQuarter", "lastQuarter", "thisYear", "lastYear", "last", "custom"] },
                                "from": { "type": "string" },
                                "to": { "type": "string" },
                                "count": { "type": "integer", "minimum": 1, "maximum": 1000 },
                                "unit": { "enum": ["day", "week", "month", "year"] },
                                "latest": { "type": "boolean" }
                            },
                            "required": ["range"],
                            "additionalProperties": false
                        },
                        "period": {
                            "type": "object",
                            "description": "A period as the answer writes it at its grain: 2026, 2026Q3, 2026-08, 2026-W32 (an ISO week), 2026-08-05, 2026-08-05 22, 2026-08-05 22:04, 2026-08-05 22:05:30.",
                            "properties": { "grain": { "enum": ["year", "quarter", "month", "week", "day", "hour", "minute", "second"] }, "key": { "type": "string" } },
                            "required": ["grain", "key"],
                            "additionalProperties": false
                        }
                    },
                    "required": ["column"],
                    "additionalProperties": false
                }
            },
            "metricFilters": {
                "type": "array",
                "maxItems": 12,
                "description": "Groups kept by a metric's total, after grouping (SQL's HAVING): the metric by its place in metrics, and a range with either end open.",
                "items": {
                    "type": "object",
                    "properties": { "metric": { "type": "integer", "minimum": 0 }, "min": { "type": "string" }, "max": { "type": "string" }, "minExclusive": { "type": "boolean" }, "maxExclusive": { "type": "boolean" }, "exclude": { "type": "boolean" } },
                    "required": ["metric"],
                    "additionalProperties": false
                }
            },
            "sort": {
                "type": "array",
                "maxItems": 8,
                "description": "How the groups along the chart (its time and dimensions) are ordered, rule by rule: the first orders them, each next one orders what those before leave equal. A rule is by a metric (its place in metrics, totalled over the whole group) or by a column along the chart (the time or a dimension) by its own values. Left out, they are in the time's own order, then their values'.",
                "items": {
                    "type": "object",
                    "properties": {
                        "metric": { "type": "integer", "minimum": 0 },
                        "column": { "type": "string" },
                        "descending": { "type": "boolean" }
                    },
                    "additionalProperties": false
                }
            },
            "limit": { "oneOf": [{ "type": "integer", "minimum": 1 }, { "const": "all" }], "description": "How many groups along the chart (its time and dimensions) to show, the first in the chart's order; 1000 when left out, \"all\" for every one of them." }
        },
        "required": ["chart"],
        "additionalProperties": false
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChartArgs {
    collection: String,
    table: String,
    spec: ChartSpec,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveChartArgs {
    collection: String,
    table: String,
    name: String,
    spec: ChartSpec,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    query: String,
    collection: Option<String>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadRowArgs {
    collection: String,
    table: String,
    key: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescribeTableArgs {
    collection: String,
    table: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadArgs {
    collection: String,
    path: String,
    chunk_id: Option<String>,
    around: Option<u32>,
    page: Option<u32>,
    lines: Option<(u32, u32)>,
    chars: Option<(u64, u64)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListSkillsArgs {
    collection: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GetSkillArgs {
    collection: Option<String>,
    name: String,
    file: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TagFilesArgs {
    collection: String,
    paths: Vec<String>,
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetFavoriteArgs {
    collection: String,
    paths: Vec<String>,
    favorite: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveCollectionArgs {
    collection: String,
    name: String,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    kind: Option<FileKind>,
    updated: bool,
    #[serde(default)]
    paths: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DownloadSkillArgs {
    collection: Option<String>,
    name: String,
}

/// Run tool `name` as `caller`, reached at `host`: its result, a failure
/// the model can act on as an error result, or `None` for a tool there
/// isn't.
async fn call(
    api: &Api,
    caller: &Caller,
    host: &str,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let done = match name {
        "list_collections" => match args::<NoArgs>(arguments) {
            Ok(NoArgs {}) => match api
                .assistant_collections(caller, oikome_api::Empty {})
                .await
            {
                Ok(collections) => {
                    let saved_filters = api
                        .assistant_saved_filters(caller)
                        .await
                        .unwrap_or_default();
                    Ok(structured(
                        json!({ "collections": collections, "savedFilters": saved_filters }),
                    ))
                }
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
        "search" => match args::<SearchArgs>(arguments) {
            Ok(a) => {
                let search = Search {
                    query: a.query,
                    collection: a.collection,
                    limit: a.limit,
                };
                api.assistant_search(caller, search).await.map(|found| {
                    // Where the words are is for the owner's page; the
                    // model reads the excerpt.
                    let hits: Vec<Value> = found
                        .hits
                        .iter()
                        .map(|h| {
                            json!({
                                "collection": h.collection,
                                "table": h.table,
                                "key": h.key,
                                "column": h.column,
                                "excerpt": h.excerpt,
                            })
                        })
                        .collect();
                    let skipped: Vec<&String> =
                        found.skipped.iter().map(|s| &s.collection).collect();
                    structured(
                        json!({ "hits": hits, "passages": found.passages, "notSearched": skipped }),
                    )
                })
            }
            Err(e) => Err(e),
        },
        "describe_table" => match args::<DescribeTableArgs>(arguments) {
            Ok(a) => api
                .assistant_describe_table(
                    caller,
                    oikome_api::TableRef {
                        space: a.collection,
                        table: a.table,
                    },
                )
                .await
                .map(|table| structured(json!(table))),
            Err(e) => Err(e),
        },
        "read" => match args::<ReadArgs>(arguments) {
            Ok(a) => api
                .assistant_read_knowledge(
                    caller,
                    ReadKnowledge {
                        collection: a.collection,
                        path: a.path,
                        chunk_id: a.chunk_id,
                        around: a.around,
                        page: a.page,
                        lines: a.lines,
                        chars: a.chars,
                    },
                )
                .await
                .map(|text| structured(json!(text))),
            Err(e) => Err(e),
        },
        "list_skills" => match args::<ListSkillsArgs>(arguments) {
            Ok(a) => api
                .assistant_list_skills(
                    caller,
                    ListSkills {
                        collection: a.collection,
                    },
                )
                .await
                .map(|skills| structured(json!({ "skills": skills }))),
            Err(e) => Err(e),
        },
        "get_skill" => match args::<GetSkillArgs>(arguments) {
            Ok(a) => api
                .assistant_get_skill(
                    caller,
                    GetSkill {
                        collection: a.collection,
                        name: a.name,
                        file: a.file,
                    },
                )
                .await
                .map(|skill| structured(json!(skill))),
            Err(e) => Err(e),
        },
        "download_skill" => match args::<DownloadSkillArgs>(arguments) {
            Ok(a) => api
                .assistant_download_skill(
                    caller,
                    GetSkill {
                        collection: a.collection,
                        name: a.name,
                        file: None,
                    },
                )
                .await
                .map(|ticket| {
                    structured(json!({
                        "url": format!("http://{host}{}", ticket.path),
                        "name": ticket.name,
                        "files": ticket.files,
                        "bytes": ticket.bytes,
                        "expiresAtMs": ticket.expires_at_ms,
                    }))
                }),
            Err(e) => Err(e),
        },
        "list_charts" => match args::<ListSkillsArgs>(arguments) {
            Ok(a) => api
                .assistant_charts(
                    caller,
                    ListSkills {
                        collection: a.collection,
                    },
                )
                .await
                .map(|tables| structured(json!({ "tables": tables }))),
            Err(e) => Err(e),
        },
        "chart" => match args::<ChartArgs>(arguments) {
            Ok(a) => api
                .assistant_chart(
                    caller,
                    AssistantChart {
                        collection: a.collection,
                        table: a.table,
                        spec: a.spec,
                    },
                )
                .await
                .map(|result| structured(json!(result))),
            Err(e) => Err(e),
        },
        "save_chart" => match args::<SaveChartArgs>(arguments) {
            Ok(a) => api
                .assistant_save_chart(
                    caller,
                    AssistantSaveChart {
                        collection: a.collection,
                        table: a.table,
                        name: a.name,
                        spec: a.spec,
                    },
                )
                .await
                .map(|view| structured(json!({ "saved": { "id": view.id, "name": view.name } }))),
            Err(e) => Err(e),
        },
        "read_row" => match args::<ReadRowArgs>(arguments) {
            Ok(a) => {
                let (collection, table, key) = (a.collection, a.table, a.key);
                api.assistant_read_row(
                    caller,
                    ReadRow {
                        space: collection.clone(),
                        table: table.clone(),
                        key: key.clone(),
                    },
                )
                .await
                .and_then(|rows| row_result(&collection, &table, &key, &rows.ipc))
            }
            Err(e) => Err(e),
        },
        "tag_files" => match args::<TagFilesArgs>(arguments) {
            Ok(a) => api
                .assistant_tag_files(
                    caller,
                    EditTags {
                        space: a.collection,
                        paths: a.paths,
                        add: a.add,
                        remove: a.remove,
                    },
                )
                .await
                .map(|_| structured(json!({ "ok": true }))),
            Err(e) => Err(e),
        },
        "set_favorite" => match args::<SetFavoriteArgs>(arguments) {
            Ok(a) => api
                .assistant_set_favorite(
                    caller,
                    SetFavorite {
                        space: a.collection,
                        paths: a.paths,
                        favorite: a.favorite,
                    },
                )
                .await
                .map(|_| structured(json!({ "ok": true }))),
            Err(e) => Err(e),
        },
        "save_collection" => match args::<SaveCollectionArgs>(arguments) {
            Ok(a) => api
                .assistant_save_collection(
                    caller,
                    SaveFilter {
                        name: a.name,
                        source: a.collection,
                        folder: a.folder,
                        tags: a.tags,
                        favorite: a.favorite,
                        kind: a.kind,
                        updated: a.updated,
                        paths: a.paths,
                    },
                )
                .await
                .map(|saved| {
                    structured(json!({ "saved": { "name": saved.name, "files": saved.files } }))
                }),
            Err(e) => Err(e),
        },
        _ => return None,
    };
    Some(match done {
        Ok(result) => result,
        Err(e) => tool_error(&e),
    })
}

fn args<T: for<'de> Deserialize<'de>>(arguments: Value) -> Result<T, ApiError> {
    serde_json::from_value(arguments).map_err(|e| ApiError::invalid(format!("arguments: {e}")))
}

/// A result as structured content, with the same JSON as text for clients
/// that read only text.
fn structured(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();
    json!({ "content": [{ "type": "text", "text": text }], "structuredContent": value })
}

/// A failure as a tool result the model can read and act on; what went
/// wrong inside stays in the node's log.
fn tool_error(e: &ApiError) -> Value {
    let text = match e.code {
        ErrorCode::Internal => "Something went wrong reading this; try again.".to_string(),
        _ => e.message.clone(),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// One row read: its fields as JSON, and a picture in it as an image.
fn row_result(
    collection: &str,
    table: &str,
    key: &[String],
    ipc: &[u8],
) -> Result<Value, ApiError> {
    let batches: Vec<RecordBatch> =
        arrow_ipc::reader::StreamReader::try_new(Cursor::new(ipc), None)
            .map_err(ApiError::internal)?
            .collect::<Result<_, _>>()
            .map_err(ApiError::internal)?;
    let Some(batch) = batches.iter().find(|b| b.num_rows() > 0) else {
        return Err(ApiError::not_found(format!(
            "No such row in {collection}.{table}"
        )));
    };
    let mut fields = Map::new();
    let mut images = Vec::new();
    for (column, field) in batch.columns().iter().zip(batch.schema().fields()) {
        let value = match value_at(column.as_ref(), 0) {
            Cell::Json(v) => v,
            Cell::Bytes(bytes) => match image_type(&bytes) {
                Some(mime) if bytes.len() <= MAX_IMAGE_BYTES => {
                    images.push(json!({ "type": "image", "data": STANDARD.encode(&bytes), "mimeType": mime }));
                    json!(format!("{mime} image, shown below"))
                }
                Some(mime) => json!(format!(
                    "{mime} image of {} bytes, too large to send",
                    bytes.len()
                )),
                None => json!(format!("{} bytes", bytes.len())),
            },
        };
        fields.insert(field.name().clone(), value);
    }
    let value = json!({ "collection": collection, "table": table, "key": key, "fields": fields });
    let mut result = structured(value);
    if let Some(content) = result["content"].as_array_mut() {
        content.extend(images);
    }
    Ok(result)
}

enum Cell {
    Json(Value),
    Bytes(Vec<u8>),
}

/// The value at `row` of `array`: numbers and booleans as JSON, bytes as
/// they are, anything else (text, dates, times) as its text.
fn value_at(array: &dyn Array, row: usize) -> Cell {
    if array.is_null(row) {
        return Cell::Json(Value::Null);
    }
    match array.data_type() {
        DataType::Binary => return Cell::Bytes(array.as_binary::<i32>().value(row).to_vec()),
        DataType::LargeBinary => return Cell::Bytes(array.as_binary::<i64>().value(row).to_vec()),
        DataType::BinaryView => return Cell::Bytes(array.as_binary_view().value(row).to_vec()),
        DataType::Boolean => return Cell::Json(json!(array.as_boolean().value(row))),
        _ => {}
    }
    let text = ArrayFormatter::try_new(array, &FormatOptions::default())
        .map(|f| f.value(row).to_string())
        .unwrap_or_default();
    if array.data_type().is_integer() || array.data_type().is_floating() {
        if let Ok(number) = serde_json::from_str::<serde_json::Number>(&text) {
            return Cell::Json(Value::Number(number));
        }
    }
    Cell::Json(Value::String(text))
}

/// The image type of `bytes`, from their first bytes.
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// At most 64 characters of something a client sent, for a message.
fn clip(text: &str) -> String {
    text.chars().take(64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    /// A modern request's params: `extra` and its `_meta`.
    fn modern(extra: Value) -> Value {
        let mut params = json!({ "_meta": { META_VERSION: "2026-07-28" } });
        if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        params
    }

    #[test]
    fn a_modern_request_must_say_the_same_in_its_headers() {
        let params = modern(json!({ "name": "search" }));
        let ok = headers(&[
            ("mcp-protocol-version", "2026-07-28"),
            ("mcp-method", "tools/call"),
            ("mcp-name", "search"),
        ]);
        assert_eq!(era_of(&ok, "tools/call", &params).ok(), Some(Era::Modern));
        // The name may come encoded.
        let encoded = format!("=?base64?{}?=", STANDARD.encode("search"));
        let ok = headers(&[
            ("mcp-protocol-version", "2026-07-28"),
            ("mcp-method", "tools/call"),
            ("mcp-name", &encoded),
        ]);
        assert_eq!(era_of(&ok, "tools/call", &params).ok(), Some(Era::Modern));
        for bad in [
            headers(&[
                ("mcp-protocol-version", "2026-07-28"),
                ("mcp-method", "tools/call"),
            ]),
            headers(&[
                ("mcp-protocol-version", "2026-07-28"),
                ("mcp-method", "tools/list"),
                ("mcp-name", "search"),
            ]),
            headers(&[
                ("mcp-protocol-version", "2026-07-28"),
                ("mcp-method", "tools/call"),
                ("mcp-name", "read_row"),
            ]),
            headers(&[("mcp-method", "tools/call"), ("mcp-name", "search")]),
        ] {
            let reply = era_of(&bad, "tools/call", &params).expect_err("refused");
            assert_eq!(reply.status, StatusCode::BAD_REQUEST);
            assert_eq!(reply.body.unwrap()["error"]["code"], HEADER_MISMATCH);
        }
    }

    #[test]
    fn versions_not_served_are_named_with_those_that_are() {
        let params = json!({ "_meta": { META_VERSION: "1900-01-01" } });
        let sent = headers(&[
            ("mcp-protocol-version", "1900-01-01"),
            ("mcp-method", "tools/list"),
        ]);
        let reply = era_of(&sent, "tools/list", &params).expect_err("refused");
        let body = reply.body.unwrap();
        assert_eq!(body["error"]["code"], UNSUPPORTED_VERSION);
        assert_eq!(body["error"]["data"]["supported"][0], "2026-07-28");
        // A legacy client: no `_meta`, an old header or none.
        for sent in [
            headers(&[]),
            headers(&[("mcp-protocol-version", "2025-06-18")]),
        ] {
            assert_eq!(
                era_of(&sent, "tools/list", &json!({})).ok(),
                Some(Era::Legacy)
            );
        }
        let old = headers(&[("mcp-protocol-version", "2024-01-01")]);
        assert!(era_of(&old, "tools/list", &json!({})).is_err());
    }

    #[test]
    fn initialize_settles_on_a_legacy_revision() {
        let id = json!(1);
        let reply = initialize(&id, &json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(
            reply.body.unwrap()["result"]["protocolVersion"],
            "2025-06-18"
        );
        let reply = initialize(&id, &json!({ "protocolVersion": "2099-01-01" }));
        let body = reply.body.unwrap();
        assert_eq!(body["result"]["protocolVersion"], LEGACY[0]);
        // Skill files as resources, and the MCP Skills extension.
        let offered = &body["result"]["capabilities"];
        assert!(offered["resources"].is_object());
        assert!(offered["extensions"][SKILLS_EXTENSION].is_object());
    }

    #[test]
    fn only_saving_a_chart_and_the_organizing_tools_change_anything() {
        let names: Vec<String> = tools()
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "list_collections",
                "search",
                "read",
                "read_row",
                "describe_table",
                "list_skills",
                "list_charts",
                "chart",
                "save_chart",
                "get_skill",
                "download_skill",
                "tag_files",
                "set_favorite",
                "save_collection"
            ]
        );
        for tool in tools().as_array().unwrap() {
            let writes = matches!(
                tool["name"].as_str().unwrap(),
                "save_chart" | "tag_files" | "set_favorite" | "save_collection"
            );
            assert_eq!(
                tool["annotations"]["readOnlyHint"], !writes,
                "{}",
                tool["name"]
            );
            assert_eq!(
                tool["annotations"]["destructiveHint"],
                tool["name"] == "tag_files",
                "{}",
                tool["name"]
            );
        }
    }

    #[test]
    fn bearer_tokens_are_read_from_authorization() {
        assert_eq!(
            bearer(&headers(&[("authorization", "Bearer oik_x")])),
            Some("oik_x")
        );
        assert_eq!(
            bearer(&headers(&[("authorization", "bearer  oik_x ")])),
            Some("oik_x")
        );
        assert_eq!(bearer(&headers(&[("authorization", "Basic abc")])), None);
        assert_eq!(bearer(&headers(&[("authorization", "Bearer ")])), None);
        assert_eq!(bearer(&headers(&[])), None);
    }

    #[test]
    fn requests_beyond_the_limit_wait() {
        let calls = Calls::default();
        for _ in 0..MAX_CALLS {
            assert!(calls.allow("a"));
        }
        assert!(!calls.allow("a"));
        assert!(calls.allow("b"));
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        assert_eq!(image_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(image_type(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(image_type(b"hello"), None);
    }
}
