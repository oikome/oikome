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

//! Make a Space's tables visible to its engine.

use std::collections::BTreeMap;
use std::sync::Arc;

use oikome_catalog::{LocationFormat, OikomeCatalog, Space};
use oikome_core::{EngineKind, SpaceKind};
use oikome_engine::{QualifiedName, QueryEngine, SpaceSource, TableSource};

use crate::error::SessionError;
use crate::registry::EngineRegistry;
use crate::subscribe::{replica_lance_root, replica_tables};

/// Snapshot to use per table when binding an analytical Space; `None`
/// entries (or a missing table) mean "current".
pub type SnapshotPins = BTreeMap<String, Option<i64>>;

/// Attach every table of `space` to its engine and return the engine.
///
/// Attaching is idempotent, so calling this before every statement only
/// costs a registry lookup per table when nothing changed.
pub async fn bind_space(
    catalog: &OikomeCatalog,
    engines: &EngineRegistry,
    space: &Space,
    pins: Option<&SnapshotPins>,
) -> Result<Arc<dyn QueryEngine>, SessionError> {
    let engine = engines.engine_for(space)?;
    if space.kind == SpaceKind::Transactional || space.engine == EngineKind::Flight {
        // The SQLite engine attaches its file when opened; a remote Space
        // queried over Flight has its tables on its owner.
        return Ok(engine);
    }

    let location = catalog.get_location(&space.location)?;
    match &location.format {
        LocationFormat::Lance { .. } => {
            let root = catalog.lance_root(&location)?;
            engine
                .attach_space(&space.name, SpaceSource::LanceNamespace { root })
                .await?;
        }
        LocationFormat::Replica { .. } | LocationFormat::StorageCopy
            if replica_lance_root(catalog, &location)?.is_some() =>
        {
            let root = replica_lance_root(catalog, &location)?.unwrap_or_default();
            engine
                .attach_space(&space.name, SpaceSource::LanceNamespace { root })
                .await?;
        }
        LocationFormat::Replica { .. } | LocationFormat::StorageCopy => {
            let tables = replica_tables(catalog, &location)?;
            for attached in engine.table_names(&space.name).await? {
                if !tables.iter().any(|(name, _, _)| *name == attached) {
                    engine
                        .detach(&QualifiedName::new(&space.name, &attached))
                        .await?;
                }
            }
            for (table, files, schema) in tables {
                engine
                    .attach(
                        &QualifiedName::new(&space.name, &table),
                        TableSource::ParquetFiles { files, schema },
                    )
                    .await?;
            }
        }
        LocationFormat::IcebergParquet { .. } => {
            let tables = catalog.space_tables(space).await?;
            // Forget tables dropped since the last bind, so a stale view can
            // never read deleted files.
            for attached in engine.table_names(&space.name).await? {
                if !tables.contains(&attached) {
                    engine
                        .detach(&QualifiedName::new(&space.name, &attached))
                        .await?;
                }
            }
            for table in tables {
                let pin = pins.and_then(|p| p.get(&table).copied().flatten());
                let resolved = catalog.resolve_table(space, &table, pin).await?;
                engine
                    .attach(
                        &QualifiedName::new(&space.name, &table),
                        TableSource::ParquetFiles {
                            files: resolved.files,
                            schema: resolved.schema,
                        },
                    )
                    .await?;
            }
        }
        LocationFormat::SqliteFile { .. } => {
            if space.engine != EngineKind::DuckDb {
                return Err(SessionError::Unsupported(format!(
                    "space '{}' is analytical over a SQLite location but uses engine {}",
                    space.name, space.engine
                )));
            }
            let path = catalog.sqlite_path(&location)?;
            // The writer's SQLite engine knows the table names; open it (read
            // access only) to enumerate them.
            let lister = engines.sqlite_for(space)?;
            for table in lister.table_names(&space.name).await? {
                engine
                    .attach(
                        &QualifiedName::new(&space.name, &table),
                        TableSource::SqliteFile {
                            path: path.clone(),
                            table,
                        },
                    )
                    .await?;
            }
        }
        LocationFormat::InPlace { .. } => {
            // Boxed: scanning a folder is a large future, and every
            // statement binds its Spaces.
            let bound = Box::pin(crate::inplace::bound(catalog, engines, &location)).await?;
            // Its analysis tables, made from its files and kept in Iceberg
            // under its name, beside the file tables. These keep their
            // complete filenames, which analysis names never are; should a
            // dataset share an analysis table's name, the analysis table is read.
            let analysis = catalog.tables_in(&space.name).await?;
            let mut names = vec![crate::inplace::FILES.to_string()];
            // Its index, when Build Index has made one: `<space>._index`.
            #[cfg(feature = "knowledge")]
            if crate::knowledge::attach_index(catalog, &engine, &space.name).await {
                names.push(crate::inplace::INDEX.to_string());
            }
            names.extend(bound.tables.iter().map(|(name, _)| name.clone()));
            names.extend(analysis.iter().map(|(name, _)| name.clone()));
            for attached in engine.table_names(&space.name).await? {
                if !names.contains(&attached) {
                    engine
                        .detach(&QualifiedName::new(&space.name, &attached))
                        .await?;
                }
            }
            engine
                .attach(
                    &QualifiedName::new(&space.name, crate::inplace::FILES),
                    TableSource::ParquetFiles {
                        files: vec![bound.files],
                        schema: crate::inplace::files_schema(),
                    },
                )
                .await?;
            for (table, source) in bound.tables {
                if analysis.iter().any(|(name, _)| *name == table) {
                    continue;
                }
                let name = QualifiedName::new(&space.name, &table);
                let dataset = matches!(
                    source,
                    TableSource::LanceDataset { .. } | TableSource::IcebergTable { .. }
                );
                if let Err(e) = engine.attach(&name, source).await {
                    // A dataset this computer can't read yet (its extension
                    // is missing) leaves the collection's other tables be.
                    if !dataset {
                        return Err(e.into());
                    }
                    engine
                        .attach(
                            &name,
                            TableSource::Unavailable {
                                message: e.to_string(),
                            },
                        )
                        .await?;
                }
            }
            for (table, resolved) in analysis {
                engine
                    .attach(
                        &QualifiedName::new(&space.name, &table),
                        TableSource::ParquetFiles {
                            files: resolved.files,
                            schema: resolved.schema,
                        },
                    )
                    .await?;
            }
        }
        LocationFormat::Remote { .. } => {
            return Err(SessionError::Unsupported(format!(
                "space '{}' is bound to a remote location but is not a remote space",
                space.name
            )))
        }
    }
    Ok(engine)
}
