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

//! Owner-device pairing, the read-only API, revocation and Activity.

use crate::common::Node;

use std::sync::Arc;

use base64::Engine;
use oikome_api::{
    AccessOutcome, AccessWho, Caller, DidRef, Empty, NewDevicePairing, PairDeviceRequest,
    PairedDevice,
};
use oikome_identity::NodeIdentity;
use oikome_network::{DeviceCallError, PeerClient};
use oikome_node::{AccessQuery, Outcome};

fn pairing_parts(qr: &str) -> (String, String) {
    let mut parts = qr.strip_prefix("oikdev1.").unwrap().split('.');
    let payload = parts.next().unwrap();
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    (
        value["pairingId"].as_str().unwrap().to_string(),
        value["secret"].as_str().unwrap().to_string(),
    )
}

async fn pair(
    node: &Node,
    phone: &Arc<NodeIdentity>,
    name: &str,
) -> (String, String, PairedDevice) {
    let pairing = node
        .api
        .create_device_pairing(&Caller::Owner, NewDevicePairing::default())
        .await
        .unwrap();
    let (id, secret) = pairing_parts(&pairing.qr);
    let request = PairDeviceRequest {
        pairing_id: id.clone(),
        secret: secret.clone(),
        device_did: phone.did().to_string(),
        name: name.to_string(),
        app_version: "0.1.0".to_string(),
        mobile_protocol: 1,
    };
    let client = PeerClient::new(
        node.url().to_string(),
        node.identity.did().clone(),
        secret.clone(),
        phone.clone(),
    );
    let bytes = client
        .pair_device(serde_json::to_value(request).unwrap())
        .await
        .unwrap();
    let paired: PairedDevice = serde_json::from_slice(&bytes).unwrap();
    (id, secret, paired)
}

fn device_client(node: &Node, phone: &Arc<NodeIdentity>, token: &str) -> PeerClient {
    PeerClient::new(
        node.url().to_string(),
        node.identity.did().clone(),
        token.to_string(),
        phone.clone(),
    )
}

fn remote_reason<T>(result: Result<T, DeviceCallError>) -> String {
    match result {
        Err(DeviceCallError::Remote(error)) => error.reason.unwrap_or(error.code),
        Err(DeviceCallError::Transport(error)) => panic!("transport error: {error}"),
        Ok(_) => panic!("expected the device call to be refused"),
    }
}

#[tokio::test]
async fn a_paired_phone_reads_but_cannot_call_owner_operations() {
    let node = Node::new(111).serve().await;
    node.sql("CREATE SPACE notes").await;
    node.sql("CREATE TABLE notes.memos (id BIGINT NOT NULL, body VARCHAR)")
        .await;
    node.sql("INSERT INTO notes.memos VALUES (1, 'hello'), (2, 'home')")
        .await;
    let phone = Arc::new(NodeIdentity::from_seed(&[112; 32]));
    let (_, secret, paired) = pair(&node, &phone, "Test iPhone").await;
    assert_eq!(paired.device.name, "Test iPhone");
    assert_eq!(paired.node_info.mobile_protocol, 1);
    assert!(paired.ucan.contains('.'));

    let client = device_client(&node, &phone, &paired.ucan);
    let info = client
        .device("node_info", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(info.reply.content_type, "application/json");
    let reads = client
        .device("count_reads_by_others", serde_json::json!({"days": 7}))
        .await
        .unwrap();
    let reads: serde_json::Value = serde_json::from_slice(&reads.body).unwrap();
    assert_eq!(reads["count"], 0);
    assert!(reads["sinceMs"].is_number());
    let tables = client
        .device("list_tables", serde_json::json!({"space":"notes"}))
        .await
        .unwrap();
    let tables: serde_json::Value = serde_json::from_slice(&tables.body).unwrap();
    assert_eq!(tables[0]["name"], "memos");
    let rows = client
        .device(
            "read_rows",
            serde_json::json!({"space":"notes","table":"memos","limit":2}),
        )
        .await
        .unwrap();
    let (_, batches) = oikome_protocol::decode_stream(rows.body).unwrap();
    assert_eq!(
        batches.iter().map(|batch| batch.num_rows()).sum::<usize>(),
        2
    );

    assert_eq!(
        remote_reason(
            client
                .device("run_sql", serde_json::json!({"sql":"SELECT 1"}))
                .await
        ),
        "device_operation_not_allowed"
    );
    assert_eq!(
        remote_reason(
            client
                .device("set_home_cards", serde_json::json!({"cards":[]}))
                .await
        ),
        "device_operation_not_allowed"
    );
    assert_eq!(
        remote_reason(
            client
                .pair_device(serde_json::json!({
                    "pairingId": "unused",
                    "secret": secret,
                    "deviceDid": phone.did().to_string(),
                    "name": "Another phone",
                    "appVersion": "0.1.0",
                    "mobileProtocol": 1
                }))
                .await
        ),
        "pairing_invalid"
    );

    node.api
        .remove_device(
            &Caller::Owner,
            DidRef {
                did: phone.did().to_string(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        remote_reason(client.device("node_info", serde_json::json!({})).await),
        "device_removed"
    );

    let mut found = false;
    for _ in 0..100 {
        let entries = node
            .access_log
            .list(&AccessQuery {
                limit: 100,
                ..Default::default()
            })
            .unwrap();
        found = entries.iter().any(|entry| {
            entry.caller.as_deref() == Some(phone.did().as_str())
                && entry.method == "device:list_tables"
                && entry.outcome == Outcome::Allowed
        }) && entries
            .iter()
            .any(|entry| entry.method == "device:run_sql" && entry.outcome == Outcome::Denied);
        if found {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        found,
        "the phone's allowed and refused calls were not both logged"
    );
}

#[tokio::test]
async fn pairing_secrets_work_once_and_expire() {
    let node = Node::new(113).serve().await;
    let phone = Arc::new(NodeIdentity::from_seed(&[114; 32]));
    let (id, secret, _) = pair(&node, &phone, "First phone").await;
    let reused = PeerClient::new(
        node.url().to_string(),
        node.identity.did().clone(),
        secret.clone(),
        phone.clone(),
    );
    assert_eq!(
        remote_reason(
            reused
                .pair_device(serde_json::json!({
                    "pairingId": id,
                    "secret": secret,
                    "deviceDid": phone.did().to_string(),
                    "name": "Second phone",
                    "appVersion": "0.1.0",
                    "mobileProtocol": 1
                }))
                .await
        ),
        "pairing_used"
    );

    let expired = node
        .api
        .create_device_pairing(&Caller::Owner, NewDevicePairing::default())
        .await
        .unwrap();
    let (id, secret) = pairing_parts(&expired.qr);
    node.api.expire_device_pairing(&id);
    let client = PeerClient::new(
        node.url().to_string(),
        node.identity.did().clone(),
        secret,
        phone,
    );
    assert_eq!(
        remote_reason(
            client
                .pair_device(serde_json::json!({
                    "pairingId": id,
                    "secret": pairing_parts(&expired.qr).1,
                    "deviceDid": NodeIdentity::from_seed(&[114; 32]).did().to_string(),
                    "name": "Late phone",
                    "appVersion": "0.1.0",
                    "mobileProtocol": 1
                }))
                .await
        ),
        "pairing_expired"
    );
}

#[tokio::test]
async fn a_phone_can_disconnect_only_itself() {
    let node = Node::new(115).serve().await;
    let phone = Arc::new(NodeIdentity::from_seed(&[116; 32]));
    let (_, _, paired) = pair(&node, &phone, "Personal phone").await;
    let client = device_client(&node, &phone, &paired.ucan);
    client
        .device("disconnect_device", serde_json::json!({}))
        .await
        .unwrap();
    assert_eq!(
        remote_reason(client.device("node_info", serde_json::json!({})).await),
        "device_removed"
    );
    assert!(node
        .api
        .list_devices(&Caller::Owner, Empty {})
        .await
        .unwrap()
        .is_empty());
}

/// Every operation the owner's pages call that is not on the device list,
/// and names that exist nowhere, are refused by name before anything runs.
#[tokio::test]
async fn every_operation_off_the_device_list_is_refused() {
    let node = Node::new(121).serve().await;
    node.sql("CREATE SPACE notes").await;
    let phone = Arc::new(NodeIdentity::from_seed(&[122; 32]));
    let (_, _, paired) = pair(&node, &phone, "Test iPhone").await;
    let client = device_client(&node, &phone, &paired.ucan);
    for operation in [
        "run_sql",
        "set_home_cards",
        "rename_node",
        "recovery_key",
        "confirm_recovery_key",
        "create_space",
        "drop_space",
        "import_files",
        "view_in_place",
        "add_source",
        "sync_source",
        "share_space",
        "revoke_share",
        "add_contact",
        "remove_contact",
        "create_invite",
        "set_reach",
        "save_analysis_view",
        "publish_home_chart",
        "pin_to_home",
        "unpin_from_home",
        "build_analysis",
        "install_plugin",
        "remove_plugin",
        "connect_assistant",
        "create_device_pairing",
        "device_pairing",
        "list_devices",
        "remove_device",
        "list_folders",
        "list_backups",
        "back_up_now",
        "knowledge_search",
        "analysis_summary",
        "open_with",
        "reveal_file",
        "not_an_operation",
        "",
    ] {
        assert_eq!(
            remote_reason(
                client
                    .device(operation, serde_json::json!({"space": "notes"}))
                    .await
            ),
            "device_operation_not_allowed",
            "{operation}"
        );
    }
    // Nothing was made or changed.
    let spaces = node
        .api
        .list_spaces(&Caller::Owner, Empty {})
        .await
        .unwrap();
    assert_eq!(
        spaces.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        vec!["notes"]
    );
    assert_eq!(
        node.api
            .list_devices(&Caller::Owner, Empty {})
            .await
            .unwrap()
            .len(),
        1
    );
}

/// Two phones racing with one QR: one is paired, the other told it was used.
#[tokio::test]
async fn a_pairing_is_redeemed_once_even_when_raced() {
    let node = Node::new(123).serve().await;
    let pairing = node
        .api
        .create_device_pairing(&Caller::Owner, NewDevicePairing::default())
        .await
        .unwrap();
    let (id, secret) = pairing_parts(&pairing.qr);
    let attempt = |seed: u8| {
        let phone = Arc::new(NodeIdentity::from_seed(&[seed; 32]));
        let client = PeerClient::new(
            node.url().to_string(),
            node.identity.did().clone(),
            secret.clone(),
            phone.clone(),
        );
        let request = serde_json::json!({
            "pairingId": id,
            "secret": secret,
            "deviceDid": phone.did().to_string(),
            "name": format!("Phone {seed}"),
            "appVersion": "0.1.0",
            "mobileProtocol": 1
        });
        async move { client.pair_device(request).await }
    };
    let (first, second) = tokio::join!(attempt(124), attempt(125));
    let outcomes = [first, second];
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    let refused = outcomes.into_iter().find(Result::is_err).unwrap();
    assert_eq!(remote_reason(refused), "pairing_used");
    assert_eq!(
        node.api
            .list_devices(&Caller::Owner, Empty {})
            .await
            .unwrap()
            .len(),
        1
    );
    // The QR the owner still sees says which phone it paired.
    let shown = node
        .api
        .device_pairing(&Caller::Owner, oikome_api::DevicePairingRef { id })
        .await
        .unwrap();
    assert!(shown.device.is_some());
}

/// A phone too old or too new for the node is told which one to update.
#[tokio::test]
async fn a_phone_with_another_device_protocol_is_told_what_to_update() {
    let node = Node::new(126).serve().await;
    let phone = Arc::new(NodeIdentity::from_seed(&[127; 32]));
    let pairing = node
        .api
        .create_device_pairing(&Caller::Owner, NewDevicePairing::default())
        .await
        .unwrap();
    let (id, secret) = pairing_parts(&pairing.qr);
    let client = PeerClient::new(
        node.url().to_string(),
        node.identity.did().clone(),
        secret.clone(),
        phone.clone(),
    );
    let refused = client
        .pair_device(serde_json::json!({
            "pairingId": id,
            "secret": secret,
            "deviceDid": phone.did().to_string(),
            "name": "Future phone",
            "appVersion": "9.0.0",
            "mobileProtocol": 2
        }))
        .await;
    let Err(DeviceCallError::Remote(failure)) = refused else {
        panic!("expected a refusal");
    };
    assert_eq!(failure.code, "conflict");
    assert_eq!(
        failure.reason.as_deref(),
        Some("mobile_protocol_incompatible")
    );
    assert_eq!(failure.params.get("supportedProtocols").unwrap(), "1");
    // The QR was not used up by the refusal.
    assert!(node
        .api
        .device_pairing(&Caller::Owner, oikome_api::DevicePairingRef { id })
        .await
        .unwrap()
        .device
        .is_none());
}

/// Activity names the phone, also once it is removed, and its refused
/// requests stay apart from its reads, which share a line a minute.
#[tokio::test]
async fn activity_shows_each_request_of_a_phone_by_its_name() {
    let node = Node::new(128).serve().await;
    node.sql("CREATE SPACE notes").await;
    let phone = Arc::new(NodeIdentity::from_seed(&[129; 32]));
    let (_, _, paired) = pair(&node, &phone, "Kitchen iPhone").await;
    let client = device_client(&node, &phone, &paired.ucan);
    for _ in 0..2 {
        client
            .device("list_tables", serde_json::json!({"space": "notes"}))
            .await
            .unwrap();
    }
    assert_eq!(
        remote_reason(
            client
                .device("run_sql", serde_json::json!({"sql": "DROP SPACE notes"}))
                .await
        ),
        "device_operation_not_allowed"
    );
    node.api
        .remove_device(
            &Caller::Owner,
            DidRef {
                did: phone.did().to_string(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        remote_reason(
            client
                .device("list_tables", serde_json::json!({"space": "notes"}))
                .await
        ),
        "device_removed"
    );

    let mut items = Vec::new();
    for _ in 0..100 {
        items = node
            .api
            .list_access(
                &Caller::Owner,
                oikome_api::ListAccess {
                    did: Some(phone.did().to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        if items.len() >= 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let find = |method: &str, outcome: AccessOutcome| {
        items
            .iter()
            .find(|item| item.method == method && item.outcome == outcome)
            .unwrap_or_else(|| panic!("{method} {outcome:?} in {items:?}"))
    };
    let read = find("device:list_tables", AccessOutcome::Allowed);
    assert_eq!(read.who, AccessWho::Device);
    assert_eq!(read.name.as_deref(), Some("Kitchen iPhone"));
    assert_eq!(read.spaces, vec!["notes".to_string()]);
    assert_eq!(read.count, 2);
    let refused = find("device:run_sql", AccessOutcome::Denied);
    assert_eq!(refused.who, AccessWho::Device);
    assert_eq!(refused.name.as_deref(), Some("Kitchen iPhone"));
    let removed = find("device:list_tables", AccessOutcome::Denied);
    assert_eq!(removed.name.as_deref(), Some("Kitchen iPhone"));
    let paired = find("do_action:oikome.pair_device", AccessOutcome::Allowed);
    assert_eq!(paired.who, AccessWho::Device);
    assert_eq!(paired.name.as_deref(), Some("Kitchen iPhone"));
}

#[tokio::test]
async fn file_export_streams_only_indexed_files_in_ranges() {
    let node = Node::new(120).serve().await;
    let folder = std::path::PathBuf::from(node.catalog.root_path()).join("shared");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("note.md"), b"hello home").unwrap();
    node.api
        .view_in_place(
            &Caller::Owner,
            oikome_api::ViewInPlace {
                place: None,
                path: folder.to_string_lossy().into_owned(),
                name: Some("docs".to_string()),
            },
        )
        .await
        .unwrap();
    let phone = Arc::new(NodeIdentity::from_seed(&[121; 32]));
    let (_, _, paired) = pair(&node, &phone, "Sharing phone").await;
    let client = device_client(&node, &phone, &paired.ucan);

    let first = client
        .device(
            "file_export",
            serde_json::json!({"space":"docs","path":"note.md","range":[0,4]}),
        )
        .await
        .unwrap();
    assert_eq!(first.body, b"hello");
    assert_eq!(first.reply.start, Some(0));
    assert_eq!(first.reply.total, Some(10));
    assert_eq!(first.reply.content_type, "application/octet-stream");
    let second = client
        .device(
            "file_export",
            serde_json::json!({"space":"docs","path":"note.md","range":[5,20]}),
        )
        .await
        .unwrap();
    assert_eq!(second.body, b" home");
    assert_eq!(second.reply.start, Some(5));

    let traversal = client
        .device(
            "file_export",
            serde_json::json!({"space":"docs","path":"../secret"}),
        )
        .await;
    assert!(matches!(traversal, Err(DeviceCallError::Remote(_))));
}
