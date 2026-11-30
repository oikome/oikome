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

//! Oikome's own read-only `oikome` schema. It is generated from the catalog
//! and rebuildable file indexes, never DuckDB's unrestricted catalog.

use std::sync::Arc;

use arrow_schema::{DataType, Field, Schema, SchemaRef};
use oikome_catalog::LocationFormat;
use oikome_engine::{QualifiedName, TableSource};
use oikome_semantic::DescribeRequest;
use serde_json::Value;

use crate::error::SessionError;
use crate::session::OikomeSession;

/// Oikome's reserved, read-only system schema.
pub const SYSTEM_SCHEMA: &str = "oikome";

/// The system relations currently available.
pub const RELATIONS: [&str; 3] = ["columns", "files", "tables"];

/// Attach the current caller's system relations to DuckDB.
pub(crate) async fn bind(session: &OikomeSession) -> Result<(), SessionError> {
    if let Some(principal) = session.principal() {
        let any = session
            .catalog
            .list_spaces()
            .into_iter()
            .any(|space| session.catalog.has_grants_in(principal, &space.name));
        if !any {
            return Err(SessionError::PermissionDenied(
                "the caller has no readable collections".into(),
            ));
        }
    }
    let engine = session.engines().duckdb()?;
    let files = file_rows(session).await?;
    let tables = table_rows(session).await?;
    let columns = column_rows(session).await?;
    for (name, schema, rows) in [
        ("files", files_schema(), files),
        ("tables", tables_schema(), tables),
        ("columns", columns_schema(), columns),
    ] {
        let batch = crate::file_object::batch(schema.clone(), &rows)?;
        engine
            .attach(
                &QualifiedName::new(SYSTEM_SCHEMA, name),
                TableSource::ArrowBatches {
                    schema,
                    batches: vec![batch],
                },
            )
            .await?;
    }
    Ok(())
}

fn files_schema() -> SchemaRef {
    let mut fields = vec![Field::new("collection", DataType::Utf8, false)];
    fields.extend(
        crate::file_object::schema()
            .fields()
            .iter()
            .map(|field| field.as_ref().clone()),
    );
    Arc::new(Schema::new(fields))
}

fn tables_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("collection", DataType::Utf8, false),
        Field::new("name", DataType::Utf8, false),
        Field::new("type", DataType::Utf8, false),
        Field::new("format", DataType::Utf8, true),
    ]))
}

fn columns_schema() -> SchemaRef {
    Arc::new(Schema::new(vec![
        Field::new("collection", DataType::Utf8, false),
        Field::new("table", DataType::Utf8, false),
        Field::new("name", DataType::Utf8, false),
        Field::new("type", DataType::Utf8, false),
        Field::new("chart_type", DataType::Utf8, false),
        Field::new("read_type", DataType::Utf8, true),
        Field::new("nullable", DataType::Boolean, false),
    ]))
}

async fn file_rows(session: &OikomeSession) -> Result<Vec<Vec<Value>>, SessionError> {
    let mut out = Vec::new();
    for space in session.catalog.list_spaces() {
        let location = session.catalog.get_location(&space.location)?;
        if !matches!(location.format, LocationFormat::InPlace { .. })
            || !unrestricted_files(session, &space.name)
        {
            continue;
        }
        // Binding an in-place Space also rebuilds a deleted index.
        Box::pin(crate::inplace::bound(
            &session.catalog,
            session.engines(),
            &location,
        ))
        .await?;
        let files = crate::inplace::list_deep(&session.catalog, &location, None, 0, u64::MAX)?;
        for file in files.files {
            let dimensions = crate::inplace::dimensions(&session.catalog, &location, &file.path)?;
            let mut row = vec![Value::String(space.name.clone())];
            row.extend(crate::file_object::object(
                &session.catalog,
                &location,
                &file,
                dimensions,
            ));
            out.push(row);
        }
    }
    Ok(out)
}

async fn table_rows(session: &OikomeSession) -> Result<Vec<Vec<Value>>, SessionError> {
    let mut out = Vec::new();
    for space in session.catalog.list_spaces() {
        let Ok(relations) = session.readable_relations(&space.name).await else {
            continue;
        };
        for table in relations {
            if table == crate::inplace::FILES {
                continue;
            }
            let described = session
                .describe_metadata(&DescribeRequest {
                    space: Some(space.name.clone()),
                    table: table.clone(),
                    detail: false,
                })
                .await;
            let Ok(described) = described else {
                continue;
            };
            out.push(vec![
                Value::String(space.name.clone()),
                Value::String(table),
                Value::String(described.table_type),
                described.format.map(Value::String).unwrap_or(Value::Null),
            ]);
        }
    }
    Ok(out)
}

async fn column_rows(session: &OikomeSession) -> Result<Vec<Vec<Value>>, SessionError> {
    let mut out = Vec::new();
    for space in session.catalog.list_spaces() {
        let Ok(relations) = session.readable_relations(&space.name).await else {
            continue;
        };
        for table in relations {
            if table == crate::inplace::FILES {
                continue;
            }
            let described = session
                .describe_metadata(&DescribeRequest {
                    space: Some(space.name.clone()),
                    table: table.clone(),
                    detail: false,
                })
                .await;
            let Ok(described) = described else {
                continue;
            };
            for column in described.columns {
                out.push(vec![
                    Value::String(space.name.clone()),
                    Value::String(table.clone()),
                    Value::String(column.name),
                    Value::String(column.data_type),
                    Value::String(column.chart_type),
                    column.read_type.map(Value::String).unwrap_or(Value::Null),
                    Value::Bool(column.nullable),
                ]);
            }
        }
    }
    Ok(out)
}

fn unrestricted_files(session: &OikomeSession, space: &str) -> bool {
    let Some(principal) = session.principal() else {
        return true;
    };
    let Some(access) =
        crate::principal_access(&session.catalog, principal, space, crate::inplace::FILES)
    else {
        return false;
    };
    access.columns.is_none()
        && !session
            .catalog
            .policies_on(space, crate::inplace::FILES)
            .into_iter()
            .any(|policy| policy.principals.iter().any(|p| p == principal))
}
