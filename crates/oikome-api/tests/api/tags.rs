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

//! Tags and favorites for every kind of file: the owner's marks on an
//! in-place collection, the tag page, filtering, rename and merge.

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
    let api = Api::new(catalog.clone(), engines.clone());
    Node { _dir: dir, api }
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
    let viewed = n
        .api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("research".into()),
            },
        )
        .await
        .unwrap();
    viewed.name
}

#[tokio::test]
async fn tags_and_favorites_are_the_same_for_every_file() {
    let n = node();
    let space = folder(&n).await;
    let paths = ["plan.md", "deals.csv", "brief.pdf"];

    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: paths.iter().map(|p| p.to_string()).collect(),
                add: vec!["Travel".into(), "to-read".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    n.api
        .set_favorite(
            &OWNER,
            SetFavorite {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                favorite: true,
            },
        )
        .await
        .unwrap();

    let page = n.api.list_files(&OWNER, list(&space)).await.unwrap();
    assert_eq!(page.files.len(), 3);
    for file in &page.files {
        let mut tags = file.tags.clone();
        tags.sort();
        assert_eq!(tags, vec!["Travel", "to-read"]);
        assert_eq!(file.favorite, file.path == "plan.md");
    }

    let tags = n.api.list_tags(&OWNER, Empty {}).await.unwrap();
    assert_eq!(tags.len(), 2);
    assert!(tags
        .iter()
        .all(|tag| tag.files == 3 && tag.collections == 1));
    let travel = tags.iter().find(|tag| tag.name == "Travel").unwrap();
    assert_eq!(travel.name, "Travel");

    let by_tag = n
        .api
        .list_tag_files(
            &OWNER,
            TagName {
                name: "travel".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(by_tag.tag.name, "Travel");
    assert_eq!(by_tag.files.len(), 3);
    assert!(by_tag.files.iter().all(|file| file.space == space));

    let mut filtered = list(&space);
    filtered.tags = Some(vec!["travel".into()]);
    assert_eq!(
        n.api
            .list_files(&OWNER, filtered)
            .await
            .unwrap()
            .files
            .len(),
        3
    );

    let mut favorites = list(&space);
    favorites.favorite = Some(true);
    let favorites = n.api.list_files(&OWNER, favorites).await.unwrap();
    assert_eq!(favorites.files.len(), 1);
    assert_eq!(favorites.files[0].path, "plan.md");

    // Spelling already in use stays as first typed; tags compare without case.
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec!["deals.csv".into()],
                add: vec!["travel".into()],
                remove: vec!["TRAVEL".into()],
            },
        )
        .await
        .unwrap();
    let page = n.api.list_files(&OWNER, list(&space)).await.unwrap();
    let deals = page
        .files
        .iter()
        .find(|file| file.path == "deals.csv")
        .unwrap();
    assert_eq!(deals.tags, vec!["to-read"]);
    assert_eq!(
        n.api.list_tags(&OWNER, Empty {}).await.unwrap()[0].name,
        "to-read"
    );

    // Rename, then merge into the other tag: file counts stay right.
    n.api
        .rename_tag(
            &OWNER,
            RenameTag {
                from: "to-read".into(),
                to: "trip".into(),
            },
        )
        .await
        .unwrap();
    n.api
        .rename_tag(
            &OWNER,
            RenameTag {
                from: "trip".into(),
                to: "Travel".into(),
            },
        )
        .await
        .unwrap();
    let tags = n.api.list_tags(&OWNER, Empty {}).await.unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "Travel");
    assert_eq!(tags[0].files, 3);

    n.api
        .delete_tag(
            &OWNER,
            TagName {
                name: "travel".into(),
            },
        )
        .await
        .unwrap();
    assert!(n.api.list_tags(&OWNER, Empty {}).await.unwrap().is_empty());
    assert!(n
        .api
        .list_files(&OWNER, list(&space))
        .await
        .unwrap()
        .files
        .iter()
        .all(|f| f.tags.is_empty()));

    n.api
        .set_favorite(
            &OWNER,
            SetFavorite {
                space: space.clone(),
                paths: vec!["plan.md".into()],
                favorite: false,
            },
        )
        .await
        .unwrap();
    assert!(n
        .api
        .list_files(&OWNER, list(&space))
        .await
        .unwrap()
        .files
        .iter()
        .all(|f| !f.favorite));
}

#[tokio::test]
async fn a_tag_name_must_be_sixty_four_characters_at_most() {
    let n = node();
    let space = folder(&n).await;
    let invalid = "x".repeat(65);
    let error = n
        .api
        .edit_tags(
            &OWNER,
            EditTags {
                space,
                paths: vec!["plan.md".into()],
                add: vec![invalid],
                remove: vec![],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Invalid);
}

#[tokio::test]
async fn raw_keywords_are_lightrooms_sidecar() {
    let n = node();
    let folder = n._dir.path().join("Shoot");
    std::fs::create_dir_all(folder.join("Day 1")).unwrap();
    let raw_dir = folder.join("Day 1");
    std::fs::write(raw_dir.join("IMG_0001.CR3"), b"not really a raw file").unwrap();
    let viewed = n
        .api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("shoot".into()),
            },
        )
        .await
        .unwrap();
    let space = viewed.name;

    let page = |folder: Option<&str>| {
        let mut page = list(&space);
        page.folder = folder.map(str::to_string);
        page
    };
    let listing = n.api.list_files(&OWNER, page(Some("Day 1"))).await.unwrap();
    assert_eq!(listing.files.len(), 1);
    assert!(listing.files[0].tags.is_empty());

    // Sidecars are off until the owner turns them on: the tag stays in
    // Oikome and nothing is written beside the RAW file.
    let raw = "Day 1/IMG_0001.CR3";
    assert!(!n.api.xmp_sidecars(&OWNER, Empty {}).await.unwrap().enabled);
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec![raw.into()],
                add: vec!["travel".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let sidecar = raw_dir.join("IMG_0001.xmp");
    assert!(!sidecar.exists());
    let listed = n.api.list_files(&OWNER, page(Some("Day 1"))).await.unwrap();
    assert_eq!(listed.files[0].tags, vec!["travel"]);

    // Turning them on writes the tags already there.
    n.api
        .set_xmp_sidecars(&OWNER, XmpSidecars { enabled: true })
        .await
        .unwrap();
    assert!(sidecar.is_file());
    assert!(!raw_dir.join("IMG_0001.CR3.xmp").exists());
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(xml.contains("travel"));
    assert!(!xml.contains("CR3.xmp"));

    // Lightroom wrote its keywords and its develop settings: both count,
    // and only the keyword fields change when Oikome writes next.
    let lightroom = "<?xml version=\"1.0\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\">\n<dc:subject><rdf:Bag><rdf:li>travel</rdf:li><rdf:li>client-work</rdf:li></rdf:Bag></dc:subject>\n<lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Xinjiang</rdf:li><rdf:li>client-work</rdf:li></rdf:Bag></lr:hierarchicalSubject>\n<crs:Exposure2012>+0.80</crs:Exposure2012>\n</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n";
    std::fs::write(&sidecar, lightroom).unwrap();
    let listed = n.api.list_files(&OWNER, page(Some("Day 1"))).await.unwrap();
    let file = &listed.files[0];
    let mut tags = file.tags.clone();
    tags.sort_by_key(|tag| tag.to_lowercase());
    assert_eq!(tags, vec!["client-work", "travel", "Xinjiang"]);
    let summaries = n.api.list_tags(&OWNER, Empty {}).await.unwrap();
    assert!(summaries
        .iter()
        .any(|tag| tag.name == "client-work" && tag.files == 1));

    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec![raw.into()],
                add: vec!["to-read".into()],
                remove: vec!["client-work".into()],
            },
        )
        .await
        .unwrap();
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(!xml.contains("client-work"));
    assert!(xml.contains("to-read"));
    assert!(xml.contains("<crs:Exposure2012>+0.80</crs:Exposure2012>"));
    let listed = n.api.list_files(&OWNER, page(Some("Day 1"))).await.unwrap();
    let mut tags = listed.files[0].tags.clone();
    tags.sort_by_key(|tag| tag.to_lowercase());
    assert_eq!(tags, vec!["to-read", "travel", "Xinjiang"]);

    n.api
        .rename_tag(
            &OWNER,
            RenameTag {
                from: "travel".into(),
                to: "trip".into(),
            },
        )
        .await
        .unwrap();
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(xml.contains("trip") && !xml.contains("travel"));
    let listed = n.api.list_files(&OWNER, page(Some("Day 1"))).await.unwrap();
    let mut tags = listed.files[0].tags.clone();
    tags.sort_by_key(|tag| tag.to_lowercase());
    assert_eq!(tags, vec!["to-read", "trip", "Xinjiang"]);

    n.api
        .set_xmp_sidecars(&OWNER, XmpSidecars { enabled: false })
        .await
        .unwrap();
    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: space.clone(),
                paths: vec![raw.into()],
                add: vec!["quiet".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(!xml.contains("quiet"));
    n.api
        .set_xmp_sidecars(&OWNER, XmpSidecars { enabled: true })
        .await
        .unwrap();
    let xml = std::fs::read_to_string(&sidecar).unwrap();
    assert!(xml.contains("quiet"));
}

#[tokio::test]
async fn embedded_xmp_of_a_camera_raw_is_read_without_touching_the_file() {
    let n = node();
    let folder = n._dir.path().join("Synced");
    std::fs::create_dir_all(&folder).unwrap();
    let xml = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:subject><rdf:Bag><rdf:li>From Synology</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF></x:xmpmeta>";
    let mut bytes = b"CR2 header and preview bytes".to_vec();
    bytes.extend_from_slice(xml.as_bytes());
    bytes.extend_from_slice(b"more camera data");
    std::fs::write(folder.join("scan.cr2"), &bytes).unwrap();
    let viewed = n
        .api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("synced".into()),
            },
        )
        .await
        .unwrap();
    let listing = n.api.list_files(&OWNER, list(&viewed.name)).await.unwrap();
    assert_eq!(listing.files[0].tags, vec!["From Synology"]);
    assert!(!folder.join("scan.xmp").exists());

    n.api
        .edit_tags(
            &OWNER,
            EditTags {
                space: viewed.name.clone(),
                paths: vec!["scan.cr2".into()],
                add: vec!["mine".into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(folder.join("scan.cr2")).unwrap(), bytes);
    let listing = n.api.list_files(&OWNER, list(&viewed.name)).await.unwrap();
    let mut tags = listing.files[0].tags.clone();
    tags.sort_by_key(|tag| tag.to_lowercase());
    assert_eq!(tags, vec!["From Synology", "mine"]);
}

#[tokio::test]
async fn tags_in_a_notes_front_matter_are_read_like_other_tags() {
    let n = node();
    let folder = n._dir.path().join("Notes");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("plan.md"),
        "---\ntitle: Plan\ntags: [trip, reading]\n---\n# Plan\n",
    )
    .unwrap();
    let viewed = n
        .api
        .view_in_place(
            &OWNER,
            ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("notes-book".into()),
            },
        )
        .await
        .unwrap();
    let listing = n.api.list_files(&OWNER, list(&viewed.name)).await.unwrap();
    assert_eq!(listing.files[0].tags, vec!["reading", "trip"]);
    let page = n
        .api
        .list_tag_files(
            &OWNER,
            TagName {
                name: "trip".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(page.files.len(), 1);
    assert_eq!(page.files[0].file.path, "plan.md");
}
