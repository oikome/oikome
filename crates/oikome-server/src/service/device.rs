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

//! The signed, UCAN-gated owner-device API over Arrow Flight.

use arrow_flight::Action;
use oikome_api::{
    AnalysisChart, AnalysisValues, Api, ApiError, Caller as ApiCaller, CountReadsByOthers,
    DailyTotalsOf, Empty, ErrorCode, FileRef, ListAccess, ListFiles, ListShares, PairDeviceRequest,
    PluginRead, ReadFileRows, ReadRow, ReadRows, Rows, Search, SpaceRef,
};
use oikome_identity::ucan::{self, VerifyOptions};
use oikome_identity::{unix_now, Capability};
use oikome_node::AccessEntry;
use oikome_protocol::{
    encode_device_reply, DeviceCall, DeviceFailure, DeviceReply, DEVICE_PROTOCOL_VERSION,
    MAX_DEVICE_BODY_BYTES, METHOD_DEVICE, METHOD_PAIR_DEVICE,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use subtle::ConstantTimeEq;
use tonic::{Request, Status};

use super::{Caller, OikomeFlightService};

const JSON: &str = "application/json";
const ARROW: &str = "application/vnd.apache.arrow.stream";

fn failure(error: ApiError) -> DeviceFailure {
    DeviceFailure {
        code: match error.code {
            ErrorCode::Invalid => "invalid",
            ErrorCode::Unauthenticated => "unauthenticated",
            ErrorCode::PermissionDenied => "permission_denied",
            ErrorCode::NotFound => "not_found",
            ErrorCode::Conflict => "conflict",
            ErrorCode::Internal => "internal",
        }
        .to_string(),
        message: error.message,
        reason: error.reason,
        params: error.params,
    }
}

pub(super) fn status(error: ApiError) -> Status {
    let code = match error.code {
        ErrorCode::Invalid => tonic::Code::InvalidArgument,
        ErrorCode::Unauthenticated => tonic::Code::Unauthenticated,
        ErrorCode::PermissionDenied => tonic::Code::PermissionDenied,
        ErrorCode::NotFound => tonic::Code::NotFound,
        ErrorCode::Conflict => tonic::Code::AlreadyExists,
        ErrorCode::Internal => tonic::Code::Internal,
    };
    let fallback = error.message.clone();
    Status::new(
        code,
        serde_json::to_string(&failure(error)).unwrap_or(fallback),
    )
}

fn parse<T: DeserializeOwned>(value: &serde_json::Value) -> Result<T, ApiError> {
    serde_json::from_value(value.clone()).map_err(|e| ApiError::invalid(format!("request: {e}")))
}

fn reply(content_type: &str, body: Vec<u8>, truncated: bool) -> Result<Vec<u8>, Status> {
    encode_device_reply(
        &DeviceReply {
            content_type: content_type.to_string(),
            truncated,
            start: None,
            total: None,
        },
        &body,
    )
    .map_err(|e| Status::internal(e.to_string()))
}

fn json<T: Serialize>(value: T) -> Result<Vec<u8>, Status> {
    reply(
        JSON,
        serde_json::to_vec(&value).map_err(|e| Status::internal(e.to_string()))?,
        false,
    )
}

fn arrow(rows: Rows) -> Result<Vec<u8>, Status> {
    reply(ARROW, rows.ipc, rows.truncated)
}

fn original(reply: oikome_api::Original) -> Result<Vec<u8>, Status> {
    encode_device_reply(
        &DeviceReply {
            content_type: reply.content_type.to_string(),
            truncated: false,
            start: Some(reply.start),
            total: Some(reply.total),
        },
        &reply.bytes,
    )
    .map_err(|e| Status::internal(e.to_string()))
}

impl OikomeFlightService {
    /// Attach the API shared with the owner's local web app.
    pub fn with_device_api(mut self, api: Api) -> Self {
        self.device_api = Some(api);
        self
    }

    fn api(&self) -> Result<Api, Status> {
        self.device_api.clone().ok_or_else(|| {
            status(ApiError::new(
                ErrorCode::Internal,
                "the device API is unavailable",
            ))
        })
    }

    async fn authorize_device(
        &self,
        entry: &mut AccessEntry,
        caller: &Caller,
    ) -> Result<ApiCaller, Status> {
        self.catalog.refresh().map_err(|_| {
            status(ApiError::new(
                ErrorCode::Internal,
                "the device registry is unavailable",
            ))
        })?;
        let verified = ucan::verify(
            &caller.ucan,
            &VerifyOptions {
                root: self.identity.did(),
                audience: &caller.did,
                required: &Capability::device(self.identity.did()),
                now: unix_now(),
                revoked: &self.catalog.revoked_ucans(),
            },
        )
        .map_err(|error| {
            let reason = match error {
                ucan::UcanError::Revoked(_) => "device_removed",
                ucan::UcanError::Expired => "device_grant_expired",
                _ => "device_unauthenticated",
            };
            status(
                ApiError::permission_denied("this device cannot read the data center")
                    .because(reason),
            )
        })?;
        entry.token_id = Some(verified.id.clone());
        let caller = ApiCaller::OwnerDevice {
            did: caller.did.to_string(),
            token_id: verified.id,
        };
        self.api()?
            .this_device(&caller, Empty {})
            .await
            .map_err(status)?;
        self.api()?
            .touch_device(&caller_did(&caller))
            .map_err(status)?;
        Ok(caller)
    }

    async fn pair(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_DEVICE_BODY_BYTES {
            return Err(status(ApiError::invalid(
                "the pairing request is too large",
            )));
        }
        let caller = self.authenticate(entry, &request, METHOD_PAIR_DEVICE, &body)?;
        let req: PairDeviceRequest = serde_json::from_slice(&body)
            .map_err(|e| status(ApiError::invalid(format!("pairing request: {e}"))))?;
        if req.device_did != caller.did.to_string()
            || !bool::from(req.secret.as_bytes().ct_eq(caller.ucan.as_bytes()))
        {
            return Err(status(
                ApiError::permission_denied("the pairing request does not match this device")
                    .because("pairing_invalid"),
            ));
        }
        let paired = self
            .api()?
            .redeem_device_pairing(req)
            .await
            .map_err(status)?;
        json(paired)
    }

    async fn device(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let body = request.get_ref().body.clone();
        if body.len() > MAX_DEVICE_BODY_BYTES {
            return Err(status(ApiError::invalid("the device request is too large")));
        }
        let caller = self.authenticate(entry, &request, METHOD_DEVICE, &body)?;
        let call: DeviceCall = serde_json::from_slice(&body)
            .map_err(|e| status(ApiError::invalid(format!("device request: {e}"))))?;
        entry.method = format!("device:{}", call.operation);
        if call.protocol != DEVICE_PROTOCOL_VERSION {
            return Err(status(
                ApiError::new(
                    ErrorCode::Conflict,
                    "the phone and data center use incompatible device protocols",
                )
                .because("mobile_protocol_incompatible")
                .with("update", "phone")
                .with("offeredProtocol", call.protocol.to_string())
                .with("supportedProtocols", DEVICE_PROTOCOL_VERSION.to_string()),
            ));
        }
        let caller = self.authorize_device(entry, &caller).await?;
        self.dispatch(entry, caller, call).await
    }

    async fn dispatch(
        &self,
        entry: &mut AccessEntry,
        caller: ApiCaller,
        call: DeviceCall,
    ) -> Result<Vec<u8>, Status> {
        let api = self.api()?;
        macro_rules! json_op {
            ($method:ident, $request:ty) => {{
                let request: $request = parse(&call.body).map_err(status)?;
                json(api.$method(&caller, request).await.map_err(status)?)
            }};
            (boxed $method:ident, $request:ty) => {{
                let request: $request = parse(&call.body).map_err(status)?;
                json(
                    Box::pin(api.$method(&caller, request))
                        .await
                        .map_err(status)?,
                )
            }};
        }

        macro_rules! space {
            ($request:ty) => {{
                let request: $request = parse(&call.body).map_err(status)?;
                entry.spaces = vec![request.space.clone()];
                request
            }};
        }
        match call.operation.as_str() {
            "node_info" => json_op!(node_info, Empty),
            "this_device" => json_op!(this_device, Empty),
            "network" => json_op!(network, Empty),
            "device_introductions" => json_op!(device_introductions, Empty),
            "list_spaces" => json_op!(list_spaces, Empty),
            "list_storages" => json_op!(list_storages, Empty),
            "list_sources" => json_op!(list_sources, Empty),
            "list_shares" => json_op!(list_shares, ListShares),
            "list_access" => json_op!(list_access, ListAccess),
            "count_reads_by_others" => json_op!(count_reads_by_others, CountReadsByOthers),
            "list_contacts" => json_op!(list_contacts, Empty),
            "list_plugins" => json_op!(list_plugins, Empty),
            "daily_totals" => {
                let request: DailyTotalsOf = space!(DailyTotalsOf);
                json(api.daily_totals(&caller, request).await.map_err(status)?)
            }
            "file_analysis" => {
                let request: SpaceRef = space!(SpaceRef);
                json(
                    Box::pin(api.file_analysis(&caller, request))
                        .await
                        .map_err(status)?,
                )
            }
            "analysis_chart" => {
                let request: AnalysisChart = space!(AnalysisChart);
                json(
                    Box::pin(api.analysis_chart(&caller, request))
                        .await
                        .map_err(status)?,
                )
            }
            "analysis_values" => {
                let request: AnalysisValues = space!(AnalysisValues);
                json(
                    Box::pin(api.analysis_values(&caller, request))
                        .await
                        .map_err(status)?,
                )
            }
            "plugin_read" => {
                let request: PluginRead = space!(PluginRead);
                arrow(api.plugin_read(&caller, request).await.map_err(status)?)
            }
            "list_tables" => {
                let request: SpaceRef = space!(SpaceRef);
                json(api.list_tables(&caller, request).await.map_err(status)?)
            }
            "read_rows" => {
                let request: ReadRows = space!(ReadRows);
                arrow(api.read_rows(&caller, request).await.map_err(status)?)
            }
            "read_row" => {
                let request: ReadRow = space!(ReadRow);
                arrow(api.read_row(&caller, request).await.map_err(status)?)
            }
            "search" => {
                let request: Search = parse(&call.body).map_err(status)?;
                entry.spaces = request.collection.clone().into_iter().collect();
                json(api.search(&caller, request).await.map_err(status)?)
            }
            "list_files" => {
                let request: ListFiles = space!(ListFiles);
                json(api.list_files(&caller, request).await.map_err(status)?)
            }
            "read_file" => {
                let request: FileRef = space!(FileRef);
                json(api.read_file(&caller, request).await.map_err(status)?)
            }
            "read_file_rows" => {
                let request: ReadFileRows = space!(ReadFileRows);
                arrow(api.read_file_rows(&caller, request).await.map_err(status)?)
            }
            "file_thumbnail" => {
                let request: FileRef = space!(FileRef);
                reply(
                    "image/jpeg",
                    api.file_thumbnail(&caller, request).await.map_err(status)?,
                    false,
                )
            }
            "file_preview" => {
                let request: FileRef = space!(FileRef);
                original(api.file_preview(&caller, request).await.map_err(status)?)
            }
            "file_original" => {
                #[derive(serde::Deserialize)]
                struct OriginalRequest {
                    space: String,
                    path: String,
                    range: Option<(u64, Option<u64>)>,
                }
                let request: OriginalRequest = parse(&call.body).map_err(status)?;
                entry.spaces = vec![request.space.clone()];
                original(
                    api.file_original(
                        &caller,
                        FileRef {
                            space: request.space,
                            path: request.path,
                        },
                        request.range,
                    )
                    .await
                    .map_err(status)?,
                )
            }
            "file_export" => {
                #[derive(serde::Deserialize)]
                struct ExportRequest {
                    space: String,
                    path: String,
                    range: Option<(u64, Option<u64>)>,
                }
                let request: ExportRequest = parse(&call.body).map_err(status)?;
                entry.spaces = vec![request.space.clone()];
                original(
                    api.file_export(
                        &caller,
                        FileRef {
                            space: request.space,
                            path: request.path,
                        },
                        request.range,
                    )
                    .await
                    .map_err(status)?,
                )
            }
            "disconnect_device" => json_op!(disconnect_device, Empty),
            _ => Err(status(
                ApiError::permission_denied("this operation is not available to an owner's device")
                    .because("device_operation_not_allowed")
                    .with("operation", call.operation),
            )),
        }
    }

    /// Redeem a pairing QR. The one-time secret takes the UCAN header's place in the request digest.
    pub(super) async fn pair_device_action(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let result = self.pair(entry, request).await;
        explain(entry, &result);
        result
    }

    /// Serve one owner-device API action.
    pub(super) async fn device_action(
        &self,
        entry: &mut AccessEntry,
        request: Request<Action>,
    ) -> Result<Vec<u8>, Status> {
        let result = self.device(entry, request).await;
        explain(entry, &result);
        result
    }
}

/// Activity says why a device request was refused in the reason's words,
/// not the structured message the phone reads.
fn explain(entry: &mut AccessEntry, result: &Result<Vec<u8>, Status>) {
    if let Err(status) = result {
        if let Ok(failure) = serde_json::from_str::<DeviceFailure>(status.message()) {
            entry.reason = Some(failure.reason.unwrap_or(failure.message));
        }
    }
}

fn caller_did(caller: &ApiCaller) -> String {
    match caller {
        ApiCaller::OwnerDevice { did, .. } => did.clone(),
        _ => unreachable!(),
    }
}
