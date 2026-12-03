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

//! Native session and the connection state shown by the shared screens.

use std::sync::Arc;

use oikome_device::{MobileDirectory, MobileSession};
use oikome_identity::NodeIdentity;
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneStatus {
    pub paired: bool,
    pub debug: bool,
    pub home_name: String,
    pub device_name: String,
    pub app_version: String,
    pub home_version: String,
    pub state: String,
    pub reason: String,
}

impl PhoneStatus {
    pub fn unpaired() -> Self {
        Self {
            paired: false,
            debug: cfg!(debug_assertions),
            home_name: String::new(),
            device_name: "iPhone".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            home_version: String::new(),
            state: "unpaired".to_string(),
            reason: String::new(),
        }
    }
}

pub struct AppState {
    pub identity: Arc<NodeIdentity>,
    pub directory: Arc<MobileDirectory>,
    pub session: tokio::sync::Mutex<Option<MobileSession>>,
    pub status: tokio::sync::Mutex<PhoneStatus>,
}

impl AppState {
    pub fn new(identity: Arc<NodeIdentity>, directory: Arc<MobileDirectory>) -> Self {
        Self {
            identity,
            directory,
            session: tokio::sync::Mutex::new(None),
            status: tokio::sync::Mutex::new(PhoneStatus::unpaired()),
        }
    }

    pub async fn note_success(&self, home_name: String, home_version: Option<String>, away: bool) {
        let mut status = self.status.lock().await;
        status.paired = true;
        status.home_name = home_name;
        if let Some(version) = home_version {
            status.home_version = version;
        }
        status.state = if away {
            "away".to_string()
        } else {
            "home".to_string()
        };
        status.reason.clear();
    }

    pub async fn note_error(&self, reason: &str) {
        let mut status = self.status.lock().await;
        status.reason = reason.to_string();
        match reason {
            "device_removed" | "device_grant_expired" => status.state = "removed".to_string(),
            "mobile_protocol_incompatible" => status.state = "incompatible".to_string(),
            "pairing_invalid" | "pairing_expired" | "pairing_used" => {
                status.state = "unpaired".to_string()
            }
            _ => status.state = "offline".to_string(),
        }
    }
}
