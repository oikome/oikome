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

//! The owner's HTTP API (`oikome serve --web`, architecture v3 §13.4):
//! `POST /api/<operation>` with a JSON request, answered with JSON or, for
//! rows, an Arrow IPC stream.
//!
//! It listens on loopback only and every caller is the node's owner, so
//! getting in is guarded closely:
//! - **Login.** A one-time token, valid for 10 minutes, is written into the
//!   login link in `.oikome/web/login` (readable by the owner only; never
//!   printed or logged). `oikome web open` opens that link. Using it sets an
//!   HttpOnly, SameSite=Strict session cookie and replaces the token.
//! - **Every request.** `Host` must name this server (DNS rebinding).
//! - **API calls.** `Origin` must be this server, `Sec-Fetch-Site` (when
//!   sent) `same-origin`, `Content-Type` JSON, and the session cookie valid.
//!   Ordinary bodies are capped at 1 MiB; deliberate file imports at 48 MiB
//!   (base64 JSON for at most 32 MiB of files).
//! - **The app.** With a web root (`--web-root`, the `apps/web` build), GET
//!   serves its files under a strict Content-Security-Policy. Paths are
//!   checked segment by segment and must resolve inside the root; paths
//!   without an extension get `index.html` (the app's own routes).
//! - **MCP.** `/mcp` is for the owner's AI assistants (`crate::mcp`): each
//!   request carries an assistant's token, and none from a web page (no
//!   `Origin`) is answered.
//! - **Google's way back.** `GET /oauth/google/callback` is where Google
//!   sends the owner after its sign-in page (3.4c). The redirect comes from
//!   another site, so the session cookie is not sent: the callback is let in
//!   by the one-time `state` of a sign-in the owner started, and answers only
//!   with a redirect to one of the app's pages. Dropbox instead shows an
//!   authorization code, which the owner submits through the authenticated
//!   `finish_dropbox` API.

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{to_bytes, Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::response::Response;
use axum::Router;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use oikome_api::{
    AcceptInvite, AddInPlaceFiles, AddInPlaceFolder, AnalysisTableRef, AnalyzeDataset, Api,
    ApiError, AssistantCollections, AssistantOrganizing, AssistantRef, BackupPlaceRef,
    BackupSettings, BorrowedJobsOf, BorrowedRef, BuildAnalysis, Caller, ConnectAssistant,
    ContactInput, ConvertSource, CountReadsByOthers, DailyTotalsOf, DefaultStorage,
    DevicePairingRef, DidRef, EditTags, Empty, ErrorCode, FilterRef, FolderRef, HomeCards,
    ImportFiles, InstallAssistant, InstallPlugin, InviteCode, InviteRef, ListAccess, ListInvites,
    ListShares, NewDevicePairing, NewNotionSource, NewPublicShare, NewSource, NewSpace, NewStorage,
    NodeName, NotionSearch, PauseSource, PluginCollections, PluginFolder, PluginRead, PluginRef,
    PublicAuthRequest, PublicAuthVerification, PublicFileRef, PublicQuery, PublicShareRef,
    ReadFileRows, ReadRow, ReadRows, RenameTag, RestoreBackup, Rows, RunSql, SaveFilter, Search,
    SetAnalysisField, SetAnalysisType, SetFavorite, SetLending, SetPluginNetwork, SetSourceEvery,
    ShareRef, ShareSpace, SourceRef, SpaceRef, SqlResult, StorageRef, TagName,
    UndoAssistantOrganizing, UpdateFilter, UpdateNotionSource, UseBorrowed, XmpSidecars,
    PLUGIN_SDK,
};
use oikome_api::{
    AnalysisChart, AnalysisValues, AnalysisViewRef, RemoveAnalysisView, SaveAnalysisView,
};
use oikome_api::{BrowsePlugins, CatalogPluginRef, PluginSwitch};
use oikome_api::{
    ContactSkillRef, ContactSkillsQuery, GetContactSkill, NewSkill, SaveSkillMd, SetSkillDownload,
    SetSkillEnabled, ShareSkill, ShowSkills, SkillName, SkillSourcePath,
};
use oikome_api::{
    DeleteGroup, GroupMembers, GroupRename, GroupShareRef, NewGroup, RemoveGroupMember,
    ShareWithGroup,
};
use oikome_api::{DropSpace, PinRef};
use oikome_api::{
    ExtensionRef, FileRef, FinishDropbox, GoogleCallback, ListFiles, RevokeSaveConfirmation,
    SaveTextFile, SaveTo, SetNetwork, ShowFolder, StartDropbox, StartGoogleDrive, ViewInPlace,
};
use oikome_api::{
    KnowledgeChunksRequest, ModelRef, RetrievalTest, SetKnowledgeChunk, SetKnowledgeModel,
};
use oikome_api::{StatusIgnore, StatusIgnoreRef};
use serde::de::DeserializeOwned;
use serde::Serialize;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;

/// Default address of the web API.
pub const DEFAULT_WEB_LISTEN: &str = "127.0.0.1:7340";
/// How long a login link works.
pub const LOGIN_TTL: Duration = Duration::from_secs(10 * 60);
/// A session ends after this long without a request.
pub const SESSION_IDLE: Duration = Duration::from_secs(12 * 3600);
/// Largest ordinary request body.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Base64 and JSON overhead on an import of at most 32 MiB of files.
pub const MAX_IMPORT_BODY_BYTES: usize = 48 * 1024 * 1024;
const ARROW_STREAM: &str = "application/vnd.apache.arrow.stream";
/// Where Google sends the owner back to, on this server.
const GOOGLE_CALLBACK: &str = "/oauth/google/callback";
const TRUNCATED_HEADER: &str = "oikome-truncated";
/// The app loads only its own files and talks only to this server.
const CONTENT_SECURITY_POLICY: &str =
    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data: blob:; media-src 'self'; connect-src 'self'; \
     frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// A plugin page runs only its own scripts and reaches nothing: no
/// connections, frames, workers or forms. `sandbox` gives it an origin of
/// its own (no cookies, no storage, no app API) even when opened on its
/// own; the app embeds it, and only the app may.
const PLUGIN_CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; \
     connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; \
     object-src 'none'; media-src 'none'; manifest-src 'none'; base-uri 'none'; \
     form-action 'none'; frame-ancestors 'self'; sandbox allow-scripts";
/// And no devices: camera, microphone, place, and the rest.
const PLUGIN_PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), \
     display-capture=(), usb=(), serial=(), hid=(), bluetooth=(), payment=(), \
     publickey-credentials-get=(), clipboard-read=(), clipboard-write=()";

/// Where the login link is written, under the node's `.oikome/` directory.
pub fn login_file(oikome_dir: &Path) -> PathBuf {
    oikome_dir.join("web").join("login")
}

fn random_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Write `contents` to `path`, readable by the owner only, replacing it at once.
fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("login file has no directory"))?;
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

struct LoginToken {
    value: String,
    expires: Instant,
}

struct WebState {
    api: Api,
    /// `Host` values this server answers to.
    hosts: [String; 3],
    port: u16,
    cookie: String,
    login_file: PathBuf,
    /// The app's files (`apps/web/dist`), canonicalized.
    web_root: Option<PathBuf>,
    login_ttl: Duration,
    login: Mutex<LoginToken>,
    /// Session id -> last request.
    sessions: Mutex<HashMap<String, Instant>>,
    /// Requests each AI assistant sent to MCP this minute.
    mcp_calls: crate::mcp::Calls,
}

/// The web API of one node.
#[derive(Clone)]
pub struct WebApp {
    state: Arc<WebState>,
}

impl std::fmt::Debug for WebApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebApp")
            .field("port", &self.state.port)
            .finish_non_exhaustive()
    }
}

impl WebApp {
    /// The web API for `api` at `addr`, which must be a loopback address.
    /// Writes the first login link to `login_file`.
    pub fn new(api: Api, addr: SocketAddr, login_file: PathBuf) -> std::io::Result<Self> {
        Self::with_login_ttl(api, addr, login_file, LOGIN_TTL)
    }

    /// Like [`Self::new`], with another lifetime for login links.
    pub fn with_login_ttl(
        api: Api,
        addr: SocketAddr,
        login_file: PathBuf,
        login_ttl: Duration,
    ) -> std::io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("the web API listens on loopback only, not {addr}"),
            ));
        }
        let port = addr.port();
        let app = Self {
            state: Arc::new(WebState {
                api,
                hosts: [
                    format!("127.0.0.1:{port}"),
                    format!("localhost:{port}"),
                    format!("[::1]:{port}"),
                ],
                port,
                cookie: format!("oikome_session_{port}"),
                login_file,
                web_root: None,
                login_ttl,
                login: Mutex::new(LoginToken {
                    value: String::new(),
                    expires: Instant::now(),
                }),
                sessions: Mutex::new(HashMap::new()),
                mcp_calls: crate::mcp::Calls::default(),
            }),
        };
        app.state.rotate_login()?;
        Ok(app)
    }

    /// Serve the app's files from `root` (the `apps/web` build), which must
    /// hold an `index.html`.
    pub fn with_web_root(mut self, root: &Path) -> std::io::Result<Self> {
        let root = oikome_core::paths::canonical(root)?;
        if !root.join("index.html").is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "{} has no index.html (build apps/web first)",
                    root.display()
                ),
            ));
        }
        let state = Arc::get_mut(&mut self.state).ok_or_else(|| {
            std::io::Error::other("set the web root before serving or cloning the app")
        })?;
        state.web_root = Some(root);
        Ok(self)
    }

    /// The HTTP routes, for serving or for calling directly in tests.
    pub fn router(&self) -> Router {
        Router::new()
            .fallback(handle)
            .with_state(self.state.clone())
    }

    /// Serve on `listener` until `shutdown` resolves, then delete the login link.
    pub async fn serve(
        self,
        listener: TcpListener,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> std::io::Result<()> {
        let state = self.state.clone();
        // Replace expired login links and forget idle sessions.
        let housekeeping = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tick.tick().await;
                let expired = state.lock_login().expires <= Instant::now();
                if expired {
                    if let Err(e) = state.rotate_login() {
                        tracing::warn!(error = %e, "could not write the login link");
                    }
                }
                state
                    .lock_sessions()
                    .retain(|_, last| last.elapsed() < SESSION_IDLE);
            }
        });
        let result = axum::serve(listener, self.router())
            .with_graceful_shutdown(shutdown)
            .await;
        housekeeping.abort();
        let _ = std::fs::remove_file(&self.state.login_file);
        result
    }
}

impl WebState {
    fn lock_login(&self) -> std::sync::MutexGuard<'_, LoginToken> {
        self.login.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn lock_sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, Instant>> {
        self.sessions.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Make a new one-time token and write its link.
    fn rotate_login(&self) -> std::io::Result<()> {
        let value = random_token()?;
        let link = format!("http://127.0.0.1:{}/login?token={value}\n", self.port);
        let mut login = self.lock_login();
        write_private(&self.login_file, &link)?;
        *login = LoginToken {
            value,
            expires: Instant::now() + self.login_ttl,
        };
        Ok(())
    }

    /// The `Host` header, if it names this server.
    fn host<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        self.hosts.iter().any(|h| h == host).then_some(host)
    }

    fn session_ok(&self, headers: &HeaderMap) -> bool {
        let Some(id) = cookie(headers, &self.cookie) else {
            return false;
        };
        let mut sessions = self.lock_sessions();
        match sessions.get_mut(id) {
            Some(last) if last.elapsed() < SESSION_IDLE => {
                *last = Instant::now();
                true
            }
            Some(_) => {
                sessions.remove(id);
                false
            }
            None => false,
        }
    }

    fn login(&self, query: Option<&str>) -> Response {
        let token = query.and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
        let valid = {
            let login = self.lock_login();
            token.is_some_and(|t| {
                login.expires > Instant::now()
                    && bool::from(t.as_bytes().ct_eq(login.value.as_bytes()))
            })
        };
        if !valid {
            return plain(
                StatusCode::UNAUTHORIZED,
                "This login link is invalid, expired or already used. Run `oikome web open` for a new one.\n",
            );
        }
        if let Err(e) = self.rotate_login() {
            tracing::warn!(error = %e, "could not write the login link");
            return plain(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Login failed on the node.\n",
            );
        }
        let session = match random_token() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(error = %e, "could not create a session");
                return plain(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Login failed on the node.\n",
                );
            }
        };
        self.lock_sessions().insert(session.clone(), Instant::now());
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::SEE_OTHER;
        let headers = response.headers_mut();
        headers.insert(header::LOCATION, HeaderValue::from_static("/"));
        if let Ok(value) = HeaderValue::from_str(&format!(
            "{}={session}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}",
            self.cookie,
            SESSION_IDLE.as_secs()
        )) {
            headers.insert(header::SET_COOKIE, value);
        }
        secure_headers(headers);
        response
    }

    /// Checks that apply to API calls only, after `Host`.
    fn api_request_ok(&self, headers: &HeaderMap, host: &str) -> Result<(), ApiError> {
        let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
        if origin != Some(format!("http://{host}").as_str()) {
            return Err(ApiError::permission_denied("cross-origin request"));
        }
        if let Some(site) = headers.get("sec-fetch-site") {
            if site.as_bytes() != b"same-origin" {
                return Err(ApiError::permission_denied("cross-site request"));
            }
        }
        let json = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.split(';').next().map(str::trim) == Some("application/json"));
        if !json {
            return Err(ApiError::invalid("send the request as application/json"));
        }
        if !self.session_ok(headers) {
            return Err(ApiError::new(
                ErrorCode::Unauthenticated,
                "log in with `oikome web open`",
            ));
        }
        Ok(())
    }

    async fn call(&self, op: &str, body: Bytes) -> Response {
        let caller = Caller::Owner;
        let api = &self.api;
        macro_rules! json_op {
            ($method:ident, $request:ty) => {
                match parse::<$request>(&body) {
                    Ok(request) => json(api.$method(&caller, request).await),
                    Err(e) => error(e),
                }
            };
            (boxed $method:ident, $request:ty) => {
                match parse::<$request>(&body) {
                    Ok(request) => json(Box::pin(api.$method(&caller, request)).await),
                    Err(e) => error(e),
                }
            };
        }
        match op {
            "node_info" => json_op!(node_info, Empty),
            "create_device_pairing" => json_op!(create_device_pairing, NewDevicePairing),
            "device_pairing" => json_op!(device_pairing, DevicePairingRef),
            "list_devices" => json_op!(list_devices, Empty),
            "remove_device" => json_op!(remove_device, DidRef),
            "rename_node" => json_op!(rename_node, NodeName),
            "list_status_ignores" => json_op!(list_status_ignores, Empty),
            "ignore_status" => json_op!(ignore_status, StatusIgnore),
            "unignore_status" => json_op!(unignore_status, StatusIgnoreRef),
            "set_home_cards" => json_op!(set_home_cards, HomeCards),
            "pin_to_home" => json_op!(pin_to_home, PinRef),
            "unpin_from_home" => json_op!(unpin_from_home, PinRef),
            "recovery_key" => json_op!(recovery_key, Empty),
            "confirm_recovery_key" => json_op!(confirm_recovery_key, Empty),
            "list_spaces" => json_op!(list_spaces, Empty),
            "create_space" => json_op!(create_space, NewSpace),
            "drop_space" => json_op!(drop_space, DropSpace),
            "import_files" => json_op!(import_files, ImportFiles),
            "save_to" => json_op!(save_to, SaveTo),
            "create_public_share" => json_op!(create_public_share, NewPublicShare),
            "list_public_shares" => json_op!(list_public_shares, Empty),
            "revoke_public_share" => json_op!(revoke_public_share, PublicShareRef),
            "view_in_place" => json_op!(view_in_place, ViewInPlace),
            "add_in_place_files" => json_op!(add_in_place_files, AddInPlaceFiles),
            "add_in_place_folder" => json_op!(add_in_place_folder, AddInPlaceFolder),
            "refresh_space" => json_op!(refresh_space, SpaceRef),
            "list_files" => json_op!(list_files, ListFiles),
            "list_tags" => json_op!(list_tags, Empty),
            "list_tag_files" => json_op!(list_tag_files, TagName),
            "edit_tags" => json_op!(edit_tags, EditTags),
            "set_favorite" => json_op!(set_favorite, SetFavorite),
            "rename_tag" => json_op!(rename_tag, RenameTag),
            "delete_tag" => json_op!(delete_tag, TagName),
            "xmp_sidecars" => json_op!(xmp_sidecars, Empty),
            "set_xmp_sidecars" => json_op!(set_xmp_sidecars, XmpSidecars),
            "save_filter" => json_op!(save_filter, SaveFilter),
            "list_filters" => json_op!(list_filters, Empty),
            "list_filter_files" => json_op!(list_filter_files, FilterRef),
            "delete_filter" => json_op!(delete_filter, FilterRef),
            "update_filter" => json_op!(update_filter, UpdateFilter),
            "read_file" => json_op!(read_file, FileRef),
            "save_text_file" => json_op!(save_text_file, SaveTextFile),
            "list_save_confirmations" => json_op!(list_save_confirmations, Empty),
            "revoke_save_confirmation" => {
                json_op!(revoke_save_confirmation, RevokeSaveConfirmation)
            }
            "read_file_rows" => match parse::<ReadFileRows>(&body) {
                Ok(request) => match api.read_file_rows(&caller, request).await {
                    Ok(rows) => arrow(rows),
                    Err(e) => error(e),
                },
                Err(e) => error(e),
            },
            "show_folder" => json_op!(show_folder, ShowFolder),
            "open_with" => json_op!(open_with, FileRef),
            "list_tables" => json_op!(list_tables, SpaceRef),
            "dataset_profile" => json_op!(boxed dataset_profile, SpaceRef),
            "analyze_dataset" => json_op!(boxed analyze_dataset, AnalyzeDataset),
            "file_analysis" => json_op!(boxed file_analysis, SpaceRef),
            "build_analysis" => json_op!(boxed build_analysis, BuildAnalysis),
            "remove_analysis_table" => json_op!(boxed remove_analysis_table, AnalysisTableRef),
            "set_analysis_field" => json_op!(boxed set_analysis_field, SetAnalysisField),
            "set_analysis_type" => json_op!(boxed set_analysis_type, SetAnalysisType),
            "analysis_summary" => json_op!(boxed analysis_summary, AnalysisTableRef),
            "save_analysis_view" => json_op!(boxed save_analysis_view, SaveAnalysisView),
            "publish_home_chart" => json_op!(publish_home_chart, AnalysisViewRef),
            "remove_analysis_view" => json_op!(boxed remove_analysis_view, RemoveAnalysisView),
            "analysis_chart" => json_op!(boxed analysis_chart, AnalysisChart),
            "analysis_values" => json_op!(boxed analysis_values, AnalysisValues),
            "install_extension" => json_op!(boxed install_extension, ExtensionRef),
            "analysis_profile" => json_op!(boxed analysis_profile, SpaceRef),
            "knowledge_status" => json_op!(boxed knowledge_status, SpaceRef),
            "prepare_knowledge" => json_op!(boxed prepare_knowledge, SpaceRef),
            "retry_knowledge" => json_op!(boxed retry_knowledge, SpaceRef),
            "knowledge_preview" => json_op!(boxed knowledge_preview, SpaceRef),
            "knowledge_chunks" => json_op!(boxed knowledge_chunks, KnowledgeChunksRequest),
            "set_knowledge_chunk" => json_op!(set_knowledge_chunk, SetKnowledgeChunk),
            "retrieval_test" => json_op!(boxed retrieval_test, RetrievalTest),
            "install_lance" => json_op!(boxed install_lance, Empty),
            "set_knowledge_model" => json_op!(boxed set_knowledge_model, SetKnowledgeModel),
            "list_models" => json_op!(boxed list_models, Empty),
            "download_model" => json_op!(boxed download_model, ModelRef),
            "remove_model" => json_op!(boxed remove_model, ModelRef),
            "knowledge_skills" => json_op!(boxed knowledge_skills, SpaceRef),
            "add_examples" => json_op!(add_examples, Empty),
            "list_storages" => json_op!(list_storages, Empty),
            "add_storage" => json_op!(add_storage, NewStorage),
            "set_default_storage" => json_op!(set_default_storage, DefaultStorage),
            "remove_storage" => json_op!(remove_storage, StorageRef),
            "google_app" => json_op!(google_app, Empty),
            // Google sends the owner back to this server, on the address
            // the owner's link to it uses (Google allows any loopback port).
            "start_google_drive" => match parse::<StartGoogleDrive>(&body) {
                Ok(request) => {
                    let back = format!("http://127.0.0.1:{}{GOOGLE_CALLBACK}", self.port);
                    json(api.start_google_drive(&caller, request, &back).await)
                }
                Err(e) => error(e),
            },
            "dropbox_app" => json_op!(dropbox_app, Empty),
            "start_dropbox" => json_op!(start_dropbox, StartDropbox),
            // Dropbox shows the code on its page; only this authenticated API
            // receives it, never a URL query or an unauthenticated callback.
            "finish_dropbox" => json_op!(finish_dropbox, FinishDropbox),
            "list_sources" => json_op!(list_sources, Empty),
            "add_source" => json_op!(add_source, NewSource),
            "search_notion" => json_op!(search_notion, NotionSearch),
            "search_notion_source" => json_op!(search_notion_source, SourceRef),
            "add_notion_source" => json_op!(add_notion_source, NewNotionSource),
            "update_notion_source" => json_op!(update_notion_source, UpdateNotionSource),
            "pull_source" => json_op!(pull_source, SourceRef),
            "pause_source" => json_op!(pause_source, PauseSource),
            "set_source_every" => json_op!(set_source_every, SetSourceEvery),
            "list_source_runs" => json_op!(list_source_runs, SourceRef),
            "remove_source" => json_op!(remove_source, SourceRef),
            "convert_source_to_file" => json_op!(convert_source_to_file, ConvertSource),
            "backup_info" => json_op!(backup_info, Empty),
            "set_backup" => json_op!(set_backup, BackupSettings),
            "turn_off_backup" => json_op!(turn_off_backup, Empty),
            "list_backups" => json_op!(list_backups, BackupPlaceRef),
            "back_up_now" => json_op!(back_up_now, Empty),
            "check_backup" => json_op!(check_backup, Empty),
            "restore_from_backup" => json_op!(restore_from_backup, RestoreBackup),
            "show_source_files" => json_op!(show_source_files, SourceRef),
            "find_places" => json_op!(find_places, Empty),
            "list_folders" => json_op!(list_folders, FolderRef),
            "search" => json_op!(search, Search),
            "read_row" => match parse::<ReadRow>(&body) {
                Ok(request) => match api.read_row(&caller, request).await {
                    Ok(rows) => arrow(rows),
                    Err(e) => error(e),
                },
                Err(e) => error(e),
            },
            "read_rows" => match parse::<ReadRows>(&body) {
                Ok(request) => match api.read_rows(&caller, request).await {
                    Ok(rows) => arrow(rows),
                    Err(e) => error(e),
                },
                Err(e) => error(e),
            },
            "run_sql" => match parse::<RunSql>(&body) {
                Ok(request) => match api.run_sql(&caller, request).await {
                    Ok(SqlResult::Rows(rows)) => arrow(rows),
                    Ok(SqlResult::Done(done)) => json(Ok(done)),
                    Err(e) => error(e),
                },
                Err(e) => error(e),
            },
            "list_own_skills" => json_op!(list_own_skills, Empty),
            "own_skill_detail" => json_op!(own_skill_detail, SkillName),
            "create_skill" => json_op!(create_skill, NewSkill),
            "inspect_skill_source" => json_op!(inspect_skill_source, SkillSourcePath),
            "add_skill_from" => json_op!(boxed add_skill_from, SkillSourcePath),
            "save_skill_md" => json_op!(boxed save_skill_md, SaveSkillMd),
            "set_skill_enabled" => json_op!(set_skill_enabled, SetSkillEnabled),
            "share_skill" => json_op!(share_skill, ShareSkill),
            "set_skill_download" => json_op!(boxed set_skill_download, SetSkillDownload),
            "check_skill_download" => json_op!(boxed check_skill_download, SkillName),
            "delete_skill" => json_op!(delete_skill, SkillName),
            "show_skills_folder" => json_op!(show_skills_folder, ShowSkills),
            "skill_download_link" => json_op!(skill_download_link, SkillName),
            "contact_skills" => json_op!(boxed contact_skills, ContactSkillsQuery),
            "preview_contact_skill" => json_op!(boxed preview_contact_skill, ContactSkillRef),
            "get_contact_skill" => json_op!(boxed get_contact_skill, GetContactSkill),
            "list_contacts" => json_op!(list_contacts, Empty),
            "add_contact" => json_op!(add_contact, ContactInput),
            "rename_contact" => json_op!(rename_contact, ContactInput),
            "remove_contact" => json_op!(remove_contact, DidRef),
            "share_space" => json_op!(share_space, ShareSpace),
            "list_groups" => json_op!(list_groups, Empty),
            "create_group" => json_op!(create_group, NewGroup),
            "rename_group" => json_op!(rename_group, GroupRename),
            "add_group_members" => json_op!(add_group_members, GroupMembers),
            "remove_group_member" => json_op!(remove_group_member, RemoveGroupMember),
            "delete_group" => json_op!(delete_group, DeleteGroup),
            "share_with_group" => json_op!(share_with_group, ShareWithGroup),
            "list_group_shares" => json_op!(list_group_shares, ListShares),
            "stop_group_share" => json_op!(stop_group_share, GroupShareRef),
            "list_invites" => json_op!(list_invites, ListInvites),
            "add_invite" => json_op!(add_invite, InviteCode),
            "accept_invite" => json_op!(accept_invite, AcceptInvite),
            "decline_invite" => json_op!(decline_invite, InviteRef),
            "clear_ended_invites" => json_op!(clear_ended_invites, Empty),
            "list_plugins" => json_op!(list_plugins, Empty),
            "inspect_plugin" => json_op!(inspect_plugin, PluginFolder),
            "install_plugin" => json_op!(install_plugin, InstallPlugin),
            "browse_plugins" => json_op!(browse_plugins, BrowsePlugins),
            "check_plugins" => json_op!(check_plugins, Empty),
            "install_catalog_plugin" => json_op!(install_catalog_plugin, CatalogPluginRef),
            "set_plugin_enabled" => json_op!(set_plugin_enabled, PluginSwitch),
            "set_plugin_auto_update" => json_op!(set_plugin_auto_update, PluginSwitch),
            "set_plugin_collections" => json_op!(set_plugin_collections, PluginCollections),
            "set_plugin_network" => json_op!(set_plugin_network, SetPluginNetwork),
            "remove_plugin" => json_op!(remove_plugin, PluginRef),
            "list_assistants" => json_op!(list_assistants, Empty),
            // Its answer holds the assistant's token, shown this once.
            "connect_assistant" => json_op!(connect_assistant, ConnectAssistant),
            "install_assistant" => json_op!(install_assistant, InstallAssistant),
            "set_assistant_collections" => {
                json_op!(set_assistant_collections, AssistantCollections)
            }
            "set_assistant_organizing" => {
                json_op!(set_assistant_organizing, AssistantOrganizing)
            }
            "undo_assistant_organizing" => {
                json_op!(undo_assistant_organizing, UndoAssistantOrganizing)
            }
            "renew_assistant_key" => json_op!(renew_assistant_key, AssistantRef),
            "end_assistant_access" => json_op!(end_assistant_access, AssistantRef),
            "remove_assistant" => json_op!(remove_assistant, AssistantRef),
            "plugin_read" => match parse::<PluginRead>(&body) {
                Ok(request) => match api.plugin_read(&caller, request).await {
                    Ok(rows) => arrow(rows),
                    Err(e) => error(e),
                },
                Err(e) => error(e),
            },
            "lending" => json_op!(lending, Empty),
            "set_lending" => json_op!(set_lending, SetLending),
            "network" => json_op!(network, Empty),
            "set_network" => json_op!(set_network, SetNetwork),
            "list_borrowed" => json_op!(list_borrowed, Empty),
            "stop_borrowing" => json_op!(stop_borrowing, BorrowedRef),
            "use_borrowed" => json_op!(use_borrowed, UseBorrowed),
            "borrowed_jobs" => json_op!(borrowed_jobs, BorrowedJobsOf),
            "daily_totals" => json_op!(daily_totals, DailyTotalsOf),
            "list_shares" => json_op!(list_shares, ListShares),
            "revoke_share" => json_op!(revoke_share, ShareRef),
            "list_access" => json_op!(list_access, ListAccess),
            "count_reads_by_others" => json_op!(count_reads_by_others, CountReadsByOthers),
            _ => error(ApiError::not_found(format!("no operation named '{op}'"))),
        }
    }
}

/// The first value of `name` in a query string, decoded; `None` if absent
/// or not text.
fn query_value(query: Option<&str>, name: &str) -> Option<String> {
    query?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| percent_decoded(&value.replace('+', " ")))?
    })
}

impl WebState {
    /// Google's way back: finish the sign-in its `state` names, then open
    /// the app's page with how it went. Nothing from the query is shown.
    async fn google_callback(&self, query: Option<&str>) -> Response {
        let back = GoogleCallback {
            state: query_value(query, "state"),
            code: query_value(query, "code"),
            error: query_value(query, "error"),
        };
        let (return_to, outcome) = self.api.finish_google_drive(back).await;
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::SEE_OTHER;
        let headers = response.headers_mut();
        if let Ok(page) = HeaderValue::from_str(&outcome.page(return_to)) {
            headers.insert(header::LOCATION, page);
        }
        secure_headers(headers);
        response
    }
}

/// The value of cookie `name` in the request's `Cookie` headers.
fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (k, v) = pair.trim().split_once('=')?;
            (k == name).then_some(v)
        })
}

fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, ApiError> {
    let body: &[u8] = if body.iter().all(u8::is_ascii_whitespace) {
        b"{}"
    } else {
        body
    };
    serde_json::from_slice(body).map_err(|e| ApiError::invalid(format!("request: {e}")))
}

/// Thumbnails and original content of folders viewed in place:
/// `/files/thumb/<collection>/<path>` and `/files/original/<collection>/<path>`.
const FILES_PREFIX: &str = "/files/";

/// `%XX` escapes decoded; `None` for a broken escape or text that is not
/// UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `Range: bytes=<start>-[<end>]`, one range only.
fn byte_range(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let value = headers.get(header::RANGE)?.to_str().ok()?;
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    if start.contains(',') || end.contains(',') {
        return None;
    }
    let start = start.trim().parse().ok()?;
    let end = match end.trim() {
        "" => None,
        e => Some(e.parse().ok()?),
    };
    Some((start, end))
}

impl WebState {
    /// A thumbnail or original medium, for the app's own pages only: the
    /// owner's session, and no other site's page.
    async fn serve_folder_file(&self, headers: &HeaderMap, host: &str, path: &str) -> Response {
        if let Some(origin) = headers.get(header::ORIGIN) {
            if origin.as_bytes() != format!("http://{host}").as_bytes() {
                return error(ApiError::permission_denied("cross-origin request"));
            }
        }
        if let Some(site) = headers.get("sec-fetch-site") {
            if !matches!(site.as_bytes(), b"same-origin" | b"none") {
                return error(ApiError::permission_denied("cross-site request"));
            }
        }
        if !self.session_ok(headers) {
            return error(ApiError::new(
                ErrorCode::Unauthenticated,
                "log in with `oikome web open`",
            ));
        }
        let rest = &path[FILES_PREFIX.len()..];
        let parsed = rest.split_once('/').and_then(|(what, rest)| {
            let (space, file) = rest.split_once('/')?;
            let file: Vec<String> = file
                .split('/')
                .map(percent_decoded)
                .collect::<Option<_>>()?;
            Some((what, percent_decoded(space)?, file.join("/")))
        });
        let Some((what, space, file)) = parsed else {
            return error(ApiError::not_found("not found"));
        };
        let req = FileRef { space, path: file };
        match what {
            "thumb" => match self.api.file_thumbnail(&Caller::Owner, req).await {
                Ok(jpeg) => {
                    let mut response = respond(StatusCode::OK, "image/jpeg", jpeg);
                    response.headers_mut().insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("private, max-age=60"),
                    );
                    response
                }
                Err(e) => error(e),
            },
            // The image a plugin made of a file Oikome does not show itself.
            "preview" => match self.api.file_preview(&Caller::Owner, req).await {
                Ok(preview) => {
                    let mut response = respond(StatusCode::OK, preview.content_type, preview.bytes);
                    response.headers_mut().insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("private, max-age=60"),
                    );
                    response
                }
                Err(e) => error(e),
            },
            "original" => {
                let range = byte_range(headers);
                match self.api.file_original(&Caller::Owner, req, range).await {
                    Ok(original) => {
                        let end = original.start + original.bytes.len() as u64;
                        let partial = range.is_some();
                        let svg = original.content_type == "image/svg+xml";
                        let pdf = original.content_type == "application/pdf";
                        let mut response = respond(
                            if partial {
                                StatusCode::PARTIAL_CONTENT
                            } else {
                                StatusCode::OK
                            },
                            original.content_type,
                            original.bytes,
                        );
                        let headers = response.headers_mut();
                        headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
                        headers.insert(
                            header::CACHE_CONTROL,
                            HeaderValue::from_static("private, max-age=60"),
                        );
                        if svg || pdf {
                            headers.insert(
                                header::CONTENT_SECURITY_POLICY,
                                HeaderValue::from_static(if svg {
                                    "default-src 'none'; style-src 'unsafe-inline'"
                                } else {
                                    "default-src 'none'"
                                }),
                            );
                        }
                        if partial {
                            if let Ok(value) = HeaderValue::from_str(&format!(
                                "bytes {}-{}/{}",
                                original.start,
                                end.saturating_sub(1),
                                original.total
                            )) {
                                headers.insert(header::CONTENT_RANGE, value);
                            }
                        }
                        response
                    }
                    Err(e) => error(e),
                }
            }
            _ => error(ApiError::not_found("not found")),
        }
    }
}

impl WebState {
    async fn serve_public(&self, path: &str) -> Response {
        let Some((id, file)) = path
            .strip_prefix("/public/")
            .and_then(|path| path.split_once('/'))
        else {
            return error(ApiError::not_found("not found"));
        };
        if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return error(ApiError::not_found("not found"));
        }
        let request = PublicShareRef { id: id.into() };
        let mut response = match file {
            "manifest.json" => match self.api.public_manifest(request).await {
                Ok(manifest) => match serde_json::to_vec(&manifest) {
                    Ok(body) => respond(StatusCode::OK, "application/json", body),
                    Err(e) => error(ApiError::internal(e)),
                },
                Err(e) => error(e),
            },
            "snapshot.zip" => match self.api.public_snapshot(request).await {
                Ok(body) => respond(StatusCode::OK, "application/zip", body),
                Err(e) => error(e),
            },
            _ => {
                // An original (copying allowed), or a photo's preview (any share).
                let (preview, path) =
                    match (file.strip_prefix("files/"), file.strip_prefix("previews/")) {
                        (Some(path), _) => (false, path),
                        (_, Some(path)) => (true, path),
                        _ => return error(ApiError::not_found("not found")),
                    };
                let Some(path) = path
                    .split('/')
                    .map(percent_decoded)
                    .collect::<Option<Vec<_>>>()
                    .map(|parts| parts.join("/"))
                else {
                    return error(ApiError::not_found("not found"));
                };
                let request = PublicFileRef {
                    id: id.into(),
                    path: path.clone(),
                };
                if preview {
                    match self.api.public_preview(request).await {
                        Ok(body) => respond(StatusCode::OK, "image/jpeg", body),
                        Err(e) => error(e),
                    }
                } else {
                    match self.api.public_file(request).await {
                        Ok(body) => respond(StatusCode::OK, content_type(Path::new(&path)), body),
                        Err(e) => error(e),
                    }
                }
            }
        };
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        response
    }

    async fn public_call(&self, path: &str, body: Bytes) -> Response {
        let Some((id, operation)) = path
            .strip_prefix("/public/")
            .and_then(|path| path.split_once('/'))
        else {
            return error(ApiError::not_found("not found"));
        };
        if id.len() != 64 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return error(ApiError::not_found("not found"));
        }
        let mismatched = || ApiError::invalid("the public share id does not match its URL");
        let mut response = match operation {
            "challenge" => match parse::<PublicAuthRequest>(&body) {
                Ok(request) if request.id == id => {
                    json(self.api.public_auth_challenge(request).await)
                }
                Ok(_) => error(mismatched()),
                Err(e) => error(e),
            },
            "verify" => match parse::<PublicAuthVerification>(&body) {
                Ok(request) if request.id == id => json(self.api.public_auth_verify(request).await),
                Ok(_) => error(mismatched()),
                Err(e) => error(e),
            },
            "query" => match parse::<PublicQuery>(&body) {
                Ok(request) if request.id == id => match self.api.public_query(request).await {
                    Ok(rows) => arrow(rows),
                    Err(e) => error(e),
                },
                Ok(_) => error(mismatched()),
                Err(e) => error(e),
            },
            _ => error(ApiError::not_found("not found")),
        };
        response.headers_mut().insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        response
    }
}

fn secure_headers(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
}

/// A skill as a ZIP, by a one-time download link (Agents › Skills). The
/// link is the secret: agents fetch it with no session. A page of another
/// origin is refused.
async fn serve_skill_zip(api: &Api, headers: &HeaderMap, host: &str, path: &str) -> Response {
    let foreign = headers
        .get(header::ORIGIN)
        .is_some_and(|o| o.to_str().ok().and_then(|o| o.strip_prefix("http://")) != Some(host))
        || headers
            .get("sec-fetch-site")
            .is_some_and(|s| s.as_bytes() == b"cross-site");
    if foreign {
        return error(ApiError::permission_denied("unexpected Origin"));
    }
    let rest = &path[oikome_api::SKILL_DOWNLOAD_PATH.len()..];
    let Some((secret, file)) = rest.split_once('/') else {
        return error(ApiError::not_found("no such download"));
    };
    let valid = secret.len() == 48 && secret.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid || !file.ends_with(".zip") {
        return error(ApiError::not_found("no such download"));
    }
    match api.skill_zip(secret).await {
        Ok((name, bytes)) => {
            let mut response = respond(StatusCode::OK, "application/zip", bytes);
            let headers = response.headers_mut();
            if let Ok(value) =
                HeaderValue::from_str(&format!("attachment; filename=\"{name}.zip\""))
            {
                headers.insert(header::CONTENT_DISPOSITION, value);
            }
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(e) => error(e),
    }
}

fn respond(status: StatusCode, content_type: &'static str, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    secure_headers(headers);
    response
}

fn plain(status: StatusCode, text: &str) -> Response {
    respond(
        status,
        "text/plain; charset=utf-8",
        text.as_bytes().to_vec(),
    )
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "md" => "text/plain; charset=utf-8",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The file under `root` that `path` names, or `None`. Paths with escapes,
/// backslashes, empty, dot or hidden segments are refused before touching
/// the disk, and the file found must still lie inside `root` once symbolic
/// links are resolved. A path without an extension is one of the app's own
/// routes and gets `index.html`.
fn app_file(root: &Path, path: &str) -> Option<PathBuf> {
    let path = if path.contains('%') {
        percent_decoded(path)?
    } else {
        path.to_string()
    };
    if path.contains(['\\', '\0']) {
        return None;
    }
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.iter().any(|s| s.starts_with('.')) {
        return None;
    }
    // Tag and saved-filter names are display names: an encoded one may
    // contain a dot or a slash and still be an app route, not a file.
    let file = if path.starts_with("/collections/") {
        root.join("index.html")
    } else {
        match segments.last() {
            Some(last) if last.contains('.') => {
                segments.iter().fold(root.to_path_buf(), |p, s| p.join(s))
            }
            _ => root.join("index.html"),
        }
    };
    let file = oikome_core::paths::canonical(file).ok()?;
    (file.starts_with(root) && file.is_file()).then_some(file)
}

async fn serve_app_file(root: &Path, path: &str) -> Response {
    let Some(file) = app_file(root, path) else {
        return error(ApiError::not_found("not found"));
    };
    let body = match tokio::fs::read(&file).await {
        Ok(body) => body,
        Err(_) => return error(ApiError::not_found("not found")),
    };
    let mut response = respond(StatusCode::OK, content_type(&file), body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    // Built assets are named by their content; everything else may change.
    if path.starts_with("/assets/") {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        // The app's fonts, for plugin pages too (their origin is their own).
        if path.ends_with(".woff2") {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
        }
    }
    response
}

/// A plugin's file, or the bridge every plugin page loads first, with the
/// plugin's policy.
fn serve_plugin_file(api: &Api, path: &str) -> Response {
    let rest = &path["/plugins/".len()..];
    let (body, file) = if rest == "sdk.js" {
        (Some(PLUGIN_SDK.as_bytes().to_vec()), "sdk.js")
    } else {
        match rest.split_once('/') {
            Some((id, file)) if !file.contains(['%', '\\', '\0']) => {
                (api.plugin_file(id, file), file)
            }
            _ => (None, rest),
        }
    };
    let Some(body) = body else {
        return error(ApiError::not_found("not found"));
    };
    let mut response = respond(StatusCode::OK, content_type(Path::new(file)), body);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(PLUGIN_CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PLUGIN_PERMISSIONS_POLICY),
    );
    headers.insert(
        HeaderName::from_static("x-dns-prefetch-control"),
        HeaderValue::from_static("off"),
    );
    response
}

fn status_of(code: ErrorCode) -> StatusCode {
    match code {
        ErrorCode::Invalid => StatusCode::BAD_REQUEST,
        ErrorCode::Unauthenticated => StatusCode::UNAUTHORIZED,
        ErrorCode::PermissionDenied => StatusCode::FORBIDDEN,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        ErrorCode::Conflict => StatusCode::CONFLICT,
        ErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn error(e: ApiError) -> Response {
    let body = serde_json::to_vec(&e).unwrap_or_default();
    respond(status_of(e.code), "application/json", body)
}

fn json<T: Serialize>(result: Result<T, ApiError>) -> Response {
    match result.and_then(|value| serde_json::to_vec(&value).map_err(ApiError::internal)) {
        Ok(body) => respond(StatusCode::OK, "application/json", body),
        Err(e) => error(e),
    }
}

fn arrow(rows: Rows) -> Response {
    let mut response = respond(StatusCode::OK, ARROW_STREAM, rows.ipc);
    if rows.truncated {
        response
            .headers_mut()
            .insert(TRUNCATED_HEADER, HeaderValue::from_static("true"));
    }
    response
}

async fn handle(State(state): State<Arc<WebState>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let Some(host) = state.host(&parts.headers) else {
        return error(ApiError::permission_denied("unexpected Host"));
    };
    let path = parts.uri.path();
    match (&parts.method, path) {
        // AI assistants, with their tokens; never the app's session.
        (_, crate::mcp::PATH) => {
            crate::mcp::handle(
                &state.api,
                &state.mcp_calls,
                &parts.method,
                &parts.headers,
                body,
            )
            .await
        }
        (&Method::GET, _) if path.starts_with(oikome_api::SKILL_DOWNLOAD_PATH) => {
            serve_skill_zip(&state.api, &parts.headers, host, path).await
        }
        (&Method::GET, "/login") => state.login(parts.uri.query()),
        (&Method::GET, "/version") => respond(
            StatusCode::OK,
            "application/json",
            serde_json::to_vec(&serde_json::json!({
                "name": "oikome",
                "version": env!("CARGO_PKG_VERSION")
            }))
            .unwrap_or_default(),
        ),
        (&Method::GET, GOOGLE_CALLBACK) => state.google_callback(parts.uri.query()).await,
        (&Method::OPTIONS, _) if path.starts_with("/public/") => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            let headers = response.headers_mut();
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, OPTIONS"),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("content-type"),
            );
            secure_headers(headers);
            response
        }
        (&Method::GET, _)
            if path.starts_with("/public/") && path["/public/".len()..].contains('/') =>
        {
            state.serve_public(path).await
        }
        (&Method::GET, _) if path.starts_with("/api/") => {
            error(ApiError::not_found("API calls use POST"))
        }
        (&Method::GET, _) if path.starts_with("/plugins/") => serve_plugin_file(&state.api, path),
        (&Method::GET, _) if path.starts_with(FILES_PREFIX) => {
            state.serve_folder_file(&parts.headers, host, path).await
        }
        (&Method::GET, _) if state.web_root.is_some() => {
            let root = state
                .web_root
                .as_deref()
                .unwrap_or(Path::new("/nonexistent"));
            serve_app_file(root, path).await
        }
        (&Method::GET, "/") => plain(
            StatusCode::OK,
            "Oikome is running without its app (start it with --web-root apps/web/dist); \
             the API is at POST /api/<operation>.\n",
        ),
        (&Method::POST, _) if path.starts_with("/public/") => {
            let body = match to_bytes(body, MAX_BODY_BYTES).await {
                Ok(body) => body,
                Err(_) => return error(ApiError::invalid("public request is too large")),
            };
            state.public_call(path, body).await
        }
        (&Method::POST, _) if path.starts_with("/api/") => {
            if let Err(e) = state.api_request_ok(&parts.headers, host) {
                return error(e);
            }
            let limit = if path == "/api/import_files" {
                MAX_IMPORT_BODY_BYTES
            } else {
                MAX_BODY_BYTES
            };
            let body = match to_bytes(body, limit).await {
                Ok(body) => body,
                Err(_) => {
                    return error(ApiError::invalid(format!(
                        "request bodies are limited to {} KiB",
                        limit / 1024
                    )))
                }
            };
            state.call(&path["/api/".len()..], body).await
        }
        _ => error(ApiError::not_found("not found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_found_by_name() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; oikome_session_7340=abc; b=2"),
        );
        assert_eq!(cookie(&headers, "oikome_session_7340"), Some("abc"));
        assert_eq!(cookie(&headers, "oikome_session_7341"), None);
    }

    #[test]
    fn app_files_stay_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = oikome_core::paths::canonical(dir.path()).unwrap();
        std::fs::write(root.join("index.html"), "<!doctype html>").unwrap();
        std::fs::create_dir(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/app-1a2b.js"), "").unwrap();
        std::fs::write(dir.path().parent().unwrap().join("secret.txt"), "").ok();
        assert_eq!(app_file(&root, "/").unwrap(), root.join("index.html"));
        assert_eq!(
            app_file(&root, "/sharing").unwrap(),
            root.join("index.html")
        );
        assert_eq!(
            app_file(&root, "/assets/app-1a2b.js").unwrap(),
            root.join("assets/app-1a2b.js")
        );
        assert_eq!(
            app_file(&root, "/collections/filters/photo-library%20%C2%B7%20cover").unwrap(),
            root.join("index.html")
        );
        assert_eq!(
            app_file(&root, "/collections/tags/v1.2").unwrap(),
            root.join("index.html")
        );
        for bad in [
            "/../secret.txt",
            "/assets/../../secret.txt",
            "/%2e%2e/secret.txt",
            "/collections/%2e%2e/assets/app-1a2b.js",
            "/.hidden.txt",
            "/assets\\..\\x.js",
            "/missing.js",
        ] {
            assert!(app_file(&root, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn query_values_are_found_and_decoded() {
        let query = Some("state=a%2Bb&code=4%2F0Ab-c&scope=x+y");
        assert_eq!(query_value(query, "state").as_deref(), Some("a+b"));
        assert_eq!(query_value(query, "code").as_deref(), Some("4/0Ab-c"));
        assert_eq!(query_value(query, "scope").as_deref(), Some("x y"));
        assert_eq!(query_value(query, "error"), None);
        assert_eq!(query_value(Some("code=%zz"), "code"), None);
        assert_eq!(query_value(None, "code"), None);
    }

    #[test]
    fn empty_bodies_parse_as_empty_objects() {
        let empty: Empty = parse(&Bytes::from_static(b"")).unwrap();
        assert_eq!(empty, Empty {});
        assert!(parse::<SpaceRef>(&Bytes::from_static(b"{}")).is_err());
    }
}
