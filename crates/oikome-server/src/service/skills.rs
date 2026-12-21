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

//! `oikome.list_skills` and `oikome.get_skill` (Agents › Skills): a
//! contact's node lists the skills this node's owner shows its owner, and
//! gets one, files and all.

use oikome_identity::ucan::Ucan;
use oikome_network::protocol::{
    GetSkillRequest, ListSkillsRequest, ListSkillsResponse, MAX_SKILLS_BODY_BYTES,
};

use super::*;

impl OikomeFlightService {
    /// The caller's UCAN for a skills call: one it issued to this node
    /// and still valid. It grants nothing; being a contact is what counts.
    fn skills_token(&self, entry: &mut AccessEntry, caller: &Caller) -> Result<(), Status> {
        let refused = |entry: &mut AccessEntry, reason: &str| {
            entry.reason = Some(reason.to_string());
            Status::unauthenticated("authentication failed")
        };
        let Ok(ucan) = Ucan::decode(&caller.ucan) else {
            return Err(refused(entry, "malformed UCAN"));
        };
        if ucan.verify_signature().is_err() {
            return Err(refused(entry, "UCAN signature"));
        }
        let payload = ucan.payload();
        if payload.iss != caller.did || &payload.aud != self.identity.did() {
            return Err(refused(entry, "UCAN not from the caller to this node"));
        }
        if payload.exp < oikome_identity::unix_now() {
            return Err(refused(entry, "UCAN expired"));
        }
        Ok(())
    }

    fn skills_api(&self) -> Result<&oikome_api::Api, Status> {
        self.device_api
            .as_ref()
            .ok_or_else(|| Status::unimplemented("skills are not served here"))
    }

    /// The skills this node's owner shows the calling contact.
    pub(super) async fn list_skills(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_SKILLS_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_LIST_SKILLS, &body)?;
        self.skills_token(entry, &caller)?;
        entry.merge = true;
        let api = self.skills_api()?;
        let req: ListSkillsRequest = serde_json::from_slice(&body)
            .map_err(|_| Status::invalid_argument("not a list_skills request"))?;
        let skills = api
            .skills_for_contact(caller.did.as_str(), req)
            .await
            .map_err(|e| {
                entry.reason = Some(e.message.clone());
                device::status(e)
            })?;
        serde_json::to_vec(&ListSkillsResponse { skills })
            .map_err(|e| Status::internal(e.to_string()))
    }

    /// One skill this node's owner shows the calling contact: its listing,
    /// then its files' bytes in the listing's order.
    pub(super) async fn get_skill(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<FlightStream<arrow_flight::Result>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_SKILLS_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_GET_SKILL, &body)?;
        self.skills_token(entry, &caller)?;
        let api = self.skills_api()?;
        let req: GetSkillRequest = serde_json::from_slice(&body)
            .map_err(|_| Status::invalid_argument("not a get_skill request"))?;
        entry.detail = Some(req.name.clone());
        let (skill, files) = api
            .skill_for_contact(caller.did.as_str(), &req.name)
            .await
            .map_err(|e| {
                entry.reason = Some(e.message.clone());
                device::status(e)
            })?;
        let mut results =
            vec![serde_json::to_vec(&skill).map_err(|e| Status::internal(e.to_string()))?];
        for file in files {
            results.extend(file.chunks(FILE_CHUNK_BYTES).map(<[u8]>::to_vec));
        }
        Ok(stream::iter(
            results
                .into_iter()
                .map(|body| Ok(arrow_flight::Result { body: body.into() })),
        )
        .boxed())
    }
}
