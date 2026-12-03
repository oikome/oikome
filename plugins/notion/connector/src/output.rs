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

use crate::ConnectError;

/// One file produced by the shared sync logic. Native comparison keeps its
/// bytes; the component keeps only the host handle and path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProducedFile {
    pub id: u32,
    pub path: String,
    pub bytes: Vec<u8>,
}

/// Streaming destination for Markdown, CSV and attachments.
pub trait FileOutput: Send {
    /// Start a file and return its connector-local handle.
    fn begin(&mut self, path: &str) -> Result<u32, ConnectError>;
    /// Append a chunk to a file started earlier.
    fn append(&mut self, id: u32, bytes: &[u8]) -> Result<(), ConnectError>;
    /// Finish a file.
    fn finish(&mut self, id: u32) -> Result<(), ConnectError>;
    /// Take the files produced since the previous drain.
    fn drain(&mut self) -> Vec<ProducedFile>;

    /// Write a complete small text file through the same streaming path.
    fn write(&mut self, path: &str, bytes: Vec<u8>) -> Result<ProducedFile, ConnectError> {
        let id = self.begin(path)?;
        self.append(id, &bytes)?;
        self.finish(id)?;
        Ok(ProducedFile {
            id,
            path: path.to_string(),
            bytes,
        })
    }
}

/// Native test output, collecting bytes for comparison with the component.
#[derive(Debug, Default)]
pub struct CollectOutput {
    files: Vec<ProducedFile>,
    next: u32,
}

impl FileOutput for CollectOutput {
    fn begin(&mut self, path: &str) -> Result<u32, ConnectError> {
        let id = self.next;
        self.next += 1;
        self.files.push(ProducedFile {
            id,
            path: path.to_string(),
            bytes: Vec::new(),
        });
        Ok(id)
    }

    fn append(&mut self, id: u32, bytes: &[u8]) -> Result<(), ConnectError> {
        let file = self
            .files
            .iter_mut()
            .find(|file| file.id == id)
            .ok_or_else(|| ConnectError::Format("unknown output file".into()))?;
        file.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn finish(&mut self, _id: u32) -> Result<(), ConnectError> {
        Ok(())
    }

    fn drain(&mut self) -> Vec<ProducedFile> {
        std::mem::take(&mut self.files)
    }
}
