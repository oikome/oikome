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

//! The small directory Discovery needs, implemented by a full node or a light client.

use std::path::PathBuf;

/// A peer's last known Flight endpoint and peer-to-peer addresses.
#[derive(Debug, Clone, Default)]
pub struct PeerInfo {
    pub endpoint: String,
    pub addrs: Vec<String>,
}

/// Contacts, paired devices and addresses kept by the running client.
pub trait PeerDirectory: Send + Sync + 'static {
    fn refresh(&self) -> Result<(), String>;
    fn contact_dids(&self) -> Vec<String>;
    fn device_dids(&self) -> Vec<String> {
        Vec::new()
    }
    fn record_peer(&self, did: &str, endpoint: &str) -> Result<(), String>;
    fn record_peer_addrs(&self, did: &str, addrs: &[String], said_at_ms: u64)
        -> Result<(), String>;
    fn peer(&self, did: &str) -> Option<PeerInfo>;
    fn state_dir(&self) -> PathBuf;
}

#[cfg(feature = "catalog")]
mod full_node {
    use super::{PeerDirectory, PeerInfo};
    use oikome_catalog::OikomeCatalog;
    use serde::Deserialize;
    use std::path::PathBuf;

    #[derive(Deserialize)]
    struct Device {
        did: String,
        #[serde(default)]
        removed_at_ms: Option<u64>,
    }

    impl PeerDirectory for OikomeCatalog {
        fn refresh(&self) -> Result<(), String> {
            OikomeCatalog::refresh(self)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }

        fn contact_dids(&self) -> Vec<String> {
            self.list_contacts()
                .into_iter()
                .map(|contact| contact.did)
                .collect()
        }

        fn device_dids(&self) -> Vec<String> {
            let path = self.oikome_dir().join("identity").join("devices.json");
            let Ok(bytes) = std::fs::read(path) else {
                return Vec::new();
            };
            serde_json::from_slice::<Vec<Device>>(&bytes)
                .unwrap_or_default()
                .into_iter()
                .filter(|device| device.removed_at_ms.is_none())
                .map(|device| device.did)
                .collect()
        }

        fn record_peer(&self, did: &str, endpoint: &str) -> Result<(), String> {
            OikomeCatalog::record_peer(self, did, endpoint).map_err(|e| e.to_string())
        }

        fn record_peer_addrs(
            &self,
            did: &str,
            addrs: &[String],
            said_at_ms: u64,
        ) -> Result<(), String> {
            OikomeCatalog::record_peer_addrs(self, did, addrs, said_at_ms)
                .map_err(|e| e.to_string())
        }

        fn peer(&self, did: &str) -> Option<PeerInfo> {
            self.get_peer(did).map(|peer| PeerInfo {
                endpoint: peer.endpoint,
                addrs: peer.addrs,
            })
        }

        fn state_dir(&self) -> PathBuf {
            self.oikome_dir()
        }
    }
}
