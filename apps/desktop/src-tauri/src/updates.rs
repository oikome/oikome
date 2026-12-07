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

//! Updates: checked and downloaded in the background, verified against the
//! updater key, then installed when the owner picks Restart to Update.

use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_updater::UpdaterExt;

/// A menu-bar app runs for weeks: look again this often.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);

/// Builds made for release carry the updater's endpoint and public key
/// (`apps/desktop/scripts/prepare-updater.mjs`); others never update.
fn configured(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|key| !key.trim().is_empty())
}

pub fn start(app: &AppHandle) {
    if !configured(app) {
        return;
    }
    if let Err(error) = app.plugin(tauri_plugin_updater::Builder::new().build()) {
        eprintln!("updates are off: {error}");
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        if let Some(ready) = tauri::async_runtime::block_on(fetch(&app)) {
            ask_to_restart(&app, ready);
            return;
        }
        std::thread::sleep(CHECK_EVERY);
    });
}

/// macOS: the new app has replaced this one; a restart opens it.
#[cfg(not(windows))]
type Ready = ();

/// Windows: running files cannot be replaced, so the downloaded installer
/// runs at the restart, once the data center has stopped.
#[cfg(windows)]
type Ready = (tauri_plugin_updater::Update, Vec<u8>);

/// A newer version, verified and ready to install, if there is one.
async fn fetch(app: &AppHandle) -> Option<Ready> {
    let update = app.updater().ok()?.check().await.ok()??;
    #[cfg(not(windows))]
    {
        update.download_and_install(|_, _| {}, || {}).await.ok()
    }
    #[cfg(windows)]
    {
        let bytes = update.download(|_, _| {}, || {}).await.ok()?;
        Some((update, bytes))
    }
}

fn ask_to_restart(app: &AppHandle, ready: Ready) {
    let words = crate::text::words();
    let handle = app.clone();
    app.dialog()
        .message(words.update_body)
        .title(words.update_title)
        .buttons(MessageDialogButtons::OkCancelCustom(
            words.restart.to_string(),
            words.later.to_string(),
        ))
        .show(move |restart| {
            if !restart {
                return;
            }
            crate::stop_service(&handle);
            #[cfg(not(windows))]
            {
                let () = ready;
                handle.restart();
            }
            // The installer replaces the files and opens the new version;
            // the updater exits this process once it has started it.
            #[cfg(windows)]
            {
                let (update, bytes) = ready;
                if let Err(error) = update.install(bytes) {
                    eprintln!("the update could not be installed: {error}");
                }
            }
        });
}
