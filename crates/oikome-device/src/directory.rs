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

//! The small persistent peer directory of a phone: its home, the contacts
//! that may introduce it there, and where each is reached.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use oikome_discovery::{PeerDirectory, PeerInfo};
use serde::{Deserialize, Serialize};

/// A contact of home's that may introduce this phone there, with the
/// short-lived credential home signed for it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Introduction {
    pub did: String,
    pub addrs: Vec<String>,
    pub credential: String,
    /// Unix seconds.
    pub expires_at: u64,
}

impl std::fmt::Debug for Introduction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Introduction")
            .field("did", &self.did)
            .field("addrs", &self.addrs)
            .field("credential", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    home: Option<String>,
    #[serde(default)]
    introductions: Vec<Introduction>,
    #[serde(default)]
    peers: BTreeMap<String, PeerInfoState>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PeerInfoState {
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    addrs: Vec<String>,
}

/// A file-backed directory with no Full Node or catalog dependencies. The
/// file is private to the app (0600); its introductions expire within a day.
pub struct MobileDirectory {
    root: PathBuf,
    state: Mutex<State>,
}

impl std::fmt::Debug for MobileDirectory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobileDirectory")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl MobileDirectory {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, String> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let state = read(&root)?;
        Ok(Self {
            root,
            state: Mutex::new(state),
        })
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> Result<T, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let out = change(&mut state);
        save(&self.root, &state)?;
        Ok(out)
    }

    fn read_state<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(
            &self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// The data center this phone is paired with: the one peer it lets in.
    pub fn set_home(&self, did: &str) -> Result<(), String> {
        self.change(|state| state.home = Some(did.to_string()))
    }

    /// Keep `introductions` in place of the ones kept before, and where
    /// each contact is reached.
    pub fn keep_introductions(&self, introductions: Vec<Introduction>) -> Result<(), String> {
        self.change(|state| {
            for introduction in &introductions {
                let peer = state.peers.entry(introduction.did.clone()).or_default();
                if !introduction.addrs.is_empty() {
                    peer.addrs = introduction.addrs.clone();
                }
            }
            state.introductions = introductions;
        })
    }

    /// Introductions that have not expired at `now` (Unix seconds).
    pub fn introductions(&self, now: u64) -> Vec<Introduction> {
        self.read_state(|state| {
            state
                .introductions
                .iter()
                .filter(|introduction| introduction.expires_at > now)
                .cloned()
                .collect()
        })
    }

    /// Forget the home, its introductions and every address.
    pub fn clear(&self) -> Result<(), String> {
        self.change(|state| *state = State::default())
    }
}

fn path(root: &Path) -> PathBuf {
    root.join("peers.json")
}

fn read(root: &Path) -> Result<State, String> {
    match std::fs::read(path(root)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn save(root: &Path, state: &State) -> Result<(), String> {
    let path = path(root);
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|e| e.to_string())?;
        file.write_all(&bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(tmp, path).map_err(|e| e.to_string())
}

impl PeerDirectory for MobileDirectory {
    fn refresh(&self) -> Result<(), String> {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = read(&self.root)?;
        Ok(())
    }

    /// Home, which may connect back while a contact introduces this phone,
    /// and the contacts that may introduce it, its only meeting points.
    fn contact_dids(&self) -> Vec<String> {
        self.read_state(|state| {
            let mut dids: BTreeSet<String> = state
                .introductions
                .iter()
                .map(|introduction| introduction.did.clone())
                .collect();
            dids.extend(state.home.clone());
            dids.into_iter().collect()
        })
    }

    fn record_peer(&self, did: &str, endpoint: &str) -> Result<(), String> {
        self.change(|state| {
            let peer = state.peers.entry(did.to_string()).or_default();
            peer.endpoint = endpoint.to_string();
        })
    }

    fn record_peer_addrs(
        &self,
        did: &str,
        addrs: &[String],
        _said_at_ms: u64,
    ) -> Result<(), String> {
        self.change(|state| {
            let peer = state.peers.entry(did.to_string()).or_default();
            peer.addrs = addrs.to_vec();
        })
    }

    fn peer(&self, did: &str) -> Option<PeerInfo> {
        self.read_state(|state| {
            state.peers.get(did).map(|peer| PeerInfo {
                endpoint: peer.endpoint.clone(),
                addrs: peer.addrs.clone(),
            })
        })
    }

    fn state_dir(&self) -> PathBuf {
        self.root.clone()
    }
}
