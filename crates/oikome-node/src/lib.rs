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

//! The Oikome node runtime.
//!
//! [`OikomeSession`] is the entry point: it parses a statement, classifies it
//! (see `oikome-semantic`), applies views and the session principal's
//! grants and row policies, and routes it to the catalog, to one Space's
//! engine, or — for statements spanning several Spaces — to the federation
//! coordinator. Engines are shared per node through [`EngineRegistry`].
//!
//! Remote Spaces (mounted with `CREATE SPACE ... WITH PEER, TOKEN`) are
//! queried through the federation coordinator too, their subqueries shipped
//! to the owner node over Arrow Flight; `ISSUE UCAN` / `REVOKE UCAN` manage
//! the capabilities other nodes use to query this one ([`capability`]).

pub mod access_log;
mod acl;
mod bind;
pub mod capability;
pub mod compute;
mod contact_skills;
pub mod datasets;
mod ddl;
mod dml;
pub mod error;
mod file_object;
mod file_sources;
mod graph;
pub mod inplace;
mod invite;
#[cfg(feature = "knowledge")]
pub mod knowledge;
mod lance;
pub mod metadata;
pub mod plugin_network;
pub mod publish;
pub mod registry;
pub mod result;
pub mod search;
pub mod secrets;
pub mod session;
pub mod snapshot;
pub mod source_file;
pub mod sources;
pub mod storage;
pub mod subscribe;
mod system_catalog;
mod wasm_sources;

pub use access_log::{
    AccessCount, AccessEntry, AccessLog, AccessLogError, AccessQuery, AccessRecord, Outcome,
};
pub use acl::principal_access;
pub use capability::{query_spaces, IssuedToken};
pub use error::SessionError;
pub use metadata::{CollectionMetadata, ColumnMetadata, TableDetail, TableMetadata};
pub use plugin_network::{PluginCancellation, PluginNetwork, PluginSecrets};
pub use publish::{spawn_publisher, PublishReport, PublishedTable};
pub use registry::{EngineRegistry, NodeConfig};
pub use result::QueryResult;
pub use search::SearchMatch;
pub use secrets::{FileSecrets, MemorySecrets, SecretBackend, SecretKind};
pub use session::{OikomeSession, SessionConfig};
pub use snapshot::HashCache;
pub use sources::{spawn_source_sync, LastPull, PullReport, PulledTable, SourceRun};
pub use storage::{
    spawn_storage_sync, PushReport, PushedTable, StorageCredentials, StorageSecrets,
};
pub use subscribe::{spawn_refresher, RefreshReport, RefreshedTable};
pub use system_catalog::SYSTEM_SCHEMA;
pub use wasm_sources::PLUGIN_MANIFEST_VERSIONS;
