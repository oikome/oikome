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

//! The phone's identity and grant in iOS Keychain, never in the app's files.

use base64::Engine;
use oikome_device::Pairing;
use oikome_identity::NodeIdentity;
#[cfg(target_vendor = "apple")]
use security_framework::access_control::{ProtectionMode, SecAccessControl};
#[cfg(target_vendor = "apple")]
use security_framework::passwords::{self, PasswordOptions};

#[cfg(target_vendor = "apple")]
const SERVICE: &str = "app.oikome.mobile";
const IDENTITY: &str = "identity";
const PAIRING: &str = "pairing";
/// `errSecItemNotFound`.
#[cfg(target_vendor = "apple")]
const NOT_FOUND: i32 = -25300;

/// This app's item for `account`, on this device only.
#[cfg(target_vendor = "apple")]
fn query(account: &str) -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(SERVICE, account);
    options.set_access_synchronized(Some(false));
    options
}

/// Replace the item: readable after the first unlock since the phone
/// started, never synced to iCloud or restored to another phone.
#[cfg(target_vendor = "apple")]
fn write(account: &str, bytes: &[u8]) -> Result<(), String> {
    remove(account)?;
    let access = SecAccessControl::create_with_protection(
        Some(ProtectionMode::AccessibleAfterFirstUnlockThisDeviceOnly),
        0,
    )
    .map_err(|e| e.to_string())?;
    let mut options = query(account);
    options.set_access_control(access);
    passwords::set_generic_password_options(bytes, options).map_err(|e| e.to_string())
}

#[cfg(target_vendor = "apple")]
fn read(account: &str) -> Result<Option<Vec<u8>>, String> {
    match passwords::generic_password(query(account)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.code() == NOT_FOUND => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(target_vendor = "apple")]
fn remove(account: &str) -> Result<(), String> {
    match passwords::delete_generic_password_options(query(account)) {
        Ok(()) => Ok(()),
        Err(error) if error.code() == NOT_FOUND => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

// The workspace also builds this crate on Linux, where there is no Keychain.
#[cfg(not(target_vendor = "apple"))]
fn write(_account: &str, _bytes: &[u8]) -> Result<(), String> {
    Err(UNSUPPORTED.to_string())
}

#[cfg(not(target_vendor = "apple"))]
fn read(_account: &str) -> Result<Option<Vec<u8>>, String> {
    Err(UNSUPPORTED.to_string())
}

#[cfg(not(target_vendor = "apple"))]
fn remove(_account: &str) -> Result<(), String> {
    Err(UNSUPPORTED.to_string())
}

#[cfg(not(target_vendor = "apple"))]
const UNSUPPORTED: &str = "this platform has no Keychain";

pub fn identity() -> Result<std::sync::Arc<NodeIdentity>, String> {
    if let Some(bytes) = read(IDENTITY)? {
        let encoded = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        return NodeIdentity::from_base64_seed(&encoded)
            .map(std::sync::Arc::new)
            .map_err(|e| e.to_string());
    }
    let identity = NodeIdentity::generate().map_err(|e| e.to_string())?;
    identity.with_seed(|seed| {
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(seed);
        write(IDENTITY, encoded.as_bytes())
    })?;
    Ok(std::sync::Arc::new(identity))
}

pub fn pairing() -> Result<Option<Pairing>, String> {
    match read(PAIRING)? {
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

pub fn save_pairing(pairing: &Pairing) -> Result<(), String> {
    let bytes = serde_json::to_vec(pairing).map_err(|e| e.to_string())?;
    write(PAIRING, &bytes)
}

pub fn delete_pairing() -> Result<(), String> {
    remove(PAIRING)
}
