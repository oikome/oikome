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

//! The Oikome peer protocol on top of Arrow Flight (architecture v3 §9).
//!
//! | Flight call | Request | Response |
//! |-------------|---------|----------|
//! | `DoAction("oikome.list_tables")` | [`ListTablesRequest`] (JSON) | [`ListTablesResponse`] (JSON) |
//! | `GetSchema` | descriptor path `[space, table]` | the relation's schema as the caller sees it |
//! | `DoGet` | ticket [`QueryTicket`] (JSON) | Arrow record batches |
//! | `DoAction("oikome.snapshot")` | [`SnapshotRequest`] (JSON) | [`SnapshotResponse`] (JSON) |
//! | `DoAction("oikome.fetch_file")` | [`FetchFileRequest`] (JSON) | the file's bytes, in chunks of [`FILE_CHUNK_BYTES`] |
//! | `DoAction("oikome.list_skills")` | [`ListSkillsRequest`] (JSON) | [`ListSkillsResponse`] (JSON) |
//! | `DoAction("oikome.get_skill")` | [`GetSkillRequest`] (JSON) | a [`SharedSkill`] (JSON), then its files' bytes in order, in chunks of [`FILE_CHUNK_BYTES`] |
//!
//! `DoGet`, `GetSchema` and `oikome.list_tables` need `space/query`;
//! `oikome.snapshot` and `oikome.fetch_file` (subscription, §5.3) need
//! `space/read`. Data files are named by their BLAKE3 hash, never by a path
//! on the owner. `oikome.list_skills` and `oikome.get_skill` (Agents ›
//! Skills) need only that the caller be one of the owner's contacts: their
//! UCAN is one the caller issued to the owner, naming no capability.
//!
//! Every call carries two headers: [`HEADER_UCAN`], the capability token,
//! and [`HEADER_AUTH`], an [`AuthRequest`](oikome_identity::AuthRequest)
//! signing the call's [`digest`]. The SQL in a ticket is in the *owner's*
//! namespace (`<space>.<table>` on the owner node); the owner parses and
//! rewrites it with its own semantic layer before any engine sees it.

use std::io::Cursor;

use arrow_schema::{ArrowError, Schema, SchemaRef};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use oikome_identity::Did;
use serde::{Deserialize, Serialize};

pub mod webrtc;

/// Header carrying the signed request (base64url JSON `AuthRequest`).
pub const HEADER_AUTH: &str = "x-oikome-auth";
/// Header carrying the UCAN.
pub const HEADER_UCAN: &str = "x-oikome-ucan";

/// `DoAction` type listing the relations of a Space the caller may read.
pub const ACTION_LIST_TABLES: &str = "oikome.list_tables";
/// `DoAction` type returning the current snapshot of a Space's tables.
pub const ACTION_SNAPSHOT: &str = "oikome.snapshot";
/// `DoAction` type streaming one data file of a snapshot.
pub const ACTION_FETCH_FILE: &str = "oikome.fetch_file";
/// `DoAction` type listing the compute methods a node offers the caller.
pub const ACTION_COMPUTE_METHODS: &str = "oikome.compute_methods";
/// `DoAction` type pairing one of the owner's devices.
pub const ACTION_PAIR_DEVICE: &str = "oikome.pair_device";
/// `DoAction` type calling the read-only API of an owner's device.
pub const ACTION_DEVICE: &str = "oikome.device";
/// `DoAction` type handing a contact an invite its sender made for it.
pub const ACTION_DELIVER_INVITE: &str = "oikome.deliver_invite";
/// `DoAction` type listing the skills the owner shows the calling contact.
pub const ACTION_LIST_SKILLS: &str = "oikome.list_skills";
/// `DoAction` type streaming one of those skills, files and all.
pub const ACTION_GET_SKILL: &str = "oikome.get_skill";

/// Method names bound into the request digest.
pub const METHOD_DO_GET: &str = "do_get";
pub const METHOD_GET_SCHEMA: &str = "get_schema";
pub const METHOD_LIST_TABLES: &str = "do_action:oikome.list_tables";
pub const METHOD_SNAPSHOT: &str = "do_action:oikome.snapshot";
pub const METHOD_FETCH_FILE: &str = "do_action:oikome.fetch_file";
pub const METHOD_COMPUTE: &str = "do_exchange:oikome.compute";
pub const METHOD_COMPUTE_METHODS: &str = "do_action:oikome.compute_methods";
pub const METHOD_PAIR_DEVICE: &str = "do_action:oikome.pair_device";
pub const METHOD_DEVICE: &str = "do_action:oikome.device";
pub const METHOD_DELIVER_INVITE: &str = "do_action:oikome.deliver_invite";
pub const METHOD_LIST_SKILLS: &str = "do_action:oikome.list_skills";
pub const METHOD_GET_SKILL: &str = "do_action:oikome.get_skill";
/// Public-share browser methods. A one-time signature challenge replaces UCAN here.
pub const METHOD_PUBLIC_CHALLENGE: &str = "public_challenge";
pub const METHOD_PUBLIC_VERIFY: &str = "public_verify";
pub const METHOD_PUBLIC_QUERY: &str = "public_query";

/// Size of the chunks `oikome.fetch_file` streams a file in.
pub const FILE_CHUNK_BYTES: usize = 1 << 20;

/// Largest SQL text accepted in a ticket.
pub const MAX_SQL_BYTES: usize = 1 << 20;
/// Largest identifier (Space or table name) accepted.
pub const MAX_IDENTIFIER_BYTES: usize = 128;
/// Largest table name accepted: a file's table is named by the file, whose
/// name a file system keeps to 255 bytes.
pub const MAX_TABLE_NAME_BYTES: usize = 255;

/// `DoGet` ticket: one query in the owner's namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryTicket {
    pub sql: String,
}

/// Largest `oikome.deliver_invite` body accepted: an invite code is a
/// token and a little more.
pub const MAX_INVITE_BODY_BYTES: usize = 20 * 1024;

/// `oikome.deliver_invite` request body: the invite code, as it would be
/// pasted. The call's UCAN is the code's token, so the request is signed
/// over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliverInviteRequest {
    pub code: String,
}

/// Why an `oikome.deliver_invite` was turned away when too many invites
/// wait there already: carried in the refusal's [`DeviceFailure`], so the
/// sender tells its owner instead of saying it wasn't reached.
pub const REASON_INVITES_FULL: &str = "invites_too_many";

/// Largest `oikome.list_skills` or `oikome.get_skill` body accepted: the
/// skills the caller got from the owner, each a name and a digest.
pub const MAX_SKILLS_BODY_BYTES: usize = 256 * 1024;
/// At most this many skills got from one contact are reported back to it.
pub const MAX_GOT_SKILLS: usize = 1000;

/// A skill the caller got from the owner before: its name and the digest of
/// the whole skill it got ([`SharedSkill::sha256`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GotSkill {
    pub name: String,
    pub sha256: String,
}

/// `oikome.list_skills` request body: the skills the caller got from the
/// owner, so the owner sees who has which version, wherever they got it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListSkillsRequest {
    #[serde(default)]
    pub got: Vec<GotSkill>,
}

/// One file of a shared skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedSkillFile {
    /// Its path within the skill's folder, `/`-separated.
    pub path: String,
    pub size: u64,
    /// `sha256:` and the lowercase hex SHA-256 of its bytes.
    pub sha256: String,
}

/// Who wrote a skill passed on by a contact who got it from someone else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillAuthor {
    pub did: String,
    /// The name the contact knows them by.
    pub name: String,
}

/// A skill the owner shows the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedSkill {
    pub name: String,
    pub description: String,
    /// Every file, `SKILL.md` first, then by path.
    pub files: Vec<SharedSkillFile>,
    /// The digest of the whole skill: `sha256:` and the SHA-256 of one
    /// line per file, sorted by path, of its digest, size and path
    /// (`sha256:<hex> <size> <path>\n`). The same files give the same
    /// digest whoever passes them on.
    pub sha256: String,
    /// When a file of it last changed.
    pub changed_ms: u64,
    /// Where the owner also keeps it (`https://…`): a ZIP with the skill's
    /// folder, fetched instead of asking the owner's computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    /// Who wrote it, when the owner got it from someone else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<SkillAuthor>,
}

/// `oikome.list_skills` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSkillsResponse {
    pub skills: Vec<SharedSkill>,
}

/// `oikome.get_skill` request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GetSkillRequest {
    pub name: String,
}

/// `oikome.list_tables` request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListTablesRequest {
    pub space: String,
}

/// `oikome.list_tables` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListTablesResponse {
    pub tables: Vec<String>,
}

/// `oikome.snapshot` request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRequest {
    pub space: String,
}

/// `oikome.snapshot` response body: the tables the caller may copy in full,
/// and the names of those it may only query (column grants or row policies).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SnapshotResponse {
    pub tables: Vec<TableSnapshot>,
    pub restricted: Vec<String>,
}

/// How a table's files are laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableFormat {
    /// Parquet data files of one Iceberg snapshot, named by hash.
    #[default]
    Iceberg,
    /// One version of a Lance dataset: every file has a path in the
    /// dataset, the version's manifest among them.
    Lance,
}

impl TableFormat {
    fn is_iceberg(&self) -> bool {
        *self == TableFormat::Iceberg
    }
}

/// One table pinned to one snapshot (a Lance version for Lance tables).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSnapshot {
    pub name: String,
    /// `None` for a table without data yet.
    pub snapshot_id: Option<i64>,
    /// Arrow schema, see [`encode_schema`].
    pub schema: String,
    pub files: Vec<FileEntry>,
    #[serde(default, skip_serializing_if = "TableFormat::is_iceberg")]
    pub format: TableFormat,
}

/// A data file of a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// BLAKE3 hash of the file, 64 lowercase hex digits.
    pub hash: String,
    pub size: u64,
    /// Path inside a Lance dataset, see [`is_lance_file_path`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// `oikome.fetch_file` request body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchFileRequest {
    pub space: String,
    pub table: String,
    pub snapshot_id: i64,
    pub hash: String,
}

/// Whether `path` is a file of a Lance dataset as shipped to subscribers:
/// relative, of plain components (letters, digits, `.`, `_`, `-`; no `..`),
/// and under `data/`, `_versions/`, `_deletions/` or `_indices/<uuid>/`.
/// Safe to join to a dataset directory once this holds.
pub fn is_lance_file_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    };
    path.len() <= 512
        && parts.iter().all(|p| plain(p))
        && matches!(
            parts.as_slice(),
            ["data" | "_versions" | "_deletions", _] | ["_indices", _, _]
        )
}

/// Whether `hash` is a BLAKE3 hash as files are named by: 64 lowercase hex
/// digits. Safe to use as a file name once this holds.
pub fn is_file_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Encode a schema for [`TableSnapshot::schema`]: an Arrow IPC stream with
/// no batches, base64url without padding.
pub fn encode_schema(schema: &Schema) -> Result<String, ArrowError> {
    let mut buf = Vec::new();
    let mut writer = arrow_ipc::writer::StreamWriter::try_new(&mut buf, schema)?;
    writer.finish()?;
    drop(writer);
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Decode a schema written by [`encode_schema`].
pub fn decode_schema(text: &str) -> Result<SchemaRef, ArrowError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|e| ArrowError::ParseError(format!("schema: {e}")))?;
    let reader = arrow_ipc::reader::StreamReader::try_new(Cursor::new(bytes), None)?;
    Ok(reader.schema())
}

/// The bytes a `GetSchema` request is identified by in its digest.
pub fn schema_payload(space: &str, table: &str) -> Vec<u8> {
    format!("{}\n{space}\n{table}", space.len()).into_bytes()
}

/// The Space and table of a [`schema_payload`].
pub fn parse_schema_payload(payload: &[u8]) -> Option<(String, String)> {
    let text = std::str::from_utf8(payload).ok()?;
    let (len, rest) = text.split_once('\n')?;
    let len: usize = len.parse().ok()?;
    let space = rest.get(..len)?;
    let table = rest.get(len..)?.strip_prefix('\n')?;
    Some((space.to_string(), table.to_string()))
}

/// A result set as an Arrow IPC stream.
pub fn encode_stream(
    schema: &SchemaRef,
    batches: &[arrow_array::RecordBatch],
) -> Result<Vec<u8>, ArrowError> {
    let mut buf = Vec::new();
    let mut writer = arrow_ipc::writer::StreamWriter::try_new(&mut buf, schema)?;
    for batch in batches {
        writer.write(batch)?;
    }
    writer.finish()?;
    drop(writer);
    Ok(buf)
}

/// Decode an Arrow IPC stream into its schema and batches.
pub fn decode_stream(
    bytes: Vec<u8>,
) -> Result<(SchemaRef, Vec<arrow_array::RecordBatch>), ArrowError> {
    let reader = arrow_ipc::reader::StreamReader::try_new(Cursor::new(bytes), None)?;
    let schema = reader.schema();
    let batches = reader.collect::<Result<Vec<_>, _>>()?;
    Ok((schema, batches))
}

/// A home-signed, short-lived permission for a contact to introduce one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceIntroductionWire {
    pub iss: Did,
    pub sub: Did,
    pub aud: Did,
    pub exp: u64,
    pub nonce: String,
    pub addrs: Vec<String>,
}

/// The device presents its home-signed credential and proves its own DID key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntroductionRequest {
    pub credential: String,
    pub auth: String,
}

/// Whether the introducer accepted the credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntroductionResponse {
    pub accepted: bool,
}

/// Version of the owner-device protocol. It is independent of app versions.
pub const DEVICE_PROTOCOL_VERSION: u32 = 1;
/// Largest device API request body.
pub const MAX_DEVICE_BODY_BYTES: usize = 1024 * 1024;

/// One owner-device API call. `body` is the operation's ordinary JSON request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceCall {
    pub protocol: u32,
    pub operation: String,
    pub body: serde_json::Value,
}

/// Metadata preceding a successful device API response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceReply {
    pub content_type: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

/// A structured device API failure, carried as the tonic status message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceFailure {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, String>,
}

/// Encode a reply as a JSON header followed by its unmodified bytes.
pub fn encode_device_reply(header: &DeviceReply, body: &[u8]) -> Result<Vec<u8>, ArrowError> {
    let header = serde_json::to_vec(header).map_err(|e| ArrowError::ParseError(e.to_string()))?;
    let mut out = Vec::with_capacity(4 + header.len() + body.len());
    out.extend_from_slice(&(header.len() as u32).to_be_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(body);
    Ok(out)
}

/// Decode a reply's header, returning it and the body after it.
pub fn decode_device_reply(bytes: &[u8]) -> Result<(DeviceReply, &[u8]), ArrowError> {
    let invalid = || ArrowError::ParseError("invalid device reply".to_string());
    let length = u32::from_be_bytes(
        bytes
            .get(..4)
            .ok_or_else(invalid)?
            .try_into()
            .map_err(|_| invalid())?,
    ) as usize;
    let header: DeviceReply = serde_json::from_slice(bytes.get(4..4 + length).ok_or_else(invalid)?)
        .map_err(|e| ArrowError::ParseError(e.to_string()))?;
    Ok((header, &bytes[4 + length..]))
}

/// Digest of a call, as signed by the caller: `method`, its payload and the
/// UCAN presented with it.
pub fn digest(method: &str, payload: &[u8], ucan: &str) -> [u8; 32] {
    oikome_identity::request_digest(method, payload, ucan)
}

/// Whether `name` is a plain identifier usable as a Space or table name in
/// a request: ASCII letters, digits, `_` or `-`, not starting with a digit.
pub fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_IDENTIFIER_BYTES
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `name` can name a table in a request. A file's table is named by
/// the whole file name (`rows.csv`, PR 35), so more than identifiers are
/// allowed: any name without control characters or path separators. The
/// SQL a node writes with it quotes it.
pub fn is_table_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TABLE_NAME_BYTES
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
}

/// A compute task (`DoExchange`, §12): the command of the first message's
/// descriptor; the input batches follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeRequest {
    /// The compute method (`sql`).
    pub method: String,
    /// The task: for `sql`, one query over the table `input`.
    pub sql: String,
}

/// One compute method a node offers, as `oikome.compute_methods` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputeMethod {
    pub method: String,
    /// The caller's limits for it, from its grant and the node's defaults.
    pub time_ms: u64,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub memory_bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_plain() {
        assert!(is_identifier("blog"));
        assert!(is_identifier("orders_2024-q1"));
        for bad in ["", "1blog", "a.b", "a\"b", "a b", "a;b", "é"] {
            assert!(!is_identifier(bad), "{bad}");
        }
        assert!(!is_identifier(&"a".repeat(MAX_IDENTIFIER_BYTES + 1)));
    }

    #[test]
    fn table_names_are_whole_file_names() {
        for ok in [
            "blog",
            "rows.csv",
            "Brand deals.xlsx",
            "2025 \"draft\".csv",
            "收支.csv",
        ] {
            assert!(is_table_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "a/b", "a\\b", "a\nb", "a\0b"] {
            assert!(!is_table_name(bad), "{bad:?}");
        }
        assert!(!is_table_name(&"a".repeat(MAX_TABLE_NAME_BYTES + 1)));
    }

    #[test]
    fn lance_file_paths_stay_inside_the_dataset() {
        for ok in [
            "data/0101abc.lance",
            "_versions/18446744073709551607.manifest",
            "_deletions/0-4-1520.arrow",
            "_indices/946532a4-b4b7-4f38-a2c5-04033ea173be/part_2_docs.lance",
        ] {
            assert!(is_lance_file_path(ok), "{ok}");
        }
        for bad in [
            "",
            "/etc/passwd",
            "data/../../x",
            "data/./x",
            "data/a/b",
            "_indices/x",
            "_transactions/1.txn",
            "data/a b",
            "data\\x",
            "_versions/",
        ] {
            assert!(!is_lance_file_path(bad), "{bad}");
        }
    }

    #[test]
    fn schema_payloads_parse_back() {
        for (space, table) in [("blog", "posts"), ("a", "b\nc"), ("a\nb", "c")] {
            assert_eq!(
                parse_schema_payload(&schema_payload(space, table)),
                Some((space.to_string(), table.to_string()))
            );
        }
        for bad in [&b""[..], b"x\nab", b"9\nab\ncd", b"\xff"] {
            assert_eq!(parse_schema_payload(bad), None);
        }
    }

    #[test]
    fn schema_payload_is_unambiguous() {
        assert_ne!(schema_payload("a", "b\nc"), schema_payload("a\nb", "c"));
    }

    #[test]
    fn tickets_reject_unknown_fields() {
        assert!(serde_json::from_str::<QueryTicket>(r#"{"sql":"SELECT 1"}"#).is_ok());
        assert!(serde_json::from_str::<QueryTicket>(r#"{"sql":"x","as":"owner"}"#).is_err());
    }

    #[test]
    fn subscription_requests_reject_unknown_fields() {
        assert!(serde_json::from_str::<SnapshotRequest>(r#"{"space":"blog"}"#).is_ok());
        assert!(serde_json::from_str::<SnapshotRequest>(r#"{"space":"blog","path":"/"}"#).is_err());
        let fetch = r#"{"space":"blog","table":"posts","snapshot_id":7,"hash":"00"}"#;
        assert!(serde_json::from_str::<FetchFileRequest>(fetch).is_ok());
        let with_path =
            r#"{"space":"blog","table":"posts","snapshot_id":7,"hash":"00","path":"/etc"}"#;
        assert!(serde_json::from_str::<FetchFileRequest>(with_path).is_err());
    }

    #[test]
    fn file_hashes_are_64_lowercase_hex_digits() {
        let hash = blake3::hash(b"parquet").to_hex().to_string();
        assert!(is_file_hash(&hash));
        assert!(!is_file_hash(&hash.to_uppercase()));
        assert!(!is_file_hash(&hash[..63]));
        for bad in ["", "../../etc/passwd", &format!("{}/", &hash[..63])] {
            assert!(!is_file_hash(bad), "{bad}");
        }
    }

    #[test]
    fn schemas_round_trip() {
        use arrow_schema::{DataType, Field};
        let schema = Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("title", DataType::Utf8, true),
        ]);
        let decoded = decode_schema(&encode_schema(&schema).unwrap()).unwrap();
        assert_eq!(decoded.as_ref(), &schema);
        assert!(decode_schema("not base64!").is_err());
        assert!(decode_schema(&URL_SAFE_NO_PAD.encode(b"not ipc")).is_err());
    }
}
