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

//! Pairing and remote calls of one owner's device.
//!
//! Pairing happens once, on the home's Wi-Fi: the phone reads the QR, then
//! redeems its one-time secret over the home's Flight endpoint. It only
//! keeps what it got (its grant and the introductions); nothing is dialed
//! through a contact then. Later calls go to the home's Flight endpoint
//! when it answers, else over libp2p: first to the home's own addresses,
//! and only when that fails does the phone present its introductions to
//! home's contacts and meet home through one of them, which hands the
//! connection over to a direct one before any data moves.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use oikome_discovery::{Discovery, DiscoveryConfig, EndpointResponse, Multiaddr, PeerConnection};
use oikome_identity::ucan::{self, VerifyOptions};
use oikome_identity::{unix_now, Capability, Did, NodeIdentity};
use oikome_network::{DeviceCallError, DeviceResponse, PeerClient, PeerRoute};
use oikome_protocol::{DeviceFailure, DEVICE_PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::directory::{Introduction, MobileDirectory};

/// The largest QR text read: a pairing is about 1.8 KB.
const MAX_QR_BYTES: usize = 4096;
/// The QR's prefix and version.
const QR_PREFIX: &str = "oikdev1";

/// Why pairing or a call failed: a refusal the phone's pages can name
/// (its `reason`), or the home not answering.
#[derive(Debug)]
pub enum SessionError {
    /// Refused here or by the home: `pairing_invalid`, `pairing_expired`,
    /// `pairing_used`, `mobile_protocol_incompatible`, `device_removed`, ...
    Refused(DeviceFailure),
    /// The home could not be reached.
    Unreachable(String),
}

impl SessionError {
    fn refused(reason: &str, message: &str) -> Self {
        Self::Refused(DeviceFailure {
            code: "permission_denied".to_string(),
            message: message.to_string(),
            reason: Some(reason.to_string()),
            params: BTreeMap::new(),
        })
    }

    fn invalid_qr() -> Self {
        Self::refused(
            "pairing_invalid",
            "this QR code is not an Oikome device code",
        )
    }

    /// The refusal's reason, or `unreachable`.
    pub fn reason(&self) -> &str {
        match self {
            Self::Refused(failure) => failure.reason.as_deref().unwrap_or(&failure.code),
            Self::Unreachable(_) => "unreachable",
        }
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(failure) => write!(f, "{}: {}", self.reason(), failure.message),
            Self::Unreachable(why) => write!(f, "unreachable: {why}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<DeviceCallError> for SessionError {
    fn from(error: DeviceCallError) -> Self {
        match error {
            DeviceCallError::Remote(failure) => Self::Refused(failure),
            DeviceCallError::Transport(error) => Self::Unreachable(error.to_string()),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PairingWire {
    v: u32,
    did: Did,
    name: String,
    protocols: Vec<u32>,
    flight: String,
    at: String,
    pairing_id: String,
    secret: String,
    expires_at: u64,
}

/// A QR read and verified, before the owner agrees to connect.
pub struct PairingOffer {
    home: Did,
    name: String,
    flight: String,
    record: String,
    pairing_id: String,
    secret: Zeroizing<String>,
    expires_at: u64,
}

impl std::fmt::Debug for PairingOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingOffer")
            .field("home", &self.home)
            .field("name", &self.name)
            .field("flight", &self.flight)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

impl PairingOffer {
    /// Read the QR's text: an Oikome device code, signed by the home it
    /// names, not expired, in a protocol this phone speaks.
    pub fn read(qr: &str) -> Result<Self, SessionError> {
        let qr = qr.trim();
        if qr.len() > MAX_QR_BYTES {
            return Err(SessionError::invalid_qr());
        }
        let mut parts = qr.split('.');
        let (Some(QR_PREFIX), Some(payload), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(SessionError::invalid_qr());
        };
        let bytes = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| SessionError::invalid_qr())?;
        let wire: PairingWire =
            serde_json::from_slice(&bytes).map_err(|_| SessionError::invalid_qr())?;
        let signature = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| SessionError::invalid_qr())?;
        wire.did
            .verify(payload.as_bytes(), &signature)
            .map_err(|_| SessionError::invalid_qr())?;
        let secret = Zeroizing::new(wire.secret);
        if wire.v != 1 {
            return Err(SessionError::invalid_qr());
        }
        if !wire.protocols.contains(&DEVICE_PROTOCOL_VERSION) {
            let mut failure = DeviceFailure {
                code: "conflict".to_string(),
                message: "the phone and data center use incompatible device protocols".to_string(),
                reason: Some("mobile_protocol_incompatible".to_string()),
                params: BTreeMap::new(),
            };
            let newer = wire.protocols.iter().any(|v| *v > DEVICE_PROTOCOL_VERSION);
            failure.params.insert(
                "update".to_string(),
                if newer { "phone" } else { "node" }.to_string(),
            );
            return Err(SessionError::Refused(failure));
        }
        if wire.expires_at <= unix_now() {
            return Err(SessionError::refused(
                "pairing_expired",
                "this QR code has expired",
            ));
        }
        if !(wire.flight.starts_with("https://") || wire.flight.starts_with("http://")) {
            return Err(SessionError::invalid_qr());
        }
        Ok(Self {
            home: wire.did,
            name: wire.name,
            flight: wire.flight,
            record: wire.at,
            pairing_id: wire.pairing_id,
            secret,
            expires_at: wire.expires_at,
        })
    }

    /// The data center's DID.
    pub fn home(&self) -> &Did {
        &self.home
    }

    /// The data center's name, to confirm with the owner.
    pub fn home_name(&self) -> &str {
        &self.name
    }

    /// When the QR expires (Unix seconds).
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

/// What a paired phone keeps. The grant is a credential: the app stores
/// it in the keychain, never in a log.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub home: Did,
    pub home_name: String,
    /// The home's Flight endpoint on its own network.
    pub flight: String,
    /// The home's signed peer-to-peer address record, as the QR had it.
    pub record: String,
    pub ucan: String,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pairing")
            .field("home", &self.home)
            .field("home_name", &self.home_name)
            .field("flight", &self.flight)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RedeemRequest<'a> {
    pairing_id: &'a str,
    secret: &'a str,
    device_did: String,
    name: &'a str,
    app_version: &'a str,
    mobile_protocol: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Paired {
    ucan: String,
    introductions: Vec<Introduction>,
}

/// How a call reached the home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Its Flight endpoint, on its network, or else libp2p.
    Any,
    /// libp2p only: the way from away from home.
    PeerToPeer,
}

/// A paired phone session. No Full Node runs in this process.
pub struct MobileSession {
    identity: Arc<NodeIdentity>,
    directory: Arc<MobileDirectory>,
    discovery: Discovery,
    pairing: Pairing,
}

impl std::fmt::Debug for MobileSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobileSession")
            .field("phone", self.identity.did())
            .field("pairing", &self.pairing)
            .finish_non_exhaustive()
    }
}

impl MobileSession {
    /// A phone's peer-to-peer layer: it serves no Flight (port 0), asks no
    /// router and finds no one by mDNS; it listens so a home met through a
    /// contact can connect back.
    pub fn phone_config() -> DiscoveryConfig {
        let mut config = DiscoveryConfig::new(
            "/ip4/0.0.0.0/tcp/0".parse().expect("a listen address"),
            EndpointResponse {
                scheme: "https".to_string(),
                port: 0,
            },
        );
        config.mdns = false;
        config.port_mapping = false;
        config
    }

    /// Redeem `offer` with the home on its network as this phone, named
    /// `device_name`. Keeps the introductions the home gave in `directory`;
    /// connects to no one else.
    pub async fn pair(
        offer: &PairingOffer,
        device_name: &str,
        identity: Arc<NodeIdentity>,
        directory: &MobileDirectory,
    ) -> Result<Pairing, SessionError> {
        if offer.expires_at <= unix_now() {
            return Err(SessionError::refused(
                "pairing_expired",
                "this QR code has expired",
            ));
        }
        let request = RedeemRequest {
            pairing_id: &offer.pairing_id,
            secret: &offer.secret,
            device_did: identity.did().to_string(),
            name: device_name,
            app_version: env!("CARGO_PKG_VERSION"),
            mobile_protocol: DEVICE_PROTOCOL_VERSION,
        };
        let request =
            serde_json::to_value(request).map_err(|e| SessionError::Unreachable(e.to_string()))?;
        // The one-time secret takes the grant's place in the signed request.
        let bytes = PeerClient::new(
            offer.flight.clone(),
            offer.home.clone(),
            offer.secret.to_string(),
            identity.clone(),
        )
        .pair_device(request)
        .await?;
        let paired: Paired = serde_json::from_slice(&bytes)
            .map_err(|e| SessionError::Unreachable(format!("pairing answer: {e}")))?;
        // The grant must be the home's, to this phone, for its device API.
        ucan::verify(
            &paired.ucan,
            &VerifyOptions {
                root: &offer.home,
                audience: identity.did(),
                required: &Capability::device(&offer.home),
                now: unix_now(),
                revoked: &Default::default(),
            },
        )
        .map_err(|_| {
            SessionError::refused(
                "device_unauthenticated",
                "the data center answered with a grant for something else",
            )
        })?;
        directory
            .clear()
            .and_then(|()| directory.set_home(offer.home.as_str()))
            .and_then(|()| directory.keep_introductions(paired.introductions))
            .map_err(SessionError::Unreachable)?;
        Ok(Pairing {
            home: offer.home.clone(),
            home_name: offer.name.clone(),
            flight: offer.flight.clone(),
            record: offer.record.clone(),
            ucan: paired.ucan,
        })
    }

    /// Start the phone's peer-to-peer layer for `pairing`, knowing where
    /// the home said it is reached.
    pub async fn start(
        pairing: Pairing,
        identity: Arc<NodeIdentity>,
        directory: Arc<MobileDirectory>,
        config: DiscoveryConfig,
    ) -> Result<Self, SessionError> {
        directory
            .set_home(pairing.home.as_str())
            .map_err(SessionError::Unreachable)?;
        let discovery = Discovery::start(&identity, directory.clone(), config)
            .await
            .map_err(|e| SessionError::Unreachable(e.to_string()))?;
        if !pairing.record.is_empty() {
            if let Err(e) = discovery
                .network()
                .learn_record(&pairing.home, &pairing.record)
            {
                tracing::debug!(error = %e, "the pairing's address record was not kept");
            }
        }
        Ok(Self {
            identity,
            directory,
            discovery,
            pairing,
        })
    }

    fn client(&self, route: Route) -> PeerClient {
        let endpoint = (route == Route::Any && !self.pairing.flight.is_empty())
            .then(|| self.pairing.flight.clone());
        PeerClient::routed(
            PeerRoute {
                endpoint,
                dialer: Some(self.discovery.dialer()),
            },
            self.pairing.home.clone(),
            self.pairing.ucan.clone(),
            self.identity.clone(),
        )
    }

    /// Present each introduction kept to its contact; how many accepted.
    pub async fn introduce(&self) -> Result<usize, SessionError> {
        let introductions = self.directory.introductions(unix_now());
        if introductions.is_empty() {
            return Err(SessionError::Unreachable(
                "no contact of the data center can introduce this phone".to_string(),
            ));
        }
        let mut accepted = 0;
        let mut why = Vec::new();
        for introduction in introductions {
            let Ok(contact) = Did::parse(&introduction.did) else {
                continue;
            };
            match self
                .discovery
                .introduce(&contact, &introduction.credential, &self.identity)
                .await
            {
                Ok(()) => accepted += 1,
                Err(e) => why.push(e),
            }
        }
        if accepted == 0 {
            return Err(SessionError::Unreachable(format!(
                "no contact introduced this phone: {}",
                why.join("; ")
            )));
        }
        Ok(accepted)
    }

    /// Call one operation of the home's device API by `route`. Over
    /// libp2p, when the home's own addresses don't answer, the phone has
    /// its contacts introduce it and tries once more.
    pub async fn call(
        &self,
        route: Route,
        operation: &str,
        body: serde_json::Value,
    ) -> Result<DeviceResponse, SessionError> {
        match self.client(route).device(operation, body.clone()).await {
            Err(DeviceCallError::Transport(first)) => {
                tracing::debug!(error = %first, "the home did not answer directly");
                if self.introduce().await.is_err() {
                    return Err(SessionError::Unreachable(first.to_string()));
                }
                Ok(self
                    .client(Route::PeerToPeer)
                    .device(operation, body)
                    .await?)
            }
            other => Ok(other?),
        }
    }

    /// Ask the home for fresh introductions and keep them.
    pub async fn refresh_introductions(&self, route: Route) -> Result<usize, SessionError> {
        let response = self
            .call(route, "device_introductions", serde_json::json!({}))
            .await?;
        let introductions: Vec<Introduction> = serde_json::from_slice(&response.body)
            .map_err(|e| SessionError::Unreachable(format!("introductions: {e}")))?;
        let count = introductions.len();
        self.directory
            .keep_introductions(introductions)
            .map_err(SessionError::Unreachable)?;
        Ok(count)
    }

    /// The peer-to-peer connections to the home now: the path the last
    /// libp2p call took (empty when it went to the Flight endpoint).
    pub async fn path(&self) -> Vec<PeerConnection> {
        self.discovery.connections(&self.pairing.home).await
    }

    /// Where this phone listens for a home met through a contact.
    pub fn listen_addrs(&self) -> Vec<Multiaddr> {
        self.discovery.listen_addrs().to_vec()
    }

    pub fn pairing(&self) -> &Pairing {
        &self.pairing
    }

    pub fn directory(&self) -> &Arc<MobileDirectory> {
        &self.directory
    }

    pub fn discovery(&self) -> &Discovery {
        &self.discovery
    }
}
