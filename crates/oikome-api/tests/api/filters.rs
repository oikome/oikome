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

//! Saved filter collections: Keep Updated follows the files, Only These
//! Files keeps the paths it was saved with.

use std::sync::Arc;

use iceberg::io::FileIO;
use oikome_api::*;
use oikome_catalog::OikomeCatalog;
use oikome_node::{EngineRegistry, MemorySecrets, NodeConfig};

const OWNER: Caller = Caller::Owner;

struct Node {
    _dir: tempfile::TempDir,
    api: Api,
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
    Node {
        _dir: dir,
        api: Api::new(catalog, engines),
    }
}

async fn source(n: &Node) -> String {
    let folder = n._dir.path().join("Stories");
    let deep = folder.join("Deep");
    std::fs::create_dir_all(&deep).unwrap();
    for name in ["a.md", "b.md"] {
        std::fs::write(folder.join(name), format!("# {name}")).unwrap();
    }
    std::fs::write(folder.join("c.csv"), "x,y\n1,2\n").unwrap();
    std::fs::write(deep.join("deep.md"), "# Deep").unwrap();
    let viewed = n
        .api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("stories".into()),
            },
        )
        .await
        .unwrap();
    viewed.name
}

async fn tag(n: &Node, space: &str, paths: &[&str], tags: &[&str]) {
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.into(),
                paths: paths.iter().map(|p| p.to_string()).collect(),
                add: tags.iter().map(|t| t.to_string()).collect(),
                remove: vec![],
            },
        )
        .await
        .unwrap();
}

fn filter(name: &str, source: &str, updated: bool) -> SaveFilter {
    SaveFilter {
        name: name.into(),
        source: source.into(),
        folder: None,
        tags: vec!["cover".into()],
        favorite: false,
        kind: None,
        updated,
        paths: None,
    }
}

#[tokio::test]
async fn keep_updated_follows_the_filter_and_only_these_files_stays_put() {
    let n = node();
    let space = source(&n).await;
    tag(&n, &space, &["a.md", "b.md"], &["cover"]).await;

    let kept = n
        .api
        .save_filter(&OWNER, filter("covers", &space, true))
        .await
        .unwrap();
    assert_eq!(kept.files, 2);
    assert!(kept.updated);
    assert_eq!(n.api.list_filters(&OWNER, Empty {}).await.unwrap().len(), 1);
    let page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "covers".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files.len(), 2);
    assert!(page.files.iter().all(|item| item.space == space));

    // Another matching file comes in, and one that lost the tag goes out.
    tag(&n, &space, &["c.csv"], &["cover"]).await;
    let page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "covers".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files.len(), 3);
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec!["a.md".into()],
                add: vec![],
                remove: vec!["cover".into()],
            },
        )
        .await
        .unwrap();
    let page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "covers".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files.len(), 2);

    let fixed = n
        .api
        .save_filter(&OWNER, filter("covers-fixed", &space, false))
        .await
        .unwrap();
    assert!(!fixed.updated);
    assert_eq!(fixed.files, 2);
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec!["b.md".into()],
                add: vec![],
                remove: vec!["cover".into()],
            },
        )
        .await
        .unwrap();
    let fixed_page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "covers-fixed".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(fixed_page.files.len(), 2);
    let kept_page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "covers".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(kept_page.files.len(), 1);

    n.api
        .delete_filter(
            &OWNER,
            FilterRef {
                name: "covers".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(n.api.list_filters(&OWNER, Empty {}).await.unwrap().len(), 1);
    assert_eq!(
        n.api
            .list_files(&OWNER, list_all(&space))
            .await
            .unwrap()
            .files
            .len(),
        3
    );
}

#[tokio::test]
async fn a_saved_filter_can_be_limited_to_a_folder_or_favorites() {
    let n = node();
    let space = source(&n).await;
    tag(&n, &space, &["a.md", "Deep/deep.md"], &["cover"]).await;
    n.api
        .set_favorite(
            &OWNER,
            SetFavorite {
                space: space.clone(),
                paths: vec!["a.md".into()],
                favorite: true,
            },
        )
        .await
        .unwrap();

    let mut deep = filter("deep-covers", &space, true);
    deep.folder = Some("Deep".into());
    assert_eq!(n.api.save_filter(&OWNER, deep).await.unwrap().files, 1);

    let mut favorites = filter("favorite-covers", &space, true);
    favorites.favorite = true;
    assert_eq!(n.api.save_filter(&OWNER, favorites).await.unwrap().files, 1);

    let taken = n
        .api
        .save_filter(&OWNER, filter("deep-covers", &space, true))
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::Conflict);
    let not_source = n
        .api
        .save_filter(&OWNER, filter("from-filter", "deep-covers", true))
        .await
        .unwrap_err();
    assert_eq!(not_source.code, ErrorCode::NotFound);
}

fn list_all(space: &str) -> ListFiles {
    ListFiles {
        space: space.into(),
        folder: None,
        offset: None,
        limit: Some(1000),
        deep: None,
        kind: None,
        sort: None,
        descending: None,
        tags: None,
        favorite: None,
        taken_on: None,
    }
}

#[tokio::test]
async fn editing_conditions_recomputes_keep_updated_and_leaves_a_fixed_snapshot() {
    let n = node();
    let space = source(&n).await;
    tag(&n, &space, &["a.md", "b.md"], &["cover"]).await;
    tag(&n, &space, &["c.csv"], &["other"]).await;
    n.api
        .save_filter(&OWNER, filter("chosen", &space, true))
        .await
        .unwrap();
    n.api
        .save_filter(&OWNER, filter("frozen", &space, false))
        .await
        .unwrap();

    let updated = n
        .api
        .update_filter(
            &OWNER,
            UpdateFilter {
                name: "chosen".into(),
                tags: vec!["other".into()],
                favorite: false,
                kind: None,
                updated: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.files, 1);
    let page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "chosen".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files[0].file.path, "c.csv");

    let frozen = n
        .api
        .update_filter(
            &OWNER,
            UpdateFilter {
                name: "frozen".into(),
                tags: vec!["other".into()],
                favorite: false,
                kind: None,
                updated: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(frozen.files, 2);
    let page = n
        .api
        .list_filter_files(
            &OWNER,
            FilterRef {
                name: "frozen".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files.len(), 2);
    assert!(page.files.iter().any(|item| item.file.path == "a.md"));
}
