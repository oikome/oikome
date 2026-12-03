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

//! Only contacts get in from outside (3.12). A connection from this node's
//! own network is let in as before (nodes find each other there); one from
//! the internet, or through another node, only from a contact's key (or a
//! paired device's, on its home). And a node helps only its own contacts
//! meet, a few kilobytes at a time.
//!
//! A node that helps also lets a stranger in from outside, on probation:
//! the only thing it may do is prove, with a credential its home signed,
//! that it is a contact's device ([`crate::introduce`]). It opens no Flight
//! stream here and keeps no place; an introduced device may then meet its
//! home here, and a stranger that proves nothing is sent away.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};
use std::time::Instant;

use libp2p::core::transport::PortUse;
use libp2p::core::Endpoint;
use libp2p::swarm::{
    dummy, ConnectionDenied, ConnectionId, FromSwarm, NetworkBehaviour, THandler, THandlerInEvent,
    THandlerOutEvent, ToSwarm,
};
use libp2p::{relay, Multiaddr, PeerId};
use oikome_identity::Did;
use oikome_protocol::IntroductionRequest;

use crate::addr::Classifier;
use crate::directory::PeerDirectory;
use crate::record::peer_id_of;

/// Contacts other processes of the node added (`oikome sql`) are read
/// from disk this often.
const REFRESH_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Told of each connection turned away from outside (for Activity).
pub type TurnedAway = Arc<dyn Fn(&PeerId, &Multiaddr) + Send + Sync>;

/// How long a stranger let in on probation has to prove an introduction.
pub const PROBATION: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether a connection is let in, and for what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// From this network, a contact, a paired device, or anyone to a public share.
    Full,
    /// A stranger from outside, to prove an introduction and nothing else.
    Probation,
    Refused,
}

/// What the gate and the meeting point check against, shared with the
/// discovery task that keeps it current.
pub struct Shared {
    contacts: RwLock<HashSet<PeerId>>,
    devices: RwLock<HashSet<PeerId>>,
    /// Devices introduced here by their home, until when (Unix seconds).
    introduced: RwLock<HashMap<PeerId, u64>>,
    /// Strangers let in on probation: since when, and from where.
    probation: RwLock<HashMap<PeerId, (Instant, Multiaddr)>>,
    turned_away: RwLock<Option<TurnedAway>>,
    /// Contacts may meet here now.
    helping: AtomicBool,
    /// Public-share methods may be reached by strangers now.
    public: AtomicBool,
    classifier: Classifier,
    catalog: Option<Arc<dyn PeerDirectory>>,
    refreshed: std::sync::Mutex<Option<Instant>>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("helping", &self.helping())
            .field("classifier", &self.classifier)
            .finish_non_exhaustive()
    }
}

impl Shared {
    /// Contacts are read from `catalog`.
    pub fn new(classifier: Classifier, catalog: Arc<dyn PeerDirectory>) -> Self {
        Self {
            classifier,
            catalog: Some(catalog),
            ..Self::empty(classifier)
        }
    }

    fn empty(classifier: Classifier) -> Self {
        Self {
            contacts: RwLock::default(),
            devices: RwLock::default(),
            introduced: RwLock::default(),
            probation: RwLock::default(),
            turned_away: RwLock::new(None),
            helping: AtomicBool::new(false),
            public: AtomicBool::new(false),
            classifier,
            catalog: None,
            refreshed: std::sync::Mutex::new(None),
        }
    }

    pub fn classifier(&self) -> Classifier {
        self.classifier
    }

    /// Tell `listener` of each connection turned away from outside.
    pub fn on_turned_away(&self, listener: TurnedAway) {
        *self.turned_away.write().unwrap_or_else(|p| p.into_inner()) = Some(listener);
    }

    fn turn_away(&self, peer: &PeerId, remote: &Multiaddr) {
        let listener = self
            .turned_away
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener(peer, remote);
        }
    }

    /// Read the contacts again (from disk, once in a while).
    pub fn reload_contacts(&self) {
        let Some(catalog) = &self.catalog else {
            return;
        };
        {
            let mut refreshed = self.refreshed.lock().unwrap_or_else(|p| p.into_inner());
            if refreshed.is_none_or(|at| at.elapsed() >= REFRESH_EVERY) {
                if let Err(e) = catalog.refresh() {
                    tracing::debug!(error = %e, "could not read the catalog again");
                }
                *refreshed = Some(Instant::now());
            }
        }
        let contacts = catalog
            .contact_dids()
            .iter()
            .filter_map(|did| peer_id_of(&Did::parse(did).ok()?))
            .collect();
        self.set_contacts(contacts);
        let devices = catalog
            .device_dids()
            .iter()
            .filter_map(|did| peer_id_of(&Did::parse(did).ok()?))
            .collect();
        *self.devices.write().unwrap_or_else(|p| p.into_inner()) = devices;
    }

    pub fn set_contacts(&self, contacts: HashSet<PeerId>) {
        *self.contacts.write().unwrap_or_else(|p| p.into_inner()) = contacts;
    }

    /// Whether `peer` is a contact; one added a moment ago counts.
    pub fn is_contact(&self, peer: &PeerId) -> bool {
        let known = self
            .contacts
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(peer);
        if known || self.catalog.is_none() {
            return known;
        }
        self.reload_contacts();
        self.contacts
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(peer)
    }

    /// Whether `peer` is one of the owner's paired devices; one paired a
    /// moment ago counts (the list is small, so it is read again at once).
    fn is_device(&self, peer: &PeerId) -> bool {
        let known = self
            .devices
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(peer);
        if known {
            return true;
        }
        let Some(catalog) = &self.catalog else {
            return false;
        };
        let devices: HashSet<PeerId> = catalog
            .device_dids()
            .iter()
            .filter_map(|did| peer_id_of(&Did::parse(did).ok()?))
            .collect();
        let found = devices.contains(peer);
        *self.devices.write().unwrap_or_else(|p| p.into_inner()) = devices;
        found
    }

    fn is_reader(&self, peer: &PeerId) -> bool {
        self.is_contact(peer) || self.is_device(peer)
    }

    /// Accept a home-vouched device for introductions only.
    pub fn introduce(
        &self,
        local: &Did,
        peer: &PeerId,
        request: &IntroductionRequest,
    ) -> Result<(), String> {
        let catalog = self
            .catalog
            .as_ref()
            .ok_or_else(|| "no directory".to_string())?;
        let expires = crate::introduce::verify(catalog, local, peer, request)?;
        self.introduced
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(*peer, expires);
        Ok(())
    }

    pub(crate) fn is_introduced(&self, peer: &PeerId) -> bool {
        self.introduced
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(peer)
            .is_some_and(|expires| expires.saturating_mul(1000) > oikome_identity::unix_now_ms())
    }

    pub fn contacts(&self) -> HashSet<PeerId> {
        self.contacts
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn set_helping(&self, on: bool) {
        self.helping.store(on, Ordering::Relaxed);
    }

    pub fn helping(&self) -> bool {
        self.helping.load(Ordering::Relaxed)
    }

    pub fn set_public(&self, on: bool) {
        self.public.store(on, Ordering::Relaxed);
    }

    /// Whether `peer` may connect from `remote`, and for what.
    pub fn admission(&self, peer: &PeerId, remote: &Multiaddr) -> Admission {
        if !self.classifier.is_outside(remote)
            || self.public.load(Ordering::Relaxed)
            || self.is_reader(peer)
        {
            Admission::Full
        } else if self.helping() {
            Admission::Probation
        } else {
            Admission::Refused
        }
    }

    /// Whether `peer` may connect from `remote` at all.
    pub fn admits(&self, peer: &PeerId, remote: &Multiaddr) -> bool {
        self.admission(peer, remote) != Admission::Refused
    }

    fn on_probation(&self, peer: PeerId, remote: &Multiaddr) {
        self.probation
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .entry(peer)
            .or_insert_with(|| (Instant::now(), remote.clone()));
    }

    fn off_probation(&self, peer: &PeerId) {
        self.probation
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(peer);
    }

    /// Whether `peer` is a stranger let in only to prove an introduction.
    pub fn is_stranger(&self, peer: &PeerId) -> bool {
        self.probation
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains_key(peer)
    }

    /// Whether `peer` may open a Flight stream here: not a stranger let in
    /// only to prove an introduction.
    pub fn may_open_flight(&self, peer: &PeerId) -> bool {
        !self.is_stranger(peer)
    }

    /// Strangers whose probation ran out without an introduction: Activity
    /// hears of them as turned away, and the caller disconnects them.
    pub fn overdue(&self) -> Vec<PeerId> {
        let overdue: Vec<(PeerId, Multiaddr)> = self
            .probation
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(peer, (since, _))| since.elapsed() >= PROBATION && !self.is_introduced(peer))
            .map(|(peer, (_, remote))| (*peer, remote.clone()))
            .collect();
        for (peer, remote) in &overdue {
            tracing::info!(%peer, %remote, "turned away a connection from outside: no introduction");
            self.off_probation(peer);
            self.turn_away(peer, remote);
        }
        overdue.into_iter().map(|(peer, _)| peer).collect()
    }
}

/// Why a connection was turned away.
#[derive(Debug)]
pub struct NotAContact;

impl std::fmt::Display for NotAContact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("only contacts connect from outside this network")
    }
}

impl std::error::Error for NotAContact {}

/// Turns away connections from outside that aren't from a contact.
pub struct Gate {
    shared: Arc<Shared>,
}

impl Gate {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }
}

impl NetworkBehaviour for Gate {
    type ConnectionHandler = dummy::ConnectionHandler;
    type ToSwarm = Infallible;

    fn handle_established_inbound_connection(
        &mut self,
        _: ConnectionId,
        peer: PeerId,
        _: &Multiaddr,
        remote: &Multiaddr,
    ) -> Result<THandler<Self>, ConnectionDenied> {
        match self.shared.admission(&peer, remote) {
            Admission::Full => Ok(dummy::ConnectionHandler),
            Admission::Probation => {
                tracing::debug!(%peer, %remote, "a stranger may prove an introduction");
                self.shared.on_probation(peer, remote);
                Ok(dummy::ConnectionHandler)
            }
            Admission::Refused => {
                tracing::info!(%peer, %remote, "turned away a connection from outside: not a contact");
                self.shared.turn_away(&peer, remote);
                Err(ConnectionDenied::new(NotAContact))
            }
        }
    }

    fn handle_established_outbound_connection(
        &mut self,
        _: ConnectionId,
        _: PeerId,
        _: &Multiaddr,
        _: Endpoint,
        _: PortUse,
    ) -> Result<THandler<Self>, ConnectionDenied> {
        Ok(dummy::ConnectionHandler)
    }

    fn on_swarm_event(&mut self, event: FromSwarm) {
        if let FromSwarm::ConnectionClosed(closed) = event {
            if closed.remaining_established == 0 {
                self.shared.off_probation(&closed.peer_id);
            }
        }
    }

    fn on_connection_handler_event(
        &mut self,
        _: PeerId,
        _: ConnectionId,
        event: THandlerOutEvent<Self>,
    ) {
        libp2p::core::util::unreachable(event)
    }

    fn poll(&mut self, _: &mut Context<'_>) -> Poll<ToSwarm<Self::ToSwarm, THandlerInEvent<Self>>> {
        Poll::Pending
    }
}

/// Lets only contacts reserve a place here, and only while this node helps.
pub struct ContactsOnly(pub Arc<Shared>);

impl relay::RateLimiter for ContactsOnly {
    fn try_next(&mut self, peer: PeerId, _: &Multiaddr, _: Instant) -> bool {
        self.0.helping() && self.0.is_contact(&peer)
    }
}

/// Lets contacts, and devices a contact's home introduced, open a circuit
/// through this node to meet someone, and only while this node helps.
pub struct ContactsAndIntroduced(pub Arc<Shared>);

impl relay::RateLimiter for ContactsAndIntroduced {
    fn try_next(&mut self, peer: PeerId, _: &Multiaddr, _: Instant) -> bool {
        self.0.helping() && (self.0.is_contact(&peer) || self.0.is_introduced(&peer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use libp2p::identity::Keypair;
    use relay::RateLimiter;

    fn internet_addr() -> Multiaddr {
        "/ip4/203.0.113.9/tcp/4001".parse().unwrap()
    }

    #[test]
    fn only_contacts_get_in_from_outside() {
        let contact = Keypair::generate_ed25519().public().to_peer_id();
        let stranger = Keypair::generate_ed25519().public().to_peer_id();
        let shared = Shared::empty(Classifier::default());
        shared.set_contacts([contact].into());
        let lan: Multiaddr = "/ip4/192.168.1.9/tcp/4001".parse().unwrap();
        let internet: Multiaddr = "/ip4/203.0.113.9/tcp/4001".parse().unwrap();
        let relayed: Multiaddr = format!("/ip4/192.168.1.9/tcp/4001/p2p/{contact}/p2p-circuit")
            .parse()
            .unwrap();
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = told.clone();
        shared.on_turned_away(Arc::new(move |_, _| {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        let mut gate = Gate::new(Arc::new(Shared::empty(Classifier::default())));
        gate.shared.on_turned_away(Arc::new({
            let told = told.clone();
            move |_, _| {
                told.fetch_add(1, Ordering::Relaxed);
            }
        }));
        let local: Multiaddr = "/ip4/192.168.1.1/tcp/4001".parse().unwrap();
        assert!(gate
            .handle_established_inbound_connection(
                ConnectionId::new_unchecked(1),
                stranger,
                &local,
                &internet_addr()
            )
            .is_err());
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(shared.admits(&stranger, &lan));
        assert!(shared.admits(&contact, &internet));
        assert!(!shared.admits(&stranger, &internet));
        assert!(!shared.admits(&stranger, &relayed));
        assert!(shared.admits(&contact, &relayed));
        shared.set_public(true);
        assert!(shared.admits(&stranger, &internet));
        shared.set_public(false);
        assert!(!shared.admits(&stranger, &internet));

        // Tests treat this computer as outside.
        let test = Shared::empty(Classifier {
            local_is_outside: true,
        });
        let here: Multiaddr = "/ip4/127.0.0.1/tcp/4001".parse().unwrap();
        assert!(!test.admits(&stranger, &here));
    }

    #[test]
    fn only_contacts_meet_here_and_only_while_helping() {
        let contact = Keypair::generate_ed25519().public().to_peer_id();
        let stranger = Keypair::generate_ed25519().public().to_peer_id();
        let shared = Arc::new(Shared::empty(Classifier::default()));
        shared.set_contacts([contact].into());
        let mut limit = ContactsOnly(shared.clone());
        let addr: Multiaddr = "/ip4/203.0.113.9/tcp/4001".parse().unwrap();
        let now = Instant::now();
        assert!(!limit.try_next(contact, &addr, now));
        shared.set_helping(true);
        assert!(limit.try_next(contact, &addr, now));
        assert!(!limit.try_next(stranger, &addr, now));
    }
    /// While this node helps, a stranger from outside is let in on
    /// probation: no Flight, no place, no circuit until introduced, and
    /// sent away (and told of) once its time is up.
    #[test]
    fn a_stranger_on_probation_may_only_prove_an_introduction() {
        let contact = Keypair::generate_ed25519().public().to_peer_id();
        let stranger = Keypair::generate_ed25519().public().to_peer_id();
        let shared = Arc::new(Shared::empty(Classifier::default()));
        shared.set_contacts([contact].into());
        let internet = internet_addr();
        assert_eq!(shared.admission(&stranger, &internet), Admission::Refused);
        shared.set_helping(true);
        assert_eq!(shared.admission(&stranger, &internet), Admission::Probation);
        assert_eq!(shared.admission(&contact, &internet), Admission::Full);

        let mut gate = Gate::new(shared.clone());
        let local: Multiaddr = "/ip4/192.168.1.1/tcp/4001".parse().unwrap();
        assert!(gate
            .handle_established_inbound_connection(
                ConnectionId::new_unchecked(1),
                stranger,
                &local,
                &internet
            )
            .is_ok());
        assert!(shared.is_stranger(&stranger));
        assert!(!shared.may_open_flight(&stranger));
        assert!(shared.may_open_flight(&contact));
        let now = Instant::now();
        assert!(!ContactsOnly(shared.clone()).try_next(stranger, &internet, now));
        let mut circuits = ContactsAndIntroduced(shared.clone());
        assert!(!circuits.try_next(stranger, &internet, now));
        assert!(circuits.try_next(contact, &internet, now));

        // Introduced by a contact's home: it may meet that home here, and
        // still opens no Flight stream.
        shared
            .introduced
            .write()
            .unwrap()
            .insert(stranger, oikome_identity::unix_now() + 60);
        assert!(circuits.try_next(stranger, &internet, now));
        assert!(!shared.may_open_flight(&stranger));
        assert!(shared.overdue().is_empty());

        // Another stranger proves nothing in time and is sent away.
        let silent = Keypair::generate_ed25519().public().to_peer_id();
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        shared.on_turned_away(Arc::new({
            let told = told.clone();
            move |_, _| {
                told.fetch_add(1, Ordering::Relaxed);
            }
        }));
        shared.probation.write().unwrap().insert(
            silent,
            (
                Instant::now() - PROBATION - std::time::Duration::from_secs(1),
                internet.clone(),
            ),
        );
        assert_eq!(shared.overdue(), vec![silent]);
        assert_eq!(told.load(Ordering::Relaxed), 1);
        assert!(!shared.is_stranger(&silent));
    }
}
