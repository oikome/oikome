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

//! Reaching a node on another network (3.12), on one computer: every node
//! treats this computer's addresses as the internet, so its Flight endpoint
//! is never recorded and Flight goes over a peer-to-peer stream; only
//! contacts get in; and two nodes that can't be reached meet at a contact
//! that can, then connect directly. The routers themselves are simulated
//! in the Docker check (tests/e2e/docker_nat.sh).

use crate::common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{ints, Node};
use oikome_api::{AnalysisViewRef, BuildAnalysis, Caller, NewDevicePairing, ViewInPlace};
use oikome_device::{
    read_home_card, MobileDirectory, MobileSession, Pairing, PairingOffer, Route, SessionError,
};
use oikome_discovery::{Discovery, DiscoveryConfig, EndpointResponse};
use oikome_identity::NodeIdentity;
use oikome_network::{PeerClient, PeerRoute, Reach, ReachWanted};
use oikome_node::AccessQuery;
use oikome_server::{serve_with_peers, OikomeFlightService};
use tokio::net::TcpListener;

/// The peer-to-peer layer of a serving node, "outside" every other node,
/// answering Flight on peer streams too. `reached` says whether it is on
/// the internet (`Some(true)`) or behind a router that won't open a port.
async fn outside(node: &Node, reached: Option<bool>) -> Discovery {
    let (scheme, rest) = node.url().split_once("://").unwrap();
    let port = rest.rsplit_once(':').unwrap().1.parse().unwrap();
    let mut config = DiscoveryConfig::new(
        "/ip4/127.0.0.1/tcp/0".parse().unwrap(),
        EndpointResponse {
            scheme: scheme.to_string(),
            port,
        },
    );
    config.mdns = false;
    config.port_mapping = false;
    config.local_is_outside = true;
    config.reached_directly = reached;
    let discovery = Discovery::start(&node.identity, node.catalog.clone(), config)
        .await
        .unwrap();
    // Flight on the streams peers open; the TCP endpoint is unused.
    let streams = discovery.take_flight_streams();
    let service = OikomeFlightService::new(node.catalog.clone(), node.engines.clone())
        .unwrap()
        .with_access_log(node.access_log.clone())
        .with_device_api(node.api.clone());
    let tls = node.identity.tls_identity().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    tokio::spawn(async move {
        let _ = serve_with_peers(
            listener,
            streams,
            service,
            Some(&tls),
            std::future::pending(),
        )
        .await;
    });
    node.engines.set_dialer(discovery.dialer());
    discovery
}

/// `b` keeps where `a` is reached, from the record `a` signed (as an
/// invite carries it).
async fn learn(b: &Discovery, a: &Discovery, a_node: &Node) {
    let record = wait_for(|| a.network().address_record()).await;
    b.network()
        .learn_record(a_node.identity.did(), &record)
        .unwrap();
}

async fn wait_for<T>(mut what: impl FnMut() -> Option<T>) -> T {
    for _ in 0..400 {
        if let Some(found) = what() {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out");
}

fn befriend(a: &Node, b: &Node, name: &str) {
    a.catalog.add_contact(&b.did(), name).unwrap();
}

async fn seed(a: &Node) {
    for sql in [
        "CREATE SPACE blog",
        "CREATE TABLE blog.posts (id BIGINT NOT NULL, title VARCHAR)",
        "INSERT INTO blog.posts VALUES (1, 'Hello'), (2, 'World')",
    ] {
        a.sql(sql).await;
    }
}

/// `owner` shares blog with `reader`, who adds it without an address.
async fn share(owner: &Node, reader: &Node) -> String {
    owner
        .sql(&format!(
            "GRANT SELECT ON blog.posts TO \"{}\"",
            reader.did()
        ))
        .await;
    let (id, token) = owner
        .issue(&format!("ISSUE UCAN ON SPACE blog TO '{}'", reader.did()))
        .await;
    reader
        .sql(&format!(
            "CREATE SPACE pub WITH TOKEN = '{token}', REMOTE = 'blog'"
        ))
        .await;
    id
}

#[tokio::test]
async fn flight_reaches_a_contact_on_another_network_over_its_peer_connection() {
    let a = Node::new(91).serve().await;
    let b = Node::new(92).serve().await;
    seed(&a).await;
    befriend(&a, &b, "Bob");
    befriend(&b, &a, "Home");
    let da = outside(&a, Some(true)).await;
    let db = outside(&b, Some(false)).await;
    learn(&db, &da, &a).await;

    let id = share(&a, &b).await;
    assert_eq!(
        ints(&b.sql("SELECT count(*) FROM pub.posts").await, 0),
        vec![2]
    );
    // Never through an endpoint on a shared network: there is none.
    let peer = b.catalog.get_peer(&a.did()).unwrap();
    assert!(peer.endpoint.is_empty(), "{peer:?}");
    assert!(!peer.addrs.is_empty());

    // Revoking still cuts it off.
    a.sql(&format!("REVOKE UCAN '{id}'")).await;
    let err = b.sql_err("SELECT count(*) FROM pub.posts").await;
    assert!(
        err.to_lowercase().contains("revoked") || err.to_lowercase().contains("permission"),
        "{err}"
    );
}

#[tokio::test]
async fn only_contacts_get_in_from_outside() {
    let a = Node::new(93).serve().await;
    let c = Node::new(94).serve().await;
    seed(&a).await;
    // C holds a valid grant, but A doesn't know C as a contact.
    befriend(&c, &a, "Home");
    let da = outside(&a, Some(true)).await;
    let turned_away = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    da.on_turned_away(std::sync::Arc::new({
        let turned_away = turned_away.clone();
        move |_, _| {
            turned_away.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }));
    let dc = outside(&c, Some(false)).await;
    learn(&dc, &da, &a).await;
    share(&a, &c).await;
    let err = c.sql_err("SELECT count(*) FROM pub.posts").await;
    assert!(err.contains("cannot reach"), "{err}");
    // Activity hears of it.
    assert!(turned_away.load(std::sync::atomic::Ordering::Relaxed) > 0);

    // Added as a contact, C gets in.
    befriend(&a, &c, "Cleo");
    assert_eq!(
        ints(&c.sql("SELECT count(*) FROM pub.posts").await, 0),
        vec![2]
    );
}

/// Two nodes behind routers that won't open a port meet at a contact
/// both reach, then connect directly; the contact passes no data.
#[tokio::test]
async fn nodes_that_cant_be_reached_meet_at_a_contact_and_connect_directly() {
    let a = Node::new(95).serve().await;
    let b = Node::new(96).serve().await;
    let c = Node::new(97).serve().await;
    seed(&a).await;
    for (x, y, name) in [
        (&a, &b, "Bob"),
        (&b, &a, "Home"),
        (&a, &c, "Cleo"),
        (&c, &a, "Home"),
        (&b, &c, "Cleo"),
        (&c, &b, "Bob"),
    ] {
        befriend(x, y, name);
    }
    let da = outside(&a, Some(false)).await;
    let db = outside(&b, Some(false)).await;
    let dc = outside(&c, Some(true)).await;
    // Each knows where Cleo is; neither knows where the other is.
    learn(&da, &dc, &c).await;
    learn(&db, &dc, &c).await;
    dc.network().set_reach(ReachWanted {
        open: false,
        public: false,
        help_contacts: true,
    });
    wait_for(|| dc.network().status().helping.then_some(())).await;

    // A shares, so it wants to be reached: its router won't, Cleo keeps
    // a place for it.
    da.network().set_reach(ReachWanted {
        open: true,
        public: false,
        help_contacts: true,
    });
    let through = wait_for(|| match da.network().status().reach {
        Reach::ThroughContact(did) => Some(did),
        _ => None,
    })
    .await;
    assert_eq!(through.to_string(), c.did());

    share(&a, &b).await;
    assert!(b
        .catalog
        .get_peer(&a.did())
        .is_none_or(|p| p.addrs.is_empty()));
    assert_eq!(
        ints(&b.sql("SELECT count(*) FROM pub.posts").await, 0),
        vec![2]
    );
    // Cleo served nothing.
    let served = c
        .access_log
        .list(&oikome_node::AccessQuery {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert!(served.is_empty(), "{served:?}");
}

#[tokio::test]
async fn a_contact_that_doesnt_help_introduces_no_one() {
    let a = Node::new(98).serve().await;
    let b = Node::new(99).serve().await;
    let c = Node::new(100).serve().await;
    seed(&a).await;
    for (x, y, name) in [
        (&a, &b, "Bob"),
        (&b, &a, "Home"),
        (&a, &c, "Cleo"),
        (&c, &a, "Home"),
        (&b, &c, "Cleo"),
        (&c, &b, "Bob"),
    ] {
        befriend(x, y, name);
    }
    let da = outside(&a, Some(false)).await;
    let db = outside(&b, Some(false)).await;
    let dc = outside(&c, Some(true)).await;
    learn(&da, &dc, &c).await;
    learn(&db, &dc, &c).await;
    // Cleo turned helping off.
    dc.network().set_reach(ReachWanted {
        open: false,
        public: false,
        help_contacts: false,
    });
    da.network().set_reach(ReachWanted {
        open: true,
        public: false,
        help_contacts: true,
    });
    wait_for(|| (da.network().status().reach == Reach::RouterRefused).then_some(())).await;
    // Still no place a while later.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(da.network().status().reach, Reach::RouterRefused);

    share(&a, &b).await;
    let err = b.sql_err("SELECT count(*) FROM pub.posts").await;
    assert!(err.contains("cannot reach"), "{err}");
}

/// Two nodes connect over QUIC when that is all one knows of the other.
#[tokio::test]
async fn nodes_connect_directly_over_quic() {
    let a = Node::new(101).serve().await;
    let b = Node::new(102).serve().await;
    seed(&a).await;
    befriend(&a, &b, "Bob");
    befriend(&b, &a, "Home");
    let da = outside(&a, Some(true)).await;
    let db = outside(&b, Some(false)).await;
    let quic: Vec<String> = da
        .listen_addrs()
        .iter()
        .map(ToString::to_string)
        .filter(|addr| addr.ends_with("/quic-v1"))
        .collect();
    assert!(!quic.is_empty(), "{:?}", da.listen_addrs());
    // B knows A only by its QUIC address.
    b.catalog.record_peer_addrs(&a.did(), &quic, 1).unwrap();

    share(&a, &b).await;
    assert_eq!(
        ints(&b.sql("SELECT count(*) FROM pub.posts").await, 0),
        vec![2]
    );
    let connections = db.connections(a.identity.did()).await;
    assert!(!connections.is_empty());
    assert!(
        connections
            .iter()
            .all(|c| c.transport == "quic" && c.dialed),
        "{connections:?}"
    );
}

/// A phone's peer-to-peer layer here: on this computer, which counts as the
/// internet, behind a router that opens no port.
fn phone_config() -> DiscoveryConfig {
    let mut config = MobileSession::phone_config();
    config.listen = "/ip4/127.0.0.1/tcp/0".parse().unwrap();
    config.local_is_outside = true;
    config.reached_directly = Some(false);
    config
}

/// The owner shows a QR on `home`; the phone reads it and pairs over the
/// home's Flight endpoint, as on the home's Wi-Fi.
async fn pair_phone(
    home: &Node,
    home_network: &Discovery,
    phone: &Arc<NodeIdentity>,
    dir: &Path,
) -> (Pairing, Arc<MobileDirectory>) {
    let api = home.api.clone().with_network(home_network.network());
    let shown = api
        .create_device_pairing(&Caller::Owner, NewDevicePairing::default())
        .await
        .unwrap();
    let offer = PairingOffer::read(&shown.qr).unwrap();
    assert_eq!(offer.home(), home.identity.did());
    let directory = Arc::new(MobileDirectory::open(dir).unwrap());
    let pairing = MobileSession::pair(&offer, "Phone", phone.clone(), &directory)
        .await
        .unwrap();
    // One QR pairs one phone.
    let again = MobileSession::pair(&offer, "Phone", phone.clone(), &directory)
        .await
        .unwrap_err();
    assert_eq!(again.reason(), "pairing_used");
    (pairing, directory)
}

/// A chart on Home, read from a CSV file the owner views in place.
async fn publish_chart(node: &Node) -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    let root = source.path().join("household");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("spending.csv"),
        "date,category,amount\n2026-09-02,Groceries,30.50\n2026-09-14,Books,12.00\n2026-10-03,Groceries,20.00\n",
    )
    .unwrap();
    node.api
        .view_in_place(
            &Caller::Owner,
            ViewInPlace {
                place: None,
                path: root.to_string_lossy().into_owned(),
                name: Some("household".into()),
            },
        )
        .await
        .unwrap();
    node.api
        .build_analysis(
            &Caller::Owner,
            BuildAnalysis {
                space: "household".into(),
                tables: vec!["spending".into()],
            },
        )
        .await
        .unwrap();
    node.api
        .publish_home_chart(
            &Caller::Owner,
            AnalysisViewRef {
                space: "household".into(),
                table: "spending".into(),
                id: "default".into(),
            },
        )
        .await
        .unwrap();
    source
}

/// Away from home, with the home reached at the addresses its QR gave (a
/// port its router opened, or IPv6): the phone reads a Home chart card
/// over a direct peer-to-peer connection, never the Flight endpoint.
#[tokio::test]
async fn a_paired_phone_reads_a_home_card_over_libp2p() {
    let home = Node::new(103).serve().await;
    let _source = publish_chart(&home).await;
    let home_network = outside(&home, Some(true)).await;
    wait_for(|| home_network.network().address_record()).await;
    let phone = Arc::new(NodeIdentity::from_seed(&[104; 32]));
    let dir = tempfile::tempdir().unwrap();
    let (mut pairing, directory) = pair_phone(&home, &home_network, &phone, dir.path()).await;
    assert!(!pairing.record.is_empty());
    // The Flight endpoint is out of reach from where the phone is now.
    pairing.flight = String::new();
    let session = MobileSession::start(pairing, phone.clone(), directory, phone_config())
        .await
        .unwrap();

    let read = read_home_card(&session, Route::PeerToPeer).await.unwrap();
    assert!(read.card.starts_with("chart:"), "{read:?}");
    assert_eq!(read.space, "household");
    assert_eq!(read.matched, 3);
    assert!(read.groups > 0, "{read:?}");
    assert!(!read.path.is_empty());
    assert!(
        read.path.iter().all(|step| step.transport != "relay"),
        "{read:?}"
    );

    // Off the list, the same way, is refused.
    let refused = session
        .call(
            Route::PeerToPeer,
            "run_sql",
            serde_json::json!({"sql": "SELECT 1"}),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.reason(), "device_operation_not_allowed");
    // Home's Activity has the phone's reads.
    let entries = home
        .access_log
        .list(&AccessQuery {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    for method in ["device:node_info", "device:analysis_chart"] {
        assert!(
            entries
                .iter()
                .any(|e| e.method == method && e.caller.as_deref() == Some(phone.did().as_str())),
            "{method}: {entries:?}"
        );
    }
}

/// Both behind routers: the phone isn't a contact of home's contact, but
/// the introduction home signed for it lets that contact help them meet;
/// then they connect directly and the contact passes no data. The
/// introduction is the phone's own: another device can't use it.
#[tokio::test]
async fn a_contact_introduces_a_paired_phone_its_home_vouched_for() {
    let home = Node::new(105).serve().await;
    let contact = Node::new(106).serve().await;
    seed(&home).await;
    befriend(&home, &contact, "Introducer");
    befriend(&contact, &home, "Home");
    let home_network = outside(&home, Some(false)).await;
    let contact_network = outside(&contact, Some(true)).await;
    learn(&home_network, &contact_network, &contact).await;
    contact_network.network().set_reach(ReachWanted {
        open: false,
        public: false,
        help_contacts: true,
    });
    wait_for(|| contact_network.network().status().helping.then_some(())).await;
    home_network.network().set_reach(ReachWanted {
        open: true,
        public: false,
        help_contacts: true,
    });
    wait_for(|| {
        matches!(
            home_network.network().status().reach,
            Reach::ThroughContact(_)
        )
        .then_some(())
    })
    .await;

    let phone = Arc::new(NodeIdentity::from_seed(&[107; 32]));
    let dir = tempfile::tempdir().unwrap();
    let (mut pairing, directory) = pair_phone(&home, &home_network, &phone, dir.path()).await;
    let introductions = directory.introductions(oikome_identity::unix_now());
    assert_eq!(introductions.len(), 1);
    assert_eq!(introductions[0].did, contact.did());
    // Away from home, none of home's own addresses answer.
    pairing.flight = String::new();
    pairing.record = String::new();
    let session = MobileSession::start(pairing, phone.clone(), directory, phone_config())
        .await
        .unwrap();

    let answer = session
        .call(Route::PeerToPeer, "list_spaces", serde_json::json!({}))
        .await
        .unwrap();
    let spaces: serde_json::Value = serde_json::from_slice(&answer.body).unwrap();
    assert!(
        spaces
            .as_array()
            .unwrap()
            .iter()
            .any(|space| space["name"] == "blog"),
        "{spaces}"
    );
    let path = session.path().await;
    assert!(!path.is_empty());
    assert!(
        path.iter().all(|step| step.transport != "relay"),
        "{path:?}"
    );
    // The contact doesn't know the phone as a contact, kept nothing of it
    // and served it nothing, not even when asked straight.
    assert!(contact.catalog.get_contact(phone.did().as_str()).is_none());
    assert!(contact.catalog.get_peer(phone.did().as_str()).is_none());
    let at_contact = PeerClient::routed(
        PeerRoute {
            endpoint: None,
            dialer: Some(session.discovery().dialer()),
        },
        contact.identity.did().clone(),
        "not-a-grant".to_string(),
        phone.clone(),
    );
    assert!(at_contact
        .device("node_info", serde_json::json!({}))
        .await
        .is_err());
    let served = contact
        .access_log
        .list(&AccessQuery {
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    assert!(served.is_empty(), "{served:?}");

    // Another device with the phone's introductions gets nowhere.
    let thief = Arc::new(NodeIdentity::from_seed(&[108; 32]));
    let thief_dir = tempfile::tempdir().unwrap();
    let thief_directory = Arc::new(MobileDirectory::open(thief_dir.path()).unwrap());
    thief_directory.keep_introductions(introductions).unwrap();
    let stolen = MobileSession::start(
        Pairing {
            home: home.identity.did().clone(),
            home_name: String::new(),
            flight: String::new(),
            record: String::new(),
            ucan: "not-a-grant".to_string(),
        },
        thief.clone(),
        thief_directory,
        phone_config(),
    )
    .await
    .unwrap();
    let error = stolen
        .call(Route::PeerToPeer, "list_spaces", serde_json::json!({}))
        .await
        .unwrap_err();
    assert!(matches!(error, SessionError::Unreachable(_)), "{error}");
    assert!(stolen.introduce().await.is_err());
}
