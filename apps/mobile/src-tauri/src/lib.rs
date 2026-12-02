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

//! The iOS application shell. For now it only proves the connection: pair
//! from a QR's text on the home's Wi-Fi, then read a Home card from the home
//! data center over libp2p. The phone's identity and grant live in memory
//! until the keychain holds them.

use std::sync::Arc;

use oikome_device::{
    read_home_card, HomeCardRead, MobileDirectory, MobileSession, PairingOffer, Route,
};
use oikome_identity::NodeIdentity;
use tauri::Manager;

struct AppState {
    identity: Arc<NodeIdentity>,
    directory: Arc<MobileDirectory>,
    session: tokio::sync::Mutex<Option<MobileSession>>,
}

/// Pair with the data center the QR names; its name.
#[tauri::command]
async fn pair(qr: String, state: tauri::State<'_, AppState>) -> Result<String, String> {
    let offer = PairingOffer::read(&qr).map_err(|e| e.reason().to_string())?;
    let pairing = MobileSession::pair(&offer, "iPhone", state.identity.clone(), &state.directory)
        .await
        .map_err(|e| e.reason().to_string())?;
    let name = pairing.home_name.clone();
    let session = MobileSession::start(
        pairing,
        state.identity.clone(),
        state.directory.clone(),
        MobileSession::phone_config(),
    )
    .await
    .map_err(|e| e.to_string())?;
    *state.session.lock().await = Some(session);
    Ok(name)
}

/// Read the first chart card on Home over libp2p only.
#[tauri::command]
async fn read_home(state: tauri::State<'_, AppState>) -> Result<HomeCardRead, String> {
    let session = state.session.lock().await;
    let session = session.as_ref().ok_or_else(|| "pair first".to_string())?;
    read_home_card(session, Route::PeerToPeer)
        .await
        .map_err(|e| e.to_string())
}

/// Start the application (the iOS entry point calls this too).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let built = tauri::Builder::default()
        .setup(|app| {
            let root = app.path().app_data_dir()?.join("device");
            let directory = Arc::new(MobileDirectory::open(root)?);
            let identity = Arc::new(NodeIdentity::generate()?);
            app.manage(AppState {
                identity,
                directory,
                session: tokio::sync::Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![pair, read_home])
        .run(tauri::generate_context!());
    if let Err(error) = built {
        eprintln!("Oikome could not start: {error}");
        std::process::exit(1);
    }
}
