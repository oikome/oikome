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

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::sync::Arc;

use arrow_array::Array;

use arrow_schema::{DataType, Field, Schema, SchemaRef};
use oikome_catalog::LocationFormat;
use oikome_engine::{QualifiedName, TableSource};
use oikome_semantic::{parse_single, DescribeRequest, OikomeStatement};
use serde_json::Value;
use sqlparser::ast::ObjectName;

use crate::error::SessionError;
use crate::result::QueryResult;
use crate::session::OikomeSession;

/// Oikome's reserved, read-only system schema.
pub const SYSTEM_SCHEMA: &str = oikome_core::SYSTEM_SCHEMA;

/// The system relations currently available.
pub const RELATIONS: [&str; 3] = ["columns", "files", "tables"];

/// Attach the current caller's system relations to DuckDB, for the query
/// `sql`. Only the relations it names are filled: each one reads every
/// readable collection (`columns` every table's schema), so a query of
/// `oikome.tables` does not pay for the others. The rest are attached
/// empty, with their schemas, so a plan over the schema still binds.
pub(crate) async fn bind(session: &OikomeSession, sql: &str) -> Result<(), SessionError> {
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
    let named = referenced(sql);
    let wanted = |relation: &str| named.is_empty() || named.contains(relation);
    let files = if wanted("files") {
        file_rows(session).await
    } else {
        Vec::new()
    };
    let tables = if wanted("tables") {
        table_rows(session).await
    } else {
        Vec::new()
    };
    let columns = if wanted("columns") {
        column_rows(session).await
    } else {
        Vec::new()
    };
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

/// The system relations `sql` names (`oikome.tables`, …, in any case);
/// none when it cannot be read, so that every relation is filled.
fn referenced(sql: &str) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    if let Ok(OikomeStatement::Sql(stmt)) = parse_single(sql) {
        let _ = sqlparser::ast::visit_relations(&*stmt, |name: &ObjectName| {
            let parts: Vec<String> = name
                .0
                .iter()
                .filter_map(|part| part.as_ident().map(|ident| ident.value.clone()))
                .collect();
            if let [schema, relation] = parts.as_slice() {
                if schema.eq_ignore_ascii_case(SYSTEM_SCHEMA) {
                    named.insert(relation.to_ascii_lowercase());
                }
            }
            ControlFlow::<()>::Continue(())
        });
    }
    named.retain(|relation| RELATIONS.contains(&relation.as_str()));
    named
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

/// Every readable file of every folder viewed in place. A collection whose
/// files cannot be listed (its index unreadable, its place gone) is left
/// out, as `tables` and `columns` leave out what cannot be read.
async fn file_rows(session: &OikomeSession) -> Vec<Vec<Value>> {
    let mut out = Vec::new();
    for space in session.catalog.list_spaces() {
        match Box::pin(files_of(session, &space.name, &space.location)).await {
            Ok(rows) => out.extend(rows),
            Err(e) => {
                tracing::warn!(collection = %space.name, error = %e, "oikome.files leaves out a collection")
            }
        }
    }
    out
}

async fn files_of(
    session: &OikomeSession,
    space: &str,
    location: &str,
) -> Result<Vec<Vec<Value>>, SessionError> {
    let location = session.catalog.get_location(location)?;
    if !matches!(location.format, LocationFormat::InPlace { .. })
        || !unrestricted_files(session, space)
    {
        return Ok(Vec::new());
    }
    // Binding an in-place Space also rebuilds a deleted index.
    Box::pin(crate::inplace::bound(
        &session.catalog,
        session.engines(),
        &location,
    ))
    .await?;
    let files = crate::inplace::list_deep(&session.catalog, &location, None, None, 0, u64::MAX)?;
    let mut out = Vec::with_capacity(files.files.len());
    for file in files.files {
        let dimensions = crate::inplace::dimensions(&session.catalog, &location, &file.path)?;
        let mut row = vec![Value::String(space.to_string())];
        row.extend(crate::file_object::object(
            &session.catalog,
            &location,
            &file,
            dimensions,
        ));
        out.push(row);
    }
    Ok(out)
}

/// Each readable collection's tables as `SHOW TABLES` lists them: their
/// type and format come from the catalog, so no table is read.
async fn table_rows(session: &OikomeSession) -> Vec<Vec<Value>> {
    let mut out = Vec::new();
    for space in session.catalog.list_spaces() {
        let Ok(QueryResult::Batches { batches, .. }) = session.show_tables(Some(&space.name)).await
        else {
            continue;
        };
        for batch in batches {
            let text = |column: usize, row: usize| {
                batch
                    .column(column)
                    .as_any()
                    .downcast_ref::<arrow_array::StringArray>()
                    .filter(|values| !values.is_null(row))
                    .map(|values| Value::String(values.value(row).to_string()))
                    .unwrap_or(Value::Null)
            };
            for row in 0..batch.num_rows() {
                out.push(vec![
                    Value::String(space.name.clone()),
                    text(0, row),
                    text(1, row),
                    text(2, row),
                ]);
            }
        }
    }
    out
}

async fn column_rows(session: &OikomeSession) -> Vec<Vec<Value>> {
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
    out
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
