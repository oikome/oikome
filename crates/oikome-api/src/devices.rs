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

//! Pairing and registration of the owner's read-only devices.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use oikome_catalog::IssuedUcan;
use oikome_identity::ucan::{UcanBuilder, ABILITY_DEVICE_READ};
use oikome_identity::{Capability, Did, Ucan};
use oikome_protocol::DeviceIntroductionWire;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::invites::read_private;
use crate::{
    now_ms, Api, ApiError, Caller, Device, DeviceIntroduction, DevicePairing, DevicePairingRef,
    Empty, ErrorCode, NewDevicePairing, PairDeviceRequest, PairedDevice, ReachChoice,
};

const DEVICES_FILE: &str = "devices.json";
const PAIRING_TTL_MS: u64 = 5 * 60 * 1000;
const DEVICE_GRANT_SECS: u64 = 365 * 86_400;
const MAX_NAME_CHARS: usize = 64;
const MAX_PENDING: usize = 8;

#[derive(Debug, Clone)]
pub(crate) struct PendingPairing {
    pub qr: String,
    pub secret_hash: [u8; 32],
    pub expires_at_ms: u64,
    pub device: Option<Device>,
    pub reach: Option<ReachChoice>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Pairings(pub(crate) Arc<Mutex<HashMap<String, PendingPairing>>>);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredDevice {
    #[serde(flatten)]
    device: Device,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removed_at_ms: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PairingWire {
    v: u32,
    did: String,
    name: String,
    protocols: Vec<u32>,
    flight: String,
    at: String,
    pairing_id: String,
    secret: String,
    expires_at: u64,
}

fn random<const N: usize>() -> Result<[u8; N], ApiError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(bytes)
}

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(ApiError::invalid("a device name has 1 to 64 characters"));
    }
    Ok(name.to_string())
}

fn pairing_error(reason: &str, message: &str) -> ApiError {
    ApiError::new(ErrorCode::PermissionDenied, message).because(reason)
}

fn qr_svg(text: &str) -> Result<String, ApiError> {
    Ok(qrcode::QrCode::new(text)
        .map_err(ApiError::internal)?
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(256, 256)
        .quiet_zone(true)
        .build())
}

impl Api {
    fn devices_path(&self) -> PathBuf {
        self.catalog
            .oikome_dir()
            .join("identity")
            .join(DEVICES_FILE)
    }

    fn stored_devices(&self) -> Result<Vec<StoredDevice>, ApiError> {
        read_private(&self.devices_path())
    }

    fn active_device(&self, did: &str) -> Result<Device, ApiError> {
        self.stored_devices()?
            .into_iter()
            .find(|stored| stored.device.did == did && stored.removed_at_ms.is_none())
            .map(|stored| stored.device)
            .ok_or_else(|| pairing_error("device_removed", "this device has been removed"))
    }

    pub(crate) fn device_names(&self) -> Vec<(String, String)> {
        self.stored_devices()
            .unwrap_or_default()
            .into_iter()
            .map(|stored| (stored.device.did, stored.device.name))
            .collect()
    }

    pub(crate) fn active_devices(&self) -> Result<Vec<Device>, ApiError> {
        Ok(self
            .stored_devices()?
            .into_iter()
            .filter(|stored| stored.removed_at_ms.is_none())
            .map(|stored| stored.device)
            .collect())
    }

    /// Devices currently paired with this data center.
    pub async fn list_devices(&self, caller: &Caller, _: Empty) -> Result<Vec<Device>, ApiError> {
        caller.require_owner()?;
        let mut devices = self.active_devices()?;
        devices.sort_by(|a, b| a.added_at_ms.cmp(&b.added_at_ms).then(a.did.cmp(&b.did)));
        Ok(devices)
    }

    fn pairing_flight(&self) -> Result<String, ApiError> {
        let template = self
            .flight_url
            .as_deref()
            .ok_or_else(|| ApiError::invalid("this node is not serving Arrow Flight"))?;
        let (scheme, authority) = template
            .split_once("://")
            .ok_or_else(|| ApiError::invalid("the Flight address is invalid"))?;
        let socket: std::net::SocketAddr = authority
            .parse()
            .map_err(|_| ApiError::invalid("the Flight address is invalid"))?;
        if !socket.ip().is_unspecified() {
            return Ok(template.to_string());
        }
        // A UDP connect chooses the outgoing interface without sending a packet.
        let probe = std::net::UdpSocket::bind("0.0.0.0:0").map_err(ApiError::internal)?;
        probe.connect("192.0.2.1:9").map_err(|_| {
            ApiError::invalid("no local network address is available; connect this computer and the phone to the same Wi-Fi")
        })?;
        let ip = probe.local_addr().map_err(ApiError::internal)?.ip();
        Ok(format!(
            "{scheme}://{}",
            std::net::SocketAddr::new(ip, socket.port())
        ))
    }

    /// Make a signed, one-time QR payload for a phone on the same Wi-Fi.
    pub async fn create_device_pairing(
        &self,
        caller: &Caller,
        req: NewDevicePairing,
    ) -> Result<DevicePairing, ApiError> {
        caller.require_owner()?;
        let id = URL_SAFE_NO_PAD.encode(random::<16>()?);
        let secret = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let expires_at_ms = now_ms() + PAIRING_TTL_MS;
        let wire = PairingWire {
            v: 1,
            did: self.node_did()?,
            name: self.settings()?.name,
            protocols: vec![oikome_protocol::DEVICE_PROTOCOL_VERSION],
            flight: self.pairing_flight()?,
            at: self.address_record().unwrap_or_default(),
            pairing_id: id.clone(),
            secret: secret.clone(),
            expires_at: expires_at_ms / 1000,
        };
        let payload =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&wire).map_err(ApiError::internal)?);
        let signature = URL_SAFE_NO_PAD.encode(self.engines.identity()?.sign(payload.as_bytes()));
        let qr = format!("oikdev1.{payload}.{signature}");
        let pending = PendingPairing {
            qr: qr.clone(),
            secret_hash: *blake3::hash(
                URL_SAFE_NO_PAD
                    .decode(&secret)
                    .map_err(ApiError::internal)?
                    .as_slice(),
            )
            .as_bytes(),
            expires_at_ms,
            device: None,
            reach: req.reach,
        };
        let mut pending_all = self
            .device_pairings
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending_all.retain(|_, old| old.expires_at_ms > now_ms() && old.device.is_none());
        if pending_all.len() >= MAX_PENDING {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "finish an existing device pairing first",
            ));
        }
        pending_all.insert(id.clone(), pending);
        Ok(DevicePairing {
            id,
            qr_svg: qr_svg(&qr)?,
            qr,
            expires_at_ms,
            device: None,
        })
    }

    /// The state of one QR, for the computer showing it.
    pub async fn device_pairing(
        &self,
        caller: &Caller,
        req: DevicePairingRef,
    ) -> Result<DevicePairing, ApiError> {
        caller.require_owner()?;
        let pending = self
            .device_pairings
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let found = pending
            .get(&req.id)
            .ok_or_else(|| ApiError::not_found("this device pairing is no longer available"))?;
        Ok(DevicePairing {
            id: req.id,
            qr_svg: qr_svg(&found.qr)?,
            qr: found.qr.clone(),
            expires_at_ms: found.expires_at_ms,
            device: found.device.clone(),
        })
    }

    /// Force a pairing to expire in an integration test.
    #[doc(hidden)]
    pub fn expire_device_pairing(&self, id: &str) {
        if let Some(pending) = self
            .device_pairings
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(id)
        {
            pending.expires_at_ms = 0;
        }
    }

    /// Consume a one-time secret and issue a device-scoped UCAN.
    pub async fn redeem_device_pairing(
        &self,
        req: PairDeviceRequest,
    ) -> Result<PairedDevice, ApiError> {
        if req.mobile_protocol != oikome_protocol::DEVICE_PROTOCOL_VERSION {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the phone and data center use incompatible device protocols",
            )
            .because("mobile_protocol_incompatible")
            .with("update", "phone")
            .with("offeredProtocol", req.mobile_protocol.to_string())
            .with(
                "supportedProtocols",
                oikome_protocol::DEVICE_PROTOCOL_VERSION.to_string(),
            ));
        }
        let device_did = Did::parse(&req.device_did)
            .map_err(|_| ApiError::invalid("the device DID is invalid"))?;
        let name = clean_name(&req.name)?;
        let secret = URL_SAFE_NO_PAD.decode(&req.secret).map_err(|_| {
            pairing_error(
                "pairing_invalid",
                "this QR code is not an Oikome device code",
            )
        })?;
        let secret_hash = blake3::hash(secret.as_slice());
        let (reach, previous) = {
            let mut pending = self
                .device_pairings
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let found = pending.get_mut(&req.pairing_id).ok_or_else(|| {
                pairing_error(
                    "pairing_invalid",
                    "this QR code is not an Oikome device code",
                )
            })?;
            if found.device.is_some() {
                return Err(pairing_error(
                    "pairing_used",
                    "this QR code has already been used",
                ));
            }
            if found.expires_at_ms <= now_ms() {
                pending.remove(&req.pairing_id);
                return Err(pairing_error("pairing_expired", "this QR code has expired"));
            }
            if !bool::from(
                found
                    .secret_hash
                    .as_slice()
                    .ct_eq(secret_hash.as_bytes().as_slice()),
            ) {
                return Err(pairing_error(
                    "pairing_invalid",
                    "this QR code is not an Oikome device code",
                ));
            }
            let placeholder = Device {
                did: device_did.to_string(),
                name,
                token_id: String::new(),
                added_at_ms: now_ms(),
                last_seen_ms: now_ms(),
            };
            found.device = Some(placeholder.clone());
            (found.reach, placeholder)
        };
        let identity = self.engines.identity()?;
        let token = UcanBuilder::new(device_did.clone(), DEVICE_GRANT_SECS)
            .capability(Capability::device(identity.did()))
            .sign(&identity)
            .map_err(ApiError::internal)?;
        let decoded = Ucan::decode(&token).map_err(ApiError::internal)?;
        let issued = oikome_node::IssuedToken {
            id: decoded.id(),
            audience: device_did.to_string(),
            expires_at: decoded.payload().exp,
            token,
        };
        self.catalog.record_issued_ucan(IssuedUcan {
            id: issued.id.clone(),
            audience: issued.audience.clone(),
            capabilities: vec![oikome_catalog::UcanCapability {
                with: format!("node://{}/device", identity.did()),
                can: ABILITY_DEVICE_READ.to_string(),
            }],
            issued_at_ms: now_ms(),
            expires_at: issued.expires_at,
        })?;
        let device = Device {
            token_id: issued.id.clone(),
            ..previous
        };
        let stored = StoredDevice {
            device: device.clone(),
            removed_at_ms: None,
        };
        let replaced =
            match self.change_private(&self.devices_path(), |devices: &mut Vec<StoredDevice>| {
                let replaced: Vec<String> = devices
                    .iter()
                    .filter(|old| old.device.did == device.did && old.removed_at_ms.is_none())
                    .map(|old| old.device.token_id.clone())
                    .collect();
                devices.retain(|old| old.device.did != device.did);
                devices.push(stored);
                replaced
            }) {
                Ok(replaced) => replaced,
                Err(error) => {
                    self.session(None).revoke_token(&issued.id)?;
                    return Err(error);
                }
            };
        // Pairing the same phone again retires the grant it held before.
        for token_id in replaced.iter().filter(|id| !id.is_empty()) {
            self.session(None).revoke_token(token_id)?;
        }
        self.reach_for(reach, &[crate::network::device_key(&device.did)])
            .await?;
        let caller = Caller::OwnerDevice {
            did: device.did.clone(),
            token_id: device.token_id.clone(),
        };
        let introductions = self.introductions_for(&device.did)?;
        Ok(PairedDevice {
            ucan: issued.token,
            device,
            node_info: self.node_info(&caller, Empty {}).await?,
            introductions,
        })
    }

    /// The device making this authenticated call.
    pub async fn this_device(&self, caller: &Caller, _: Empty) -> Result<Device, ApiError> {
        let Caller::OwnerDevice { did, token_id } = caller else {
            return Err(ApiError::permission_denied(
                "only a paired device can ask which device it is",
            ));
        };
        let device = self.active_device(did)?;
        if &device.token_id != token_id {
            return Err(pairing_error(
                "device_removed",
                "this device grant has been replaced",
            ));
        }
        Ok(device)
    }

    fn introductions_for(&self, device_did: &str) -> Result<Vec<DeviceIntroduction>, ApiError> {
        let device_did =
            Did::parse(device_did).map_err(|_| ApiError::invalid("the device DID is invalid"))?;
        let identity = self.engines.identity()?;
        let expires_at = oikome_identity::unix_now() + 86_400;
        let mut introductions = Vec::new();
        for contact in self.catalog.list_contacts() {
            let Ok(audience) = Did::parse(&contact.did) else {
                continue;
            };
            let Some(peer) = self.catalog.get_peer(&contact.did) else {
                continue;
            };
            if peer.addrs.is_empty() {
                continue;
            }
            let wire = DeviceIntroductionWire {
                iss: identity.did().clone(),
                sub: device_did.clone(),
                aud: audience,
                exp: expires_at,
                nonce: URL_SAFE_NO_PAD.encode(random::<16>()?),
                addrs: peer.addrs,
            };
            let payload =
                URL_SAFE_NO_PAD.encode(serde_json::to_vec(&wire).map_err(ApiError::internal)?);
            let signature = URL_SAFE_NO_PAD.encode(identity.sign(payload.as_bytes()));
            introductions.push(DeviceIntroduction {
                did: contact.did,
                addrs: wire.addrs,
                credential: format!("oikintro1.{payload}.{signature}"),
                expires_at,
            });
        }
        Ok(introductions)
    }

    /// Contacts willing to introduce this device, with short-lived credentials.
    pub async fn device_introductions(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<DeviceIntroduction>, ApiError> {
        let device = self.this_device(caller, Empty {}).await?;
        self.introductions_for(&device.did)
    }

    /// Mark a successful device request for the device list, at most once a minute.
    #[doc(hidden)]
    pub fn touch_device(&self, did: &str) -> Result<(), ApiError> {
        let now = now_ms();
        self.change_private(&self.devices_path(), |devices: &mut Vec<StoredDevice>| {
            for stored in devices {
                if stored.device.did == did
                    && stored.removed_at_ms.is_none()
                    && now.saturating_sub(stored.device.last_seen_ms) >= 60_000
                {
                    stored.device.last_seen_ms = now;
                }
            }
        })
    }

    fn revoke(&self, did: &str, token_id: &str) -> Result<Device, ApiError> {
        let device = self.active_device(did)?;
        if device.token_id != token_id {
            return Err(pairing_error(
                "device_removed",
                "this device grant has been replaced",
            ));
        }
        self.session(None).revoke_token(token_id)?;
        self.change_private(&self.devices_path(), |devices: &mut Vec<StoredDevice>| {
            for stored in devices {
                if stored.device.did == did {
                    stored.removed_at_ms = Some(now_ms());
                }
            }
        })?;
        self.remember_name(&device.did, &device.name);
        self.update_reach();
        Ok(device)
    }

    /// Remove a device as its owner; its next request is refused.
    pub async fn remove_device(
        &self,
        caller: &Caller,
        req: crate::DidRef,
    ) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let device = self.active_device(&req.did)?;
        self.revoke(&device.did, &device.token_id)?;
        Ok(Empty {})
    }

    /// Disconnect only the grant presented by this device.
    pub async fn disconnect_device(&self, caller: &Caller, _: Empty) -> Result<Empty, ApiError> {
        let Caller::OwnerDevice { did, token_id } = caller else {
            return Err(ApiError::permission_denied(
                "only a paired device can disconnect itself",
            ));
        };
        self.revoke(did, token_id)?;
        Ok(Empty {})
    }
}
