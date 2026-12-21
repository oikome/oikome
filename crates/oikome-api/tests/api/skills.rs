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

//! Agents › Skills: the owner's skills in `Skills/`, written, added from a
//! folder or a ZIP, edited, turned on for agents and downloaded by them.

use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;

use base64::Engine as _;
use iceberg::io::FileIO;
use oikome_api::*;
use oikome_catalog::OikomeCatalog;
use oikome_node::{AccessLog, EngineRegistry, MemorySecrets, NodeConfig};
use sha2::{Digest, Sha256};

const OWNER: Caller = Caller::Owner;

struct Node {
    dir: tempfile::TempDir,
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
    let log = AccessLog::open(&catalog.oikome_dir()).unwrap();
    let api = Api::new(catalog, engines).with_access_log(log);
    Node { dir, api }
}

fn name(name: &str) -> SkillName {
    SkillName { name: name.into() }
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

async fn create(n: &Node, skill: &str, description: &str) -> OwnSkill {
    n.api
        .create_skill(
            &OWNER,
            NewSkill {
                name: skill.into(),
                description: description.into(),
                download_url: None,
            },
        )
        .await
        .unwrap()
}

async fn agent(n: &Node) -> Caller {
    let connected = n
        .api
        .connect_assistant(
            &OWNER,
            ConnectAssistant {
                name: "Codex".into(),
                app: AssistantApp::Codex,
                plugin: None,
                client: None,
                collections: Vec::new(),
            },
        )
        .await
        .unwrap();
    n.api.assistant_by_token(Some(&connected.token)).unwrap()
}

fn reason(e: &ApiError) -> &str {
    e.reason.as_deref().unwrap_or_default()
}

#[tokio::test]
async fn a_new_skill_is_written_and_edited_by_its_owner() {
    let n = node();
    let made = create(
        &n,
        "trip-planner",
        "Plan a trip: \"days\", stops and a packing list",
    )
    .await;
    assert_eq!(
        made.description,
        "Plan a trip: \"days\", stops and a packing list"
    );
    assert!(
        made.enabled,
        "the owner's own skill is offered to agents at once"
    );
    assert_eq!(made.audience, SkillAudience::OnlyYou);
    assert_eq!((made.files, made.problem), (1, None));

    let detail = n
        .api
        .own_skill_detail(&OWNER, name("trip-planner"))
        .await
        .unwrap();
    let text = detail.skill_md.clone().unwrap();
    assert!(text.starts_with("---\nname: trip-planner\ndescription: "));
    assert_eq!(detail.files[0].path, "SKILL.md");
    assert!(Path::new(&detail.folder).ends_with("Skills/trip-planner"));

    for (skill, why) in [
        ("trip-planner", "skill_exists"),
        ("Trip", "skill_bad_name"),
        ("oikome-knowledge", "skill_reserved"),
    ] {
        let e = n
            .api
            .create_skill(
                &OWNER,
                NewSkill {
                    name: skill.into(),
                    description: "x".into(),
                    download_url: None,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(reason(&e), why, "{skill}");
    }

    // An edit is saved only over the version it began from.
    let edited = format!("{text}\n## Steps\n\n1. Pick the days.\n");
    let stale = n
        .api
        .save_skill_md(
            &OWNER,
            SaveSkillMd {
                name: "trip-planner".into(),
                text: edited.clone(),
                base: "sha256:0".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(reason(&stale), "skill_changed");
    let saved = n
        .api
        .save_skill_md(
            &OWNER,
            SaveSkillMd {
                name: "trip-planner".into(),
                text: edited.clone(),
                base: made.sha256.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.skill_md.as_deref(), Some(edited.as_str()));
    assert_ne!(saved.skill.sha256, made.sha256);

    // A description removed shows as the skill's problem, and it isn't offered.
    let broken = edited.replace("description: ", "summary: ");
    let broken = n
        .api
        .save_skill_md(
            &OWNER,
            SaveSkillMd {
                name: "trip-planner".into(),
                text: broken,
                base: saved.skill.sha256.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(broken.skill.problem.as_deref(), Some("bad_description"));

    let unknown = n
        .api
        .share_skill(
            &OWNER,
            ShareSkill {
                name: "trip-planner".into(),
                audience: SkillAudience::Chosen {
                    contacts: vec!["did:key:z6MkNobody".into()],
                    groups: Vec::new(),
                },
            },
        )
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let shared = n
        .api
        .share_skill(
            &OWNER,
            ShareSkill {
                name: "trip-planner".into(),
                audience: SkillAudience::AllContacts,
            },
        )
        .await
        .unwrap();
    assert_eq!(shared.audience, SkillAudience::AllContacts);

    let bad = n
        .api
        .set_skill_download(
            &OWNER,
            SetSkillDownload {
                name: "trip-planner".into(),
                url: Some("http://files.example.com/trip.zip".into()),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(reason(&bad), "skill_bad_address");

    n.api
        .delete_skill(&OWNER, name("trip-planner"))
        .await
        .unwrap();
    assert!(!n.dir.path().join("Skills/trip-planner").exists());
    assert!(n
        .api
        .list_own_skills(&OWNER, Empty {})
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a_skill_comes_from_a_folder_or_a_zip() {
    let n = node();
    let source = n.dir.path().join("Downloads/packing-list");
    std::fs::create_dir_all(source.join("scripts")).unwrap();
    std::fs::write(
        source.join("SKILL.md"),
        "---\nname: packing-list\ndescription: Make a packing list for a trip\nmetadata:\n  author: maya\n---\n\nList what to pack.\n",
    )
    .unwrap();
    std::fs::write(source.join("scripts/weather.py"), "print('sunny')\n").unwrap();
    std::fs::write(source.join(".DS_Store"), [0u8; 4]).unwrap();
    let path = source.to_string_lossy().into_owned();

    let seen = n
        .api
        .inspect_skill_source(
            &OWNER,
            SkillSourcePath {
                path: path.clone(),
                download_url: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (
            seen.name.as_deref(),
            seen.files,
            seen.problem.as_deref(),
            seen.taken
        ),
        (Some("packing-list"), 2, None, false)
    );

    n.api
        .add_skill_from(
            &OWNER,
            SkillSourcePath {
                path: path.clone(),
                download_url: None,
            },
        )
        .await
        .unwrap();
    let detail = n
        .api
        .own_skill_detail(&OWNER, name("packing-list"))
        .await
        .unwrap();
    let files: Vec<(&str, bool)> = detail
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.script))
        .collect();
    assert_eq!(files, [("SKILL.md", false), ("scripts/weather.py", true)]);
    let again = n
        .api
        .add_skill_from(
            &OWNER,
            SkillSourcePath {
                path,
                download_url: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(reason(&again), "skill_exists");

    // The owner's download gives a ZIP with one folder named after it.
    let link = n
        .api
        .skill_download_link(&OWNER, name("packing-list"))
        .await
        .unwrap();
    let secret = link
        .path
        .trim_start_matches(SKILL_DOWNLOAD_PATH)
        .split('/')
        .next()
        .unwrap();
    let (zip_name, zip) = n.api.skill_zip(secret).await.unwrap();
    assert_eq!(zip_name, "packing-list");
    let used = n.api.skill_zip(secret).await.unwrap_err();
    assert_eq!(used.code, ErrorCode::NotFound, "a link works once");
    let mut archive = zip::ZipArchive::new(Cursor::new(zip.clone())).unwrap();
    let mut names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["packing-list/SKILL.md", "packing-list/scripts/weather.py"]
    );
    let mut text = String::new();
    archive
        .by_name("packing-list/SKILL.md")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.contains("author: maya"));

    // The same ZIP, from this computer, gives the same skill back.
    n.api
        .delete_skill(&OWNER, name("packing-list"))
        .await
        .unwrap();
    let file = n.dir.path().join("Downloads/packing-list.zip");
    std::fs::write(&file, &zip).unwrap();
    let back = n
        .api
        .add_skill_from(
            &OWNER,
            SkillSourcePath {
                path: file.to_string_lossy().into_owned(),
                download_url: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(back.sha256, detail.skill.sha256);

    // Over the limit of files, it is refused.
    let many = n.dir.path().join("Downloads/many");
    std::fs::create_dir_all(&many).unwrap();
    std::fs::write(
        many.join("SKILL.md"),
        "---\nname: many\ndescription: Many files\n---\n",
    )
    .unwrap();
    for i in 0..512 {
        std::fs::write(many.join(format!("{i}.txt")), "x").unwrap();
    }
    let path = many.to_string_lossy().into_owned();
    let seen = n
        .api
        .inspect_skill_source(
            &OWNER,
            SkillSourcePath {
                path: path.clone(),
                download_url: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(seen.problem.as_deref(), Some("too_many_files"));
    let refused = n
        .api
        .add_skill_from(
            &OWNER,
            SkillSourcePath {
                path,
                download_url: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(reason(&refused), "skill_source");
}

#[tokio::test]
async fn agents_get_the_skills_turned_on_by_any_way_they_ask() {
    let n = node();
    create(&n, "trip-planner", "Plan a trip").await;
    let icon: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0, 0xff, 0xfe];
    std::fs::write(n.dir.path().join("Skills/trip-planner/icon.png"), &icon).unwrap();
    let me = agent(&n).await;

    let listed = n
        .api
        .assistant_list_skills(&me, ListSkills { collection: None })
        .await
        .unwrap();
    let names: Vec<(&str, SkillSource)> =
        listed.iter().map(|s| (s.name.as_str(), s.source)).collect();
    assert_eq!(
        names,
        [
            ("oikome-knowledge", SkillSource::Oikome),
            ("trip-planner", SkillSource::Owner)
        ]
    );
    assert_eq!(listed[1].uri, "skill://oikome/skills/trip-planner/SKILL.md");

    let md = n
        .api
        .assistant_get_skill(
            &me,
            GetSkill {
                collection: None,
                name: "trip-planner".into(),
                file: None,
            },
        )
        .await
        .unwrap();
    assert!(md.text.unwrap().contains("Plan a trip"));
    let png = n
        .api
        .assistant_get_skill(
            &me,
            GetSkill {
                collection: None,
                name: "trip-planner".into(),
                file: Some("icon.png".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (png.text, png.size, png.sha256.as_str()),
        (None, 7, sha256(&icon).as_str())
    );
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(png.base64.unwrap())
            .unwrap(),
        icon
    );

    // The MCP Skills extension's entries: front matter as written, every
    // file with its digest.
    let entries = n.api.assistant_skill_entries(&me).await.unwrap();
    let entry = entries
        .iter()
        .find(|e| e.uri.contains("/skills/trip-planner/"))
        .unwrap();
    assert_eq!(entry.frontmatter["description"], "Plan a trip");
    let resources = entry.resources.clone().unwrap();
    let icon_entry = resources
        .iter()
        .find(|r| r.uri.ends_with("/icon.png"))
        .unwrap();
    assert_eq!(icon_entry.digest, format!("sha256:{}", sha256(&icon)));
    let read = n
        .api
        .assistant_read_skill_uri(&me, &entry.uri)
        .await
        .unwrap();
    assert_eq!(read.mime_type, "text/markdown");
    assert!(entries
        .iter()
        .any(|e| e.uri == "skill://oikome/oikome-knowledge/SKILL.md"));

    // Any client can install it: a one-time link to a ZIP.
    let ticket = n
        .api
        .assistant_download_skill(
            &me,
            GetSkill {
                collection: None,
                name: "trip-planner".into(),
                file: None,
            },
        )
        .await
        .unwrap();
    assert_eq!((ticket.files, ticket.bytes > 7), (2, true));
    let secret = ticket
        .path
        .trim_start_matches(SKILL_DOWNLOAD_PATH)
        .split('/')
        .next()
        .unwrap();
    let (_, zip) = n.api.skill_zip(secret).await.unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    let mut bytes = Vec::new();
    archive
        .by_name("trip-planner/icon.png")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, icon);

    let detail = n
        .api
        .own_skill_detail(&OWNER, name("trip-planner"))
        .await
        .unwrap();
    assert_eq!(detail.skill.fetched_by, ["Codex"]);

    // Turned off, no agent gets it.
    n.api
        .set_skill_enabled(
            &OWNER,
            SetSkillEnabled {
                name: "trip-planner".into(),
                enabled: false,
            },
        )
        .await
        .unwrap();
    let listed = n
        .api
        .assistant_list_skills(&me, ListSkills { collection: None })
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    let gone = n
        .api
        .assistant_get_skill(
            &me,
            GetSkill {
                collection: None,
                name: "trip-planner".into(),
                file: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let gone = n
        .api
        .assistant_download_skill(
            &me,
            GetSkill {
                collection: None,
                name: "trip-planner".into(),
                file: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);

    // Activity: what the agent got, under its name.
    let mut lines = Vec::new();
    for _ in 0..300 {
        lines = n
            .api
            .list_access(&OWNER, ListAccess::default())
            .await
            .unwrap();
        if lines.iter().any(|l| l.method == "assistant_skill") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let line = lines
        .iter()
        .find(|l| l.method == "assistant_skill")
        .unwrap();
    assert!(line
        .detail
        .as_deref()
        .unwrap_or_default()
        .starts_with("trip-planner/"));
}
