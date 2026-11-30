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

use std::path::PathBuf;

use arrow_array::RecordBatch;
use arrow_schema::SchemaRef;

/// A physical source an engine can be asked to expose as a table.
#[derive(Debug, Clone)]
pub enum TableSource {
    /// A set of Parquet files, typically the data files of one Iceberg snapshot.
    ///
    /// `files` may be empty for a table without a snapshot; the engine must
    /// then expose an empty table with `schema`.
    ParquetFiles {
        files: Vec<PathBuf>,
        schema: SchemaRef,
    },
    /// One table inside a SQLite database file.
    SqliteFile { path: PathBuf, table: String },
    /// In-memory Arrow batches (remote results, temporary tables).
    ArrowBatches {
        schema: SchemaRef,
        batches: Vec<RecordBatch>,
    },
    /// A data file read where it is, each time the table is read (a folder
    /// viewed in place, §7.7). The engine never writes it. A direct file table
    /// also exposes its collection-relative `source_file`.
    File {
        path: PathBuf,
        format: FileFormat,
        source_file: Option<String>,
    },
    /// A Lance dataset another program wrote, read where it is: its latest
    /// version each time it is read (PR 31). The engine never writes it.
    LanceDataset { path: PathBuf },
    /// An Iceberg table another program wrote, read from one of its
    /// metadata files, whose every path the node has checked (PR 31). The
    /// engine never writes it.
    IcebergTable { metadata: PathBuf },
    /// A table that can't be read now: reading it fails with `message`
    /// (the place its file is on can't be reached).
    Unavailable { message: String },
}

/// The kind of a data file read in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileFormat {
    Csv,
    Parquet,
    Json,
}

impl FileFormat {
    /// The format a file's extension names, if any.
    pub fn of_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "csv" | "tsv" => Some(FileFormat::Csv),
            "parquet" => Some(FileFormat::Parquet),
            "json" | "jsonl" | "ndjson" => Some(FileFormat::Json),
            _ => None,
        }
    }
}

/// A physical source an engine exposes as a whole Space: its tables appear as
/// `<space>.<table>` and are read and written through the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceSource {
    /// A directory of Lance datasets, one `<table>.lance` per table.
    LanceNamespace { root: PathBuf },
}

impl TableSource {
    /// Short human-readable kind, for error messages.
    pub fn kind_name(&self) -> &'static str {
        match self {
            TableSource::ParquetFiles { .. } => "parquet files",
            TableSource::SqliteFile { .. } => "sqlite file",
            TableSource::ArrowBatches { .. } => "arrow batches",
            TableSource::File { .. } => "file",
            TableSource::LanceDataset { .. } => "lance dataset",
            TableSource::IcebergTable { .. } => "iceberg table",
            TableSource::Unavailable { .. } => "unavailable table",
        }
    }
}
