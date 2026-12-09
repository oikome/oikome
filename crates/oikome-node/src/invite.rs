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

//! Handing a contact the invite made for it (#37), over the route a query
//! to its node takes: on this network, or across networks as 3.12 reaches
//! it.

use oikome_identity::Did;
use oikome_network::{Delivered, PeerClient};

use crate::error::SessionError;
use crate::session::OikomeSession;

impl OikomeSession {
    /// Hand the node `to` the invite `code`, made for it with `token`. Its
    /// node keeps it waiting, turns it away because too many wait there, or
    /// refuses it. Owner only.
    pub async fn deliver_invite(
        &self,
        to: &str,
        token: &str,
        code: &str,
    ) -> Result<Delivered, SessionError> {
        self.deny_principal("delivering an invite")?;
        let client = PeerClient::routed(
            self.engines().peer_route(None, to)?,
            Did::parse(to)?,
            token.to_string(),
            self.engines().identity()?,
        )
        .allow_http(self.engines().allow_http());
        Ok(client.deliver_invite(code).await?)
    }
}
