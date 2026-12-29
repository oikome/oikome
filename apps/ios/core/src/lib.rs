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

//! The iPhone app's core: the device session, Keychain and the web views'
//! schemes, behind one C function for Swift (`include/oikome_core.h`).
//!
//! `oikome_invoke(command, input, context, reply)` takes a command name and
//! its JSON input and calls `reply` once, on a background thread, with the
//! answer's bytes and a JSON line describing them.

mod commands;
mod keychain;
mod schemes;
mod state;

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use arrow_array::Array;
use arrow_cast::display::{ArrayFormatter, FormatOptions};
use arrow_ipc::reader::StreamReader;
use oikome_device::{MobileDirectory, MobileSession};
use oikome_protocol::DeviceFailure;
use serde::Deserialize;
use serde_json::{json, Value};
pub use state::{AppState, PhoneStatus};

/// The started app: its session state and the bundled web resources.
pub struct App {
    pub state: AppState,
    pub resources: PathBuf,
}

/// What one command answers: bytes, and a JSON line about them (for a
/// failure, the bytes are a `DeviceFailure`).
#[derive(Debug)]
pub struct Answer {
    pub ok: bool,
    pub body: Vec<u8>,
    pub meta: Value,
}

impl Answer {
    fn json(value: impl serde::Serialize) -> Self {
        Self {
            ok: true,
            body: serde_json::to_vec(&value).unwrap_or_default(),
            meta: json!({ "contentType": "application/json" }),
        }
    }

    fn failed(failure: DeviceFailure) -> Self {
        Self {
            ok: false,
            body: serde_json::to_vec(&failure).unwrap_or_default(),
            meta: json!({ "contentType": "application/json" }),
        }
    }

    fn from(result: Result<impl serde::Serialize, DeviceFailure>) -> Self {
        result.map_or_else(Self::failed, Self::json)
    }
}

const ARROW: &str = "application/vnd.apache.arrow.stream";

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static APP: OnceLock<Arc<App>> = OnceLock::new();

fn invalid(message: impl Into<String>) -> DeviceFailure {
    commands::failure("invalid", "invalid_request", message)
}

fn input<T: for<'a> Deserialize<'a>>(bytes: &[u8]) -> Result<T, DeviceFailure> {
    serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    data_dir: PathBuf,
    resources_dir: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceCall {
    operation: String,
    #[serde(default)]
    body: Value,
    /// Table rows as JSON (`rows_json`) for the native screens; the web
    /// views read the Arrow stream as the web app does.
    #[serde(default)]
    json_rows: bool,
}

#[derive(Deserialize)]
struct Qr {
    qr: String,
}

#[derive(Deserialize)]
struct SchemeRequest {
    path: String,
    range: Option<String>,
}

/// Arrow rows (`read_rows`, `read_file_rows`, …) as JSON for Swift: each
/// column's name and Arrow type, and each cell as its display text, nulls
/// as null.
fn rows_json(ipc: &[u8]) -> Result<Value, String> {
    let reader = StreamReader::try_new(ipc, None).map_err(|e| e.to_string())?;
    let columns: Vec<Value> = reader
        .schema()
        .fields()
        .iter()
        .map(|field| json!({ "name": field.name(), "type": field.data_type().to_string() }))
        .collect();
    let options = FormatOptions::default();
    let mut rows = Vec::new();
    for batch in reader {
        let batch = batch.map_err(|e| e.to_string())?;
        let cells = batch
            .columns()
            .iter()
            .map(|column| ArrayFormatter::try_new(column.as_ref(), &options).map(|f| (column, f)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        for row in 0..batch.num_rows() {
            rows.push(Value::Array(
                cells
                    .iter()
                    .map(|(column, format)| {
                        if column.is_null(row) {
                            Value::Null
                        } else {
                            Value::String(format.value(row).to_string())
                        }
                    })
                    .collect(),
            ));
        }
    }
    Ok(json!({ "columns": columns, "rows": rows }))
}

/// Read Keychain, open this phone's directory and restore its pairing.
async fn start(request: Start) -> Result<Arc<App>, DeviceFailure> {
    if let Some(app) = APP.get() {
        return Ok(app.clone());
    }
    let directory = MobileDirectory::open(request.data_dir.join("device"))
        .map_err(|e| commands::failure("internal", "directory_failed", e))?;
    let (identity, keychain_error) = match keychain::identity() {
        Ok(identity) => (identity, None),
        Err(error) => (
            Arc::new(
                oikome_identity::NodeIdentity::generate()
                    .map_err(|e| commands::failure("internal", "identity_failed", e.to_string()))?,
            ),
            Some(error),
        ),
    };
    let app = Arc::new(App {
        state: AppState::new(identity, Arc::new(directory)),
        resources: request.resources_dir,
    });
    let app = APP.get_or_init(|| app).clone();
    let state = &app.state;
    let mut restored = None;
    if let Some(error) = keychain_error {
        eprintln!("Oikome could not read the iOS Keychain: {error}");
        state.status.lock().await.reason = "keychain_failed".to_string();
    } else {
        match keychain::pairing() {
            Ok(pairing) => restored = pairing,
            Err(error) => {
                eprintln!("Oikome could not restore the iOS Keychain grant: {error}");
                state.status.lock().await.reason = "keychain_failed".to_string();
            }
        }
    }
    // Debug builds only: pair from a QR given at launch, as UI tests pass
    // launch environment, so the simulator is driven without a camera.
    #[cfg(debug_assertions)]
    if restored.is_none() {
        if let Ok(qr) = std::env::var("OIKOME_DEBUG_PAIRING_QR") {
            if let Err(error) = commands::pair_with(state, &qr).await {
                eprintln!("Oikome could not pair from OIKOME_DEBUG_PAIRING_QR: {error:?}");
            }
        }
    }
    if let Some(pairing) = restored {
        match MobileSession::start(
            pairing.clone(),
            state.identity.clone(),
            state.directory.clone(),
            MobileSession::phone_config(),
        )
        .await
        {
            Ok(session) => {
                *state.session.lock().await = Some(Arc::new(session));
                state.note_success(pairing.home_name, None, false).await;
            }
            Err(error) => {
                let mut status = state.status.lock().await;
                status.paired = true;
                status.home_name = pairing.home_name;
                status.state = "offline".to_string();
                status.reason = error.reason().to_string();
            }
        }
    }
    Ok(app)
}

/// Answer one command; `app` is the started app, if `start` has run.
pub async fn invoke(app: Option<Arc<App>>, command: &str, bytes: &[u8]) -> Answer {
    if command == "start" {
        return match input::<Start>(bytes) {
            Ok(request) => match start(request).await {
                Ok(app) => Answer::json(app.state.status.lock().await.clone()),
                Err(failure) => Answer::failed(failure),
            },
            Err(failure) => Answer::failed(failure),
        };
    }
    let Some(app) = app else {
        return Answer::failed(commands::failure(
            "internal",
            "not_started",
            "the app's core has not started",
        ));
    };
    let state = &app.state;
    match command {
        "device_call" => match input::<DeviceCall>(bytes) {
            Ok(call) => match commands::call(state, &call.operation, call.body).await {
                Ok(response) => {
                    let (content_type, body) =
                        if call.json_rows && response.reply.content_type == ARROW {
                            match rows_json(&response.body) {
                                Ok(rows) => (
                                    "application/json".to_string(),
                                    rows.to_string().into_bytes(),
                                ),
                                Err(error) => {
                                    return Answer::failed(commands::failure(
                                        "internal",
                                        "rows_unreadable",
                                        error,
                                    ))
                                }
                            }
                        } else {
                            (response.reply.content_type, response.body)
                        };
                    Answer {
                        ok: true,
                        meta: json!({
                            "contentType": content_type,
                            "truncated": response.reply.truncated,
                            "start": response.reply.start,
                            "total": response.reply.total,
                        }),
                        body,
                    }
                }
                Err(failure) => Answer::failed(failure),
            },
            Err(failure) => Answer::failed(failure),
        },
        "phone_status" => Answer::json(state.status.lock().await.clone()),
        "inspect_pairing" => {
            Answer::from(input::<Qr>(bytes).and_then(|q| commands::inspect_pairing(&q.qr)))
        }
        "pair" => match input::<Qr>(bytes) {
            Ok(q) => Answer::from(commands::pair_with(state, &q.qr).await),
            Err(failure) => Answer::failed(failure),
        },
        "disconnect" => Answer::from(commands::disconnect(state).await),
        "forget_home" => Answer::from(commands::forget(state).await),
        "file" | "plugin_page" => match input::<SchemeRequest>(bytes) {
            Ok(request) => {
                let page = if command == "file" {
                    schemes::file(state, &request.path, request.range.as_deref()).await
                } else {
                    schemes::plugin(&app.resources, &request.path).await
                };
                Answer {
                    ok: true,
                    meta: json!({ "status": page.status, "headers": page.headers }),
                    body: page.body,
                }
            }
            Err(failure) => Answer::failed(failure),
        },
        _ => Answer::failed(invalid(format!("no command {command}"))),
    }
}

/// Swift's callback: called once per `oikome_invoke`, on a background thread.
pub type Reply =
    extern "C" fn(context: *mut c_void, ok: bool, body: *const u8, len: usize, meta: *const c_char);

/// Swift's context pointer, handed back untouched to `reply`.
struct Context(*mut c_void);
// SAFETY: the pointer is never dereferenced here, only passed back to Swift's
// `reply`, which resumes a continuation that may be resumed from any thread.
unsafe impl Send for Context {}

/// Run `command` with `input` and call `reply(context, …)` once with the
/// answer.
///
/// # Safety
///
/// `command` must be a valid NUL-terminated UTF-8 string and `input` must
/// point to `len` readable bytes (or be null when `len` is 0), both for the
/// duration of this call. `reply` must be safe to call from any thread, and
/// `context` must stay valid until it is.
#[no_mangle]
pub unsafe extern "C" fn oikome_invoke(
    command: *const c_char,
    input: *const u8,
    len: usize,
    context: *mut c_void,
    reply: Reply,
) {
    // SAFETY: the caller guarantees `command` is a valid C string for this call.
    let command = unsafe { CStr::from_ptr(command) }
        .to_string_lossy()
        .into_owned();
    let bytes = if input.is_null() || len == 0 {
        Vec::new()
    } else {
        // SAFETY: the caller guarantees `len` readable bytes at `input` for this call.
        unsafe { std::slice::from_raw_parts(input, len) }.to_vec()
    };
    let context = Context(context);
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("the core's runtime starts")
    });
    runtime.spawn(async move {
        let context = context;
        let answer = invoke(APP.get().cloned(), &command, &bytes).await;
        let meta = CString::new(answer.meta.to_string()).unwrap_or_default();
        reply(
            context.0,
            answer.ok,
            answer.body.as_ptr(),
            answer.body.len(),
            meta.as_ptr(),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> Arc<App> {
        let dir = tempfile::tempdir().unwrap().keep();
        let directory = MobileDirectory::open(dir.join("device")).unwrap();
        let identity = Arc::new(oikome_identity::NodeIdentity::generate().unwrap());
        Arc::new(App {
            state: AppState::new(identity, Arc::new(directory)),
            resources: dir,
        })
    }

    fn failure(answer: &Answer) -> DeviceFailure {
        assert!(!answer.ok, "{answer:?}");
        serde_json::from_slice(&answer.body).unwrap()
    }

    #[tokio::test]
    async fn commands_need_the_core_started() {
        let answer = invoke(None, "phone_status", b"{}").await;
        assert_eq!(failure(&answer).reason.as_deref(), Some("not_started"));
    }

    #[tokio::test]
    async fn an_unpaired_phone_reads_nothing() {
        let app = app();
        let status = invoke(Some(app.clone()), "phone_status", b"{}").await;
        let status: Value = serde_json::from_slice(&status.body).unwrap();
        assert_eq!(status["state"], "unpaired");
        let call = invoke(
            Some(app),
            "device_call",
            br#"{"operation":"list_spaces","body":{}}"#,
        )
        .await;
        let refused = failure(&call);
        assert_eq!(
            (refused.code.as_str(), refused.reason.as_deref()),
            ("unauthenticated", Some("unpaired"))
        );
    }

    #[tokio::test]
    async fn a_refused_call_does_not_read_as_out_of_reach() {
        let app = app();
        let state = |app: Arc<App>| async move { app.state.status.lock().await.state.clone() };
        app.state.note_success("Home".into(), None, false).await;
        for answer in [None, Some("preview_failed")] {
            app.state.note_error(answer).await;
            assert_eq!(state(app.clone()).await, "home");
        }
        app.state.note_error(Some("unreachable")).await;
        assert_eq!(state(app.clone()).await, "offline");
        app.state.note_error(Some("device_removed")).await;
        assert_eq!(state(app).await, "removed");
    }

    #[test]
    fn rows_reach_swift_as_text_cells() {
        use arrow_array::{Int64Array, RecordBatch, StringArray};
        use arrow_schema::{DataType, Field, Schema};
        let schema = Arc::new(Schema::new(vec![
            Field::new("title", DataType::Utf8, true),
            Field::new("views", DataType::Int64, true),
        ]));
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(StringArray::from(vec![Some("Sayram"), None])),
                Arc::new(Int64Array::from(vec![Some(1200), Some(7)])),
            ],
        )
        .unwrap();
        let mut ipc = Vec::new();
        let mut writer = arrow_ipc::writer::StreamWriter::try_new(&mut ipc, &schema).unwrap();
        writer.write(&batch).unwrap();
        writer.finish().unwrap();
        drop(writer);
        assert_eq!(
            rows_json(&ipc).unwrap(),
            json!({
                "columns": [{"name": "title", "type": "Utf8"}, {"name": "views", "type": "Int64"}],
                "rows": [["Sayram", "1200"], [null, "7"]],
            })
        );
        assert!(rows_json(b"not arrow").is_err());
    }

    #[tokio::test]
    async fn unknown_commands_and_bad_input_are_refused() {
        let app = app();
        let unknown = invoke(Some(app.clone()), "run_sql", b"{}").await;
        assert_eq!(failure(&unknown).code, "invalid");
        let bad = invoke(Some(app), "inspect_pairing", b"not json").await;
        assert_eq!(failure(&bad).code, "invalid");
    }
}
