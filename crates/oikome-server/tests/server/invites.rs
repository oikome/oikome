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

//! Invites handed from one data center to another (#37): a contact's is
//! kept waiting as a pasted one is; anyone else's, or one its sender did not
//! make, is turned away and never listed.

use crate::common::{ints, Node};

use std::time::Duration;

use oikome_api::{
    AcceptInvite, Caller, ContactInput, DeleteGroup, GroupMemberState, GroupMembers, GroupShare,
    Invite, InviteCode, InviteKind, ListInvites, ListShares, NewGroup, NewShare, RemoveGroupMember,
    SetLending, Share, ShareSpace, ShareStatus, ShareWithGroup,
};
use oikome_network::protocol::METHOD_DELIVER_INVITE;
use oikome_network::PeerClient;
use oikome_node::{AccessQuery, AccessRecord, Outcome};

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
}

async fn share_blog(alice: &Node, bob: &Node) -> NewShare {
    alice
        .api
        .share_space(
            &OWNER,
            ShareSpace {
                space: "blog".into(),
                did: bob.did(),
                allow_copy: None,
                expires_in_days: Some(30),
                reach: None,
            },
        )
        .await
        .unwrap()
}

/// Alice has a blog and Bob as a contact, and knows where he is served.
async fn alice_and_bob(alice_seed: u8, bob_seed: u8) -> (Node, Node) {
    let alice = Node::new(alice_seed).serve().await;
    let bob = Node::new(bob_seed).serve().await;
    for sql in [
        "CREATE SPACE blog",
        "CREATE TABLE blog.posts (id BIGINT NOT NULL, title VARCHAR)",
        "INSERT INTO blog.posts VALUES (1, 'Hello'), (2, 'World')",
    ] {
        alice.sql(sql).await;
    }
    add_contact(&alice, &bob, "Bob").await;
    alice.catalog.record_peer(&bob.did(), bob.url()).unwrap();
    (alice, bob)
}

/// Every invite waiting at `node`.
async fn invites(node: &Node) -> Vec<Invite> {
    node.api
        .list_invites(&OWNER, ListInvites::default())
        .await
        .unwrap()
        .invites
}

/// `count` invites kept at `node` already, none of them usable.
fn kept_already(node: &Node, count: usize) {
    let all: Vec<serde_json::Value> = (0..count)
        .map(|i| {
            serde_json::json!({
                "id": format!("kept-{i}"),
                "token": format!("x.{i}.y"),
                "peer": null,
                "from": "",
                "received_at_ms": i,
            })
        })
        .collect();
    let path = node
        .catalog
        .oikome_dir()
        .join("identity")
        .join("invites.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(&all).unwrap()).unwrap();
}

/// The newest delivery Bob's node recorded.
async fn delivery(node: &Node) -> AccessRecord {
    for _ in 0..200 {
        let found = node
            .access_log
            .list(&AccessQuery {
                limit: 50,
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .find(|r| r.method == METHOD_DELIVER_INVITE);
        if let Some(found) = found {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no delivery was recorded");
}

#[tokio::test]
async fn a_contacts_invite_arrives_and_waits_until_first_used() {
    let (alice, bob) = alice_and_bob(51, 52).await;
    add_contact(&bob, &alice, "Alice").await;

    let made = share_blog(&alice, &bob).await;
    assert!(made.delivered);
    let invites = invites(&bob).await;
    assert_eq!(invites.len(), 1);
    let invite = &invites[0];
    assert_eq!(invite.kind, InviteKind::Collection);
    assert_eq!(invite.from_did, alice.did());
    assert_eq!(invite.from_name, "Alice");
    assert_eq!(invite.space, "blog");
    let record = delivery(&bob).await;
    assert_eq!(record.outcome, Outcome::Allowed);
    assert_eq!(record.caller.as_deref(), Some(alice.did().as_str()));

    // Alice sees Bob hasn't accepted it yet.
    let shares = || async {
        alice
            .api
            .list_shares(&OWNER, ListShares::default())
            .await
            .unwrap()
    };
    let share = shares()
        .await
        .into_iter()
        .find(|s| s.id == made.id)
        .unwrap();
    assert!(share.waiting);

    // Delivered again (Alice shares again), it is still one invite.
    let again = share_blog(&alice, &bob).await;
    assert!(again.delivered);
    let invites = self::invites(&bob).await;
    assert_eq!(invites.len(), 1);

    // Bob accepts and reads it: Alice's side stops waiting.
    let added = bob
        .api
        .accept_invite(
            &OWNER,
            AcceptInvite {
                id: invites[0].id.clone(),
                name: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        ints(
            &bob.sql(&format!("SELECT id FROM {}.posts ORDER BY id", added.name))
                .await,
            0
        ),
        vec![1, 2]
    );
    for _ in 0..200 {
        let share = shares()
            .await
            .into_iter()
            .find(|s| s.id == again.id)
            .unwrap();
        if !share.waiting {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the share still waits after Bob used it");
}

#[tokio::test]
async fn an_invite_from_someone_not_a_contact_is_turned_away() {
    // Bob hasn't added Alice: she gets the code to send.
    let (alice, bob) = alice_and_bob(53, 54).await;
    let made = share_blog(&alice, &bob).await;
    assert!(!made.delivered && !made.full);
    assert!(made.invite.starts_with("oik1-"));
    assert!(invites(&bob).await.is_empty());
    let record = delivery(&bob).await;
    assert_eq!(record.outcome, Outcome::Denied);
    assert_eq!(record.caller.as_deref(), Some(alice.did().as_str()));
    assert!(
        record.reason.as_deref().unwrap_or("").contains("contact"),
        "{record:?}"
    );
}

#[tokio::test]
async fn only_the_sender_delivers_an_invite_it_made() {
    let (alice, bob) = alice_and_bob(55, 56).await;
    let carol = Node::new(57);
    add_contact(&bob, &alice, "Alice").await;
    add_contact(&bob, &carol, "Carol").await;
    // Bob is not reached: Alice holds a code made for him.
    alice
        .catalog
        .record_peer(&bob.did(), "https://127.0.0.1:9")
        .unwrap();
    let made = share_blog(&alice, &bob).await;
    assert!(!made.delivered);

    // Carol, a contact of Bob's too, hands him Alice's invite as hers.
    let as_carol = PeerClient::new(
        bob.url().to_string(),
        bob.identity.did().clone(),
        made.token.clone(),
        carol.identity.clone(),
    );
    assert!(as_carol.deliver_invite(&made.invite).await.is_err());
    let record = delivery(&bob).await;
    assert_eq!(record.outcome, Outcome::Denied);
    assert_eq!(record.caller.as_deref(), Some(carol.did().as_str()));
    assert!(
        record.reason.as_deref().unwrap_or("").contains("made it"),
        "{record:?}"
    );

    // Alice can't sign the call with one token and hand over another.
    let other = alice
        .issue(&format!(
            "ISSUE UCAN ON SPACE blog TO '{}' EXPIRES IN '1h'",
            bob.did()
        ))
        .await
        .1;
    let as_alice = PeerClient::new(
        bob.url().to_string(),
        bob.identity.did().clone(),
        other,
        alice.identity.clone(),
    );
    assert!(as_alice.deliver_invite(&made.invite).await.is_err());
    assert!(invites(&bob).await.is_empty());

    // Signed over its own token, Alice's own invite is taken.
    let as_alice = PeerClient::new(
        bob.url().to_string(),
        bob.identity.did().clone(),
        made.token.clone(),
        alice.identity.clone(),
    );
    as_alice.deliver_invite(&made.invite).await.unwrap();
    assert_eq!(invites(&bob).await.len(), 1);
}

#[tokio::test]
async fn a_contact_with_too_many_invites_waiting_is_told_apart() {
    let (alice, bob) = alice_and_bob(60, 61).await;
    add_contact(&bob, &alice, "Alice").await;
    kept_already(&bob, 999);
    // Bob's node is reached but keeps no more: Alice gets the code, and
    // knows why.
    let made = share_blog(&alice, &bob).await;
    assert!(!made.delivered);
    assert!(made.full);
    let record = delivery(&bob).await;
    assert_eq!(record.caller.as_deref(), Some(alice.did().as_str()));
    assert!(
        record.reason.as_deref().unwrap_or("").contains("too many"),
        "{record:?}"
    );

    // Once he clears some, the code she holds is taken.
    kept_already(&bob, 998);
    bob.api
        .add_invite(
            &OWNER,
            InviteCode {
                invite: made.invite,
            },
        )
        .await
        .unwrap();
    assert_eq!(invites(&bob).await.len(), 1);
}

#[tokio::test]
async fn lending_hands_each_contact_its_invite() {
    let (alice, bob) = alice_and_bob(58, 59).await;
    add_contact(&bob, &alice, "Alice").await;
    let saved = alice
        .api
        .set_lending(
            &OWNER,
            SetLending {
                on: true,
                people: vec![bob.did()],
                concurrent: 2,
                per_hour: 20,
                reach: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.invites.len(), 1);
    assert!(saved.invites[0].delivered);
    let invites = invites(&bob).await;
    assert_eq!(invites.len(), 1);
    assert_eq!(invites[0].kind, InviteKind::Compute);
    assert_eq!(invites[0].from_name, "Alice");
}

/// A group share once none of its invites is still on its way.
async fn settled(node: &Node, id: &str) -> GroupShare {
    for _ in 0..300 {
        let share = node
            .api
            .list_group_shares(&OWNER, ListShares::default())
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .expect("the group share is listed");
        if share
            .members
            .iter()
            .all(|m| m.state != GroupMemberState::Sending)
        {
            return share;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("a group's invites were still on their way");
}

fn state(share: &GroupShare, did: &str) -> Option<GroupMemberState> {
    share.members.iter().find(|m| m.did == did).map(|m| m.state)
}

/// Every share Alice made with `did`.
async fn shares_with(node: &Node, did: &str) -> Vec<Share> {
    node.api
        .list_shares(&OWNER, ListShares::default())
        .await
        .unwrap()
        .into_iter()
        .filter(|s| s.did == did)
        .collect()
}

async fn share_with(node: &Node, group: &str) -> GroupShare {
    node.api
        .share_with_group(
            &OWNER,
            ShareWithGroup {
                space: "blog".into(),
                group: group.to_string(),
                allow_copy: None,
                expires_in_days: Some(30),
                reach: None,
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_group_share_reaches_each_member_once_and_follows_the_owners_answers() {
    // Bob and Dave are online; Carol, a contact too, can't be reached.
    let (alice, bob) = alice_and_bob(131, 132).await;
    let dave = Node::new(133).serve().await;
    let carol = Node::new(134);
    add_contact(&alice, &dave, "Dave").await;
    alice.catalog.record_peer(&dave.did(), dave.url()).unwrap();
    add_contact(&alice, &carol, "Carol").await;
    add_contact(&bob, &alice, "Alice").await;
    add_contact(&dave, &alice, "Alice").await;
    let family = alice
        .api
        .create_group(
            &OWNER,
            NewGroup {
                name: "Family".into(),
                members: Some(vec![bob.did(), carol.did()]),
            },
        )
        .await
        .unwrap();

    // Each member gets a share of their own; Carol's invite doesn't arrive,
    // so hers is taken back at once and not sent again.
    let made = share_with(&alice, &family.id).await;
    assert_eq!(made.members.len(), 2);
    let sent = settled(&alice, &made.id).await;
    assert_eq!(state(&sent, &bob.did()), Some(GroupMemberState::Waiting));
    assert_eq!(
        state(&sent, &carol.did()),
        Some(GroupMemberState::NotDelivered)
    );
    assert_eq!(sent.status, ShareStatus::Active);
    assert!(alice.catalog.has_space_grant(&bob.did(), "blog"));
    assert!(!alice.catalog.has_space_grant(&carol.did(), "blog"));
    assert_eq!(invites(&bob).await.len(), 1);
    let bobs = shares_with(&alice, &bob.did()).await;
    assert_eq!(bobs.len(), 1);
    assert_eq!(bobs[0].group_share.as_deref(), Some(made.id.as_str()));
    assert_eq!(
        shares_with(&alice, &carol.did()).await[0].status,
        ShareStatus::Revoked
    );

    // Dave joins and the owner shares with him too: once, ending with the rest.
    let joined = GroupMembers {
        id: family.id.clone(),
        members: vec![dave.did()],
        share: Some(true),
    };
    alice
        .api
        .add_group_members(&OWNER, joined.clone())
        .await
        .unwrap();
    let sent = settled(&alice, &made.id).await;
    assert_eq!(state(&sent, &dave.did()), Some(GroupMemberState::Waiting));
    assert_eq!(invites(&dave).await.len(), 1);
    let daves = shares_with(&alice, &dave.did()).await;
    assert_eq!(daves.len(), 1);
    assert!(daves[0].expires_at.abs_diff(made.expires_at) <= 1);
    // Added again, he gets nothing more.
    alice.api.add_group_members(&OWNER, joined).await.unwrap();
    assert_eq!(shares_with(&alice, &dave.did()).await.len(), 1);

    // Bob leaves, keeping what he has as his own share.
    let changed = alice
        .api
        .remove_group_member(
            &OWNER,
            RemoveGroupMember {
                id: family.id.clone(),
                did: bob.did(),
                stop: Some(false),
            },
        )
        .await
        .unwrap();
    assert_eq!(changed.stopped_shares, 0);
    assert!(!changed.group.members.contains(&bob.did()));
    let bobs = shares_with(&alice, &bob.did()).await;
    assert_eq!(bobs[0].status, ShareStatus::Active);
    assert_eq!(bobs[0].group_share, None);
    assert_eq!(state(&settled(&alice, &made.id).await, &bob.did()), None);

    // Dave leaves, his share stopped; it stays listed with the group.
    let changed = alice
        .api
        .remove_group_member(
            &OWNER,
            RemoveGroupMember {
                id: family.id.clone(),
                did: dave.did(),
                stop: Some(true),
            },
        )
        .await
        .unwrap();
    assert_eq!(changed.stopped_shares, 1);
    assert!(!alice.catalog.has_space_grant(&dave.did(), "blog"));
    let sent = settled(&alice, &made.id).await;
    assert_eq!(state(&sent, &dave.did()), Some(GroupMemberState::Stopped));
    // No one has it any more.
    assert_eq!(sent.status, ShareStatus::Revoked);

    // Both back, without its shares; shared with again, then the group is
    // deleted and its shares stopped. Bob keeps his own share, and with it
    // the grant.
    alice
        .api
        .add_group_members(
            &OWNER,
            GroupMembers {
                id: family.id.clone(),
                members: vec![bob.did(), dave.did()],
                share: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(shares_with(&alice, &dave.did()).await.len(), 1);
    let again = share_with(&alice, &family.id).await;
    settled(&alice, &again.id).await;
    let deleted = alice
        .api
        .delete_group(
            &OWNER,
            DeleteGroup {
                id: family.id.clone(),
                stop: Some(true),
            },
        )
        .await
        .unwrap();
    assert_eq!(deleted.stopped_shares, 2);
    assert!(alice.catalog.has_space_grant(&bob.did(), "blog"));
    assert!(!alice.catalog.has_space_grant(&dave.did(), "blog"));
    let listed = settled(&alice, &again.id).await;
    assert_eq!(listed.group_name, "Family");
    assert_eq!(listed.status, ShareStatus::Revoked);

    // A group deleted keeping its shares: each member's becomes their own.
    let friends = alice
        .api
        .create_group(
            &OWNER,
            NewGroup {
                name: "Friends".into(),
                members: Some(vec![dave.did()]),
            },
        )
        .await
        .unwrap();
    let theirs = share_with(&alice, &friends.id).await;
    settled(&alice, &theirs.id).await;
    alice
        .api
        .delete_group(
            &OWNER,
            DeleteGroup {
                id: friends.id.clone(),
                stop: None,
            },
        )
        .await
        .unwrap();
    let kept: Vec<Share> = shares_with(&alice, &dave.did())
        .await
        .into_iter()
        .filter(|s| s.status == ShareStatus::Active)
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].group_share, None);
    let left = alice
        .api
        .list_group_shares(&OWNER, ListShares::default())
        .await
        .unwrap();
    assert!(left.iter().all(|s| s.id != theirs.id));
}
