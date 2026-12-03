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

//! Tauri commands exposed to the app's own screens, never to plugin frames.

use std::collections::BTreeMap;

use oikome_device::{MobileSession, PairingOffer, Route, SessionError};
use oikome_network::DeviceResponse;
use oikome_protocol::DeviceFailure;
use serde::Serialize;

use crate::{keychain, AppState};

fn failure(code: &str, reason: &str, message: impl Into<String>) -> DeviceFailure {
    DeviceFailure {
        code: code.to_string(),
        message: message.into(),
        reason: Some(reason.to_string()),
        params: BTreeMap::new(),
    }
}

fn session_error(error: SessionError) -> DeviceFailure {
    match error {
        SessionError::Refused(failure) => failure,
        SessionError::Unreachable(message) => failure("network", "unreachable", message),
    }
}

pub async fn call(
    state: &AppState,
    operation: &str,
    body: serde_json::Value,
) -> Result<DeviceResponse, DeviceFailure> {
    let session = state.session.lock().await;
    let Some(session) = session.as_ref() else {
        return Err(failure(
            "unauthenticated",
            "unpaired",
            "pair with the data center first",
        ));
    };
    match session.call(Route::Any, operation, body).await {
        Ok(response) => {
            let away = !session.path().await.is_empty();
            let version = (operation == "node_info")
                .then(|| serde_json::from_slice::<serde_json::Value>(&response.body).ok())
                .flatten()
                .and_then(|info| info["version"].as_str().map(str::to_string));
            state
                .note_success(session.pairing().home_name.clone(), version, away)
                .await;
            Ok(response)
        }
        Err(error) => {
            let failure = session_error(error);
            state
                .note_error(failure.reason.as_deref().unwrap_or("unreachable"))
                .await;
            Err(failure)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    content_type: String,
    truncated: bool,
    start: Option<u64>,
    total: Option<u64>,
    body: Vec<u8>,
}

impl From<DeviceResponse> for Reply {
    fn from(response: DeviceResponse) -> Self {
        Self {
            content_type: response.reply.content_type,
            truncated: response.reply.truncated,
            start: response.reply.start,
            total: response.reply.total,
            body: response.body,
        }
    }
}

#[tauri::command]
pub async fn device_call(
    operation: String,
    body: serde_json::Value,
    state: tauri::State<'_, AppState>,
) -> Result<Reply, DeviceFailure> {
    call(&state, &operation, body).await.map(Reply::from)
}

#[tauri::command]
pub async fn phone_status(
    state: tauri::State<'_, AppState>,
) -> Result<crate::PhoneStatus, DeviceFailure> {
    Ok(state.status.lock().await.clone())
}

#[tauri::command]
pub fn inspect_pairing(qr: String) -> Result<String, DeviceFailure> {
    PairingOffer::read(&qr)
        .map(|offer| offer.home_name().to_string())
        .map_err(session_error)
}

#[tauri::command]
pub async fn pair(qr: String, state: tauri::State<'_, AppState>) -> Result<(), DeviceFailure> {
    pair_with(&state, &qr).await
}

/// Pair with the data center a QR names and keep the grant in Keychain.
pub async fn pair_with(state: &AppState, qr: &str) -> Result<(), DeviceFailure> {
    let offer = PairingOffer::read(qr).map_err(session_error)?;
    let pairing = MobileSession::pair(&offer, "iPhone", state.identity.clone(), &state.directory)
        .await
        .map_err(session_error)?;
    let session = MobileSession::start(
        pairing.clone(),
        state.identity.clone(),
        state.directory.clone(),
        MobileSession::phone_config(),
    )
    .await
    .map_err(session_error)?;
    keychain::save_pairing(&pairing).map_err(|e| failure("internal", "keychain_failed", e))?;
    let name = pairing.home_name.clone();
    *state.session.lock().await = Some(session);
    state.note_success(name, None, false).await;
    Ok(())
}

#[tauri::command]
pub async fn disconnect(state: tauri::State<'_, AppState>) -> Result<(), DeviceFailure> {
    call(&state, "disconnect_device", serde_json::json!({})).await?;
    forget(&state).await
}

/// Forget the data center on this phone only, when it cannot be reached to
/// revoke the grant: the owner removes the phone in My devices instead.
#[tauri::command]
pub async fn forget_home(state: tauri::State<'_, AppState>) -> Result<(), DeviceFailure> {
    forget(&state).await
}

async fn forget(state: &AppState) -> Result<(), DeviceFailure> {
    *state.session.lock().await = None;
    keychain::delete_pairing().map_err(|e| failure("internal", "keychain_failed", e))?;
    state
        .directory
        .clear()
        .map_err(|e| failure("internal", "directory_failed", e))?;
    *state.status.lock().await = crate::PhoneStatus::unpaired();
    Ok(())
}
