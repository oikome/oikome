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

//! A connector whose destination is a folder of ordinary files rather than
//! rows of a transactional Space. The node owns all filesystem access: a
//! connector returns relative paths and bytes, and a complete listing of the
//! files it currently owns. Only files from the previous committed listing
//! may be removed.

use async_trait::async_trait;

use crate::ConnectError;

/// Live progress of one file-source pull. Stage values are stable identifiers
/// for the app to translate; `current` is the remote item's own title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileProgress {
    pub discovered: u64,
    pub processed: u64,
    pub total: Option<u64>,
    pub stage: String,
    pub current: Option<String>,
}

/// One file to create or replace, at a `/`-separated path within the
/// source's own destination folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWrite {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// One source-owned file renamed within the destination folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMove {
    pub from: String,
    pub to: String,
}

/// The files changed by one pull and the connector's next cursor.
#[derive(Debug, Default)]
pub struct FilePull {
    pub writes: Vec<FileWrite>,
    /// Owned files whose paths changed. Destinations with fresh writes are
    /// written directly; the node physically moves only the other files.
    pub moves: Vec<FileMove>,
    /// Every file the connector owns after this pull, including unchanged
    /// files carried over from the previous cursor.
    pub paths: Vec<String>,
    pub cursor: Option<String>,
    /// Whether `paths` is a complete inventory. A complete pull removes only
    /// previously owned paths that are absent from it.
    pub complete: bool,
}

/// A source that keeps ordinary files in step with an external app.
#[async_trait]
pub trait FileConnector: Send + Sync {
    /// The connector kind, such as `notion`.
    fn kind(&self) -> &'static str;

    /// Read changes since `cursor`, or make a full export when it is `None`.
    async fn pull_files(&self, cursor: Option<&str>) -> Result<FilePull, ConnectError>;

    /// Read with live progress. Connectors without detailed reporting keep
    /// the same behavior through this default implementation.
    async fn pull_files_with_progress(
        &self,
        cursor: Option<&str>,
        progress: &(dyn Fn(FileProgress) + Send + Sync),
    ) -> Result<FilePull, ConnectError> {
        let _ = progress;
        self.pull_files(cursor).await
    }
}
