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

//! The Arrow Flight service a node exposes to its peers.
//!
//! Every call goes through the same gate:
//!
//! 1. **Authenticate** — the `x-oikome-auth` header must be a fresh, unseen
//!    request signed by the caller's DID for this node, over this call's
//!    method, payload and UCAN.
//! 2. **Authorize** — the `x-oikome-ucan` token must chain back to this
//!    node, be issued to the caller, be unexpired and unrevoked (re-read
//!    from the registry on every call), and grant the call's ability on
//!    every Space the request names: `space/query` to query,
//!    `space/read` to subscribe. Remote Spaces are never served.
//! 3. **Execute** as a read-only principal — the DID the node issued the
//!    root token to — through the node's own semantic layer, so its grants,
//!    column restrictions and row policies apply to whatever the peer sent.
//!    A subscription copies files, which no policy can filter, so it only
//!    covers tables the principal may read in full.
//!
//! Authentication and capability failures all look the same to the caller.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_flight::encode::FlightDataEncoderBuilder;
use arrow_flight::error::FlightError;
use arrow_flight::flight_service_server::FlightService;
use arrow_flight::{
    Action, ActionType, Criteria, Empty, FlightData, FlightDescriptor, FlightInfo,
    HandshakeRequest, HandshakeResponse, PollInfo, PutResult, SchemaAsIpc, SchemaResult, Ticket,
};
use arrow_ipc::writer::IpcWriteOptions;
use arrow_schema::SchemaRef;
use futures::stream;
use futures::{StreamExt, TryStreamExt};
use oikome_api::{
    Api, ApiError, ErrorCode, PublicAuthRequest, PublicAuthVerification, PublicQuery,
};
use oikome_catalog::lance::{lance_tables, lance_version, DATASET_SUFFIX};
use oikome_catalog::{LocationFormat, OikomeCatalog, Space};
use oikome_core::{CatalogError, SpaceKind};
use oikome_engine::{EngineError, RecordBatchStream};
use oikome_identity::ucan::{
    self, Capability, VerifyOptions, ABILITY_QUERY, ABILITY_READ, MAX_TOKEN_BYTES,
};
use oikome_identity::{unix_now, unix_now_ms, AuthRequest, Did, NodeIdentity};
use oikome_network::protocol::webrtc::{encode_reply, Envelope, ReplyHeader};
use oikome_network::protocol::{
    digest, encode_stream, is_file_hash, is_identifier, is_table_name, parse_schema_payload,
    schema_payload, FetchFileRequest, ListTablesRequest, ListTablesResponse, QueryTicket,
    SnapshotRequest, SnapshotResponse, ACTION_COMPUTE_METHODS, ACTION_DELIVER_INVITE,
    ACTION_DEVICE, ACTION_FETCH_FILE, ACTION_GET_SKILL, ACTION_LIST_SKILLS, ACTION_LIST_TABLES,
    ACTION_PAIR_DEVICE, ACTION_SNAPSHOT, FILE_CHUNK_BYTES, HEADER_AUTH, HEADER_UCAN, MAX_SQL_BYTES,
    METHOD_COMPUTE, METHOD_COMPUTE_METHODS, METHOD_DELIVER_INVITE, METHOD_DEVICE, METHOD_DO_GET,
    METHOD_FETCH_FILE, METHOD_GET_SCHEMA, METHOD_GET_SKILL, METHOD_LIST_SKILLS, METHOD_LIST_TABLES,
    METHOD_PAIR_DEVICE, METHOD_PUBLIC_CHALLENGE, METHOD_PUBLIC_QUERY, METHOD_PUBLIC_VERIFY,
    METHOD_SNAPSHOT,
};
use oikome_node::access_log::entry_now;
use oikome_node::snapshot::table_snapshot;
use oikome_node::{
    query_spaces, AccessEntry, AccessLog, EngineRegistry, OikomeSession, Outcome, SessionConfig,
    SessionError,
};
use oikome_semantic::rewrite::quote_ident;
use oikome_semantic::SemanticError;
use tokio::io::AsyncReadExt;
use tonic::{Request, Response, Status, Streaming};

use crate::replay::{ReplayError, ReplayGuard};

mod compute;
mod device;
mod invite;
mod skills;

const DENIED: &str = "permission denied";
const MAX_ACTION_BODY_BYTES: usize = 4096;
/// Log a local I/O failure and return a status that does not reveal it.
fn io_status(e: std::io::Error) -> Status {
    tracing::warn!(error = %e, "serving a data file failed");
    Status::internal("reading data failed on the remote node")
}

type FlightStream<T> = Pin<Box<dyn futures::Stream<Item = Result<T, Status>> + Send + 'static>>;

/// An authenticated request: who sent it and the UCAN it presented.
struct Caller {
    did: Did,
    ucan: String,
}

/// The node's Flight endpoint.
pub struct OikomeFlightService {
    catalog: Arc<OikomeCatalog>,
    engines: Arc<EngineRegistry>,
    identity: Arc<NodeIdentity>,
    replay: ReplayGuard,
    access_log: Option<AccessLog>,
    public_api: Option<Api>,
    /// The node's API: for an owner's devices, and for invites contacts
    /// deliver (#37).
    device_api: Option<Api>,
}

impl std::fmt::Debug for OikomeFlightService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OikomeFlightService")
            .field("did", self.identity.did())
            .finish_non_exhaustive()
    }
}

/// Map a session error to a status a peer may see. Details of internal
/// failures (paths, storage errors) are logged, not returned.
fn session_status(e: SessionError) -> Status {
    match e {
        SessionError::PermissionDenied(msg) => Status::permission_denied(msg),
        SessionError::Semantic(SemanticError::TableNotFound(t)) => {
            Status::not_found(format!("Table not found: {t}"))
        }
        SessionError::Catalog(CatalogError::SpaceNotFound(s)) => {
            Status::not_found(format!("Space not found: {s}"))
        }
        SessionError::Catalog(CatalogError::TableNotFound(t)) => {
            Status::not_found(format!("Table not found: {t}"))
        }
        e @ (SessionError::Semantic(_)
        | SessionError::Unsupported(_)
        | SessionError::NoDefaultSpace
        | SessionError::Engine(
            EngineError::Sql(_) | EngineError::TableNotFound(_) | EngineError::TypeMismatch { .. },
        )) => Status::invalid_argument(e.to_string()),
        other => {
            tracing::warn!(error = %other, "peer request failed");
            Status::internal("query failed on the remote node")
        }
    }
}

fn public_status(error: ApiError) -> Status {
    match error.code {
        ErrorCode::Invalid => Status::invalid_argument(error.message),
        ErrorCode::Unauthenticated => Status::unauthenticated(error.message),
        ErrorCode::PermissionDenied => Status::permission_denied(error.message),
        ErrorCode::NotFound => Status::not_found(error.message),
        ErrorCode::Conflict => Status::already_exists(error.message),
        ErrorCode::Internal => Status::internal(error.message),
    }
}

impl OikomeFlightService {
    /// A service answering for the node whose engines are `engines`.
    pub fn new(
        catalog: Arc<OikomeCatalog>,
        engines: Arc<EngineRegistry>,
    ) -> Result<Self, SessionError> {
        let identity = engines.identity()?;
        Ok(Self {
            catalog,
            engines,
            identity,
            replay: ReplayGuard::default(),
            access_log: None,
            public_api: None,
            device_api: None,
        })
    }

    /// Share the web API's visitor challenges and sessions with browser WebRTC calls.
    pub fn with_public_api(mut self, api: Api) -> Self {
        self.public_api = Some(api);
        self
    }

    /// Record every request in `log` (architecture v3 §9): one entry per
    /// call, whether it was served, refused or failed. `fetch_file` is
    /// recorded only when refused; the subscription it belongs to is
    /// recorded by its `oikome.snapshot` call.
    pub fn with_access_log(mut self, log: AccessLog) -> Self {
        self.access_log = Some(log);
        self
    }

    /// Finish `entry` from the call's result and hand it to the access log.
    fn audit<T>(&self, mut entry: AccessEntry, result: &Result<T, Status>) {
        let Some(log) = &self.access_log else {
            return;
        };
        match result {
            Ok(_) => {
                entry.outcome = Outcome::Allowed;
                entry.reason = None;
                // A phone shows one screen with many reads: one line a minute
                // for each kind of read of a collection.
                entry.merge |= entry.method.starts_with("device:");
            }
            Err(status) => {
                entry.outcome = match status.code() {
                    tonic::Code::Unauthenticated
                    | tonic::Code::PermissionDenied
                    | tonic::Code::ResourceExhausted => Outcome::Denied,
                    _ => Outcome::Failed,
                };
                if entry.reason.is_none() {
                    entry.reason = Some(status.message().to_string());
                }
            }
        }
        log.record(entry);
    }

    /// This node's DID.
    pub fn did(&self) -> &Did {
        self.identity.did()
    }

    fn header<'a, T>(request: &'a Request<T>, name: &str) -> Option<&'a str> {
        request.metadata().get(name).and_then(|v| v.to_str().ok())
    }

    /// Step 1: check the signed request header for `method` with `payload`.
    fn authenticate<T>(
        &self,
        entry: &mut AccessEntry,
        request: &Request<T>,
        method: &str,
        payload: &[u8],
    ) -> Result<Caller, Status> {
        self.authenticate_parts(
            entry,
            Self::header(request, HEADER_AUTH),
            Self::header(request, HEADER_UCAN),
            method,
            payload,
        )
    }

    /// Step 1 on the values of the two headers, whatever carried them.
    fn authenticate_parts(
        &self,
        entry: &mut AccessEntry,
        auth: Option<&str>,
        ucan: Option<&str>,
        method: &str,
        payload: &[u8],
    ) -> Result<Caller, Status> {
        let fail = |reason: String| {
            tracing::info!(%reason, method, "peer authentication failed");
            (Status::unauthenticated("authentication failed"), reason)
        };
        let result = (|| -> Result<Caller, (Status, String)> {
            let ucan = ucan.ok_or_else(|| fail("missing UCAN".to_string()))?;
            if ucan.len() > MAX_TOKEN_BYTES {
                return Err(fail("UCAN too large".to_string()));
            }
            let auth = auth
                .ok_or_else(|| fail("missing auth header".to_string()))
                .and_then(|h| AuthRequest::from_header(h).map_err(|e| fail(e.to_string())))?;
            let now = unix_now_ms();
            let did = auth
                .verify(self.identity.did(), now, &digest(method, payload, ucan))
                .map_err(|e| fail(e.to_string()))?;
            match self
                .replay
                .check(did.as_str(), &auth.nonce, auth.timestamp_ms, now)
            {
                Ok(()) => {}
                Err(ReplayError::Replayed) => return Err(fail("replayed request".to_string())),
                Err(ReplayError::Saturated) => {
                    return Err((
                        Status::resource_exhausted("too many requests"),
                        "too many requests".to_string(),
                    ))
                }
            }
            Ok(Caller {
                did,
                ucan: ucan.to_string(),
            })
        })();
        match result {
            Ok(caller) => {
                entry.caller = Some(caller.did.to_string());
                Ok(caller)
            }
            Err((status, reason)) => {
                entry.reason = Some(reason);
                Err(status)
            }
        }
    }

    /// Step 2: check that the caller's UCAN grants `ability` on every Space
    /// it names and return the principal to run the request as.
    fn authorize(
        &self,
        entry: &mut AccessEntry,
        caller: &Caller,
        spaces: &BTreeSet<String>,
        ability: &str,
    ) -> Result<String, Status> {
        entry.spaces = spaces.iter().cloned().collect();
        let deny = |reason: String| {
            tracing::info!(caller = %caller.did, %reason, "peer request denied");
            (Status::permission_denied(DENIED), reason)
        };
        let result = (|| -> Result<(String, Option<String>), (Status, String)> {
            if spaces.is_empty() {
                return Err(deny("request names no space".to_string()));
            }
            // Pick up revocations and grants made by other processes.
            self.catalog.refresh().map_err(|e| {
                tracing::warn!(error = %e, "could not reload the registry");
                (
                    Status::internal("registry unavailable"),
                    "registry unavailable".to_string(),
                )
            })?;
            let revoked = self.catalog.revoked_ucans();
            let now = unix_now();
            let mut principal: Option<Did> = None;
            let mut token_id = None;
            for space in spaces {
                let verified = ucan::verify(
                    &caller.ucan,
                    &VerifyOptions {
                        root: self.identity.did(),
                        audience: &caller.did,
                        required: &Capability::space(self.identity.did(), space, ability),
                        now,
                        revoked: &revoked,
                    },
                )
                .map_err(|e| deny(format!("{space}: {e}")))?;
                if principal.as_ref().is_some_and(|p| *p != verified.principal) {
                    return Err(deny("one request, several principals".to_string()));
                }
                principal = Some(verified.principal);
                token_id = Some(verified.id);
                if self
                    .catalog
                    .get_space(space)
                    .is_ok_and(|s| s.kind == SpaceKind::Remote)
                {
                    return Err(deny(format!("{space} is a remote space")));
                }
            }
            principal
                .map(|p| (p.to_string(), token_id))
                .ok_or_else(|| deny("no principal".to_string()))
        })();
        match result {
            Ok((principal, token_id)) => {
                entry.token_id = token_id;
                Ok(principal)
            }
            Err((status, reason)) => {
                entry.reason = Some(reason);
                Err(status)
            }
        }
    }

    /// Step 3: a read-only session acting for `principal`.
    fn session(&self, principal: String) -> OikomeSession {
        OikomeSession::new(
            self.catalog.clone(),
            self.engines.clone(),
            SessionConfig {
                default_space: None,
                principal: Some(principal),
            },
        )
    }

    async fn list_tables(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_ACTION_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_LIST_TABLES, &body)?;
        self.list_tables_for(entry, &caller, &body).await
    }

    async fn list_tables_for(
        &self,
        entry: &mut AccessEntry,
        caller: &Caller,
        body: &[u8],
    ) -> Result<Vec<u8>, Status> {
        let req: ListTablesRequest = serde_json::from_slice(body)
            .map_err(|e| Status::invalid_argument(format!("list_tables request: {e}")))?;
        if !is_identifier(&req.space) {
            return Err(Status::invalid_argument("invalid space name"));
        }
        let principal = self.authorize(
            entry,
            caller,
            &BTreeSet::from([req.space.clone()]),
            ABILITY_QUERY,
        )?;
        let tables = self
            .session(principal)
            .readable_relations(&req.space)
            .await
            .map_err(session_status)?;
        serde_json::to_vec(&ListTablesResponse { tables })
            .map_err(|e| Status::internal(e.to_string()))
    }

    /// A Space a peer may subscribe to: analytical and stored as Iceberg
    /// tables or Lance datasets. Transactional Spaces are shared by
    /// publishing them. Returns the Space and, for Lance, its datasets'
    /// directory.
    fn subscribable(&self, name: &str) -> Result<(Space, Option<PathBuf>), Status> {
        let space = self
            .catalog
            .get_space(name)
            .map_err(|e| session_status(e.into()))?;
        match space.kind {
            SpaceKind::Analytical => {}
            SpaceKind::Transactional => {
                return Err(Status::failed_precondition(format!(
                    "space '{name}' is transactional: PUBLISH it and subscribe to the publication"
                )))
            }
            // authorize() already refuses these; never serve them onwards.
            SpaceKind::Remote => return Err(Status::permission_denied(DENIED)),
        }
        match self.catalog.get_location(&space.location) {
            Ok(l) if matches!(l.format, LocationFormat::IcebergParquet { .. }) => Ok((space, None)),
            Ok(l) if matches!(l.format, LocationFormat::Lance { .. }) => {
                let root = self
                    .catalog
                    .lance_root(&l)
                    .map_err(|e| session_status(e.into()))?;
                Ok((space, Some(root)))
            }
            _ => Err(Status::failed_precondition(format!(
                "space '{name}' is not stored as Iceberg tables or Lance datasets and cannot be subscribed"
            ))),
        }
    }

    /// Whether `principal` may read `space.table` in full: `None` if no
    /// grant covers it (on the table or the whole Space), `Some(false)` under
    /// a column grant or a row policy.
    fn full_access(&self, principal: &str, space: &str, table: &str) -> Option<bool> {
        let access = oikome_node::principal_access(&self.catalog, principal, space, table)?;
        Some(access.columns.is_none() && access.row_filters.is_none())
    }

    /// `oikome.snapshot`: the current snapshot of every table of a Space the
    /// caller may copy, with its files named by hash.
    async fn snapshot(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_ACTION_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_SNAPSHOT, &body)?;
        let req: SnapshotRequest = serde_json::from_slice(&body)
            .map_err(|e| Status::invalid_argument(format!("snapshot request: {e}")))?;
        if !is_identifier(&req.space) {
            return Err(Status::invalid_argument("invalid space name"));
        }
        let principal = self.authorize(
            entry,
            &caller,
            &BTreeSet::from([req.space.clone()]),
            ABILITY_READ,
        )?;
        let (space, lance) = self.subscribable(&req.space)?;
        let mut response = SnapshotResponse::default();
        let tables = match &lance {
            Some(root) => lance_tables(root),
            None => self.catalog.space_tables(&space).await,
        }
        .map_err(|e| session_status(e.into()))?;
        for table in tables {
            match self.full_access(&principal, &space.name, &table) {
                None => continue,
                Some(false) => {
                    response.restricted.push(table);
                    continue;
                }
                Some(true) => {}
            }
            let (snapshot, _) = table_snapshot(
                &self.catalog,
                self.engines.hashes(),
                &space,
                lance.as_deref(),
                &table,
            )
            .await
            .map_err(|e| match e {
                SessionError::Catalog(CatalogError::Io(e)) => io_status(e),
                e => session_status(e),
            })?;
            response.tables.push(snapshot);
        }
        tracing::debug!(caller = %caller.did, %principal, space = %space.name, tables = response.tables.len(), "serving snapshot");
        serde_json::to_vec(&response).map_err(|e| Status::internal(e.to_string()))
    }

    /// `oikome.fetch_file`: stream one data file of a table's snapshot.
    async fn fetch_file(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<FlightStream<arrow_flight::Result>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_ACTION_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_FETCH_FILE, &body)?;
        let req: FetchFileRequest = serde_json::from_slice(&body)
            .map_err(|e| Status::invalid_argument(format!("fetch_file request: {e}")))?;
        if !is_identifier(&req.space) || !is_identifier(&req.table) || !is_file_hash(&req.hash) {
            return Err(Status::invalid_argument("invalid space, table or file"));
        }
        let principal = self.authorize(
            entry,
            &caller,
            &BTreeSet::from([req.space.clone()]),
            ABILITY_READ,
        )?;
        let (space, lance) = self.subscribable(&req.space)?;
        if self.full_access(&principal, &space.name, &req.table) != Some(true) {
            tracing::info!(caller = %caller.did, table = %req.table, "file of a restricted table refused");
            entry.reason = Some(format!("{}: file of a restricted table", req.table));
            return Err(Status::permission_denied(DENIED));
        }
        let not_found = || Status::not_found("file not found in this snapshot");
        let files = match &lance {
            Some(root) => {
                let dataset = root.join(format!("{}{DATASET_SUFFIX}", req.table));
                let version = u64::try_from(req.snapshot_id).map_err(|_| not_found())?;
                let version = lance_version(&dataset, Some(version)).await.map_err(|e| {
                    tracing::info!(error = %e, "fetch_file: version not resolved");
                    not_found()
                })?;
                version
                    .files
                    .iter()
                    .chain([&version.manifest])
                    .map(|relative| dataset.join(relative))
                    .collect()
            }
            None => {
                self.catalog
                    .resolve_table(&space, &req.table, Some(req.snapshot_id))
                    .await
                    .map_err(|e| {
                        tracing::info!(error = %e, "fetch_file: snapshot not resolved");
                        not_found()
                    })?
                    .files
            }
        };
        let mut found = None;
        for path in files {
            if self
                .engines
                .hashes()
                .hash(&path)
                .await
                .map_err(io_status)?
                .0
                == req.hash
            {
                found = Some(path);
                break;
            }
        }
        let file = tokio::fs::File::open(found.ok_or_else(not_found)?)
            .await
            .map_err(io_status)?;
        let chunks = stream::try_unfold(file, |mut file| async move {
            let mut buf = vec![0u8; FILE_CHUNK_BYTES];
            let n = file.read(&mut buf).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.truncate(n);
            Ok(Some((arrow_flight::Result { body: buf.into() }, file)))
        })
        .map_err(io_status);
        Ok(Box::pin(chunks))
    }
}

impl OikomeFlightService {
    /// `GetSchema` of `[space, table]` as the caller sees it.
    async fn get_schema_inner(
        &self,
        entry: &mut AccessEntry,
        request: Request<FlightDescriptor>,
    ) -> Result<Response<SchemaResult>, Status> {
        let path = request.get_ref().path.clone();
        let [space, table] = path.as_slice() else {
            return Err(Status::invalid_argument("expected the path [space, table]"));
        };
        if !is_identifier(space) || !is_table_name(table) {
            return Err(Status::invalid_argument("invalid space or table name"));
        }
        let caller = self.authenticate(
            entry,
            &request,
            METHOD_GET_SCHEMA,
            &schema_payload(space, table),
        )?;
        let schema = self.schema_for(entry, &caller, space, table).await?;
        let result: SchemaResult = SchemaAsIpc::new(&schema, &IpcWriteOptions::default())
            .try_into()
            .map_err(|e: arrow_schema::ArrowError| Status::internal(e.to_string()))?;
        Ok(Response::new(result))
    }

    /// `DoGet`: run the ticket's query and stream the result.
    async fn do_get_inner(
        &self,
        entry: &mut AccessEntry,
        request: Request<Ticket>,
    ) -> Result<Response<FlightStream<FlightData>>, Status> {
        let ticket = request.get_ref().ticket.clone();
        if ticket.len() > MAX_SQL_BYTES + 64 {
            return Err(Status::invalid_argument("query too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_DO_GET, &ticket)?;
        let (schema, batches) = self.query_for(entry, &caller, &ticket).await?;
        let flight = FlightDataEncoderBuilder::new()
            .with_schema(schema)
            .build(batches.map_err(|e| FlightError::ExternalError(Box::new(e))))
            .map_err(Status::from);
        Ok(Response::new(Box::pin(flight)))
    }

    /// Schema of `space.table` as `caller`'s principal sees it.
    async fn schema_for(
        &self,
        entry: &mut AccessEntry,
        caller: &Caller,
        space: &str,
        table: &str,
    ) -> Result<SchemaRef, Status> {
        let principal = self.authorize(
            entry,
            caller,
            &BTreeSet::from([space.to_string()]),
            ABILITY_QUERY,
        )?;
        // Both names are validated identifiers, and quoted on top.
        let sql = format!(
            "SELECT * FROM {}.{} LIMIT 0",
            quote_ident(space),
            quote_ident(table)
        );
        let (schema, _) = self
            .session(principal)
            .sql_stream(&sql)
            .await
            .map_err(session_status)?;
        Ok(schema)
    }

    /// Run the query of a ticket for `caller`'s principal.
    async fn query_for(
        &self,
        entry: &mut AccessEntry,
        caller: &Caller,
        ticket: &[u8],
    ) -> Result<(SchemaRef, RecordBatchStream), Status> {
        let QueryTicket { sql } = serde_json::from_slice(ticket)
            .map_err(|e| Status::invalid_argument(format!("ticket: {e}")))?;
        let spaces = query_spaces(&sql).map_err(session_status)?;
        let principal = self.authorize(entry, caller, &spaces, ABILITY_QUERY)?;
        tracing::debug!(caller = %caller.did, %principal, ?spaces, "serving peer query");
        self.session(principal)
            .sql_stream(&sql)
            .await
            .map_err(session_status)
    }

    async fn serve_public_envelope(&self, envelope: &Envelope) -> Result<Vec<u8>, Status> {
        let api = self
            .public_api
            .as_ref()
            .ok_or_else(|| Status::unimplemented("public shares are unavailable"))?;
        let payload = envelope
            .payload()
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        if payload.len() > MAX_SQL_BYTES + 4096 {
            return Err(Status::invalid_argument("request too large"));
        }
        let invalid = |e| Status::invalid_argument(format!("request: {e}"));
        match envelope.method.as_str() {
            METHOD_PUBLIC_CHALLENGE => {
                let request: PublicAuthRequest =
                    serde_json::from_slice(&payload).map_err(invalid)?;
                let challenge = api
                    .public_auth_challenge(request)
                    .await
                    .map_err(public_status)?;
                serde_json::to_vec(&challenge).map_err(|e| Status::internal(e.to_string()))
            }
            METHOD_PUBLIC_VERIFY => {
                let request: PublicAuthVerification =
                    serde_json::from_slice(&payload).map_err(invalid)?;
                let session = api
                    .public_auth_verify(request)
                    .await
                    .map_err(public_status)?;
                serde_json::to_vec(&session).map_err(|e| Status::internal(e.to_string()))
            }
            METHOD_PUBLIC_QUERY => {
                let request: PublicQuery = serde_json::from_slice(&payload).map_err(invalid)?;
                Ok(api.public_query(request).await.map_err(public_status)?.ipc)
            }
            _ => Err(Status::unimplemented("unknown public method")),
        }
    }

    /// Serve one call that did not come over Arrow Flight (a browser's
    /// WebRTC channel, §10): the same authentication, authorization and
    /// semantic layer, with the result as one message — an Arrow IPC stream
    /// for `do_get` and `get_schema`, JSON for `list_tables`.
    pub async fn serve_envelope(&self, envelope: &Envelope) -> Result<Vec<u8>, Status> {
        if matches!(
            envelope.method.as_str(),
            METHOD_PUBLIC_CHALLENGE | METHOD_PUBLIC_VERIFY | METHOD_PUBLIC_QUERY
        ) {
            return self.serve_public_envelope(envelope).await;
        }
        let method = match envelope.method.as_str() {
            m @ (METHOD_LIST_TABLES | METHOD_GET_SCHEMA | METHOD_DO_GET) => m,
            _ => "unknown",
        };
        let mut entry = entry_now(method);
        let result = self.serve_envelope_inner(&mut entry, envelope).await;
        self.audit(entry, &result);
        result
    }

    async fn serve_envelope_inner(
        &self,
        entry: &mut AccessEntry,
        envelope: &Envelope,
    ) -> Result<Vec<u8>, Status> {
        let payload = envelope
            .payload()
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        let caller = self.authenticate_parts(
            entry,
            Some(&envelope.auth),
            Some(&envelope.ucan),
            &envelope.method,
            &payload,
        )?;
        let ipc = |schema: &SchemaRef, batches: &[RecordBatch]| {
            encode_stream(schema, batches).map_err(|e| Status::internal(e.to_string()))
        };
        match envelope.method.as_str() {
            METHOD_LIST_TABLES if payload.len() <= MAX_ACTION_BODY_BYTES => {
                self.list_tables_for(entry, &caller, &payload).await
            }
            METHOD_GET_SCHEMA => {
                let (space, table) = parse_schema_payload(&payload)
                    .filter(|(s, t)| is_identifier(s) && is_table_name(t))
                    .ok_or_else(|| Status::invalid_argument("invalid space or table name"))?;
                ipc(&self.schema_for(entry, &caller, &space, &table).await?, &[])
            }
            METHOD_DO_GET if payload.len() <= MAX_SQL_BYTES + 64 => {
                let (schema, stream) = self.query_for(entry, &caller, &payload).await?;
                let batches: Vec<RecordBatch> = stream
                    .try_collect()
                    .await
                    .map_err(|e| session_status(e.into()))?;
                ipc(&schema, &batches)
            }
            METHOD_LIST_TABLES | METHOD_DO_GET => {
                Err(Status::invalid_argument("request too large"))
            }
            _ => Err(Status::unimplemented("unknown method")),
        }
    }
}

/// The reply status for a gRPC code, as sent over WebRTC.
fn status_name(code: tonic::Code) -> &'static str {
    use tonic::Code;
    match code {
        Code::Ok => "ok",
        Code::Unauthenticated => "unauthenticated",
        Code::PermissionDenied => "permission_denied",
        Code::NotFound => "not_found",
        Code::InvalidArgument => "invalid_argument",
        Code::FailedPrecondition => "failed_precondition",
        Code::ResourceExhausted => "resource_exhausted",
        Code::Unimplemented => "unimplemented",
        _ => "internal",
    }
}

#[async_trait::async_trait]
impl oikome_webrtc::Handler for OikomeFlightService {
    async fn call(&self, envelope: Envelope) -> Vec<u8> {
        let (header, body) = match self.serve_envelope(&envelope).await {
            Ok(body) => (
                ReplyHeader {
                    status: "ok".to_string(),
                    message: String::new(),
                },
                body,
            ),
            Err(status) => (
                ReplyHeader {
                    status: status_name(status.code()).to_string(),
                    message: status.message().to_string(),
                },
                Vec::new(),
            ),
        };
        encode_reply(&header, &body)
    }
}

fn single_result(body: Vec<u8>) -> FlightStream<arrow_flight::Result> {
    stream::once(async move { Ok(arrow_flight::Result { body: body.into() }) }).boxed()
}

#[tonic::async_trait]
impl FlightService for OikomeFlightService {
    type HandshakeStream = FlightStream<HandshakeResponse>;
    type ListFlightsStream = FlightStream<FlightInfo>;
    type DoGetStream = FlightStream<FlightData>;
    type DoPutStream = FlightStream<PutResult>;
    type DoExchangeStream = FlightStream<FlightData>;
    type DoActionStream = FlightStream<arrow_flight::Result>;
    type ListActionsStream = FlightStream<ActionType>;

    async fn handshake(
        &self,
        _request: Request<Streaming<HandshakeRequest>>,
    ) -> Result<Response<Self::HandshakeStream>, Status> {
        Err(Status::unimplemented(
            "no handshake: every request is signed (x-oikome-auth)",
        ))
    }

    async fn list_flights(
        &self,
        _request: Request<Criteria>,
    ) -> Result<Response<Self::ListFlightsStream>, Status> {
        Err(Status::unimplemented("use the oikome.list_tables action"))
    }

    async fn get_flight_info(
        &self,
        _request: Request<FlightDescriptor>,
    ) -> Result<Response<FlightInfo>, Status> {
        Err(Status::unimplemented("send queries with DoGet"))
    }

    async fn poll_flight_info(
        &self,
        _request: Request<FlightDescriptor>,
    ) -> Result<Response<PollInfo>, Status> {
        Err(Status::unimplemented("send queries with DoGet"))
    }

    /// Schema of `[space, table]` as the caller sees it (granted columns only).
    async fn get_schema(
        &self,
        request: Request<FlightDescriptor>,
    ) -> Result<Response<SchemaResult>, Status> {
        let mut entry = entry_now(METHOD_GET_SCHEMA);
        let result = self.get_schema_inner(&mut entry, request).await;
        self.audit(entry, &result);
        result
    }

    /// Run a query in this node's namespace and stream the result.
    async fn do_get(
        &self,
        request: Request<Ticket>,
    ) -> Result<Response<Self::DoGetStream>, Status> {
        let mut entry = entry_now(METHOD_DO_GET);
        let result = self.do_get_inner(&mut entry, request).await;
        self.audit(entry, &result);
        result
    }

    async fn do_put(
        &self,
        _request: Request<Streaming<FlightData>>,
    ) -> Result<Response<Self::DoPutStream>, Status> {
        Err(Status::unimplemented("peers are read-only"))
    }

    /// A compute task from a peer (§12).
    async fn do_exchange(
        &self,
        request: Request<Streaming<FlightData>>,
    ) -> Result<Response<Self::DoExchangeStream>, Status> {
        let mut entry = entry_now(METHOD_COMPUTE);
        let result = self.compute(&mut entry, request).await;
        self.audit(entry, &result);
        Ok(Response::new(result?))
    }

    async fn do_action(
        &self,
        request: Request<Action>,
    ) -> Result<Response<Self::DoActionStream>, Status> {
        let out = match request.get_ref().r#type.as_str() {
            ACTION_PAIR_DEVICE => {
                let mut entry = entry_now(METHOD_PAIR_DEVICE);
                let result = self.pair_device_action(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_DEVICE => {
                let mut entry = entry_now(METHOD_DEVICE);
                let result = self.device_action(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_DELIVER_INVITE => {
                let mut entry = entry_now(METHOD_DELIVER_INVITE);
                let result = self.deliver_invite(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_LIST_SKILLS => {
                let mut entry = entry_now(METHOD_LIST_SKILLS);
                let result = self.list_skills(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_GET_SKILL => {
                let mut entry = entry_now(METHOD_GET_SKILL);
                let result = self.get_skill(&mut entry, request).await;
                self.audit(entry, &result);
                result?
            }
            ACTION_LIST_TABLES => {
                let mut entry = entry_now(METHOD_LIST_TABLES);
                let result = self.list_tables(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_SNAPSHOT => {
                let mut entry = entry_now(METHOD_SNAPSHOT);
                let result = self.snapshot(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_COMPUTE_METHODS => {
                let mut entry = entry_now(METHOD_COMPUTE_METHODS);
                let result = self.compute_methods(&mut entry, request).await;
                self.audit(entry, &result);
                single_result(result?)
            }
            ACTION_FETCH_FILE => {
                let mut entry = entry_now(METHOD_FETCH_FILE);
                let result = self.fetch_file(&mut entry, request).await;
                // Only refusals: a subscription fetches every file and is
                // already recorded by its snapshot call.
                if result.is_err() {
                    self.audit(entry, &result);
                }
                result?
            }
            _ => return Err(Status::unimplemented("unknown action")),
        };
        Ok(Response::new(out))
    }

    async fn list_actions(
        &self,
        _request: Request<Empty>,
    ) -> Result<Response<Self::ListActionsStream>, Status> {
        let action = |name: &str, description: &str| {
            Ok(ActionType {
                r#type: name.to_string(),
                description: description.to_string(),
            })
        };
        let actions = vec![
            action(
                ACTION_PAIR_DEVICE,
                "Pair an owner's device with a one-time secret",
            ),
            action(ACTION_DEVICE, "Read-only API of an owner's paired device"),
            action(
                ACTION_DELIVER_INVITE,
                "Hand a contact an invite made for it",
            ),
            action(
                ACTION_LIST_SKILLS,
                "Skills the owner shows the calling contact",
            ),
            action(
                ACTION_GET_SKILL,
                "One skill the owner shows the calling contact, files and all",
            ),
            action(
                ACTION_LIST_TABLES,
                "Relations of a Space the caller may read",
            ),
            action(
                ACTION_SNAPSHOT,
                "Current snapshot of the tables the caller may copy (space/read)",
            ),
            action(
                ACTION_FETCH_FILE,
                "One data file of a snapshot, by hash (space/read)",
            ),
            action(
                ACTION_COMPUTE_METHODS,
                "Compute methods the caller may run here, with its limits (compute/*)",
            ),
        ];
        Ok(Response::new(Box::pin(stream::iter(actions))))
    }
}
