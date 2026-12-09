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

//! `oikome.deliver_invite` (#37): a contact's node hands this one an invite
//! it made for it, which then waits here as a pasted one does.

use oikome_network::protocol::{
    DeliverInviteRequest, MAX_INVITE_BODY_BYTES, METHOD_DELIVER_INVITE,
};

use super::*;

impl OikomeFlightService {
    /// Keep the invite in the request, signed by its sender over its own
    /// token. Only a contact's, and only one it made for this node.
    pub(super) async fn deliver_invite(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_INVITE_BODY_BYTES {
            return Err(Status::invalid_argument("request too large"));
        }
        let caller = self.authenticate(entry, &request, METHOD_DELIVER_INVITE, &body)?;
        let Some(api) = &self.device_api else {
            return Err(Status::unimplemented("invites are not taken here"));
        };
        let req: DeliverInviteRequest =
            serde_json::from_slice(&body).map_err(|_| Status::invalid_argument("not an invite"))?;
        // A refusal says why, as the device API's do, so a sender turned
        // away because too many invites wait here can say so.
        api.receive_invite(&caller.did, &caller.ucan, &req.code)
            .await
            .map_err(|e| {
                entry.reason = Some(e.message.clone());
                device::status(e)
            })?;
        Ok(b"{}".to_vec())
    }
}
