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
//! ClickHouse's `_file` and BigQuery's `_FILE_NAME` are: the `*` of what a
//! statement returns leaves it out, and naming it adds it once
//! (`SELECT *, _source_file`). DuckDB's views have no hidden columns, so the
//! node writes that `*` as `* EXCLUDE (_source_file)`, which DataFusion reads
//! too when a query spans collections. Every other `*` (a subquery's, a
//! CTE's, the ones grants and views are written with) keeps the column, so
//! a condition, a join or an outer query can still use it, and the tables
//! themselves are left as they are.

use std::collections::BTreeMap;

use sqlparser::ast::{
    ExcludeSelectItem, Expr, Ident, ObjectName, Query, Select, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableFactor, TableWithJoins,
    WildcardAdditionalOptions,
};

/// The hidden column's name.
pub const SOURCE_FILE: &str = "_source_file";

/// How a relation in a FROM clause carries the column, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Carried {
    /// It has none.
    No,
    /// A table's own, or passed on by a `*`: hidden.
    Hidden,
    /// Selected by name in a subquery: an ordinary column from then on.
    Shown,
}

/// What the CTEs in scope carry, by name.
type Ctes = BTreeMap<String, Carried>;

/// Leave the column out of the `*` (and `t.*`) of what `stmt` returns, over
/// relations that carry it hidden: `has(collection, table)` says which
/// tables have one.
pub(crate) fn hide(stmt: &mut Statement, has: &dyn Fn(&str, &str) -> bool) {
    let query = match stmt {
        Statement::Query(query) => query,
        Statement::Insert(insert) => match insert.source.as_mut() {
            Some(query) => query,
            None => return,
        },
        _ => return,
    };
    hide_returned(query, has, &Ctes::new());
}

fn hide_returned(query: &mut Query, has: &dyn Fn(&str, &str) -> bool, outer: &Ctes) {
    let ctes = ctes_of(query, has, outer);
    hide_in(&mut query.body, has, &ctes);
}

/// The returned SELECTs: one, or each of a UNION's.
fn hide_in(body: &mut SetExpr, has: &dyn Fn(&str, &str) -> bool, ctes: &Ctes) {
    match body {
        SetExpr::Select(select) => hide_in_select(select, has, ctes),
        SetExpr::SetOperation { left, right, .. } => {
            hide_in(left, has, ctes);
            hide_in(right, has, ctes);
        }
        SetExpr::Query(query) => hide_returned(query, has, ctes),
        _ => {}
    }
}

fn hide_in_select(select: &mut Select, has: &dyn Fn(&str, &str) -> bool, ctes: &Ctes) {
    let from = from_carried(&select.from, has, ctes);
    // EXCLUDE goes by name: where a relation shows the column as an ordinary
    // one, the star keeps every column of that name.
    let star = if from.iter().any(|(_, c)| *c == Carried::Shown) {
        Carried::Shown
    } else {
        from.iter().map(|(_, c)| *c).max().unwrap_or(Carried::No)
    };
    for item in &mut select.projection {
        match item {
            SelectItem::Wildcard(options) if star == Carried::Hidden => exclude(options),
            SelectItem::QualifiedWildcard(
                SelectItemQualifiedWildcardKind::ObjectName(name),
                options,
            ) if qualified(&from, name) == Carried::Hidden => exclude(options),
            _ => {}
        }
    }
}

/// The CTEs `query` defines, each seeing those before it, over `outer`.
fn ctes_of(query: &Query, has: &dyn Fn(&str, &str) -> bool, outer: &Ctes) -> Ctes {
    let mut ctes = outer.clone();
    if let Some(with) = &query.with {
        for cte in &with.cte_tables {
            let carried = carried_query(&cte.query, has, &ctes);
            ctes.insert(cte.alias.name.value.to_ascii_lowercase(), carried);
        }
    }
    ctes
}

/// How a query's result carries the column.
fn carried_query(query: &Query, has: &dyn Fn(&str, &str) -> bool, outer: &Ctes) -> Carried {
    let ctes = ctes_of(query, has, outer);
    carried_body(&query.body, has, &ctes)
}

fn carried_body(body: &SetExpr, has: &dyn Fn(&str, &str) -> bool, ctes: &Ctes) -> Carried {
    match body {
        SetExpr::Select(select) => {
            let from = from_carried(&select.from, has, ctes);
            select
                .projection
                .iter()
                .map(|item| match item {
                    SelectItem::Wildcard(options) if !excludes(options) => {
                        from.iter().map(|(_, c)| *c).max().unwrap_or(Carried::No)
                    }
                    SelectItem::QualifiedWildcard(
                        SelectItemQualifiedWildcardKind::ObjectName(name),
                        options,
                    ) if !excludes(options) => qualified(&from, name),
                    SelectItem::UnnamedExpr(expr) if names_column(expr) => Carried::Shown,
                    SelectItem::ExprWithAlias { alias, .. }
                        if alias.value.eq_ignore_ascii_case(SOURCE_FILE) =>
                    {
                        Carried::Shown
                    }
                    _ => Carried::No,
                })
                .max()
                .unwrap_or(Carried::No)
        }
        // A UNION's columns are named by its first SELECT.
        SetExpr::SetOperation { left, .. } => carried_body(left, has, ctes),
        SetExpr::Query(query) => carried_query(query, has, ctes),
        _ => Carried::No,
    }
}

/// Each relation a SELECT reads itself, by the name its columns are
/// qualified with, and how it carries the column.
fn from_carried(
    from: &[TableWithJoins],
    has: &dyn Fn(&str, &str) -> bool,
    ctes: &Ctes,
) -> Vec<(String, Carried)> {
    let mut out = Vec::new();
    for table in from {
        relations(table, has, ctes, &mut out);
    }
    out
}

fn relations(
    table: &TableWithJoins,
    has: &dyn Fn(&str, &str) -> bool,
    ctes: &Ctes,
    out: &mut Vec<(String, Carried)>,
) {
    for factor in std::iter::once(&table.relation).chain(table.joins.iter().map(|j| &j.relation)) {
        match factor {
            TableFactor::Table {
                name,
                alias,
                args: None,
                ..
            } => {
                let parts: Vec<&str> = name
                    .0
                    .iter()
                    .filter_map(|part| part.as_ident())
                    .map(|ident| ident.value.as_str())
                    .collect();
                let (table, carried) = match parts.as_slice() {
                    [collection, table] => (
                        *table,
                        if has(collection, table) {
                            Carried::Hidden
                        } else {
                            Carried::No
                        },
                    ),
                    [cte] => (
                        *cte,
                        ctes.get(&cte.to_ascii_lowercase())
                            .copied()
                            .unwrap_or(Carried::No),
                    ),
                    _ => continue,
                };
                let qualifier = alias
                    .as_ref()
                    .map_or_else(|| table.to_string(), |alias| alias.name.value.clone());
                out.push((qualifier, carried));
            }
            TableFactor::Derived {
                subquery, alias, ..
            } => {
                let qualifier = alias
                    .as_ref()
                    .map_or_else(String::new, |alias| alias.name.value.clone());
                out.push((qualifier, carried_query(subquery, has, ctes)));
            }
            TableFactor::NestedJoin {
                table_with_joins, ..
            } => relations(table_with_joins, has, ctes, out),
            _ => {}
        }
    }
}

/// How the relation a `t.*` names carries the column.
fn qualified(from: &[(String, Carried)], name: &ObjectName) -> Carried {
    let Some(qualifier) = name.0.last().and_then(|part| part.as_ident()) else {
        return Carried::No;
    };
    from.iter()
        .filter(|(table, _)| table.eq_ignore_ascii_case(&qualifier.value))
        .map(|(_, c)| *c)
        .max()
        .unwrap_or(Carried::No)
}

/// `_source_file` or `t._source_file`.
fn names_column(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(ident) => ident.value.eq_ignore_ascii_case(SOURCE_FILE),
        Expr::CompoundIdentifier(parts) => parts
            .last()
            .is_some_and(|ident| ident.value.eq_ignore_ascii_case(SOURCE_FILE)),
        _ => false,
    }
}

fn excludes(options: &WildcardAdditionalOptions) -> bool {
    let column = |name: &ObjectName| {
        name.0
            .last()
            .and_then(|part| part.as_ident())
            .is_some_and(|ident| ident.value.eq_ignore_ascii_case(SOURCE_FILE))
    };
    match &options.opt_exclude {
        Some(ExcludeSelectItem::Single(name)) => column(name),
        Some(ExcludeSelectItem::Multiple(names)) => names.iter().any(column),
        None => false,
    }
}

fn exclude(options: &mut WildcardAdditionalOptions) {
    if excludes(options) {
        return;
    }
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
    fn the_star_of_what_a_query_returns_leaves_it_out() {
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
        // A condition still reads it.
        assert_eq!(
            hidden("SELECT * FROM c.\"rows.csv\" WHERE _source_file = 'rows.csv'"),
            "SELECT * EXCLUDE (_source_file) FROM c.\"rows.csv\" WHERE _source_file = 'rows.csv'"
        );
        // INSERT ... SELECT * as SELECT * reads.
        assert_eq!(
            hidden("INSERT INTO c.items SELECT * FROM c.\"rows.csv\""),
            "INSERT INTO c.items SELECT * EXCLUDE (_source_file) FROM c.\"rows.csv\""
        );
    }

    #[test]
    fn naming_it_adds_it_once() {
        assert_eq!(
            hidden("SELECT *, _source_file FROM c.\"rows.csv\""),
            "SELECT * EXCLUDE (_source_file), _source_file FROM c.\"rows.csv\""
        );
        // Selected by name in a subquery, it is an ordinary column after.
        let shown = "SELECT * FROM (SELECT id, _source_file FROM c.\"rows.csv\") AS s";
        assert_eq!(hidden(shown), shown);
    }

    #[test]
    fn inner_stars_keep_it_for_the_query_around_them() {
        // The subquery's own star keeps it; the star returned leaves it out.
        assert_eq!(
            hidden("SELECT * FROM (SELECT * FROM c.\"rows.csv\") AS t"),
            "SELECT * EXCLUDE (_source_file) FROM (SELECT * FROM c.\"rows.csv\") AS t"
        );
        let outer = "SELECT t._source_file FROM (SELECT * FROM c.\"rows.csv\") AS t";
        assert_eq!(hidden(outer), outer);
        assert_eq!(
            hidden(
                "WITH t AS (SELECT * FROM c.\"a.csv\") \
                 SELECT * FROM t UNION ALL SELECT * FROM c.\"b.csv\""
            ),
            "WITH t AS (SELECT * FROM c.\"a.csv\") \
             SELECT * EXCLUDE (_source_file) FROM t \
             UNION ALL SELECT * EXCLUDE (_source_file) FROM c.\"b.csv\""
        );
    }

    #[test]
    fn tables_without_it_are_left_as_written() {
        for sql in [
            "SELECT * FROM c.items",
            "SELECT * FROM oikome.files",
            "SELECT id FROM c.\"rows.csv\"",
            "SELECT * FROM (SELECT id FROM c.\"rows.csv\") AS t",
            "SELECT 1",
        ] {
            assert_eq!(hidden(sql), sql);
        }
    }
}
