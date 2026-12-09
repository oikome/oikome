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
    AcceptInvite, Caller, ContactInput, Invite, InviteCode, InviteKind, ListInvites, ListShares,
    NewShare, SetLending, ShareSpace,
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
