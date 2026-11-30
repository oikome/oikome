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

//! A collection's index in SQL: `<collection>._index` (PR 35). The index the
//! owner builds (Build Index) keeps passages of the collection's files, and
//! vectors once a model is chosen, in Lance (docs/knowledge-schema.md §5.1).
//! SQL reads them as a read-only view of the passages search finds: the
//! current conversion of each file, without the passages the owner turned
//! off. It goes with its collection, as the passages do: shared, granted
//! and removed with it.

use std::path::Path;
use std::sync::Arc;

use arrow_array::{RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use oikome_catalog::OikomeCatalog;
use oikome_engine::name::quote_ident;
use oikome_engine::{QualifiedName, QueryEngine, SpaceSource, TableSource};

use super::catalog::Catalog;
use crate::error::SessionError;
use crate::inplace::INDEX;

/// What a reader of the index needs: where each passage is and what it
/// says. The bookkeeping (asset, conversion, digests) stays out.
const COLUMNS: [&str; 9] = [
    "chunk_id",
    "channel",
    "path",
    "seq",
    "heading",
    "text",
    "page",
    "line_start",
    "line_end",
];

/// Attach `space`'s index as `<space>._index` when it has one, and say
/// whether it does. Nothing here stops the collection's other tables from
/// binding: when the index cannot be read (the `lance` extension is not on
/// this node, its control plane is unreadable), `_index` says why.
pub(crate) async fn attach(
    catalog: &OikomeCatalog,
    engine: &Arc<dyn QueryEngine>,
    space: &str,
) -> bool {
    let dir = catalog.oikome_dir().join("knowledge").join(space);
    let root = dir.join("lance");
    if !root.join("chunks.lance").exists() {
        return false;
    }
    if let Err(e) = Box::pin(view(engine, space, &dir, &root)).await {
        let _ = engine
            .attach(
                &QualifiedName::new(space, INDEX),
                TableSource::Unavailable {
                    message: format!("{space}.{INDEX} can't be read right now: {e}"),
                },
            )
            .await;
    }
    true
}

async fn view(
    engine: &Arc<dyn QueryEngine>,
    space: &str,
    dir: &Path,
    root: &Path,
) -> Result<(), SessionError> {
    let cat = Catalog::open(dir)?;
    let current: Vec<String> = cat.current()?.into_values().collect();
    let off: Vec<String> = cat.disabled()?.into_iter().collect();

    // The passages, as the knowledge store attaches them (a name no Space
    // can have: Space names have no ':').
    let namespace = format!("oikome-knowledge:{space}");
    engine
        .attach_space(
            &namespace,
            SpaceSource::LanceNamespace {
                root: root.to_path_buf(),
            },
        )
        .await?;
    let passages = QualifiedName::new(namespace.as_str(), "chunks");
    let schema = engine.table_schema(&passages).await?;
    // A vector column per model, `vec_<model>`, once one is chosen.
    let vectors = schema
        .fields()
        .iter()
        .map(|field| field.name().as_str())
        .filter(|name| name.starts_with("vec_"));

    // Which conversions are current, which passages are off: kept beside
    // the view, in a schema no collection can name either.
    let filters = format!("oikome-index:{space}");
    for (table, column, values) in [
        ("current", "conversion_id", current),
        ("off", "chunk_id", off),
    ] {
        let schema = Arc::new(Schema::new(vec![Field::new(column, DataType::Utf8, false)]));
        let batch =
            RecordBatch::try_new(schema.clone(), vec![Arc::new(StringArray::from(values))])?;
        engine
            .attach(
                &QualifiedName::new(filters.as_str(), table),
                TableSource::ArrowBatches {
                    schema,
                    batches: vec![batch],
                },
            )
            .await?;
    }

    let columns: Vec<String> = COLUMNS
        .iter()
        .copied()
        .chain(vectors)
        .map(quote_ident)
        .collect();
    engine
        .execute(
            &format!("CREATE SCHEMA IF NOT EXISTS {}", quote_ident(space)),
            &[],
        )
        .await?;
    engine
        .execute(
            &format!(
                "CREATE OR REPLACE VIEW {space}.{index} AS SELECT {columns} FROM {passages} \
                 WHERE conversion_id IN (SELECT conversion_id FROM {filters}.\"current\") \
                 AND chunk_id NOT IN (SELECT chunk_id FROM {filters}.\"off\")",
                space = quote_ident(space),
                index = quote_ident(INDEX),
                columns = columns.join(", "),
                passages = passages.quoted(),
                filters = quote_ident(&filters),
            ),
            &[],
        )
        .await?;
    Ok(())
}
