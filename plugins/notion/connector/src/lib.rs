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
//! attachments, and one CSV per data source.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::future::BoxFuture;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use oikome_connect::files::{FileConnector, FileMove, FileProgress, FilePull, FileWrite};
use oikome_connect::ConnectError;

mod api;
mod discovery;
mod markdown;
mod paths;
mod sync;

pub use api::{NotionSearchItem, NotionSource, NotionSyncSummary};
pub use oikome_connect::notion::{NotionRoot, NotionRootKind, KIND};

#[cfg(test)]
mod real_tests;
#[cfg(test)]
mod tests;
