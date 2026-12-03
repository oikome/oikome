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

//! The iOS application shell: shared screens over the native device session.

mod commands;
mod keychain;
mod protocols;
mod state;

use oikome_device::{MobileDirectory, MobileSession};
pub use state::{AppState, PhoneStatus};
use tauri::Manager;

/// Start the application (the iOS entry point calls this too).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    let builder = builder
        .setup(|app| {
            let root = app.path().app_data_dir()?.join("device");
            let directory = std::sync::Arc::new(MobileDirectory::open(root)?);
            let (identity, keychain_error) = match keychain::identity() {
                Ok(identity) => (identity, None),
                Err(error) => (
                    std::sync::Arc::new(oikome_identity::NodeIdentity::generate()?),
                    Some(error),
                ),
            };
            app.manage(AppState::new(identity, directory));
            let state = app.state::<AppState>();
            let mut restored = None;
            if let Some(error) = keychain_error {
                eprintln!("Oikome could not read the iOS Keychain: {error}");
                state.status.blocking_lock().reason = "keychain_failed".to_string();
            } else {
                match keychain::pairing() {
                    Ok(pairing) => restored = pairing,
                    Err(error) => {
                        eprintln!("Oikome could not restore the iOS Keychain grant: {error}");
                        state.status.blocking_lock().reason = "keychain_failed".to_string();
                    }
                }
            }
            // Debug builds only: pair from a QR given at launch, as UI tests
            // pass launch arguments, so the simulator can be driven without
            // a camera or taps.
            #[cfg(debug_assertions)]
            if restored.is_none() {
                if let Ok(qr) = std::env::var("OIKOME_DEBUG_PAIRING_QR") {
                    let handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        let state = handle.state::<AppState>();
                        if let Err(error) = commands::pair_with(&state, &qr).await {
                            eprintln!(
                                "Oikome could not pair from OIKOME_DEBUG_PAIRING_QR: {error:?}"
                            );
                        }
                    });
                }
            }
            // Debug builds only: open a page of this app at launch.
            #[cfg(debug_assertions)]
            if let (Ok(route), Some(window)) = (
                std::env::var("OIKOME_DEBUG_ROUTE"),
                app.get_webview_window("main"),
            ) {
                let current = window.url()?;
                match current.join(&route) {
                    // `tauri://localhost` has an opaque origin, so compare its parts.
                    Ok(url)
                        if url.scheme() == current.scheme()
                            && url.host_str() == current.host_str()
                            && url.port() == current.port() =>
                    {
                        window.navigate(url)?
                    }
                    _ => eprintln!("Oikome ignored OIKOME_DEBUG_ROUTE: not a page of this app"),
                }
            }
            if let Some(pairing) = restored {
                let started = tauri::async_runtime::block_on(MobileSession::start(
                    pairing.clone(),
                    state.identity.clone(),
                    state.directory.clone(),
                    MobileSession::phone_config(),
                ));
                match started {
                    Ok(session) => {
                        *state.session.blocking_lock() = Some(session);
                        tauri::async_runtime::block_on(state.note_success(
                            pairing.home_name,
                            None,
                            false,
                        ));
                    }
                    Err(error) => {
                        let mut status = state.status.blocking_lock();
                        status.paired = true;
                        status.home_name = pairing.home_name;
                        status.state = "offline".to_string();
                        status.reason = error.reason().to_string();
                    }
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::device_call,
            commands::phone_status,
            commands::inspect_pairing,
            commands::pair,
            commands::disconnect,
            commands::forget_home,
        ]);
    let built = protocols::register(builder).run(tauri::generate_context!());
    if let Err(error) = built {
        eprintln!("Oikome could not start: {error}");
        std::process::exit(1);
    }
}
