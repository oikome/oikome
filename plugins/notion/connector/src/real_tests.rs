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

fn check(condition: bool, message: &str) -> Result<(), ConnectError> {
    if condition {
        Ok(())
    } else {
        Err(ConnectError::Format(message.into()))
    }
}

async fn create_page(
    client: &NotionClient,
    parent: &str,
    title: &str,
    markdown: &str,
) -> Result<String, ConnectError> {
    let page = client
        .post(
            "/pages",
            &json!({
                "parent": {"page_id": parent},
                "properties": {"title": [{"text": {"content": title}}]},
                "markdown_version": "v2",
                "markdown": markdown
            }),
        )
        .await?;
    page.get("id")
        .and_then(Value::as_str)
        .map(normalize_id)
        .ok_or_else(|| ConnectError::Format("a created Notion page had no id".into()))
}

async fn insert_markdown(
    client: &NotionClient,
    page: &str,
    markdown: &str,
) -> Result<(), ConnectError> {
    client
        .request(
            reqwest::Method::PATCH,
            &format!("/pages/{page}/markdown"),
            Some(&json!({
                "markdown_version": "v2",
                "type": "insert_content",
                "insert_content": {"content": markdown}
            })),
        )
        .await?;
    Ok(())
}

/// Uses the real Notion account only when explicitly configured. Every
/// object is created beneath the designated sandbox page and the fixture
/// root is moved to trash at the end. No other workspace content is touched.
#[tokio::test]
async fn real_notion_sync_reconciles_pages_databases_and_attachments() {
    let (Ok(token), Ok(sandbox)) = (
        std::env::var("OIKOME_TEST_NOTION_TOKEN"),
        std::env::var("OIKOME_TEST_NOTION_PAGE"),
    ) else {
        eprintln!("skipping real Notion test: OIKOME_TEST_NOTION_TOKEN or OIKOME_TEST_NOTION_PAGE is not set");
        return;
    };
    let client = NotionClient::new(Zeroizing::new(token)).unwrap();
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let root = create_page(
        &client,
        &sandbox,
        &format!("Oikome PR37 {suffix}"),
        "# PR 37 fixture\n\nInline <b>bold</b> <i>italic</i> <s>removed</s> <u>under</u> <span color=\"orange\">color</span> $x + y$ [^https://example.com/source]\n\n<ol><li>One</li><li>Two</li></ol>\n\n<ul><li>Parent\n\n<ul><li>Nested item</li></ul></li></ul>\n\n<bookmark source=\"https://example.com\">Bookmark title</bookmark>\n\n<toggle>Folded\n\nInside the fold.</toggle>\n\n<callout>Note text</callout>\n\n<columns><column>First</column><column>Second</column></columns>\n\n```rust\nlet answer = 42;\n```\n\n$$\nx + y = z\n$$\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n<image source=\"https://www.notion.so/images/meta/default.png\">Image</image>\n\n<file source=\"https://www.notion.so/images/meta/default.png\">Attachment</file>",
    )
    .await
    .unwrap();
    let mut moved_outside = None;
    let result: Result<(), ConnectError> = async {
        let dangerous = create_page(
            &client,
            &root,
            "../CON / unsafe",
            "Dangerous title\n\n<image source=\"https://www.notion.so/images/meta/default.png\">Attached image</image>",
        )
        .await?;
        let nested = create_page(&client, &dangerous, "Nested", "Nested body").await?;
        let destination = create_page(&client, &root, "Destination", "Destination body").await?;
        let referrer_id = create_page(
            &client,
            &root,
            "Referrer",
            // A link to another page is a mention; `<page>` would make it a subpage here.
            &format!("<mention url=\"https://www.notion.so/{dangerous}\">Dangerous</mention>\n\n<mention url=\"https://www.notion.so/{nested}\">Nested</mention>"),
        )
        .await?;
        let database = client
            .post(
                "/databases",
                &json!({
                    "parent": {"type": "page_id", "page_id": root},
                    "title": [{"text": {"content": "Records"}}],
                    "is_inline": true,
                    // Since 2025-09-03 a database's columns belong to its first data source.
                    "initial_data_source": {
                        "properties": {
                            "Name": {"title": {}},
                            "Amount": {"number": {}},
                            "Day": {"date": {}},
                            "Choice": {"select": {"options": [{"name": "One"}]}},
                            "Tags": {"multi_select": {"options": [{"name": "A"}, {"name": "B"}]}},
                            "Done": {"checkbox": {}}
                        }
                    }
                }),
            )
            .await?;
        let database_id = database
            .get("id")
            .and_then(Value::as_str)
            .map(normalize_id)
            .ok_or_else(|| ConnectError::Format("a created database had no id".into()))?;
        let data_source_id = database
            .get("data_sources")
            .and_then(Value::as_array)
            .and_then(|sources| sources.first())
            .and_then(|source| source.get("id"))
            .and_then(Value::as_str)
            .map(normalize_id)
            .ok_or_else(|| {
                ConnectError::Format("a created database had no data source".into())
            })?;
        for (name, amount, done) in [("First", 12.5, true), ("Second", -3.0, false)] {
            client
                .post(
                    "/pages",
                    &json!({
                        "parent": {"data_source_id": data_source_id},
                        "properties": {
                            "Name": {"title": [{"text": {"content": name}}]},
                            "Amount": {"number": amount},
                            "Day": {"date": {"start": "2026-11-30"}},
                            "Choice": {"select": {"name": "One"}},
                            "Tags": {"multi_select": [{"name": "A"}, {"name": "B"}]},
                            "Done": {"checkbox": done}
                        },
                        "markdown_version": "v2",
                        "markdown": "Database row body"
                    }),
                )
                .await?;
        }
        let source = NotionSource {
            client: NotionClient::new(Zeroizing::new(
                std::env::var("OIKOME_TEST_NOTION_TOKEN").unwrap(),
            ))?,
            roots: vec![NotionRoot {
                id: root.clone(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            }],
        };
        let first = source.pull_files(None).await?;
        check(
            first.paths.iter().any(|path| path.ends_with(".csv")),
            &format!("database CSV missing from {:?}", first.paths),
        )?;
        check(
            first.paths.iter().any(|path| path.contains(".assets/")),
            "attachments missing",
        )?;
        check(
            first
                .paths
                .iter()
                .all(|path| !path.contains("..") && !path.starts_with('/')),
            "unsafe exported path",
        )?;
        check(first.paths.len() >= 9, "pages or database rows missing")?;
        let root_markdown = first
            .writes
            .iter()
            .find(|write| {
                write.path.ends_with(&format!("/Oikome PR37 {suffix}.md"))
            })
            .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
            .unwrap_or_default();
        check(
            root_markdown.contains("**bold**")
                && root_markdown.contains("*italic*")
                && root_markdown.contains("~~removed~~")
                && root_markdown.contains("under color")
                && root_markdown.contains("$x + y$")
                && root_markdown.contains("](https://example.com/source)")
                && root_markdown.contains("1. One\n2. Two")
                && root_markdown.contains("- Parent\n  - Nested item")
                && root_markdown.contains("[Bookmark title](https://example.com)"),
            &format!(
                "inline formatting, citations, lists or bookmark titles were lost: {root_markdown}"
            ),
        )?;
        check(
            first.paths.iter().any(|path| path.ends_with("/Nested.md")),
            "a child missing from the search index was not discovered from its parent",
        )?;
        let cursor = first.cursor.as_deref();
        let second = source.pull_files(cursor).await?;
        check(
            second.writes.is_empty(),
            "unchanged pages were pulled again",
        )?;

        insert_markdown(&client, &nested, "Changed once").await?;
        let third = source.pull_files(second.cursor.as_deref()).await?;
        check(
            third
                .writes
                .iter()
                .all(|write| write.path.ends_with("Nested.md")),
            "more than the changed page was pulled",
        )?;
        client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{dangerous}"),
                Some(&json!({
                    "properties": {"title": [{"text": {"content": "Renamed / Safe"}}]}
                })),
            )
            .await?;
        let renamed = source.pull_files(third.cursor.as_deref()).await?;
        check(
            renamed.paths.iter().any(|path| path.ends_with("/Renamed Safe.md"))
                && renamed
                    .paths
                    .iter()
                    .any(|path| path.contains("Renamed Safe.assets/")),
            &format!("renamed page or attachment did not move: {:?}", renamed.paths),
        )?;
        check(
            renamed.paths.iter().all(|path| !path.contains("_CON unsafe")),
            "the old renamed-page paths remain",
        )?;
        let referrer = renamed
            .writes
            .iter()
            .find(|write| write.path.ends_with("/Referrer.md"))
            .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
            .unwrap_or_default();
        check(
            referrer.contains("Renamed%20Safe.md"),
            "a link was not rewritten after rename",
        )?;

        client
            .post(
                &format!("/pages/{dangerous}/move"),
                &json!({"parent": {"type": "page_id", "page_id": destination}}),
            )
            .await?;
        let moved = source.pull_files(renamed.cursor.as_deref()).await?;
        check(
            moved
                .paths
                .iter()
                .any(|path| path.ends_with("/Destination/Renamed Safe.md"))
                && moved.paths.iter().any(|path| {
                    path.ends_with("/Destination/Renamed Safe/Nested.md")
                })
                && moved.paths.iter().any(|path| {
                    path.contains("/Destination/Renamed Safe.assets/")
                }),
            &format!(
                "moved page, child or attachment did not follow its parent: {:?}",
                moved.paths
            ),
        )?;
        let referrer = moved
            .writes
            .iter()
            .find(|write| write.path.ends_with("/Referrer.md"))
            .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
            .unwrap_or_default();
        check(
            referrer.contains("Destination/Renamed%20Safe.md"),
            "a link was not rewritten after move",
        )?;

        let sandbox_raw = client.get(&format!("/pages/{sandbox}")).await?;
        let sandbox_title = safe_stem(&page_title(&sandbox_raw));
        let nested_root = NotionRoot {
            id: nested.clone(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: Some("Nested".into()),
        };
        let referrer_root = NotionRoot {
            id: referrer_id.clone(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: Some("Referrer".into()),
        };
        let mut selection = NotionSource {
            client: NotionClient::new(Zeroizing::new(
                std::env::var("OIKOME_TEST_NOTION_TOKEN").unwrap(),
            ))?,
            roots: vec![nested_root.clone(), referrer_root],
        };
        let updates = std::sync::Mutex::new(Vec::new());
        let selected = selection
            .pull_files_with_progress(None, &|progress| {
                updates.lock().unwrap().push(progress);
            })
            .await?;
        let old_nested = format!(
            "{sandbox_title}/Oikome PR37 {suffix}/Destination/Renamed Safe/Nested.md"
        );
        check(
            selected.paths.iter().any(|path| path == &old_nested),
            &format!("a deep selection lost its readable ancestors: {:?}", selected.paths),
        )?;
        check(
            !selected.paths.iter().any(|path| path.ends_with("/Renamed Safe.md")),
            "an unselected ancestor exported its own body",
        )?;
        check(
            selected.paths.iter().any(|path| path.ends_with("/Referrer.md")),
            "the second selected root is missing",
        )?;
        let summary = NotionSource::sync_summary(selected.cursor.as_deref().unwrap())?;
        check(
            summary.pages == 2 && summary.databases == 0 && summary.roots.len() == 2,
            "the completed Notion summary has the wrong roots or counts",
        )?;
        {
            let updates = updates.lock().unwrap();
            check(
                updates.iter().any(|update| update.stage == "discovering")
                    && updates.iter().any(|update| {
                        update.stage == "processing" && update.processed == 2 && update.total == Some(2)
                    }),
                "live Notion progress did not report discovery and processing",
            )?;
        }

        client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{dangerous}"),
                Some(&json!({
                    "properties": {"title": [{"text": {"content": "Ancestor Renamed"}}]}
                })),
            )
            .await?;
        let ancestor_renamed = selection.pull_files(selected.cursor.as_deref()).await?;
        let new_nested = format!(
            "{sandbox_title}/Oikome PR37 {suffix}/Destination/Ancestor Renamed/Nested.md"
        );
        check(
            ancestor_renamed.paths.iter().any(|path| path == &new_nested)
                && ancestor_renamed.moves.iter().any(|movement| {
                    movement.from == old_nested && movement.to == new_nested
                }),
            &format!(
                "renaming an unselected ancestor did not move the deep selection: paths={:?}, moves={:?}",
                ancestor_renamed.paths, ancestor_renamed.moves
            ),
        )?;
        let linked = ancestor_renamed
            .writes
            .iter()
            .find(|write| write.path.ends_with("/Referrer.md"))
            .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
            .unwrap_or_default();
        check(
            linked.contains("Destination/Ancestor%20Renamed/Nested.md"),
            &format!("an ancestor rename did not rewrite a relative link: {linked}"),
        )?;

        selection.roots.retain(|root| root.id == nested_root.id);
        let narrowed = selection.pull_files(ancestor_renamed.cursor.as_deref()).await?;
        check(
            narrowed.paths.iter().any(|path| path == &new_nested)
                && !narrowed.paths.iter().any(|path| path.ends_with("/Referrer.md")),
            "changing selected roots did not reconcile the owned-file inventory",
        )?;

        let second_source = client
            .post(
                "/data_sources",
                &json!({
                    "parent": {"database_id": database_id},
                    "title": [{"text": {"content": "Second"}}],
                    "properties": {
                        "Name": {"title": {}},
                        "Amount": {"number": {}}
                    }
                }),
            )
            .await?;
        let second_source_id = second_source
            .get("id")
            .and_then(Value::as_str)
            .map(normalize_id)
            .ok_or_else(|| ConnectError::Format("second data source had no id".into()))?;
        client
            .post(
                "/pages",
                &json!({
                    "parent": {"data_source_id": second_source_id},
                    "properties": {
                        "Name": {"title": [{"text": {"content": "Other"}}]},
                        "Amount": {"number": 7}
                    },
                    "markdown_version": "v2",
                    "markdown": "Second data source row"
                }),
            )
            .await?;
        let with_sources = source.pull_files(moved.cursor.as_deref()).await?;
        check(
            with_sources
                .paths
                .iter()
                .any(|path| path.ends_with("/Second.csv"))
                && with_sources
                    .paths
                    .iter()
                    .any(|path| path.ends_with("/Second/Other.md")),
            &format!(
                "multiple data sources did not export separately: {:?}",
                with_sources.paths
            ),
        )?;
        check(
            with_sources
                .paths
                .iter()
                .filter(|path| path.ends_with(".csv"))
                .count()
                == 2,
            "multi-source database did not replace the single-source export with two CSVs",
        )?;

        let added = create_page(&client, &root, "Added", "Added body").await?;
        let fourth = source.pull_files(with_sources.cursor.as_deref()).await?;
        check(
            fourth.paths.iter().any(|path| path.ends_with("Added.md")),
            "new page missing",
        )?;
        client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{added}"),
                Some(&json!({"in_trash": true})),
            )
            .await?;
        let fifth = source.pull_files(fourth.cursor.as_deref()).await?;
        check(
            !fifth.paths.iter().any(|path| path.ends_with("Added.md")),
            "deleted page remains",
        )?;

        let outside = create_page(&client, &root, "Outside", "Outside body").await?;
        moved_outside = Some(outside.clone());
        let sixth = source.pull_files(fifth.cursor.as_deref()).await?;
        check(
            sixth.paths.iter().any(|path| path.ends_with("Outside.md")),
            &format!(
                "the page later moved outside was not initially synced: {:?}",
                sixth.paths
            ),
        )?;
        client
            .post(
                &format!("/pages/{outside}/move"),
                &json!({"parent": {"type": "page_id", "page_id": sandbox}}),
            )
            .await?;
        let seventh = source.pull_files(sixth.cursor.as_deref()).await?;
        check(
            !seventh.paths.iter().any(|path| path.ends_with("Outside.md")),
            "a readable page moved outside the selected root remains synced",
        )?;

        client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{root}"),
                Some(&json!({"in_trash": true})),
            )
            .await?;
        let failed = source.pull_files(seventh.cursor.as_deref()).await;
        check(
            failed.is_err(),
            "an unreadable root was treated as an empty sync",
        )?;
        check(
            seventh.paths.len() >= 9,
            "the unreadable-root check lost its previous inventory",
        )?;
        Ok(())
    }
    .await;
    if let Some(outside) = moved_outside {
        let _ = client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{outside}"),
                Some(&json!({"in_trash": true})),
            )
            .await;
    }
    if result.is_err() {
        let _ = client
            .request(
                reqwest::Method::PATCH,
                &format!("/pages/{root}"),
                Some(&json!({"in_trash": true})),
            )
            .await;
    }
    result.unwrap();
}

/// Reads past Notion's retrieval limit of about 20,000 blocks: a page of
/// 20,100 paragraphs comes back truncated, and the blocks left out are
/// read from `unknown_block_ids`. Building the page takes Notion about a
/// quarter of an hour, so this runs only when asked, with the same
/// sandbox: `cargo t --lib real_notion -- --ignored`.
#[tokio::test]
#[ignore = "builds a 20,100-paragraph page in the Notion sandbox, about 15 minutes"]
async fn real_notion_long_page_is_read_past_truncation() {
    let (Ok(token), Ok(sandbox)) = (
        std::env::var("OIKOME_TEST_NOTION_TOKEN"),
        std::env::var("OIKOME_TEST_NOTION_PAGE"),
    ) else {
        eprintln!("skipping real Notion test: OIKOME_TEST_NOTION_TOKEN or OIKOME_TEST_NOTION_PAGE is not set");
        return;
    };
    let client = NotionClient::new(Zeroizing::new(token.clone())).unwrap();
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let root = create_page(
        &client,
        &sandbox,
        &format!("Oikome PR37 long {suffix}"),
        "Paragraph start.",
    )
    .await
    .unwrap();
    let result: Result<(), ConnectError> = async {
        // More than the retrieval limit; each request stays below
        // Notion's per-call content limit, and the client its rate limit.
        for start in (0..20_100).step_by(100) {
            let markdown = (start..start + 100)
                .map(|n| format!("Paragraph {n}."))
                .collect::<Vec<_>>()
                .join("\n\n");
            insert_markdown(&client, &root, &markdown).await?;
        }
        let source = NotionSource {
            client: NotionClient::new(Zeroizing::new(token))?,
            roots: vec![NotionRoot {
                id: root.clone(),
                kind: NotionRootKind::Page,
                data_source_id: None,
                title: None,
            }],
        };
        let pulled = source.pull_files(None).await?;
        let markdown = pulled
            .writes
            .iter()
            .find(|write| write.path.ends_with(".md"))
            .map(|write| String::from_utf8_lossy(&write.bytes).into_owned())
            .unwrap_or_default();
        check(
            markdown.contains("Paragraph 0.") && markdown.contains("Paragraph 20099."),
            "the truncated page was not completed",
        )
    }
    .await;
    // Trashed whatever happened: the sandbox keeps nothing of it.
    let _ = client
        .request(
            reqwest::Method::PATCH,
            &format!("/pages/{root}"),
            Some(&json!({"in_trash": true})),
        )
        .await;
    result.unwrap();
}
