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

//! Short-lived, home-vouched introductions for paired devices.

use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use libp2p::PeerId;
use oikome_identity::{unix_now_ms, AuthRequest, Did};
use oikome_protocol::{digest, DeviceIntroductionWire, IntroductionRequest};

use crate::directory::PeerDirectory;
use crate::record::peer_id_of;

/// The request-response used only to prove an introduction before relaying.
pub const INTRODUCTION_PROTOCOL: &str = "/oikome/introduce/1";
const MAX_CREDENTIAL_BYTES: usize = 16 * 1024;

/// Verify a device and its home-signed credential, returning its expiry.
pub fn verify(
    directory: &Arc<dyn PeerDirectory>,
    local: &Did,
    peer: &PeerId,
    request: &IntroductionRequest,
) -> Result<u64, String> {
    if request.credential.len() > MAX_CREDENTIAL_BYTES {
        return Err("the introduction is too large".to_string());
    }
    let mut parts = request.credential.split('.');
    let (Some("oikintro1"), Some(payload), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("the introduction is malformed".to_string());
    };
    let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|e| e.to_string())?;
    let wire: DeviceIntroductionWire = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let signature = URL_SAFE_NO_PAD
        .decode(signature)
        .map_err(|e| e.to_string())?;
    wire.iss
        .verify(payload.as_bytes(), &signature)
        .map_err(|e| e.to_string())?;
    if &wire.aud != local {
        return Err("the introduction is for another node".to_string());
    }
    if peer_id_of(&wire.sub).as_ref() != Some(peer) {
        return Err("the introduction is for another device".to_string());
    }
    if wire.exp.saturating_mul(1000) <= unix_now_ms() {
        return Err("the introduction has expired".to_string());
    }
    if !directory.contact_dids().contains(&wire.iss.to_string()) {
        return Err("the issuing home is not a contact".to_string());
    }
    let auth = AuthRequest::from_header(&request.auth).map_err(|e| e.to_string())?;
    let caller = auth
        .verify(
            local,
            unix_now_ms(),
            &digest("oikome.introduce", request.credential.as_bytes(), ""),
        )
        .map_err(|e| e.to_string())?;
    if caller != wire.sub {
        return Err("the device signature does not match the introduction".to_string());
    }
    Ok(wire.exp)
}
