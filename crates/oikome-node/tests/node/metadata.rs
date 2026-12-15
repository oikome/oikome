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

//! Metadata statements follow the session's grants and analysis types.

use std::sync::Arc;

use arrow_array::{Array, Int64Array, StringArray};
use iceberg::io::FileIO;
use oikome_catalog::OikomeCatalog;
use oikome_node::{
    EngineRegistry, NodeConfig, OikomeSession, QueryResult, SessionConfig, SessionError,
};

struct Node {
    _dir: tempfile::TempDir,
    catalog: Arc<OikomeCatalog>,
    engines: Arc<EngineRegistry>,
    owner: OikomeSession,
}

impl Node {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Arc::new(
            OikomeCatalog::open(FileIO::new_with_fs(), dir.path().to_str().unwrap()).unwrap(),
        );
        let engines =
            Arc::new(EngineRegistry::new(catalog.clone(), NodeConfig::default()).unwrap());
        let owner = OikomeSession::new(catalog.clone(), engines.clone(), SessionConfig::default());
        Self {
            _dir: dir,
            catalog,
            engines,
            owner,
        }
    }

    fn principal(&self, name: &str) -> OikomeSession {
        OikomeSession::new(
            self.catalog.clone(),
            self.engines.clone(),
            SessionConfig {
                principal: Some(name.into()),
                ..Default::default()
            },
        )
    }

    async fn run(&self, statements: &[&str]) {
        for sql in statements {
            self.owner
                .sql(sql)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
    }
}

fn strings(result: &QueryResult, column: usize) -> Vec<String> {
    result
        .batches()
        .iter()
        .flat_map(|b| {
            let values = b
                .column(column)
                .as_any()
                .downcast_ref::<StringArray>()
                .unwrap();
            (0..values.len())
                .filter(|i| !values.is_null(*i))
                .map(|i| values.value(i).to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn integers(result: &QueryResult, column: usize) -> Vec<i64> {
    result
        .batches()
        .iter()
        .flat_map(|b| {
            b.column(column)
                .as_any()
                .downcast_ref::<Int64Array>()
                .unwrap()
                .values()
                .to_vec()
        })
        .collect()
}

#[tokio::test]
async fn metadata_lists_and_describes_only_readable_collections_tables_and_columns() {
    let n = Node::new();
    n.run(&[
        "CREATE SPACE blog",
        "CREATE SPACE private",
        "CREATE TABLE blog.posts (id BIGINT NOT NULL, title VARCHAR, score DOUBLE, day DATE, changed_at TIMESTAMP, visible BOOLEAN)",
        "CREATE TABLE blog.hidden (secret VARCHAR)",
        "CREATE TABLE private.notes (body VARCHAR)",
        "CREATE VIEW blog.titles AS SELECT id, title FROM blog.posts",
        "INSERT INTO blog.posts VALUES (1, 'hello', 2.5, '2026-01-01', '2026-01-01 10:00:00', true)",
        "GRANT SELECT (id, title) ON blog.posts TO alice",
        "GRANT SELECT ON blog.titles TO alice",
    ])
    .await;

    assert!(n.owner.sql("SHOW TABLES").await.is_err());
    let shown = n.owner.sql("SHOW COLLECTIONS").await.unwrap();
    assert_eq!(strings(&shown, 0), ["blog", "private"]);
    let tables = n.owner.sql("SHOW TABLES FROM blog").await.unwrap();
    assert_eq!(strings(&tables, 0), ["hidden", "posts", "titles"]);
    assert_eq!(strings(&tables, 1), ["managed", "managed", "view"]);
    assert_eq!(strings(&tables, 2), ["iceberg", "iceberg"]);
    assert!(tables.batches()[0].column(2).is_null(2));

    let alice = n.principal("alice");
    let shown = alice.sql("SHOW COLLECTIONS").await.unwrap();
    assert_eq!(strings(&shown, 0), ["blog"]);
    let tables = alice.sql("SHOW TABLES FROM blog").await.unwrap();
    assert_eq!(strings(&tables, 0), ["posts", "titles"]);
    let described = alice.sql("DESCRIBE blog.posts").await.unwrap();
    assert_eq!(strings(&described, 0), ["id", "title"]);
    assert_eq!(strings(&described, 1), ["BIGINT", "VARCHAR"]);
    assert_eq!(strings(&described, 2), ["integer", "text"]);
    assert!(described
        .schema()
        .unwrap()
        .fields()
        .iter()
        .map(|f| f.name().as_str())
        .eq(["name", "type", "chart_type", "read_type", "nullable"]));

    assert!(alice.sql("SHOW TABLES FROM private").await.is_err());
    assert!(alice.sql("DESCRIBE blog.hidden").await.is_err());
    assert!(alice.sql("DESCRIBE private.notes").await.is_err());
    assert!(alice
        .sql("SELECT * FROM information_schema.tables")
        .await
        .is_err());

    alice.sql("SET SPACE blog").await.unwrap();
    assert_eq!(
        strings(&alice.sql("SHOW TABLES").await.unwrap(), 0),
        ["posts", "titles"]
    );
    assert_eq!(
        strings(&alice.sql("DESCRIBE posts").await.unwrap(), 0),
        ["id", "title"]
    );

    n.run(&["REVOKE SELECT ON blog.titles FROM alice"]).await;
    assert_eq!(
        strings(&alice.sql("SHOW TABLES").await.unwrap(), 0),
        ["posts"]
    );
}

#[tokio::test]
async fn describe_shows_analysis_types_and_detail_without_leaking_paths_to_principals() {
    let n = Node::new();
    n.run(&[
        "CREATE SPACE blog",
        "CREATE TABLE blog.posts (id BIGINT, title VARCHAR, score DOUBLE)",
        "INSERT INTO blog.posts VALUES (1, 'one', 1.0), (2, 'two', 2.0)",
        "GRANT SELECT ON SPACE blog TO alice",
        "CREATE POLICY first_only ON blog.posts TO alice USING (id = 1)",
    ])
    .await;
    let analysis = n.catalog.oikome_dir().join("analysis");
    std::fs::create_dir_all(&analysis).unwrap();
    std::fs::write(
        analysis.join("blog.json"),
        r#"{"tables":{"posts":{"files":[{"path":"data/posts.csv","size":10,"modified_ms":1}],"types":{"id":"decimal","score":"text"},"decimals":{"id":[20,4]},"built_at_ms":123,"rows":1}}}"#,
    )
    .unwrap();

    let described = n.owner.sql("DESCRIBE blog.posts").await.unwrap();
    assert_eq!(strings(&described, 0), ["id", "title", "score"]);
    assert_eq!(strings(&described, 1), ["BIGINT", "VARCHAR", "DOUBLE"]);
    assert_eq!(strings(&described, 2), ["decimal", "text", "text"]);
    assert_eq!(strings(&described, 3), ["DECIMAL(20, 4)", "VARCHAR"]);

    let detail = n.owner.sql("DESCRIBE DETAIL blog.posts").await.unwrap();
    assert_eq!(strings(&detail, 0), ["blog"]);
    assert_eq!(strings(&detail, 1), ["posts"]);
    assert_eq!(strings(&detail, 2), ["managed"]);
    assert_eq!(strings(&detail, 3), ["iceberg"]);
    assert!(strings(&detail, 4)[0].contains("blog"));
    assert_eq!(strings(&detail, 5), ["data/posts.csv"]);
    assert_eq!(integers(&detail, 6), [2]);
    // When it was built, as a time rather than milliseconds.
    let built = detail.batches()[0].column(7);
    assert_eq!(
        built.data_type(),
        &arrow_schema::DataType::Timestamp(arrow_schema::TimeUnit::Millisecond, None)
    );
    assert_eq!(
        built
            .as_any()
            .downcast_ref::<arrow_array::TimestampMillisecondArray>()
            .unwrap()
            .value(0),
        123
    );

    let alice = n.principal("alice");
    let detail = alice.sql("DESCRIBE DETAIL blog.posts").await.unwrap();
    assert!(detail.batches()[0].column(4).is_null(0));
    assert!(detail.batches()[0].column(5).is_null(0));
    assert_eq!(integers(&detail, 6), [1]);
    assert!(detail.batches()[0].column(7).is_null(0));
}

#[tokio::test]
async fn metadata_distinguishes_managed_external_and_their_formats() {
    let n = Node::new();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("docs");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("items.csv"), "id,title\n1,hello\n").unwrap();
    n.owner
        .sql(&format!(
            "CREATE SPACE docs WITH PLACE = 'local', PATH = '{}'",
            source.display()
        ))
        .await
        .unwrap();
    n.owner.sql("REFRESH SPACE docs").await.unwrap();

    let tables = n.owner.sql("SHOW TABLES FROM docs").await.unwrap();
    assert_eq!(strings(&tables, 0), ["items.csv"]);
    assert_eq!(strings(&tables, 1), ["external"]);
    assert_eq!(strings(&tables, 2), ["csv"]);

    let analysis = n.catalog.oikome_dir().join("analysis");
    std::fs::create_dir_all(&analysis).unwrap();
    let path = analysis.join("docs.json");
    std::fs::write(
        &path,
        r#"{"tables":{"items.csv":{"files":[],"types":{},"decimals":{},"built_at_ms":1,"rows":1}}}"#,
    )
    .unwrap();
    let tables = n.owner.sql("SHOW TABLES FROM docs").await.unwrap();
    assert_eq!(strings(&tables, 1), ["managed"]);
    assert_eq!(strings(&tables, 2), ["iceberg"]);

    std::fs::write(
        &path,
        r#"{"tables":{"items.csv":{"files":[],"types":{},"decimals":{},"built_at_ms":1,"rows":1,"dataset":{"kind":"lance","columns":[]}}}}"#,
    )
    .unwrap();
    let tables = n.owner.sql("SHOW TABLES FROM docs").await.unwrap();
    assert_eq!(strings(&tables, 1), ["external"]);
    assert_eq!(strings(&tables, 2), ["lance"]);
    let detail = n
        .owner
        .sql("DESCRIBE DETAIL docs.\"items.csv\"")
        .await
        .unwrap();
    assert_eq!(strings(&detail, 2), ["external"]);
    assert_eq!(strings(&detail, 3), ["lance"]);
}

#[tokio::test]
async fn show_files_lists_one_folder_with_formats_limits_and_file_table_grants() {
    let n = Node::new();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("docs");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("items.csv"), "id,title\n1,hello\n").unwrap();
    std::fs::write(source.join("notes.md"), "# Notes\n").unwrap();
    std::fs::write(source.join("blob.xyz"), b"unknown").unwrap();
    std::fs::create_dir(source.join("spending")).unwrap();
    std::fs::write(
        source.join("spending/2025-01.csv"),
        "day,amount\n2025-01-01,2\n",
    )
    .unwrap();
    n.owner
        .sql(&format!(
            "CREATE SPACE docs WITH PLACE = 'local', PATH = '{}'",
            source.display()
        ))
        .await
        .unwrap();
    n.owner.sql("REFRESH SPACE docs").await.unwrap();
    n.owner.sql("CREATE SPACE blog").await.unwrap();
    n.owner
        .sql("GRANT SELECT ON docs.files TO alice")
        .await
        .unwrap();
    n.owner
        .sql("GRANT SELECT ON docs.\"items.csv\" TO bob")
        .await
        .unwrap();

    assert!(n.owner.sql("SHOW FILES").await.is_err());
    let listed = n.owner.sql("SHOW FILES FROM docs").await.unwrap();
    assert_eq!(
        listed
            .schema()
            .unwrap()
            .fields()
            .iter()
            .map(|field| field.name().as_str())
            .collect::<Vec<_>>(),
        ["name", "kind", "format", "size", "modified"]
    );
    assert_eq!(
        listed.schema().unwrap().field(4).data_type(),
        &arrow_schema::DataType::Timestamp(arrow_schema::TimeUnit::Millisecond, None,)
    );
    assert_eq!(
        strings(&listed, 0),
        ["spending", "blob.xyz", "items.csv", "notes.md"]
    );
    assert_eq!(strings(&listed, 1), ["folder", "file", "table", "file"]);
    assert_eq!(strings(&listed, 2), ["xyz", "csv", "md"]);
    assert!(listed.batches()[0].column(2).is_null(0));

    let limited = n.owner.sql("SHOW FILES FROM docs LIMIT 2").await.unwrap();
    assert_eq!(limited.num_rows(), 2);
    assert_eq!(strings(&limited, 0), ["spending", "blob.xyz"]);
    let inside = n
        .owner
        .sql("SHOW FILES FROM docs IN 'spending'")
        .await
        .unwrap();
    assert_eq!(strings(&inside, 0), ["2025-01.csv"]);
    assert_eq!(strings(&inside, 1), ["table"]);
    assert_eq!(strings(&inside, 2), ["csv"]);
    assert!(n.owner.sql("SHOW FILES FROM blog").await.is_err());
    assert!(n
        .owner
        .sql("SHOW FILES FROM docs LIMIT 10001")
        .await
        .is_err());
    assert!(n.owner.sql("SHOW FILES FROM docs IN '../'").await.is_err());

    let alice = n.principal("alice");
    assert_eq!(
        strings(&alice.sql("SHOW FILES FROM docs").await.unwrap(), 0),
        ["spending", "blob.xyz", "items.csv", "notes.md"]
    );
    assert!(n
        .principal("bob")
        .sql("SHOW FILES FROM docs")
        .await
        .is_err());
    n.owner
        .sql("GRANT SELECT (name) ON docs.files TO partial")
        .await
        .unwrap();
    assert!(n
        .principal("partial")
        .sql("SHOW FILES FROM docs")
        .await
        .is_err());
    n.owner
        .sql("GRANT SELECT ON docs.files TO filtered")
        .await
        .unwrap();
    n.owner
        .sql("CREATE POLICY only_items ON docs.files TO filtered USING (name = 'items.csv')")
        .await
        .unwrap();
    assert!(n
        .principal("filtered")
        .sql("SHOW FILES FROM docs")
        .await
        .is_err());
    alice.sql("SET SPACE docs").await.unwrap();
    assert_eq!(alice.sql("SHOW FILES").await.unwrap().num_rows(), 4);
}

#[tokio::test]
async fn a_hyphenated_default_space_can_query_a_file_by_its_table_name() {
    let n = Node::new();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("content");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("rows.jsonl"),
        "{\"id\":1,\"title\":\"hello\"}\n",
    )
    .unwrap();
    std::fs::write(source.join("rows.csv"), "id,title\n2,world\n").unwrap();
    n.owner
        .sql(&format!(
            "CREATE SPACE \"content-files\" WITH PLACE = 'local', PATH = '{}'",
            source.display()
        ))
        .await
        .unwrap();
    n.owner.sql("USE content-files").await.unwrap();
    let tables = n.owner.sql("SHOW TABLES").await.unwrap();
    assert_eq!(strings(&tables, 0), ["rows.csv", "rows.jsonl"]);
    assert_eq!(strings(&tables, 1), ["external", "external"]);
    assert_eq!(strings(&tables, 2), ["csv", "jsonl"]);
    let rows = n.owner.sql("SELECT * FROM \"rows.jsonl\"").await.unwrap();
    assert_eq!(integers(&rows, 0), [1]);
    let rows = n.owner.sql("SELECT * FROM \"rows.csv\"").await.unwrap();
    assert_eq!(integers(&rows, 0), [2]);
    assert!(n.owner.sql("SELECT * FROM \"rows\"").await.is_err());
}

#[tokio::test]
async fn direct_file_tables_expose_only_their_relative_source_path() {
    let n = Node::new();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("objects");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("rows.jsonl"), "{\"id\":1}\n{\"id\":2}\n").unwrap();
    std::fs::write(
        source.join("existing.csv"),
        "id,_source_file\n3,user-supplied\n",
    )
    .unwrap();
    n.owner
        .sql(&format!(
            "CREATE SPACE objects WITH PLACE = 'local', PATH = '{}'",
            source.display()
        ))
        .await
        .unwrap();
    n.owner.sql("USE objects").await.unwrap();

    // `_source_file` is hidden: `SELECT *` leaves it out, as DESCRIBE
    // does, and a query that names it has it.
    let names = |result: &QueryResult| -> Vec<String> {
        let QueryResult::Batches { schema, .. } = result else {
            panic!("expected rows");
        };
        schema.fields().iter().map(|f| f.name().clone()).collect()
    };
    let rows = n.owner.sql("SELECT * FROM \"rows.jsonl\"").await.unwrap();
    assert_eq!(names(&rows), ["id"]);
    assert_eq!(integers(&rows, 0), [1, 2]);
    let rows = n
        .owner
        .sql("SELECT r.* FROM \"rows.jsonl\" r")
        .await
        .unwrap();
    assert_eq!(names(&rows), ["id"]);
    // Named, it is there once, as Databricks' `SELECT *, _metadata` is;
    // an outer query reads it through a subquery's star.
    let rows = n
        .owner
        .sql("SELECT *, _source_file FROM \"rows.jsonl\" ORDER BY id")
        .await
        .unwrap();
    assert_eq!(names(&rows), ["id", "_source_file"]);
    let rows = n
        .owner
        .sql("SELECT s._source_file FROM (SELECT * FROM \"rows.jsonl\") s LIMIT 1")
        .await
        .unwrap();
    assert_eq!(strings(&rows, 0), ["rows.jsonl"]);
    let rows = n
        .owner
        .sql("SELECT * FROM \"rows.jsonl\" WHERE _source_file = 'rows.jsonl'")
        .await
        .unwrap();
    assert_eq!(names(&rows), ["id"]);
    let described = n.owner.sql("DESCRIBE \"rows.jsonl\"").await.unwrap();
    assert_eq!(strings(&described, 0), ["id"]);
    let rows = n
        .owner
        .sql("SELECT id, _source_file FROM \"rows.jsonl\" ORDER BY id")
        .await
        .unwrap();
    assert_eq!(strings(&rows, 1), ["rows.jsonl", "rows.jsonl"]);
    let existing = n
        .owner
        .sql("SELECT id, _source_file FROM \"existing.csv\"")
        .await
        .unwrap();
    assert_eq!(integers(&existing, 0), [3]);
    assert_eq!(strings(&existing, 1), ["existing.csv"]);
    // For someone granted the table, a row policy may filter by it, and
    // their star leaves it out too.
    n.owner
        .sql("GRANT SELECT ON SPACE objects TO alice")
        .await
        .unwrap();
    n.owner
        .sql(
            "CREATE POLICY own_file ON objects.\"rows.jsonl\" TO alice \
             USING (_source_file = 'rows.jsonl' AND id = 1)",
        )
        .await
        .unwrap();
    let alice = n.principal("alice");
    let rows = alice
        .sql("SELECT * FROM objects.\"rows.jsonl\"")
        .await
        .unwrap();
    assert_eq!(names(&rows), ["id"]);
    assert_eq!(integers(&rows, 0), [1]);
    let rows = alice
        .sql("SELECT *, _source_file FROM objects.\"rows.jsonl\"")
        .await
        .unwrap();
    assert_eq!(names(&rows), ["id", "_source_file"]);
    // Across collections, DataFusion reads the star the same way.
    let across = n
        .owner
        .sql(
            "SELECT * FROM \"rows.jsonl\" r JOIN oikome.files f \
             ON f.collection = 'objects' AND f.path = 'rows.jsonl' ORDER BY r.id",
        )
        .await
        .unwrap();
    assert!(!names(&across).iter().any(|name| name == "_source_file"));
    assert!(names(&across).iter().any(|name| name == "path"));
    let joined = n
        .owner
        .sql(
            "SELECT r.id, f.path FROM \"rows.jsonl\" r \
             JOIN oikome.files f ON f.path = r._source_file \
             WHERE f.collection = 'objects' ORDER BY r.id",
        )
        .await
        .unwrap();
    assert_eq!(integers(&joined, 0), [1, 2]);
    assert_eq!(strings(&joined, 1), ["rows.jsonl", "rows.jsonl"]);
}

#[tokio::test]
async fn every_file_has_one_fixed_schema_and_non_tabular_files_return_file_objects() {
    let n = Node::new();
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("objects");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("rows.jsonl"), "{\"id\":1}\n").unwrap();
    std::fs::write(source.join("rows.csv"), "id\n2\n").unwrap();
    std::fs::write(source.join("xx.txt"), "hello").unwrap();
    std::fs::write(source.join("xx.mp3"), b"audio").unwrap();
    std::fs::write(source.join("xx.jpg"), b"image").unwrap();
    std::fs::write(source.join("unknown.xyz"), b"unknown").unwrap();
    // A spreadsheet is a table (its sheets become analysis tables); a JSON
    // file that is no table is a file.
    std::fs::write(source.join("book.xlsx"), b"sheets").unwrap();
    std::fs::write(source.join("broken.json"), "not json").unwrap();
    n.owner
        .sql(&format!(
            "CREATE SPACE objects WITH PLACE = 'local', PATH = '{}'",
            source.display()
        ))
        .await
        .unwrap();
    n.owner.sql("USE objects").await.unwrap();
    assert_eq!(
        integers(
            &n.owner.sql("SELECT * FROM \"rows.jsonl\"").await.unwrap(),
            0
        ),
        [1]
    );
    assert_eq!(
        integers(&n.owner.sql("SELECT * FROM \"rows.csv\"").await.unwrap(), 0),
        [2]
    );

    let expected = [
        "path", "name", "folder", "kind", "format", "size", "modified", "storage", "uri", "text",
        "metadata",
    ];
    for file in ["xx.txt", "xx.mp3", "xx.jpg", "unknown.xyz", "broken.json"] {
        let result = n
            .owner
            .sql(&format!("SELECT * FROM \"{file}\""))
            .await
            .unwrap();
        assert_eq!(result.num_rows(), 1);
        assert_eq!(
            result
                .schema()
                .unwrap()
                .fields()
                .iter()
                .map(|field| field.name().as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(strings(&result, 0), [file]);
        assert_eq!(strings(&result, 3), ["file"]);
        assert_eq!(strings(&result, 7), ["local"]);
        assert!(strings(&result, 8)[0].starts_with("file://"));
        let metadata = result.batches()[0]
            .column(10)
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap()
            .value(0);
        assert!(serde_json::from_str::<serde_json::Value>(metadata)
            .unwrap()
            .is_object());
    }
    assert_eq!(
        strings(&n.owner.sql("SELECT * FROM \"xx.txt\"").await.unwrap(), 9),
        ["hello"]
    );
    assert_eq!(
        strings(&n.owner.sql("SELECT * FROM \"xx.mp3\"").await.unwrap(), 4),
        ["mp3"]
    );
    assert_eq!(
        strings(&n.owner.sql("SELECT * FROM \"xx.jpg\"").await.unwrap(), 4),
        ["jpg"]
    );
    assert_eq!(
        strings(
            &n.owner.sql("SELECT * FROM \"unknown.xyz\"").await.unwrap(),
            4
        ),
        ["xyz"]
    );
    let described = n.owner.sql("DESCRIBE \"xx.mp3\"").await.unwrap();
    assert_eq!(strings(&described, 0), expected);
    let global = n
        .owner
        .sql(
            "SELECT collection, path, kind, format, text FROM oikome.files \
             WHERE collection = 'objects' AND path = 'xx.txt'",
        )
        .await
        .unwrap();
    assert_eq!(strings(&global, 0), ["objects"]);
    assert_eq!(strings(&global, 1), ["xx.txt"]);
    assert_eq!(strings(&global, 2), ["file"]);
    assert_eq!(strings(&global, 3), ["txt"]);
    assert_eq!(strings(&global, 4), ["hello"]);
    let tables = n
        .owner
        .sql(
            "SELECT name, type, format FROM oikome.tables \
             WHERE collection = 'objects' ORDER BY name",
        )
        .await
        .unwrap();
    assert_eq!(strings(&tables, 0), ["rows.csv", "rows.jsonl"]);
    assert_eq!(strings(&tables, 1), ["external", "external"]);
    assert_eq!(strings(&tables, 2), ["csv", "jsonl"]);
    let columns = n
        .owner
        .sql(
            "SELECT name, type FROM oikome.columns \
             WHERE collection = 'objects' AND \"table\" = 'rows.jsonl'",
        )
        .await
        .unwrap();
    // `_source_file` is hidden here too, as DESCRIBE hides it.
    assert_eq!(strings(&columns, 0), ["id"]);
    assert_eq!(strings(&columns, 1), ["BIGINT"]);
    let system = n.owner.sql("SHOW TABLES FROM oikome").await.unwrap();
    assert_eq!(strings(&system, 0), ["columns", "files", "tables"]);
    // Oikome's own schema is no collection's name, in any case.
    for reserved in ["oikome", "Oikome"] {
        let refused = n
            .owner
            .sql(&format!("CREATE SPACE {reserved}"))
            .await
            .unwrap_err()
            .to_string();
        assert!(refused.contains("oikome"), "{refused}");
        assert!(!refused.contains("information_schema"), "{refused}");
    }

    // A spreadsheet is a table in every listing, and no table of its own.
    let book = n
        .owner
        .sql(
            "SELECT kind, format FROM oikome.files \
             WHERE collection = 'objects' AND path = 'book.xlsx'",
        )
        .await
        .unwrap();
    assert_eq!(strings(&book, 0), ["table"]);
    assert_eq!(strings(&book, 1), ["xlsx"]);
    let listed = n.owner.sql("SHOW FILES FROM objects").await.unwrap();
    let kinds: std::collections::BTreeMap<String, String> = strings(&listed, 0)
        .into_iter()
        .zip(strings(&listed, 1))
        .collect();
    assert_eq!(kinds["book.xlsx"], "table");
    assert_eq!(kinds["broken.json"], "file");
    assert_eq!(kinds["rows.csv"], "table");

    // A file table's detail: its own file, where it is.
    let detail = n
        .owner
        .sql("DESCRIBE DETAIL objects.\"rows.csv\"")
        .await
        .unwrap();
    let location = strings(&detail, 4).remove(0);
    assert!(
        location.starts_with("file://") && location.ends_with("/objects/rows.csv"),
        "{location}"
    );
    assert_eq!(strings(&detail, 5), ["rows.csv"]);

    n.owner
        .sql("GRANT SELECT ON objects.files TO alice")
        .await
        .unwrap();
    let alice = n.principal("alice");
    alice.sql("USE objects").await.unwrap();
    // A file's uri is the owner's: someone else's `*` leaves it out, so a
    // node that read the schema and names each column never asks for it.
    let without: Vec<&str> = expected
        .iter()
        .copied()
        .filter(|name| *name != "uri")
        .collect();
    for sql in [
        "SELECT * FROM \"xx.txt\"",
        "SELECT * FROM objects.files WHERE path = 'xx.txt'",
        "SELECT f.* FROM objects.files AS f WHERE path = 'xx.txt'",
    ] {
        let result = alice.sql(sql).await.unwrap();
        assert_eq!(result.num_rows(), 1, "{sql}");
        let schema = result.schema().unwrap();
        let columns: Vec<&str> = schema.fields().iter().map(|f| f.name().as_str()).collect();
        assert_eq!(columns, without, "{sql}");
    }
    let empty = alice
        .sql("SELECT * FROM objects.files LIMIT 0")
        .await
        .unwrap();
    assert!(empty.schema().unwrap().field_with_name("uri").is_err());
    assert!(alice.sql("SELECT uri FROM objects.files").await.is_err());
}

#[tokio::test]
async fn metadata_statements_name_spaces_for_peer_authorization() {
    assert!(matches!(
        oikome_node::query_spaces("SHOW COLLECTIONS"),
        Err(SessionError::PermissionDenied(_))
    ));
    assert_eq!(
        oikome_node::query_spaces("SHOW TABLES FROM blog")
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["blog"]
    );
    assert_eq!(
        oikome_node::query_spaces("DESCRIBE DETAIL blog.posts")
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["blog"]
    );
    assert_eq!(
        oikome_node::query_spaces("SHOW FILES FROM blog")
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["blog"]
    );
    assert!(oikome_node::query_spaces("DESCRIBE posts").is_err());
    assert!(oikome_node::query_spaces("SHOW TABLES").is_err());
    assert!(oikome_node::query_spaces("SHOW FILES").is_err());
    assert!(matches!(
        oikome_node::query_spaces("SHOW IDENTITY"),
        Err(SessionError::PermissionDenied(_))
    ));
}
