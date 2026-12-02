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

//! The phone's connection check, built for the iOS Simulator and run in it
//! (`xcrun simctl spawn`) by `apps/mobile/scripts/simulator-check.mjs`: pair
//! with a QR's text on the home's network, then read the first chart card on
//! Home over libp2p only, never the Flight endpoint, and print one line of
//! JSON saying what was read and over which connection. Nothing secret is
//! printed: the QR's file is read once and removed.
//!
//! - `OIKOME_PHONE_DIR`: the phone's state directory.
//! - `OIKOME_PAIRING_QR_FILE`: a file holding the QR's text.
//! - `OIKOME_PHONE_LISTEN`: where the phone listens (default loopback, so the
//!   check opens nothing on the computer's network).

use std::sync::Arc;

use oikome_device::{read_home_card, MobileDirectory, MobileSession, PairingOffer, Route};
use oikome_identity::NodeIdentity;

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

async fn check() -> Result<serde_json::Value, String> {
    let dir = env("OIKOME_PHONE_DIR")?;
    let qr_file = env("OIKOME_PAIRING_QR_FILE")?;
    let qr = std::fs::read_to_string(&qr_file).map_err(|e| format!("the QR file: {e}"))?;
    std::fs::remove_file(&qr_file).map_err(|e| format!("the QR file: {e}"))?;

    let identity = Arc::new(NodeIdentity::generate().map_err(|e| e.to_string())?);
    let directory = Arc::new(MobileDirectory::open(&dir)?);
    let offer = PairingOffer::read(&qr).map_err(|e| e.to_string())?;
    let pairing = MobileSession::pair(&offer, "Simulator iPhone", identity.clone(), &directory)
        .await
        .map_err(|e| format!("pairing: {e}"))?;

    let mut config = MobileSession::phone_config();
    config.listen = std::env::var("OIKOME_PHONE_LISTEN")
        .unwrap_or_else(|_| "/ip4/127.0.0.1/tcp/0".to_string())
        .parse()
        .map_err(|e| format!("OIKOME_PHONE_LISTEN: {e:?}"))?;
    let session = MobileSession::start(pairing, identity.clone(), directory, config)
        .await
        .map_err(|e| e.to_string())?;
    let read = read_home_card(&session, Route::PeerToPeer)
        .await
        .map_err(|e| format!("reading Home: {e}"))?;
    // The same way, an operation off the device list is refused.
    let refused = match session
        .call(
            Route::PeerToPeer,
            "run_sql",
            serde_json::json!({ "sql": "SELECT 1" }),
        )
        .await
    {
        Ok(_) => "allowed".to_string(),
        Err(error) => error.reason().to_string(),
    };
    Ok(serde_json::json!({
        "phone": identity.did().to_string(),
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "listen": session.listen_addrs().iter().map(ToString::to_string).collect::<Vec<_>>(),
        "flightEndpointUsedForReads": false,
        "read": read,
        "runSql": refused,
    }))
}

#[tokio::main]
async fn main() {
    match check().await {
        Ok(report) => println!("phone-check: {report}"),
        Err(error) => {
            println!("phone-check-failed: {error}");
            std::process::exit(1);
        }
    }
}
