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

//! The SQL representation of any indexed file. The index keeps its UI-oriented
//! kinds; SQL presents one stable file/table distinction and a format column.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow_array::{
    ArrayRef, BooleanArray, Int64Array, RecordBatch, StringArray, TimestampMillisecondArray,
};
use arrow_schema::{DataType, Field, Schema, SchemaRef, TimeUnit};
use oikome_catalog::{Location, LocationFormat, OikomeCatalog};
use serde_json::{Map, Value};

use crate::error::SessionError;
use crate::inplace::{FileEntry, DATASET, TABLE};

/// The fixed schema of the `files` relation and of a non-tabular file object.
pub fn schema() -> SchemaRef {
    let text = |name: &str, nullable| Field::new(name, DataType::Utf8, nullable);
    Arc::new(Schema::new(vec![
        text("path", false),
        text("name", false),
        text("folder", false),
        text("kind", false),
        text("format", true),
        Field::new("size", DataType::Int64, false),
        Field::new(
            "modified",
            DataType::Timestamp(TimeUnit::Millisecond, None),
            true,
        ),
        text("storage", false),
        text("uri", true).with_metadata(std::collections::HashMap::from([(
            "oikome.owner_only".into(),
            "true".into(),
        )])),
        text("text", true),
        text("metadata", false),
    ]))
}

/// One file's normalized format: its extension, or a dataset's format.
pub(crate) fn format_of(file: &FileEntry) -> Option<String> {
    if file.kind == DATASET {
        return file.text.clone();
    }
    Path::new(&file.path)
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty())
        .map(|extension| extension.to_ascii_lowercase())
}

/// One file object as the fixed SQL schema. Metadata is a JSON object whose
/// values retain their JSON types, including numbers and booleans.
pub(crate) fn object(
    catalog: &OikomeCatalog,
    location: &Location,
    file: &FileEntry,
    dimensions: Option<(u32, u32)>,
) -> Vec<Value> {
    let table = file.kind == TABLE || file.kind == DATASET;
    let mut metadata = Map::new();
    if table {
        if let Some(table) = analysis_table(catalog, location, &file.path) {
            metadata.insert("table".into(), Value::String(table));
        }
    }
    for (key, value) in [
        ("title", file.title.clone()),
        ("taken", file.taken.clone()),
        ("written", file.written.clone()),
        ("place", file.place.clone()),
        ("credit", file.credit.clone()),
    ] {
        if let Some(value) = value {
            metadata.insert(key.into(), Value::String(value));
        }
    }
    if let Some((width, height)) = dimensions {
        metadata.insert("width".into(), Value::from(width));
        metadata.insert("height".into(), Value::from(height));
    }
    let (storage, uri) = location_of(location, &file.path);
    vec![
        Value::String(file.path.clone()),
        Value::String(file.name.clone()),
        Value::String(
            Path::new(&file.path)
                .parent()
                .map(|folder| folder.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default(),
        ),
        Value::String(if table { "table" } else { "file" }.into()),
        format_of(file).map(Value::String).unwrap_or(Value::Null),
        Value::from(file.size),
        Value::from(file.modified_ms),
        Value::String(storage),
        uri.map(Value::String).unwrap_or(Value::Null),
        file.text.clone().map(Value::String).unwrap_or(Value::Null),
        Value::String(Value::Object(metadata).to_string()),
    ]
}

/// Build one Arrow batch from values in the schema's column order.
pub(crate) fn batch(schema: SchemaRef, rows: &[Vec<Value>]) -> Result<RecordBatch, SessionError> {
    let mut columns: Vec<ArrayRef> = Vec::with_capacity(schema.fields().len());
    for (index, field) in schema.fields().iter().enumerate() {
        let values = rows.iter().map(|row| &row[index]);
        let column: ArrayRef = match field.data_type() {
            DataType::Utf8 => Arc::new(StringArray::from(
                values
                    .map(|value| value.as_str().map(str::to_string))
                    .collect::<Vec<_>>(),
            )),
            DataType::Int64 => Arc::new(Int64Array::from(
                values
                    .map(|value| {
                        value
                            .as_i64()
                            .or_else(|| value.as_u64().and_then(|n| i64::try_from(n).ok()))
                    })
                    .collect::<Vec<_>>(),
            )),
            DataType::Timestamp(TimeUnit::Millisecond, _) => Arc::new(
                TimestampMillisecondArray::from(values.map(Value::as_i64).collect::<Vec<_>>()),
            ),
            DataType::Boolean => Arc::new(BooleanArray::from(
                values.map(Value::as_bool).collect::<Vec<_>>(),
            )),
            other => {
                return Err(SessionError::Unsupported(format!(
                    "unsupported file metadata type {other}"
                )))
            }
        };
        columns.push(column);
    }
    RecordBatch::try_new(schema, columns).map_err(SessionError::from)
}

fn analysis_table(catalog: &OikomeCatalog, location: &Location, path: &str) -> Option<String> {
    let space = catalog
        .list_spaces()
        .into_iter()
        .find(|space| space.location == location.id)?;
    let kept = catalog
        .oikome_dir()
        .join("analysis")
        .join(format!("{}.json", space.name));
    let value = std::fs::read(kept)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    value
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|value| value.get("tables"))
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|tables| tables.iter())
        .find_map(|(name, table)| {
            table
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flat_map(|files| files.iter())
                .any(|file| file.get("path").and_then(Value::as_str) == Some(path))
                .then_some(name.clone())
        })
        .or_else(|| {
            (Path::new(path)
                .parent()
                .is_none_or(|parent| parent == Path::new("")))
            .then(|| name_of(path).to_string())
        })
}

fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn location_of(location: &Location, path: &str) -> (String, Option<String>) {
    let LocationFormat::InPlace {
        place,
        path: root,
        sources,
    } = &location.format
    else {
        return ("local".into(), None);
    };
    let source = sources
        .as_ref()
        .and_then(|sources| {
            sources
                .iter()
                .filter_map(|source| {
                    let mount = source.mount.as_deref()?;
                    (path == mount || path.starts_with(&format!("{mount}/"))).then_some(source)
                })
                .max_by_key(|source| source.mount.as_ref().map(String::len).unwrap_or(0))
        })
        .map(|source| {
            let mount = source.mount.as_deref().unwrap_or_default();
            (
                source,
                path.strip_prefix(mount)
                    .and_then(|path| path.strip_prefix('/'))
                    .unwrap_or(path),
            )
        });
    let (place, root, relative) = match source {
        Some((source, relative)) => (source.place.as_deref(), source.root.as_str(), relative),
        None => (place.as_deref(), root.as_str(), path),
    };
    let storage = place.unwrap_or("local").to_string();
    let uri = if place.is_some() {
        Some(format!(
            "oikome://{storage}/{}/{}",
            root.trim_matches('/'),
            relative
        ))
    } else {
        let full = PathBuf::from(root).join(relative);
        Some(format!("file://{}", full.display()))
    };
    (storage, uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_has_the_same_fixed_schema() {
        let fields = schema();
        assert_eq!(
            fields
                .fields()
                .iter()
                .map(|field| field.name().as_str())
                .collect::<Vec<_>>(),
            [
                "path", "name", "folder", "kind", "format", "size", "modified", "storage", "uri",
                "text", "metadata"
            ]
        );
        assert_eq!(
            fields.field(6).data_type(),
            &DataType::Timestamp(TimeUnit::Millisecond, None)
        );
    }
}
