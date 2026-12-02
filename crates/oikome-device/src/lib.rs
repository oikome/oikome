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

//! The lightweight Rust client embedded in the iOS app: it pairs with the
//! owner's data center once on its Wi-Fi, then reads it through the
//! device-only API from anywhere, over libp2p when away from home. No Full
//! Node, catalog or query engine is compiled in.

mod check;
mod directory;
mod session;

pub use check::{read_home_card, HomeCardRead, PathStep};
pub use directory::{Introduction, MobileDirectory};
pub use oikome_discovery::{DiscoveryConfig, Multiaddr, PeerConnection};
pub use session::{MobileSession, Pairing, PairingOffer, Route, SessionError};
