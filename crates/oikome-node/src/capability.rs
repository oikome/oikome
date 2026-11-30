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

//! Identity and capability statements, and remote Spaces (architecture v3 §9):
//! `SHOW IDENTITY`, `ISSUE UCAN`, `REVOKE UCAN`, `SHOW UCANS` and
//! `CREATE SPACE ... WITH PEER = ..., TOKEN = ...`.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use arrow_array::{ArrayRef, BooleanArray, Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use oikome_catalog::{validate_peer_url, HeldToken, IssuedUcan, UcanCapability};
use oikome_core::{CatalogError, CreateSpaceRequest, SpaceKind};
use oikome_identity::ucan::{
    self, Capability, Ucan, UcanBuilder, VerifyOptions, ABILITY_ALL, ABILITY_QUERY, ABILITY_READ,
};
use oikome_identity::{unix_now, unix_now_ms, Did};
use oikome_semantic::{classify, parse_single, IssueUcanRequest, OikomeStatement, StatementClass};

use crate::error::SessionError;
use crate::result::QueryResult;
use crate::session::OikomeSession;

pub(crate) fn invalid(msg: impl Into<String>) -> SessionError {
    CatalogError::InvalidProperty(msg.into()).into()
}

fn batch(fields: Vec<Field>, columns: Vec<ArrayRef>) -> Result<QueryResult, SessionError> {
    let schema = Arc::new(Schema::new(fields));
    let batch = RecordBatch::try_new(schema.clone(), columns)?;
    Ok(QueryResult::Batches {
        schema,
        batches: vec![batch],
    })
}

/// An issued token as a row: `id, audience, expires_at, token`.
pub(crate) fn issued_result(issued: IssuedToken) -> Result<QueryResult, SessionError> {
    batch(
        vec![
            Field::new("id", DataType::Utf8, false),
            Field::new("audience", DataType::Utf8, false),
            Field::new("expires_at", DataType::Int64, false),
            Field::new("token", DataType::Utf8, false),
        ],
        vec![
            Arc::new(StringArray::from(vec![issued.id])),
            Arc::new(StringArray::from(vec![issued.audience])),
            Arc::new(Int64Array::from(vec![issued.expires_at as i64])),
            Arc::new(StringArray::from(vec![issued.token])),
        ],
    )
}

/// The Spaces a query or metadata statement names before views are expanded:
/// those a peer must hold a capability for. Metadata without a named Space
/// (`SHOW COLLECTIONS`, a bare table) is refused; peers always qualify.
pub fn query_spaces(sql: &str) -> Result<BTreeSet<String>, SessionError> {
    match parse_single(sql)? {
        OikomeStatement::Sql(mut stmt) => match classify(&mut stmt, None)? {
            StatementClass::Query { spaces } => Ok(spaces),
            _ => Err(SessionError::PermissionDenied(
                "peers may only run queries".to_string(),
            )),
        },
        OikomeStatement::ShowTables(Some(space)) => Ok(BTreeSet::from([space])),
        OikomeStatement::ShowFiles(request) => request
            .space
            .map(|space| BTreeSet::from([space]))
            .ok_or_else(|| {
                SessionError::PermissionDenied("peers must qualify the files listed".to_string())
            }),
        OikomeStatement::Describe(request) => request
            .space
            .map(|space| BTreeSet::from([space]))
            .ok_or_else(|| {
                SessionError::PermissionDenied("peers must qualify the table described".to_string())
            }),
        _ => Err(SessionError::PermissionDenied(
            "peers may only run queries and metadata statements".to_string(),
        )),
    }
}

/// A UCAN this node just issued. The token itself is not stored anywhere:
/// this is the only time it is available.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// Token id: hex of the first 128 bits of its BLAKE3 hash.
    pub id: String,
    /// DID the token was issued to.
    pub audience: String,
    /// Expiry, in seconds since the Unix epoch.
    pub expires_at: u64,
    /// The signed token.
    pub token: String,
}

impl std::fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedToken")
            .field("id", &self.id)
            .field("audience", &self.audience)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl OikomeSession {
    /// `SHOW IDENTITY`
    pub(crate) fn show_identity(&self) -> Result<QueryResult, SessionError> {
        let identity = self.engines().identity()?;
        batch(
            vec![Field::new("did", DataType::Utf8, false)],
            vec![Arc::new(StringArray::from(vec![identity
                .did()
                .to_string()]))],
        )
    }

    /// `ISSUE UCAN`: sign a capability for a peer and return it as a row
    /// (`id, audience, expires_at, token`).
    pub(crate) fn issue_ucan(
        &self,
        request: &IssueUcanRequest,
    ) -> Result<QueryResult, SessionError> {
        issued_result(self.issue_token(request)?)
    }

    /// Sign a capability for a peer (`ISSUE UCAN`). Only the token's id and
    /// claims are recorded; the token is returned once. Owner only.
    pub fn issue_token(&self, request: &IssueUcanRequest) -> Result<IssuedToken, SessionError> {
        self.deny_principal("ISSUE UCAN")?;
        let identity = self.engines().identity()?;
        let audience = Did::parse(&request.audience)?;
        if ![ABILITY_QUERY, ABILITY_READ, ABILITY_ALL].contains(&request.ability.as_str()) {
            return Err(invalid(format!(
                "unknown ability '{}' (expected '{ABILITY_QUERY}', '{ABILITY_READ}' or '{ABILITY_ALL}')",
                request.ability
            )));
        }
        let mut capabilities = Vec::with_capacity(request.spaces.len());
        for name in &request.spaces {
            if name != "*" {
                let space = self.space(name)?;
                if space.kind == SpaceKind::Remote {
                    return Err(SessionError::Unsupported(format!(
                        "space '{name}' belongs to another node; only its owner can grant it"
                    )));
                }
            }
            capabilities.push(Capability::space(identity.did(), name, &request.ability));
        }

        let mut builder = UcanBuilder::new(audience.clone(), request.lifetime_secs);
        for capability in &capabilities {
            builder = builder.capability(capability.clone());
        }
        let token = builder
            .sign(&identity)
            .map_err(|e| invalid(e.to_string()))?;
        let decoded = Ucan::decode(&token).map_err(|e| invalid(e.to_string()))?;
        let id = decoded.id();
        let expires_at = decoded.payload().exp;
        self.catalog.record_issued_ucan(IssuedUcan {
            id: id.clone(),
            audience: audience.to_string(),
            capabilities: capabilities
                .into_iter()
                .map(|c| UcanCapability {
                    with: c.with,
                    can: c.can,
                })
                .collect(),
            issued_at_ms: unix_now_ms(),
            expires_at,
        })?;
        Ok(IssuedToken {
            id,
            audience: audience.to_string(),
            expires_at,
            token,
        })
    }

    /// `REVOKE UCAN '<id>'`: 1 row affected if newly revoked, 0 if it already was.
    pub(crate) fn revoke_ucan(&self, id: &str) -> Result<QueryResult, SessionError> {
        Ok(QueryResult::RowsAffected(u64::from(self.revoke_token(id)?)))
    }

    /// Revoke a token by id (`REVOKE UCAN`); returns whether it was newly
    /// revoked. Owner only.
    pub fn revoke_token(&self, id: &str) -> Result<bool, SessionError> {
        self.deny_principal("REVOKE UCAN")?;
        Ok(self.catalog.revoke_ucan(id)?)
    }

    /// `SHOW UCANS`: every token this node issued or revoked.
    pub(crate) fn show_ucans(&self) -> Result<QueryResult, SessionError> {
        let issued = self.catalog.list_issued_ucans();
        let revoked: HashSet<String> = self.catalog.revoked_ucans();
        let mut ids = Vec::new();
        let mut audiences = Vec::new();
        let mut capabilities = Vec::new();
        let mut expires = Vec::new();
        let mut is_revoked = Vec::new();
        for u in &issued {
            ids.push(u.id.clone());
            audiences.push(Some(u.audience.clone()));
            capabilities.push(Some(
                u.capabilities
                    .iter()
                    .map(|c| format!("{} {}", c.can, c.with))
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
            expires.push(Some(u.expires_at as i64));
            is_revoked.push(revoked.contains(&u.id));
        }
        // Revoked ids issued elsewhere (delegations of our tokens).
        for r in self.catalog.list_revocations() {
            if !issued.iter().any(|u| u.id == r.id) {
                ids.push(r.id);
                audiences.push(None);
                capabilities.push(None);
                expires.push(None);
                is_revoked.push(true);
            }
        }
        batch(
            vec![
                Field::new("id", DataType::Utf8, false),
                Field::new("audience", DataType::Utf8, true),
                Field::new("capabilities", DataType::Utf8, true),
                Field::new("expires_at", DataType::Int64, true),
                Field::new("revoked", DataType::Boolean, false),
            ],
            vec![
                Arc::new(StringArray::from(ids)),
                Arc::new(StringArray::from(audiences)),
                Arc::new(StringArray::from(capabilities)),
                Arc::new(Int64Array::from(expires)),
                Arc::new(BooleanArray::from(is_revoked)),
            ],
        )
    }

    /// `SHOW PEERS`: nodes found by discovery and the endpoint each announced.
    /// `SHOW WEBRTC`: the access record a serving node signed for browsers
    /// (architecture v3 §10), to hand to a browser as `PEER = '<record>'`.
    pub(crate) fn show_webrtc(&self) -> Result<QueryResult, SessionError> {
        let record = match std::fs::read_to_string(self.catalog.webrtc_record_path()) {
            Ok(record) => record,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SessionError::Unsupported(
                    "this node is not serving WebRTC; start it with `serve --webrtc-listen`"
                        .to_string(),
                ))
            }
            Err(e) => return Err(CatalogError::Io(e).into()),
        };
        batch(
            vec![Field::new("record", DataType::Utf8, false)],
            vec![Arc::new(StringArray::from(vec![record.trim().to_string()]))],
        )
    }

    pub(crate) fn show_peers(&self) -> Result<QueryResult, SessionError> {
        // Discovery records peers from the serving process.
        self.catalog.refresh()?;
        let peers = self.catalog.list_peers();
        batch(
            vec![
                Field::new("did", DataType::Utf8, false),
                Field::new("endpoint", DataType::Utf8, false),
                Field::new("last_seen_ms", DataType::Int64, false),
            ],
            vec![
                Arc::new(StringArray::from_iter_values(peers.iter().map(|p| &p.did))),
                Arc::new(StringArray::from_iter_values(
                    peers.iter().map(|p| &p.endpoint),
                )),
                Arc::new(Int64Array::from_iter_values(
                    peers.iter().map(|p| p.last_seen_ms as i64),
                )),
            ],
        )
    }

    /// `CREATE SPACE <name> WITH PEER = ..., TOKEN = ...`: mount a Space of
    /// another node. The token must have been issued (or delegated) to this
    /// node and grant `space/query` on the remote Space; its root issuer is
    /// the owner every request will be signed for.
    pub(crate) fn create_remote_space(
        &self,
        request: CreateSpaceRequest,
    ) -> Result<QueryResult, SessionError> {
        let name = request.name.clone();
        let (peer, remote, token) = Self::peer_space_request(request)?;
        let owner = self.peer_space_owner(&token, &remote, ABILITY_QUERY)?;
        // Fail now on a plaintext address or an owner not discovered yet.
        self.engines().peer_route(peer.as_deref(), owner.as_str())?;
        self.catalog.create_remote_space(
            &name,
            peer.as_deref(),
            &remote,
            owner.as_str(),
            HeldToken::new(token),
        )?;
        Ok(QueryResult::Empty)
    }

    /// The peer (`None`: found by discovery), remote Space name (default:
    /// the local name) and token of a `CREATE SPACE ... WITH TOKEN` request.
    pub(crate) fn peer_space_request(
        request: CreateSpaceRequest,
    ) -> Result<(Option<String>, String, String), SessionError> {
        let peer = request.peer.as_deref().map(validate_peer_url).transpose()?;
        let token = request
            .token
            .ok_or_else(|| invalid("a remote space needs TOKEN = '<ucan>'"))?;
        let remote = request.remote.unwrap_or(request.name);
        Ok((peer, remote, token))
    }

    /// Check that `token` was issued (or delegated) to this node and grants
    /// `ability` on `remote`; return its root issuer, the node every request
    /// will be signed for.
    pub(crate) fn peer_space_owner(
        &self,
        token: &str,
        remote: &str,
        ability: &str,
    ) -> Result<Did, SessionError> {
        let me = self.engines().identity()?;
        let decoded = Ucan::decode(token).map_err(|e| invalid(format!("TOKEN: {e}")))?;
        let owner = decoded
            .root_issuer()
            .map_err(|e| invalid(format!("TOKEN: {e}")))?;
        if &owner == me.did() {
            return Err(invalid(
                "TOKEN was issued by this node; query its spaces directly",
            ));
        }
        let verb = if ability == ABILITY_QUERY {
            "query"
        } else {
            "subscribe to"
        };
        ucan::verify(
            token,
            &VerifyOptions {
                root: &owner,
                audience: me.did(),
                required: &Capability::space(&owner, remote, ability),
                now: unix_now(),
                revoked: &HashSet::new(),
            },
        )
        .map_err(|e| {
            invalid(format!(
                "TOKEN does not let this node {verb} '{remote}': {e}"
            ))
        })?;
        Ok(owner)
    }

    /// Relations (tables and views) of `space` this session may read: all
    /// of them for the owner, the granted ones for a principal (a whole-Space
    /// grant covers every table and the views that read only this Space). A principal
    /// with no grant in `space` gets `Space not found`, as for `SET SPACE`.
    pub async fn readable_relations(&self, space: &str) -> Result<Vec<String>, SessionError> {
        if space == crate::SYSTEM_SCHEMA {
            return Ok(crate::system_catalog::RELATIONS
                .into_iter()
                .map(String::from)
                .collect());
        }
        if let Some(p) = self.principal() {
            if !self.catalog.has_grants_in(p, space) {
                return Err(CatalogError::SpaceNotFound(space.to_string()).into());
            }
        }
        let resolved = self.space(space)?;
        if resolved.kind == SpaceKind::Remote && self.principal().is_some() {
            return Err(SessionError::PermissionDenied(
                "remote spaces are not served to peers".to_string(),
            ));
        }
        let engine = self.bind(&resolved).await?;
        let mut names: BTreeSet<String> = engine.table_names(space).await?.into_iter().collect();
        names.extend(self.catalog.list_views(space).into_iter().map(|v| v.name));
        if let Some(p) = self.principal() {
            names
                .retain(|rel| crate::acl::principal_access(&self.catalog, p, space, rel).is_some());
        }
        Ok(names.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_spaces_requires_qualified_queries() {
        let spaces =
            query_spaces("SELECT p.id FROM blog.posts p JOIN news.items i ON true").unwrap();
        assert_eq!(
            spaces.into_iter().collect::<Vec<_>>(),
            vec!["blog".to_string(), "news".to_string()]
        );
        assert!(query_spaces("SELECT 1").unwrap().is_empty());
        for refused in [
            "DELETE FROM blog.posts",
            "INSERT INTO blog.posts VALUES (1)",
            "DROP TABLE blog.posts",
            "CREATE SPACE x",
            "ISSUE UCAN ON SPACE blog TO 'did:key:z'",
            "GRANT SELECT ON blog.posts TO alice",
        ] {
            assert!(
                matches!(
                    query_spaces(refused),
                    Err(SessionError::PermissionDenied(_))
                ),
                "{refused}"
            );
        }
        assert!(query_spaces("SELECT * FROM posts").is_err());
    }
}
