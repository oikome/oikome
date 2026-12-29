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

//! Agents organizing: the opt-in per collection, tags, favorites and saved
//! collections through the assistant calls, Activity, and Undo.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iceberg::io::FileIO;
use oikome_api::*;
use oikome_catalog::OikomeCatalog;
use oikome_node::{AccessLog, EngineRegistry, MemorySecrets, NodeConfig};
use rusqlite::Connection;

const OWNER: Caller = Caller::Owner;

struct Node {
    _dir: tempfile::TempDir,
    api: Api,
    catalog: Arc<OikomeCatalog>,
}

fn node() -> Node {
    let dir = tempfile::tempdir().unwrap();
    let catalog =
        Arc::new(OikomeCatalog::open(FileIO::new_with_fs(), dir.path().to_str().unwrap()).unwrap());
    let engines = Arc::new(
        EngineRegistry::new(
            catalog.clone(),
            NodeConfig {
                secret_backend: Some(Arc::new(MemorySecrets::default())),
                ..NodeConfig::default()
            },
        )
        .unwrap(),
    );
    let log = AccessLog::open(&catalog.oikome_dir()).unwrap();
    let api = Api::new(catalog.clone(), engines).with_access_log(log);
    Node {
        _dir: dir,
        api,
        catalog,
    }
}

fn list(space: &str) -> ListFiles {
    ListFiles {
        space: space.into(),
        folder: None,
        offset: None,
        limit: None,
        deep: None,
        kind: None,
        sort: None,
        descending: None,
        tags: None,
        favorite: None,
        taken_on: None,
    }
}

async fn folder(n: &Node) -> String {
    let folder = n._dir.path().join("Research");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("plan.md"), "# Plan\n\nShip it").unwrap();
    std::fs::write(folder.join("deals.csv"), "name,value\na,1\n").unwrap();
    std::fs::write(folder.join("brief.pdf"), b"%PDF-1.4\n").unwrap();
    n.api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("research".into()),
            },
        )
        .await
        .unwrap()
        .name
}

/// Connect an agent that reads the folder viewed in place.
async fn connect(n: &Node) -> (String, String, Caller) {
    let connected = n
        .api
        .connect_assistant(
            &OWNER,
            ConnectAssistant {
                name: "Claude Code".into(),
                app: AssistantApp::ClaudeCode,
                plugin: None,
                client: None,
                collections: vec!["research".into()],
            },
        )
        .await
        .unwrap();
    let me = n.api.assistant_by_token(Some(&connected.token)).unwrap();
    let did = match &me {
        Caller::Principal { did } => did.clone(),
        _ => panic!("the token is the assistant's"),
    };
    (connected.assistant.id, did, me)
}

/// The first Activity line that `matches`, once the access log has written
/// it.
async fn activity_line(n: &Node, what: &str, matches: impl Fn(&AccessItem) -> bool) -> AccessItem {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let items = n
            .api
            .list_access(&OWNER, ListAccess::default())
            .await
            .unwrap();
        if let Some(line) = items.into_iter().find(&matches) {
            return line;
        }
        assert!(Instant::now() < deadline, "Activity never had {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The allowed organizing line once it has `calls` calls.
async fn organizing_line(n: &Node, calls: u64) -> AccessItem {
    activity_line(n, &format!("an organizing line with {calls} calls"), |i| {
        i.method == "assistant_organize" && i.outcome == AccessOutcome::Allowed && i.count >= calls
    })
    .await
}

/// The denied organizing line, once the access log has flushed it.
async fn denied_organizing_line(n: &Node) -> AccessItem {
    activity_line(n, "a denied organizing line", |i| {
        i.method == "assistant_organize" && i.outcome == AccessOutcome::Denied
    })
    .await
}

/// Wait for the next minute when this one has under ten seconds left, so
/// the calls that follow fall in one minute.
async fn room_in_this_minute() {
    let into = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        % 60_000;
    if into > 50_000 {
        tokio::time::sleep(Duration::from_millis((60_000 - into) as u64 + 100)).await;
    }
}

fn tags_on(page: &FileListing, path: &str) -> (Vec<String>, bool) {
    let file = page.files.iter().find(|f| f.path == path).unwrap();
    let mut tags = file.tags.clone();
    tags.sort();
    (tags, file.favorite)
}

#[tokio::test]
async fn an_assistant_organizes_only_where_the_owner_allows_and_undo_restores_its_marks() {
    let n = node();
    let space = folder(&n).await;
    let (id, did, me) = connect(&n).await;

    // It reads the collection but may not organize it.
    let refused = n
        .api
        .assistant_tag_files(
            &me,
            EditTags {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                add: vec!["cover".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
    // The refusal is one Activity line of its own.
    let denied = denied_organizing_line(&n).await;
    assert_eq!(denied.outcome, AccessOutcome::Denied);
    assert_eq!(denied.who, AccessWho::Assistant);

    // Only collections it may read can be opened to organizing.
    let bad = n
        .api
        .set_assistant_organizing(
            &OWNER,
            AssistantOrganizing {
                id: id.clone(),
                organizing: vec!["elsewhere".into()],
            },
        )
        .await
        .unwrap_err();
    assert!(bad.message.contains("may read"));
    assert_eq!(
        n.api
            .assistant_collections(&me, Empty {})
            .await
            .unwrap()
            .len(),
        1
    );

    let allowed = n
        .api
        .set_assistant_organizing(
            &OWNER,
            AssistantOrganizing {
                id: id.clone(),
                organizing: vec![space.clone()],
            },
        )
        .await
        .unwrap();
    assert_eq!(allowed.organizing, vec![space.clone()]);
    // Adding organizing does not add a read grant.
    assert_eq!(allowed.collections, vec![space.clone()]);

    // Tags and a favorite in the same minute are one Activity line.
    room_in_this_minute().await;
    n.api
        .assistant_tag_files(
            &me,
            EditTags {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                add: vec!["cover".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    n.api
        .assistant_set_favorite(
            &me,
            SetFavorite {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                favorite: true,
            },
        )
        .await
        .unwrap();
    n.api
        .assistant_tag_files(
            &me,
            EditTags {
                space: space.clone(),
                paths: vec!["deals.csv".into()],
                add: vec!["cover".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    let page = n.api.list_files(&OWNER, list(&space)).await.unwrap();
    assert_eq!(tags_on(&page, "plan.md"), (vec!["cover".to_string()], true));
    assert_eq!(
        tags_on(&page, "deals.csv"),
        (vec!["cover".to_string()], false)
    );

    let line = organizing_line(&n, 3).await;
    assert_eq!(line.who, AccessWho::Assistant);
    assert_eq!(line.spaces, vec![space.clone()]);
    let o = line.organizing.clone().expect("its summary");
    assert_eq!(o.files, 2);
    assert!(o.tags && o.favorites && !o.undone && o.filters.is_empty());

    // The marks say which agent made them.
    let db = Connection::open(n.catalog.oikome_dir().join("marks.sqlite")).unwrap();
    let by: Option<String> = db
        .query_row(
            "SELECT by FROM file_tags WHERE space = ?1 AND path = 'plan.md'",
            [&space],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(by.as_deref(), Some(did.as_str()));

    // The owner changes one file after the agent.
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                add: vec!["owner".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    let undone = n
        .api
        .undo_assistant_organizing(
            &OWNER,
            UndoAssistantOrganizing {
                did: did.clone(),
                space: space.clone(),
                at_ms: line.at_ms,
            },
        )
        .await
        .unwrap();
    assert_eq!(undone.files_changed, 1);
    assert_eq!(undone.files_skipped, 1);

    let page = n.api.list_files(&OWNER, list(&space)).await.unwrap();
    assert_eq!(tags_on(&page, "deals.csv"), (Vec::<String>::new(), false));
    // The file the owner changed keeps its state.
    assert_eq!(
        tags_on(&page, "plan.md"),
        (vec!["cover".to_string(), "owner".to_string()], true)
    );

    // The same run cannot be undone twice.
    let again = n
        .api
        .undo_assistant_organizing(
            &OWNER,
            UndoAssistantOrganizing {
                did,
                space,
                at_ms: line.at_ms,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::Conflict);
}

#[tokio::test]
async fn an_assistant_saves_collections_it_can_organize_and_undo_removes_them() {
    let n = node();
    let space = folder(&n).await;
    let (id, _, me) = connect(&n).await;
    n.api
        .set_assistant_organizing(
            &OWNER,
            AssistantOrganizing {
                id: id.clone(),
                organizing: vec![space.clone()],
            },
        )
        .await
        .unwrap();

    // Only These Files, with explicit paths.
    let saved = n
        .api
        .assistant_save_collection(
            &me,
            SaveFilter {
                name: "Picks".into(),
                source: space.clone(),
                folder: None,
                tags: vec![],
                favorite: false,
                kind: None,
                updated: false,
                paths: Some(vec!["plan.md".into(), "deals.csv".into()]),
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.name, "Picks");
    assert_eq!(saved.files, 2);

    // It can see the collection it made; the owner can too.
    assert_eq!(
        n.api
            .assistant_saved_filters(&me)
            .await
            .unwrap()
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Picks"]
    );
    assert!(n
        .api
        .list_filters(&OWNER, Empty {})
        .await
        .unwrap()
        .iter()
        .any(|f| f.name == "Picks"));

    let line = organizing_line(&n, 1).await;
    let o = line.organizing.clone().expect("its summary");
    assert_eq!(o.filters, vec!["Picks".to_string()]);
    assert_eq!(o.files, 0);

    let undone = n
        .api
        .undo_assistant_organizing(
            &OWNER,
            UndoAssistantOrganizing {
                did: match &me {
                    Caller::Principal { did } => did.clone(),
                    _ => panic!(),
                },
                space: space.clone(),
                at_ms: line.at_ms,
            },
        )
        .await
        .unwrap();
    assert_eq!(undone.filters_removed, 1);
    assert_eq!(undone.files_changed, 0);
    assert!(n
        .api
        .list_filters(&OWNER, Empty {})
        .await
        .unwrap()
        .iter()
        .all(|f| f.name != "Picks"));
    assert!(n.api.assistant_saved_filters(&me).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_collection_the_owner_changed_is_kept_when_a_run_is_undone() {
    let n = node();
    let space = folder(&n).await;
    let (id, did, me) = connect(&n).await;
    n.api
        .set_assistant_organizing(
            &OWNER,
            AssistantOrganizing {
                id,
                organizing: vec![space.clone()],
            },
        )
        .await
        .unwrap();
    n.api
        .assistant_save_collection(
            &me,
            SaveFilter {
                name: "Picks".into(),
                source: space.clone(),
                folder: None,
                tags: vec![],
                favorite: false,
                kind: None,
                updated: true,
                paths: None,
            },
        )
        .await
        .unwrap();
    let line = organizing_line(&n, 1).await;

    // The owner changes the saved collection after the agent.
    n.api
        .update_filter(
            &OWNER,
            UpdateFilter {
                name: "Picks".into(),
                tags: vec!["cover".into()],
                favorite: false,
                kind: None,
                updated: true,
            },
        )
        .await
        .unwrap();

    let undone = n
        .api
        .undo_assistant_organizing(
            &OWNER,
            UndoAssistantOrganizing {
                did,
                space: space.clone(),
                at_ms: line.at_ms,
            },
        )
        .await
        .unwrap();
    assert_eq!(undone.filters_removed, 0);
    assert_eq!(undone.filters_skipped, 1);
    assert!(n
        .api
        .list_filters(&OWNER, Empty {})
        .await
        .unwrap()
        .iter()
        .any(|f| f.name == "Picks"));
}

#[tokio::test]
async fn organizing_ends_with_the_read_grant_and_access() {
    let n = node();
    let space = folder(&n).await;
    let (id, _, me) = connect(&n).await;
    n.api
        .set_assistant_organizing(
            &OWNER,
            AssistantOrganizing {
                id: id.clone(),
                organizing: vec![space.clone()],
            },
        )
        .await
        .unwrap();
    // Taking the read collection away takes organizing with it.
    let read = n
        .api
        .set_assistant_collections(
            &OWNER,
            AssistantCollections {
                id: id.clone(),
                collections: vec![],
            },
        )
        .await
        .unwrap();
    assert!(read.collections.is_empty());
    assert!(read.organizing.is_empty());
    assert!(n
        .api
        .assistant_tag_files(
            &me,
            EditTags {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                add: vec!["cover".into()],
                remove: vec![],
            },
        )
        .await
        .is_err());

    // So does ending its access.
    let ended = n
        .api
        .end_assistant_access(&OWNER, AssistantRef { id })
        .await
        .unwrap();
    assert!(ended.organizing.is_empty());
}
