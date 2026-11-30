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

//! `_source_file`, the file a row of a file's table or an analysis table
//! came from (PR 35), is a hidden column, as Databricks' `_metadata`,
//! ClickHouse's `_file` and BigQuery's `_FILE_NAME` are: `SELECT *` leaves
//! it out, and a query that names it has it. DuckDB's views have no hidden
//! columns, so the node writes `*` as `* EXCLUDE (_source_file)` over the
//! tables that have one, which DataFusion reads too when a query spans
//! collections. The tables themselves are left as they are, so grants, row
//! policies (which may filter by it) and views go on as before.

use std::ops::ControlFlow;

use sqlparser::ast::{
    ExcludeSelectItem, Ident, ObjectName, Query, Select, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, TableFactor, VisitMut, VisitorMut,
    WildcardAdditionalOptions,
};

/// The hidden column's name.
pub const SOURCE_FILE: &str = "_source_file";

/// Whether a statement names the column anywhere, and so has it: in what it
/// selects, a condition, a join, an order. A string that merely contains
/// the name counts too; it only shows the column.
pub(crate) fn named(sql: &str) -> bool {
    sql.to_ascii_lowercase().contains(SOURCE_FILE)
}

/// Leave the column out of every `*` (and `t.*`) over a table that has one:
/// `has(collection, table)` says which do.
pub(crate) fn hide(stmt: &mut sqlparser::ast::Statement, has: &dyn Fn(&str, &str) -> bool) {
    let _ = stmt.visit(&mut Hide { has });
}

struct Hide<'a> {
    has: &'a dyn Fn(&str, &str) -> bool,
}

impl VisitorMut for Hide<'_> {
    type Break = ();

    // Every query, a subquery's and a CTE's too: their own `*` read their
    // own tables.
    fn pre_visit_query(&mut self, query: &mut Query) -> ControlFlow<()> {
        hide_in(&mut query.body, self.has);
        ControlFlow::Continue(())
    }
}

fn hide_in(body: &mut SetExpr, has: &dyn Fn(&str, &str) -> bool) {
    match body {
        SetExpr::Select(select) => hide_in_select(select, has),
        SetExpr::SetOperation { left, right, .. } => {
            hide_in(left, has);
            hide_in(right, has);
        }
        // A nested query is visited as one; nothing else has a `*`.
        _ => {}
    }
}

fn hide_in_select(select: &mut Select, has: &dyn Fn(&str, &str) -> bool) {
    // The tables this SELECT reads itself (not through a subquery), by the
    // name its columns are qualified with, and whether each has the column.
    let mut tables: Vec<(String, bool)> = Vec::new();
    for from in &select.from {
        for factor in std::iter::once(&from.relation).chain(from.joins.iter().map(|j| &j.relation))
        {
            let TableFactor::Table {
                name, alias, args, ..
            } = factor
            else {
                continue;
            };
            if args.is_some() {
                continue;
            }
            let parts: Vec<&str> = name
                .0
                .iter()
                .filter_map(|part| part.as_ident())
                .map(|ident| ident.value.as_str())
                .collect();
            let [collection, table] = parts.as_slice() else {
                continue;
            };
            let qualifier = alias
                .as_ref()
                .map_or_else(|| table.to_string(), |alias| alias.name.value.clone());
            tables.push((qualifier, has(collection, table)));
        }
    }
    if !tables.iter().any(|(_, has)| *has) {
        return;
    }
    for item in &mut select.projection {
        match item {
            SelectItem::Wildcard(options) => exclude(options),
            SelectItem::QualifiedWildcard(
                SelectItemQualifiedWildcardKind::ObjectName(name),
                options,
            ) => {
                let qualifier = name
                    .0
                    .last()
                    .and_then(|part| part.as_ident())
                    .map(|ident| ident.value.as_str());
                if tables
                    .iter()
                    .any(|(table, has)| *has && Some(table.as_str()) == qualifier)
                {
                    exclude(options);
                }
            }
            _ => {}
        }
    }
}

fn exclude(options: &mut WildcardAdditionalOptions) {
    let column = ObjectName::from(vec![Ident::new(SOURCE_FILE)]);
    options.opt_exclude = Some(match options.opt_exclude.take() {
        None => ExcludeSelectItem::Multiple(vec![column]),
        Some(ExcludeSelectItem::Single(one)) => ExcludeSelectItem::Multiple(vec![one, column]),
        Some(ExcludeSelectItem::Multiple(mut many)) => {
            many.push(column);
            ExcludeSelectItem::Multiple(many)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use oikome_semantic::{parse_single, OikomeStatement};

    fn hidden(sql: &str) -> String {
        let OikomeStatement::Sql(stmt) = parse_single(sql).unwrap() else {
            panic!("{sql}");
        };
        let mut stmt = *stmt;
        hide(&mut stmt, &|collection, table| {
            collection == "c" && table.ends_with(".csv")
        });
        stmt.to_string()
    }

    #[test]
    fn a_star_over_a_table_with_the_column_leaves_it_out() {
        assert_eq!(
            hidden("SELECT * FROM c.\"rows.csv\""),
            "SELECT * EXCLUDE (_source_file) FROM c.\"rows.csv\""
        );
        assert_eq!(
            hidden("SELECT r.*, f.* FROM c.\"rows.csv\" AS r JOIN oikome.files AS f ON true"),
            "SELECT r.* EXCLUDE (_source_file), f.* FROM c.\"rows.csv\" AS r \
             JOIN oikome.files AS f ON true"
        );
        assert_eq!(
            hidden("SELECT * EXCLUDE (id) FROM c.\"rows.csv\""),
            "SELECT * EXCLUDE (id, _source_file) FROM c.\"rows.csv\""
        );
        // A subquery's, a CTE's and a UNION's own stars.
        assert_eq!(
            hidden("SELECT * FROM (SELECT * FROM c.\"rows.csv\") AS t"),
            "SELECT * FROM (SELECT * EXCLUDE (_source_file) FROM c.\"rows.csv\") AS t"
        );
        assert_eq!(
            hidden("WITH t AS (SELECT * FROM c.\"a.csv\") SELECT * FROM t UNION ALL SELECT * FROM c.\"b.csv\""),
            "WITH t AS (SELECT * EXCLUDE (_source_file) FROM c.\"a.csv\") \
             SELECT * FROM t UNION ALL SELECT * EXCLUDE (_source_file) FROM c.\"b.csv\""
        );
    }

    #[test]
    fn tables_without_the_column_are_left_as_written() {
        for sql in [
            "SELECT * FROM c.items",
            "SELECT * FROM oikome.files",
            "SELECT id FROM c.\"rows.csv\"",
            "SELECT 1",
        ] {
            assert_eq!(hidden(sql), sql);
        }
    }

    #[test]
    fn a_statement_naming_the_column_has_it() {
        assert!(named("SELECT _source_file FROM c.\"rows.csv\""));
        assert!(named(
            "SELECT * FROM c.\"rows.csv\" r JOIN oikome.files f ON f.path = r.\"_SOURCE_FILE\""
        ));
        assert!(named(
            "SELECT * FROM c.\"a.csv\" JOIN c.\"b.csv\" USING (_source_file)"
        ));
        assert!(!named("SELECT * FROM c.\"rows.csv\""));
    }
}
