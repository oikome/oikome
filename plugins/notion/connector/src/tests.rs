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

use super::*;
use crate::api::*;
use crate::discovery::*;
use crate::markdown::*;
use crate::paths::*;

#[test]
fn titles_cannot_escape_or_name_special_files() {
    for title in [
        "../outside",
        "..\\..\\outside",
        "a/b\\c",
        "CON",
        "CON.txt",
        "NUL",
        "...",
        "\0\n",
    ] {
        let stem = safe_stem(title);
        assert!(!stem.contains(['/', '\\']));
        assert!(!stem.contains(".."));
        assert!(!stem.chars().any(char::is_control));
        assert!(matches!(
            safe_stem(title).as_str(),
            "_" | "_CON"
                | "_CON.txt"
                | "_NUL"
                | "Untitled"
                | "a b c"
                | "outside"
                | "outside outside"
        ));
    }
    assert_eq!(safe_stem("Notes / 2026"), "Notes 2026");
    assert_eq!(safe_stem("CON"), "_CON");
}

#[test]
fn links_stay_relative_to_the_exported_page() {
    assert_eq!(relative_link("Root/Page.md", "Root/Child.md"), "Child.md");
    assert_eq!(
        relative_link("Root/Page.md", "Other/A file.md"),
        "../Other/A%20file.md"
    );
    assert_eq!(
        relative_link("Page.md", "Page.assets/a#b.png"),
        "Page.assets/a%23b.png"
    );
}

#[test]
fn properties_become_yaml_and_csv_without_injection() {
    let raw = json!({"properties": {
        "Name": {"type": "title", "title": [{"plain_text": "A, \"quoted\"\nline"}]},
        "Done": {"type": "checkbox", "checkbox": true},
        "Tags": {"type": "multi_select", "multi_select": [{"name": "one"}, {"name": "two"}]},
        "Day": {"type": "date", "date": {"start": "2026-11-30", "end": null}}
    }});
    let properties = row_properties(&raw);
    let yaml = front_matter(&properties);
    assert!(yaml.contains("\"Done\": true"));
    assert!(yaml.contains("\"Tags\": [\"one\",\"two\"]"));
    let item = Item {
        root: NotionRoot {
            id: "1".repeat(32),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        },
        title: "Row".into(),
        parent: None,
        edited: String::new(),
        raw,
    };
    let csv = database_csv(&BTreeMap::new(), &[&item]);
    assert!(csv.contains("\"A, \"\"quoted\"\"\nline\""));
    assert!(csv.contains("one; two"));
}

#[test]
fn pages_and_databases_do_not_share_a_child_folder() {
    let root = |id: &str, kind| NotionRoot {
        id: id.into(),
        kind,
        data_source_id: None,
        title: None,
    };
    let page = Item {
        root: root("page", NotionRootKind::Page),
        title: "Same".into(),
        parent: None,
        edited: String::new(),
        raw: Value::Null,
    };
    let database = Item {
        root: root("database", NotionRootKind::Database),
        title: "Same".into(),
        parent: None,
        edited: String::new(),
        raw: Value::Null,
    };
    let by_id = HashMap::from([
        (page.root.id.clone(), page.clone()),
        (database.root.id.clone(), database.clone()),
    ]);
    let selected = HashSet::from(["page".to_string(), "database".to_string()]);
    let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
    assert_eq!(paths["page"], "Same 2.md");
    assert_eq!(paths["database"], "Same.csv");
}

#[tokio::test]
async fn notion_tags_become_portable_markdown() {
    let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
    let page = "Root/Page.md".to_string();
    let child = "1".repeat(32);
    let paths = HashMap::from([(child.clone(), "Root/Child.md".to_string())]);
    let titles = HashMap::from([(child.clone(), "Child".to_string())]);
    let mut output = CollectOutput::default();
    let mut converter = MarkdownConverter {
        client: &client,
        paths: &paths,
        titles: &titles,
        page_path: &page,
        previous: None,
        reuse_assets: false,
        output: &mut output,
        moves: Vec::new(),
        links: BTreeSet::new(),
        asset_names: HashSet::new(),
    };
    let markdown = converter
        .convert(&format!(
            "<toggle>Summary\n\nBody</toggle>\n\n<callout>Remember</callout>\n\n<columns><column>One</column><column>Two</column></columns>\n\n<page url=\"https://www.notion.so/{child}\"><b>Child</b></page>"
        ))
        .await
        .unwrap();
    assert!(markdown.contains("<details><summary>Summary</summary>"));
    assert!(markdown.contains("> [!note]\n> Remember"));
    assert!(markdown.contains("One") && markdown.contains("Two"));
    assert!(markdown.contains("[**Child**](Child.md)"));
    assert!(!markdown.contains("<page") && !markdown.contains("<columns>"));
}

#[tokio::test]
async fn inline_formatting_citations_and_container_tags_survive() {
    let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
    let paths = HashMap::new();
    let mut output = CollectOutput::default();
    let mut converter = MarkdownConverter {
        client: &client,
        paths: &paths,
        titles: &HashMap::new(),
        page_path: "Root.md",
        previous: None,
        reuse_assets: false,
        output: &mut output,
        moves: Vec::new(),
        links: BTreeSet::new(),
        asset_names: HashSet::new(),
    };
    let markdown = converter
        .convert(
            "<p>Paragraph <b>bold <i>both</i></b> <i>italic</i> <s>gone</s> <u>under</u> <span color=\"orange\">color</span> $x + y$</p>\n\n\
             [^https://example.com/source]\n\n\
             <date start=\"2026-12-01\" end=\"2026-12-02\" start-time=\"09:30\" end-time=\"10:30\" time-zone=\"Asia/Shanghai\" />\n\n\
             <ol><li>First</li><li>Second</li></ol>\n\n\
             <ul><li>Parent\n\n<ul><li>Nested</li></ul></li></ul>\n\n\
             `<b>inline code</b>`\n\n```html\n<b>fenced code</b>\n```\n\n\
             <table><tr><th><b>Head</b></th></tr><tr><td>Cell</td></tr></table>\n\n\
             <div>literal</div>",
        )
        .await
        .unwrap();
    assert!(markdown.contains("Paragraph **bold *both*** *italic* ~~gone~~ under color $x + y$"));
    assert!(markdown.contains("[https://example.com/source](https://example.com/source)"));
    assert!(markdown.contains("2026-12-01 09:30 → 2026-12-02 10:30 (Asia/Shanghai)"));
    assert!(markdown.contains("1. First\n2. Second"));
    assert!(markdown.contains("- Parent\n  - Nested"));
    assert!(markdown.contains("`<b>inline code</b>`"));
    assert!(markdown.contains("```html\n<b>fenced code</b>\n```"));
    assert!(markdown.contains("| **Head** |"));
    assert!(markdown.contains("<div>literal</div>"));
}

#[test]
fn child_references_come_from_page_bodies_not_search_or_mentions() {
    let page = "a".repeat(32);
    let database = "b".repeat(32);
    let folder = "c".repeat(32);
    let mentioned = "d".repeat(32);
    let markdown = format!(
        "<page url=\"https://www.notion.so/{page}\">Page</page>\n\n\
         <database url=\"https://www.notion.so/{database}\">Database</database>\n\n\
         <folder url=\"https://www.notion.so/{folder}\">Folder</folder>\n\n\
         <mention url=\"https://www.notion.so/{mentioned}\">Mention</mention>\n\n\
         `<page url=\"https://www.notion.so/{mentioned}\">Inline code</page>`\n\n\
         ```html\n<page url=\"https://www.notion.so/{mentioned}\">Code</page>\n```"
    );
    assert_eq!(
        child_references(&markdown),
        vec![
            ChildReference {
                id: page,
                kind: DiscoveryKind::Page,
            },
            ChildReference {
                id: database,
                kind: DiscoveryKind::Database,
            },
            ChildReference {
                id: folder,
                kind: DiscoveryKind::Folder,
            },
        ]
    );
}

#[test]
fn renamed_and_moved_pages_get_new_paths_without_suffix_jitter() {
    let item = |id: &str, title: &str, parent: Option<&str>| Item {
        root: NotionRoot {
            id: id.into(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        },
        title: title.into(),
        parent: parent.map(str::to_string),
        edited: String::new(),
        raw: Value::Null,
    };
    let root = item("root", "Root", None);
    let parent = item("parent", "Parent", Some("root"));
    let child = item("child", "Renamed", Some("parent"));
    let by_id = HashMap::from([
        ("root".into(), root),
        ("parent".into(), parent),
        ("child".into(), child),
    ]);
    let selected = HashSet::from(["root".into(), "parent".into(), "child".into()]);
    let previous = Cursor {
        items: BTreeMap::from([(
            "child".into(),
            CursorItem {
                path: "Root/Old.md".into(),
                number: Some(1),
                ..Default::default()
            },
        )]),
        ..Default::default()
    };
    let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &previous);
    assert_eq!(paths["child"], "Root/Parent/Renamed.md");

    let first = item("first", "Same", None);
    let second = item("second", "Same", None);
    let added = item("added", "Same", None);
    let by_id = HashMap::from([
        ("first".into(), first),
        ("second".into(), second),
        ("added".into(), added),
    ]);
    let selected = HashSet::from(["first".into(), "second".into(), "added".into()]);
    let previous = Cursor {
        items: BTreeMap::from([
            (
                "first".into(),
                CursorItem {
                    path: "Same.md".into(),
                    number: Some(1),
                    ..Default::default()
                },
            ),
            (
                "second".into(),
                CursorItem {
                    path: "Same 2.md".into(),
                    number: Some(2),
                    ..Default::default()
                },
            ),
        ]),
        ..Default::default()
    };
    let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &previous);
    assert_eq!(paths["first"], "Same.md");
    assert_eq!(paths["second"], "Same 2.md");
    assert_eq!(paths["added"], "Same 3.md");
}

#[test]
fn unselected_ancestors_become_folders_with_stable_names() {
    let item = |id: &str, title: &str, parent: Option<&str>| Item {
        root: NotionRoot {
            id: id.into(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        },
        title: title.into(),
        parent: parent.map(str::to_string),
        edited: String::new(),
        raw: Value::Null,
    };
    let workspace = item("workspace", "Workspace", None);
    let section = item("section", "Section", Some("workspace"));
    let selected = item("selected", "Selected", Some("section"));
    let other = item("other", "Other", Some("workspace"));
    let by_id = HashMap::from([("selected".into(), selected), ("other".into(), other)]);
    let selected_ids = HashSet::from(["selected".into(), "other".into()]);
    let ancestors = HashMap::from([
        ("selected".into(), vec![workspace.clone(), section.clone()]),
        ("other".into(), vec![workspace.clone()]),
    ]);
    let (paths, _, folders) = allocate_paths(&by_id, &selected_ids, &ancestors, &Cursor::default());
    assert_eq!(paths["selected"], "Workspace/Section/Selected.md");
    assert_eq!(paths["other"], "Workspace/Other.md");
    assert!(!by_id.contains_key("workspace"));
    assert_eq!(folders["workspace"].path, "Workspace");
    assert_eq!(folders["section"].path, "Workspace/Section");

    let previous = Cursor {
        folders,
        ..Default::default()
    };
    let ancestors = HashMap::from([
        (
            "selected".into(),
            vec![item("workspace", "Renamed", None), section],
        ),
        ("other".into(), vec![item("workspace", "Renamed", None)]),
    ]);
    let (paths, _, _) = allocate_paths(&by_id, &selected_ids, &ancestors, &previous);
    assert_eq!(paths["selected"], "Renamed/Section/Selected.md");
    assert_eq!(paths["other"], "Renamed/Other.md");
}

#[test]
fn multiple_data_sources_have_separate_csvs_and_row_folders() {
    let database_id = "d".repeat(32);
    let first_source = "a".repeat(32);
    let second_source = "b".repeat(32);
    let first_row = "1".repeat(32);
    let second_row = "2".repeat(32);
    let database = Item {
        root: NotionRoot {
            id: database_id.clone(),
            kind: NotionRootKind::Database,
            data_source_id: Some(first_source.clone()),
            title: None,
        },
        title: "Records".into(),
        parent: None,
        edited: String::new(),
        raw: json!({"data_sources": [
            {"id": first_source, "name": "First"},
            {"id": second_source, "name": "Second"}
        ]}),
    };
    let row = |id: &str, source: &str, title: &str| Item {
        root: NotionRoot {
            id: id.into(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        },
        title: title.into(),
        parent: Some(source.into()),
        edited: String::new(),
        raw: Value::Null,
    };
    let by_id = HashMap::from([
        (database_id.clone(), database.clone()),
        (first_row.clone(), row(&first_row, &first_source, "One")),
        (second_row.clone(), row(&second_row, &second_source, "Two")),
    ]);
    let selected = HashSet::from([database_id.clone(), first_row.clone(), second_row.clone()]);
    let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
    assert_eq!(paths[&database_id], "Records/First.csv");
    assert_eq!(paths[&first_row], "Records/First/One.md");
    assert_eq!(paths[&second_row], "Records/Second/Two.md");
    assert_eq!(
        export_path(&database, &paths[&database_id], &second_source),
        "Records/Second.csv"
    );

    let mut single = database.clone();
    single.raw = json!({"data_sources": [{"id": first_source, "name": "First"}]});
    let by_id = HashMap::from([
        (database_id.clone(), single.clone()),
        (first_row.clone(), row(&first_row, &first_source, "One")),
    ]);
    let selected = HashSet::from([database_id.clone(), first_row.clone()]);
    let (paths, _, _) = allocate_paths(&by_id, &selected, &Default::default(), &Cursor::default());
    assert_eq!(paths[&database_id], "Records.csv");
    assert_eq!(paths[&first_row], "Records/One.md");
    assert_eq!(
        export_path(&single, &paths[&database_id], &first_source),
        "Records.csv"
    );
}

#[tokio::test]
async fn ancestors_cross_blocks_and_stop_at_the_highest_readable_page() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let block = "b".repeat(32);
    let parent = "a".repeat(32);
    let workspace = "c".repeat(32);
    let server_block = block.clone();
    let server_parent = parent.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]);
            let path = request
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_string();
            let (status, body) = if path == format!("/blocks/{server_block}") {
                (
                    "200 OK",
                    json!({"object": "block", "id": server_block, "parent": {"block_id": server_parent}}),
                )
            } else if path == format!("/pages/{server_parent}") {
                (
                    "200 OK",
                    json!({
                        "object": "page", "id": server_parent,
                        "parent": {"page_id": workspace},
                        "properties": {"title": {"type": "title", "title": [{"plain_text": "Readable"}]}},
                        "last_edited_time": "2026-01-01T00:00:00Z"
                    }),
                )
            } else {
                ("404 Not Found", json!({"message": "not shared"}))
            };
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let mut client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
    client.base = format!("http://{address}");
    let child = Item {
        root: NotionRoot {
            id: "d".repeat(32),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        },
        title: "Child".into(),
        parent: Some(block),
        edited: String::new(),
        raw: Value::Null,
    };
    let ancestors = readable_ancestors(&client, &child).await.unwrap();
    server.abort();
    assert_eq!(ancestors.len(), 1);
    assert_eq!(ancestors[0].root.id, parent);
    assert_eq!(ancestors[0].title, "Readable");
}

#[tokio::test]
async fn candidate_tokens_must_read_every_selected_root() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let good = "a".repeat(32);
    let missing = "b".repeat(32);
    let server_good = good.clone();
    let server_missing = missing.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let read = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..read]);
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let rejected = request
                .to_ascii_lowercase()
                .contains("authorization: bearer bad");
            let (status, body) = if rejected {
                ("401 Unauthorized", json!({"message": "bad token"}))
            } else if path == format!("/pages/{server_missing}") {
                ("404 Not Found", json!({"message": "not shared"}))
            } else if path == format!("/pages/{server_good}") {
                ("200 OK", json!({"object": "page", "id": server_good}))
            } else {
                ("404 Not Found", json!({"message": "missing"}))
            };
            let body = body.to_string();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let mut client = NotionClient::new(Zeroizing::new("good".into())).unwrap();
    client.base = format!("http://{address}");
    let roots = vec![
        NotionRoot {
            id: good,
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: Some("Good".into()),
        },
        NotionRoot {
            id: missing,
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: Some("Missing".into()),
        },
    ];
    let unreadable =
        NotionSource::unreadable_roots_at(Zeroizing::new("good".into()), &roots, &client.base)
            .await
            .unwrap();
    assert_eq!(unreadable, vec!["Missing"]);
    let rejected =
        NotionSource::unreadable_roots_at(Zeroizing::new("bad".into()), &roots, &client.base)
            .await
            .unwrap();
    assert_eq!(rejected, vec!["Good", "Missing"]);
    server.abort();
}

#[tokio::test]
async fn cached_markdown_moves_assets_and_rewrites_links_without_downloading() {
    let client = NotionClient::new(Zeroizing::new("unused".into())).unwrap();
    let child = "c".repeat(32);
    let paths = HashMap::from([(child.clone(), "Root/Moved/Child.md".to_string())]);
    let previous = CursorItem {
        path: "Root/Old.md".into(),
        files: vec!["Root/Old.md".into(), "Root/Old.assets/picture.png".into()],
        ..Default::default()
    };
    let page_path = "Root/Moved/Renamed.md".to_string();
    let mut output = CollectOutput::default();
    let mut converter = MarkdownConverter {
        client: &client,
        paths: &paths,
        titles: &HashMap::new(),
        page_path: &page_path,
        previous: Some(&previous),
        reuse_assets: true,
        output: &mut output,
        moves: Vec::new(),
        links: BTreeSet::new(),
        asset_names: HashSet::new(),
    };
    let markdown = converter
        .convert(&format!(
            "<page url=\"https://www.notion.so/{child}\">Child</page>\n\n<image source=\"https://prod-files-secure.s3.us-west-2.amazonaws.com/picture.png\">Picture</image>"
        ))
        .await
        .unwrap();
    assert!(markdown.contains("[Child](Child.md)"));
    assert!(markdown.contains("Renamed.assets/picture.png"));
    assert!(converter.output.drain().is_empty());
    assert_eq!(
        converter.moves,
        vec![FileMove {
            from: "Root/Old.assets/picture.png".into(),
            to: "Root/Moved/Renamed.assets/picture.png".into(),
        }]
    );
    assert!(converter.links.contains(&child));
}
