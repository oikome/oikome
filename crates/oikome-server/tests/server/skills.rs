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

//! Skills between contacts (Agents › Skills): a contact sees only the
//! skills shown to them, gets one from the owner's computer when its
//! download address doesn't give it, keeps it turned off until turned on,
//! and the owner sees who has which version. A stranger sees nothing.

use crate::common::Node;

use oikome_api::{
    Caller, ContactInput, ContactSkillRef, ContactSkillState, ContactSkillsQuery, GetContactSkill,
    GroupMembers, NewGroup, NewSkill, RemoveGroupMember, SaveSkillMd, SetSkillDownload, ShareSkill,
    SkillAudience, SkillCheck, SkillDownloadState, SkillName, SkillVia,
};
use oikome_network::protocol::{METHOD_GET_SKILL, METHOD_LIST_SKILLS};
use oikome_node::{AccessQuery, Outcome};

const OWNER: Caller = Caller::Owner;

async fn add_contact(node: &Node, other: &Node, name: &str) {
    node.api
        .add_contact(
            &OWNER,
            ContactInput {
                did: other.did(),
                name: name.to_string(),
            },
        )
        .await
        .unwrap();
    node.catalog.record_peer(&other.did(), other.url()).unwrap();
}

async fn skill(node: &Node, name: &str, description: &str) {
    node.api
        .create_skill(
            &OWNER,
            NewSkill {
                name: name.into(),
                description: description.into(),
                download_url: None,
            },
        )
        .await
        .unwrap();
}

async fn share(node: &Node, name: &str, audience: SkillAudience) {
    node.api
        .share_skill(
            &OWNER,
            ShareSkill {
                name: name.into(),
                audience,
            },
        )
        .await
        .unwrap();
}

/// What `node`'s contacts show it now, by contact name and skill name.
async fn shown(node: &Node) -> Vec<(String, String, ContactSkillState)> {
    node.api
        .contact_skills(&OWNER, ContactSkillsQuery { refresh: true })
        .await
        .unwrap()
        .contacts
        .into_iter()
        .flat_map(|c| {
            c.skills
                .into_iter()
                .map(move |s| (c.name.clone(), s.name, s.state))
        })
        .collect()
}

#[tokio::test]
async fn contacts_get_the_skills_shown_to_them() {
    let maya = Node::new(71).serve().await;
    let bob = Node::new(72).serve().await;
    add_contact(&maya, &bob, "Bob").await;
    add_contact(&bob, &maya, "Maya").await;
    skill(&maya, "packing-list", "Make a packing list for a trip").await;
    skill(&maya, "pr-writer", "Write a pull request description").await;
    skill(&maya, "secret-notes", "Only for Maya").await;
    share(&maya, "packing-list", SkillAudience::AllContacts).await;
    let travel = maya
        .api
        .create_group(
            &OWNER,
            NewGroup {
                name: "Travel friends".into(),
                members: None,
            },
        )
        .await
        .unwrap();
    share(
        &maya,
        "pr-writer",
        SkillAudience::Chosen {
            contacts: Vec::new(),
            groups: vec![travel.id.clone()],
        },
    )
    .await;

    // A group counts with its members as they are when Bob's node asks.
    assert_eq!(
        shown(&bob).await,
        [(
            "Maya".into(),
            "packing-list".into(),
            ContactSkillState::Available
        )]
    );
    maya.api
        .add_group_members(
            &OWNER,
            GroupMembers {
                id: travel.id.clone(),
                members: vec![bob.did()],
                share: None,
            },
        )
        .await
        .unwrap();
    let names: Vec<String> = shown(&bob).await.into_iter().map(|s| s.1).collect();
    assert_eq!(names, ["packing-list", "pr-writer"]);

    // An address that gives nothing: the skill comes from Maya's computer.
    maya.api
        .set_skill_download(
            &OWNER,
            SetSkillDownload {
                name: "packing-list".into(),
                url: Some("https://skills.invalid/packing-list.zip".into()),
            },
        )
        .await
        .unwrap();
    let own = maya
        .api
        .own_skill_detail(
            &OWNER,
            SkillName {
                name: "packing-list".into(),
            },
        )
        .await
        .unwrap();
    let check = own.skill.download_check.clone().unwrap();
    assert_eq!(check.state, SkillDownloadState::Failed);
    shown(&bob).await;
    let preview = bob
        .api
        .preview_contact_skill(
            &OWNER,
            ContactSkillRef {
                did: maya.did(),
                name: "packing-list".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (preview.via, preview.check, preview.online),
        (SkillVia::Computer, SkillCheck::Matches, true)
    );
    assert_eq!(preview.files.len(), 1);
    let got = bob
        .api
        .get_contact_skill(
            &OWNER,
            GetContactSkill {
                did: maya.did(),
                name: "packing-list".into(),
                anyway: false,
            },
        )
        .await
        .unwrap();
    assert!(
        !got.enabled,
        "a skill got is off for agents until turned on"
    );
    assert_eq!(got.audience, SkillAudience::OnlyYou);
    assert_eq!(got.origin.as_ref().unwrap().from.name, "Maya");
    assert_eq!(got.sha256, own.skill.sha256);
    let edit = bob
        .api
        .save_skill_md(
            &OWNER,
            SaveSkillMd {
                name: "packing-list".into(),
                text: "changed".into(),
                base: got.sha256.clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(edit.reason.as_deref(), Some("skill_not_yours"));

    // Maya changes it: Bob sees a new version and Maya that his is older.
    let text = own.skill_md.unwrap();
    maya.api
        .save_skill_md(
            &OWNER,
            SaveSkillMd {
                name: "packing-list".into(),
                text: format!("{text}\nPack light.\n"),
                base: own.skill.sha256.clone(),
            },
        )
        .await
        .unwrap();
    let states = shown(&bob).await;
    assert!(states.contains(&(
        "Maya".into(),
        "packing-list".into(),
        ContactSkillState::Update
    )));
    let mine = maya
        .api
        .own_skill_detail(
            &OWNER,
            SkillName {
                name: "packing-list".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!((mine.skill.got_by, mine.skill.got_by_older), (1, 1));
    let updated = bob
        .api
        .get_contact_skill(
            &OWNER,
            GetContactSkill {
                did: maya.did(),
                name: "packing-list".into(),
                anyway: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.sha256, mine.skill.sha256);
    let states = shown(&bob).await;
    assert!(states.contains(&("Maya".into(), "packing-list".into(), ContactSkillState::Got)));
    let mine = maya
        .api
        .own_skill_detail(
            &OWNER,
            SkillName {
                name: "packing-list".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!((mine.skill.got_by, mine.skill.got_by_older), (1, 0));

    // Out of the group, Bob no longer sees pr-writer; a skill never shown
    // can't be got by name.
    maya.api
        .remove_group_member(
            &OWNER,
            RemoveGroupMember {
                id: travel.id,
                did: bob.did(),
                stop: None,
            },
        )
        .await
        .unwrap();
    let names: Vec<String> = shown(&bob).await.into_iter().map(|s| s.1).collect();
    assert_eq!(names, ["packing-list"]);
    let hidden = bob
        .api
        .get_contact_skill(
            &OWNER,
            GetContactSkill {
                did: maya.did(),
                name: "secret-notes".into(),
                anyway: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(hidden.reason.as_deref(), Some("skill_not_shown"));

    // Maya's Activity has Bob's node's calls.
    let log = maya
        .access_log
        .list(&AccessQuery {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert!(log
        .iter()
        .any(|r| r.method == METHOD_LIST_SKILLS && r.outcome == Outcome::Allowed));
    assert!(log
        .iter()
        .any(|r| r.method == METHOD_GET_SKILL && r.detail.as_deref() == Some("packing-list")));
}

#[tokio::test]
async fn a_stranger_sees_no_skills() {
    let maya = Node::new(73).serve().await;
    let eve = Node::new(74).serve().await;
    skill(&maya, "packing-list", "Make a packing list for a trip").await;
    share(&maya, "packing-list", SkillAudience::AllContacts).await;
    // Eve knows Maya; Maya doesn't know Eve.
    add_contact(&eve, &maya, "Maya").await;
    let found = eve
        .api
        .contact_skills(&OWNER, ContactSkillsQuery { refresh: true })
        .await
        .unwrap();
    assert!(found.contacts.is_empty(), "{found:?}");
    let refused = eve
        .api
        .get_contact_skill(
            &OWNER,
            GetContactSkill {
                did: maya.did(),
                name: "packing-list".into(),
                anyway: false,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some("skill_not_shown"));
    let log = maya
        .access_log
        .list(&AccessQuery {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert!(log
        .iter()
        .any(|r| r.method == METHOD_LIST_SKILLS && r.outcome == Outcome::Denied));
}
