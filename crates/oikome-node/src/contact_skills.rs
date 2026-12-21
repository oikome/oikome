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

//! Asking a contact's node for the skills its owner shows this one, over
//! the route a query to it takes. The calls carry a short UCAN this node
//! issues to the contact, naming no capability: the contact's node checks
//! only that the caller is one of its owner's contacts.

use oikome_engine::EngineError;
use oikome_identity::ucan::UcanBuilder;
use oikome_identity::Did;
use oikome_network::protocol::{GotSkill, SharedSkill};
use oikome_network::PeerClient;

use crate::error::SessionError;
use crate::session::OikomeSession;

/// How long the UCAN of a call to a contact for skills lasts.
const CALL_TOKEN_SECS: u64 = 300;

impl OikomeSession {
    fn skills_client(&self, contact: &str) -> Result<PeerClient, SessionError> {
        self.deny_principal("asking a contact for skills")?;
        let identity = self.engines().identity()?;
        let did = Did::parse(contact)?;
        let token = UcanBuilder::new(did.clone(), CALL_TOKEN_SECS)
            .sign(&identity)
            .map_err(|e| SessionError::Engine(EngineError::Remote(e.to_string())))?;
        Ok(PeerClient::routed(
            self.engines().peer_route(None, contact)?,
            did,
            token,
            identity,
        )
        .allow_http(self.engines().allow_http()))
    }

    /// The skills the contact `contact` shows this node's owner, telling it
    /// which of them were got before (`got`). Owner only.
    pub async fn contact_skills(
        &self,
        contact: &str,
        got: Vec<GotSkill>,
    ) -> Result<Vec<SharedSkill>, SessionError> {
        Ok(self.skills_client(contact)?.list_skills(got).await?)
    }

    /// One of those skills, its listing and its files' bytes in order, at
    /// most `max_bytes`. Owner only.
    pub async fn contact_skill(
        &self,
        contact: &str,
        name: &str,
        max_bytes: u64,
    ) -> Result<(SharedSkill, Vec<Vec<u8>>), SessionError> {
        Ok(self
            .skills_client(contact)?
            .get_skill(name, max_bytes)
            .await?)
    }
}
