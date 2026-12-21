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

//! The node's network boundary for source plugins. Manifest declarations,
//! owner consent, DNS, secrets, cancellation and Activity all live here.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use oikome_connect::network::{NetworkDeclaration, NetworkSecret};
use oikome_identity::unix_now_ms;
use oikome_sandbox::source::{FileProgress, Header, HttpRequest, HttpResponse, SourceHost};
use reqwest::header::{HeaderName, HeaderValue, LOCATION};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::access_log::{AccessEntry, AccessLog, Outcome};
use crate::error::SessionError;

const CONSENT_FILE: &str = "plugin-network.json";
const MAX_RESPONSE: usize = 64 * 1024 * 1024;
const MAX_REQUEST: usize = 1024 * 1024;
const MAX_HEADERS: usize = 16 * 1024;
const MAX_URL: usize = 2048;
const MAX_REDIRECTS: usize = 5;
const RETRYABLE_HEADERS: [&str; 3] = ["content-type", "content-length", "retry-after"];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConsentRecord {
    did: String,
    domains: BTreeSet<String>,
    secrets: BTreeSet<NetworkSecret>,
}

impl ConsentRecord {
    fn covers(&self, declaration: &NetworkDeclaration) -> bool {
        declaration
            .domains
            .iter()
            .all(|domain| self.domains.contains(domain))
            && declaration
                .bindings()
                .iter()
                .all(|binding| self.secrets.contains(binding))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ConsentFile {
    #[serde(default)]
    plugins: BTreeMap<String, ConsentRecord>,
}

#[derive(Debug)]
struct ConsentStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl ConsentStore {
    fn new(oikome_dir: &Path) -> Self {
        Self {
            path: oikome_dir.join(CONSENT_FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<ConsentFile, SessionError> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| SessionError::Metadata(format!("plugin network consent: {e}"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ConsentFile::default()),
            Err(e) => Err(SessionError::Metadata(e.to_string())),
        }
    }

    fn write(&self, file: &ConsentFile) -> Result<(), SessionError> {
        let bytes = serde_json::to_vec(file).map_err(|e| SessionError::Metadata(e.to_string()))?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| SessionError::Metadata("plugin network consent has no parent".into()))?;
        std::fs::create_dir_all(parent).map_err(|e| SessionError::Metadata(e.to_string()))?;
        let temporary = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let result = (|| -> Result<(), SessionError> {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut out = options
                .open(&temporary)
                .map_err(|e| SessionError::Metadata(e.to_string()))?;
            out.write_all(&bytes)
                .and_then(|_| out.sync_all())
                .map_err(|e| SessionError::Metadata(e.to_string()))?;
            std::fs::rename(&temporary, &self.path)
                .map_err(|e| SessionError::Metadata(e.to_string()))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }

    fn grant(
        &self,
        plugin: &str,
        did: &str,
        declaration: &NetworkDeclaration,
    ) -> Result<(), SessionError> {
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.read()?;
        file.plugins.insert(
            plugin.to_string(),
            ConsentRecord {
                did: did.to_string(),
                domains: declaration.domains.iter().cloned().collect(),
                secrets: declaration.bindings().into_iter().collect(),
            },
        );
        self.write(&file)
    }

    fn revoke(&self, plugin: &str) -> Result<(), SessionError> {
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut file = self.read()?;
        file.plugins.remove(plugin);
        self.write(&file)
    }

    fn allows(&self, plugin: &str, declaration: &NetworkDeclaration) -> Result<bool, SessionError> {
        let _one = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(self
            .read()?
            .plugins
            .get(plugin)
            .is_some_and(|record| record.covers(declaration)))
    }
}

/// A cancellation shared by every wait in one source call.
#[derive(Debug, Default)]
pub struct PluginCancellation {
    cancelled: AtomicBool,
    notify: Notify,
}

impl PluginCancellation {
    /// Stop the call and wake all pending waits.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Whether this call has been stopped.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    async fn wait(&self) {
        // Register before checking the flag, so a cancel between the two is
        // not missed: `notify_waiters` wakes futures created before it runs.
        let notified = self.notify.notified();
        if !self.is_cancelled() {
            notified.await;
        }
    }
}

/// DNS answers used by the network policy.
#[async_trait]
pub trait PluginDns: Send + Sync + std::fmt::Debug {
    /// Resolve one domain. Every returned address is checked.
    async fn lookup(&self, domain: &str, port: u16) -> Result<Vec<IpAddr>, String>;
}

#[derive(Debug)]
struct SystemDns;

#[async_trait]
impl PluginDns for SystemDns {
    async fn lookup(&self, domain: &str, port: u16) -> Result<Vec<IpAddr>, String> {
        tokio::net::lookup_host((domain, port))
            .await
            .map(|addresses| addresses.map(|address| address.ip()).collect())
            .map_err(|e| e.to_string())
    }
}

/// Construction of the HTTP client for one checked address.
pub trait PluginDial: Send + Sync + std::fmt::Debug {
    /// Build a client that connects to `address` while retaining the domain's
    /// TLS name and HTTP Host.
    fn client(&self, domain: &str, address: SocketAddr) -> Result<reqwest::Client, String>;
}

#[derive(Debug)]
struct SystemDial;

impl PluginDial for SystemDial {
    fn client(&self, domain: &str, address: SocketAddr) -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .resolve(domain, address)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("Oikome/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())
    }
}

/// Secrets resolved by a source call. The component never sees these values.
pub trait PluginSecrets: Send {
    /// Return the value for a declared id, if the source has one.
    fn secret(&mut self, id: &str) -> Result<Option<Zeroizing<String>>, String>;
}

/// Shared network state for all source plugins on this node.
#[derive(Debug)]
pub struct PluginNetwork {
    store: ConsentStore,
    dns: Arc<dyn PluginDns>,
    dial: Arc<dyn PluginDial>,
    access_log: OnceLock<AccessLog>,
    next: Mutex<HashMap<(String, String), Instant>>,
    cancellations: Mutex<HashMap<String, HashMap<u64, Arc<PluginCancellation>>>>,
    next_cancellation: AtomicU64,
}

impl PluginNetwork {
    /// Open the production network boundary in a node's private directory.
    pub fn new(oikome_dir: &Path) -> Arc<Self> {
        Self::with_transport(oikome_dir, Arc::new(SystemDns), Arc::new(SystemDial))
    }

    /// Open with explicit DNS and dialing, for a local policy test service.
    pub fn with_transport(
        oikome_dir: &Path,
        dns: Arc<dyn PluginDns>,
        dial: Arc<dyn PluginDial>,
    ) -> Arc<Self> {
        Arc::new(Self {
            store: ConsentStore::new(oikome_dir),
            dns,
            dial,
            access_log: OnceLock::new(),
            next: Mutex::new(HashMap::new()),
            cancellations: Mutex::new(HashMap::new()),
            next_cancellation: AtomicU64::new(1),
        })
    }

    /// Share the node's Activity writer with network requests.
    pub fn set_access_log(&self, log: AccessLog) {
        let _ = self.access_log.set(log);
    }

    /// Record the owner's current full consent for a plugin.
    pub fn grant(
        &self,
        plugin: &str,
        did: &str,
        declaration: &NetworkDeclaration,
    ) -> Result<(), SessionError> {
        self.store.grant(plugin, did, declaration)
    }

    /// Whether the current declaration is wholly covered by consent.
    pub fn allows(
        &self,
        plugin: &str,
        declaration: &NetworkDeclaration,
    ) -> Result<bool, SessionError> {
        self.store.allows(plugin, declaration)
    }

    /// Revoke a plugin and immediately stop its active calls.
    pub fn revoke(&self, plugin: &str) -> Result<(), SessionError> {
        self.store.revoke(plugin)?;
        self.interrupt(plugin);
        Ok(())
    }

    /// Stop a plugin's active calls, keeping the owner's consent: it was
    /// turned off.
    pub fn interrupt(&self, plugin: &str) {
        let calls = self
            .cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin)
            .cloned()
            .unwrap_or_default();
        for call in calls.values() {
            call.cancel();
        }
    }

    /// Download `url`, an address someone gave rather than a plugin's
    /// declared domain, under the checks a plugin's requests have: HTTPS on
    /// port 443 to a named host whose every address is public, each redirect
    /// checked again, at most `max` bytes. A refusal or failure is its
    /// reason (`local_address`, `response_too_large`, `http_status`).
    pub async fn fetch_public(&self, url: &str, max: usize) -> Result<Vec<u8>, String> {
        if url.len() > MAX_URL {
            return Err("url_too_long".into());
        }
        let mut parsed = reqwest::Url::parse(url).map_err(|_| "invalid_url".to_string())?;
        for hop in 0..=MAX_REDIRECTS {
            let domain = parsed
                .host_str()
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if let Some(reason) = url_refusal(&parsed, &domain) {
                return Err(reason.into());
            }
            let address = public_address(&*self.dns, &domain)
                .await
                .map_err(|(_, reason)| reason.to_string())?;
            let client = self
                .dial
                .client(&domain, address)
                .map_err(|_| "client_failed".to_string())?;
            let mut response = client
                .get(parsed.clone())
                .send()
                .await
                .map_err(|_| "request_failed".to_string())?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get(LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| "request_failed".to_string())?;
                if hop == MAX_REDIRECTS {
                    break;
                }
                parsed = parsed
                    .join(location)
                    .map_err(|_| "invalid_redirect".to_string())?;
                continue;
            }
            if !status.is_success() {
                return Err("http_status".into());
            }
            if response
                .content_length()
                .is_some_and(|length| length > max as u64)
            {
                return Err("response_too_large".into());
            }
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| "request_failed".to_string())?
            {
                if body.len() + chunk.len() > max {
                    return Err("response_too_large".into());
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(body);
        }
        Err("too_many_redirects".into())
    }

    /// Construct the host for one component call and register its cancellation.
    pub fn host(
        self: &Arc<Self>,
        plugin: &str,
        did: &str,
        declaration: NetworkDeclaration,
        secrets: Box<dyn PluginSecrets>,
    ) -> PluginHttp {
        let id = self.next_cancellation.fetch_add(1, Ordering::Relaxed);
        let cancellation = Arc::new(PluginCancellation::default());
        self.cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(plugin.to_string())
            .or_default()
            .insert(id, cancellation.clone());
        PluginHttp {
            network: self.clone(),
            plugin: plugin.to_string(),
            did: did.to_string(),
            declaration,
            secrets,
            cancellation,
            cancellation_id: id,
            runtime: tokio::runtime::Handle::current(),
            responses: HashMap::new(),
            next_response: 1,
        }
    }
}

/// A source component's network host. It owns every live reqwest response.
struct LiveResponse {
    response: reqwest::Response,
    read: usize,
    pending: std::collections::VecDeque<Vec<u8>>,
}

/// A source component's network host. It owns every live reqwest response.
pub struct PluginHttp {
    network: Arc<PluginNetwork>,
    plugin: String,
    did: String,
    declaration: NetworkDeclaration,
    secrets: Box<dyn PluginSecrets>,
    cancellation: Arc<PluginCancellation>,
    cancellation_id: u64,
    runtime: tokio::runtime::Handle,
    responses: HashMap<u32, LiveResponse>,
    next_response: u32,
}

impl std::fmt::Debug for PluginHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHttp")
            .field("plugin", &self.plugin)
            .finish_non_exhaustive()
    }
}

impl Drop for PluginHttp {
    fn drop(&mut self) {
        if let Some(calls) = self
            .network
            .cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&self.plugin)
        {
            calls.remove(&self.cancellation_id);
        }
    }
}

async fn cancellable<F: Future>(
    cancellation: &PluginCancellation,
    future: F,
) -> Result<F::Output, &'static str> {
    if cancellation.is_cancelled() {
        return Err("cancelled");
    }
    tokio::select! {
        _ = cancellation.wait() => Err("cancelled"),
        output = future => Ok(output),
    }
}

/// Whether `ip` is on the public internet: not this computer, the local
/// network, or a range kept for anything else.
fn public_ip(ip: IpAddr) -> bool {
    fn v4_public(v4: std::net::Ipv4Addr) -> bool {
        let [a, b, c, _] = v4.octets();
        !(a == 0
            || a == 10
            || a == 127
            || a >= 224
            || (a == 100 && (64..=127).contains(&b))
            || (a == 169 && b == 254)
            || (a == 172 && (16..=31).contains(&b))
            || (a == 192 && b == 168)
            || (a == 192 && b == 0 && c == 0)
            || (a == 192 && b == 0 && c == 2)
            || (a == 192 && b == 88 && c == 99)
            || (a == 198 && (18..=19).contains(&b))
            || (a == 198 && b == 51 && c == 100)
            || (a == 203 && b == 0 && c == 113))
    }
    fn v6_public(v6: std::net::Ipv6Addr) -> bool {
        if let Some(v4) = v6.to_ipv4_mapped() {
            return v4_public(v4);
        }
        let segments = v6.segments();
        let embedded = |high: u16, low: u16| {
            let [a, b] = high.to_be_bytes();
            let [c, d] = low.to_be_bytes();
            std::net::Ipv4Addr::new(a, b, c, d)
        };
        // NAT64 (64:ff9b::/96) and 6to4 (2002::/16) reach the IPv4
        // address they carry, so that address must be public too.
        if segments[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
            return v4_public(embedded(segments[6], segments[7]));
        }
        if segments[0] == 0x2002 {
            return v4_public(embedded(segments[1], segments[2]));
        }
        let [a, b, ..] = segments;
        // Local-use NAT64 (64:ff9b:1::/48) and Teredo (2001::/32).
        if (a == 0x0064 && b == 0xff9b) || (a == 0x2001 && b == 0) {
            return false;
        }
        !(a == 0
            || (a == 0x2001 && b == 0x0db8)
            || (a == 0x2001 && b == 0x0002)
            || (a == 0x2001 && b & 0xfff0 == 0x0010)
            || (a == 0x0100 && b == 0)
            || (a & 0xfe00 == 0xfc00)
            || (a & 0xffc0 == 0xfe80)
            || (a & 0xff00 == 0xff00))
    }
    match ip {
        IpAddr::V4(v4) => v4_public(v4),
        IpAddr::V6(v6) => v6_public(v6),
    }
}

/// Why `url` may not be requested, before its host is looked up: only
/// HTTPS on port 443 to a named host, without user info.
fn url_refusal(url: &reqwest::Url, domain: &str) -> Option<&'static str> {
    if url.scheme() != "https" {
        return Some("https_required");
    }
    if url.port_or_known_default() != Some(443) {
        return Some("port_not_allowed");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Some("userinfo_not_allowed");
    }
    if domain.parse::<IpAddr>().is_ok() {
        return Some("ip_literal");
    }
    if domain == "localhost" || !domain.contains('.') || !domain.is_ascii() {
        return Some("invalid_domain");
    }
    None
}

/// The address `domain` is reached at, once every address it has is public.
async fn public_address(
    dns: &dyn PluginDns,
    domain: &str,
) -> Result<SocketAddr, (Outcome, &'static str)> {
    let addresses = dns
        .lookup(domain, 443)
        .await
        .map_err(|_| (Outcome::Failed, "dns_failed"))?;
    let Some(first) = addresses.first().copied() else {
        return Err((Outcome::Failed, "dns_empty"));
    };
    if addresses.iter().any(|ip| !public_ip(*ip)) {
        return Err((Outcome::Denied, "local_address"));
    }
    Ok(SocketAddr::new(first, 443))
}

impl PluginHttp {
    fn log(&self, outcome: Outcome, domain: &str, reason: Option<&str>) {
        if let Some(log) = self.network.access_log.get() {
            log.record(AccessEntry {
                at_ms: unix_now_ms(),
                caller: Some(self.did.clone()),
                method: "plugin_network".into(),
                spaces: Vec::new(),
                token_id: None,
                outcome,
                reason: reason.map(str::to_string),
                detail: Some(domain.to_string()),
                merge: true,
            });
        }
    }

    fn error(&self, outcome: Outcome, domain: &str, reason: &'static str) -> String {
        self.log(outcome, domain, Some(reason));
        format!("{reason}: {domain}")
    }

    fn check_cancelled(&self, domain: &str) -> Result<(), String> {
        if self.cancellation.is_cancelled() {
            Err(self.error(Outcome::Denied, domain, "cancelled"))
        } else {
            Ok(())
        }
    }

    fn allowed(&self, domain: &str) -> Result<(), String> {
        if !self.declaration.allows(domain) {
            return Err(self.error(Outcome::Denied, domain, "undeclared_domain"));
        }
        match self.network.allows(&self.plugin, &self.declaration) {
            Ok(true) => Ok(()),
            Ok(false) => Err(self.error(Outcome::Denied, domain, "not_consented")),
            Err(_) => Err(self.error(Outcome::Failed, domain, "consent_unreadable")),
        }
    }

    async fn throttle(&self, domain: &str) -> Result<(), String> {
        let wait = {
            let mut next = self.network.next.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let at = next
                .get(&(self.plugin.clone(), domain.to_string()))
                .copied();
            let wait = at.map(|at| at.saturating_duration_since(now));
            next.insert(
                (self.plugin.clone(), domain.to_string()),
                at.map_or(now, |at| at.max(now)) + Duration::from_millis(340),
            );
            wait
        };
        if let Some(wait) = wait.filter(|wait| !wait.is_zero()) {
            cancellable(&self.cancellation, tokio::time::sleep(wait))
                .await
                .map_err(|reason| self.error(Outcome::Denied, domain, reason))?;
        }
        self.check_cancelled(domain)
    }

    async fn checked_address(
        &self,
        url: &reqwest::Url,
        domain: &str,
    ) -> Result<SocketAddr, String> {
        if let Some(reason) = url_refusal(url, domain) {
            return Err(self.error(Outcome::Denied, domain, reason));
        }
        self.allowed(domain)?;
        cancellable(
            &self.cancellation,
            public_address(&*self.network.dns, domain),
        )
        .await
        .map_err(|reason| self.error(Outcome::Denied, domain, reason))?
        .map_err(|(outcome, reason)| self.error(outcome, domain, reason))
    }

    async fn request_async(&mut self, request: HttpRequest) -> Result<HttpResponse, String> {
        let mut url = request.url.clone();
        let log_domain = reqwest::Url::parse(&url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_else(|| "invalid".to_string());
        if request.url.len() > MAX_URL {
            return Err(self.error(Outcome::Denied, &log_domain, "url_too_long"));
        }
        if request
            .body
            .as_ref()
            .is_some_and(|body| body.len() > MAX_REQUEST)
        {
            return Err(self.error(Outcome::Denied, &log_domain, "request_too_large"));
        }
        if request
            .headers
            .iter()
            .map(|header| header.name.len() + header.value.len())
            .sum::<usize>()
            > MAX_HEADERS
        {
            return Err(self.error(Outcome::Denied, &log_domain, "headers_too_large"));
        }
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| self.error(Outcome::Denied, &log_domain, "invalid_method"))?;

        for hop in 0..=MAX_REDIRECTS {
            let mut parsed = reqwest::Url::parse(&url)
                .map_err(|_| self.error(Outcome::Denied, &log_domain, "invalid_url"))?;
            let domain = parsed
                .host_str()
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| "invalid".to_string());
            let address = self.checked_address(&parsed, &domain).await?;
            self.throttle(&domain).await?;

            let mut secret = None;
            if let Some(id) = &request.secret_id {
                let bound = self.declaration.secret_allows(id, &domain);
                if hop == 0 && !bound {
                    return Err(self.error(Outcome::Denied, &domain, "secret_not_allowed"));
                }
                if bound {
                    let granted = self
                        .declaration
                        .bindings()
                        .iter()
                        .any(|binding| binding.id == *id && binding.domains[0] == domain);
                    if granted {
                        secret = self.secrets.secret(id).map_err(|_| {
                            self.error(Outcome::Failed, &domain, "secret_unreadable")
                        })?;
                    }
                }
            }
            if hop == 0 && request.secret_id.is_some() && secret.is_none() {
                return Err(self.error(Outcome::Denied, &domain, "secret_missing"));
            }

            let client = self
                .network
                .dial
                .client(&domain, address)
                .map_err(|_| self.error(Outcome::Failed, &domain, "client_failed"))?;
            let mut outgoing = client.request(method.clone(), parsed.clone());
            for header in &request.headers {
                let lower = header.name.to_ascii_lowercase();
                if matches!(
                    lower.as_str(),
                    "host"
                        | "content-length"
                        | "transfer-encoding"
                        | "connection"
                        | "authorization"
                        | "cookie"
                        | "proxy-authorization"
                        | "user-agent"
                ) {
                    continue;
                }
                let name = HeaderName::from_bytes(header.name.as_bytes())
                    .map_err(|_| self.error(Outcome::Denied, &domain, "invalid_header"))?;
                let value = HeaderValue::from_str(&header.value)
                    .map_err(|_| self.error(Outcome::Denied, &domain, "invalid_header"))?;
                outgoing = outgoing.header(name, value);
            }
            if let Some(secret) = secret {
                outgoing = outgoing.bearer_auth(secret.as_str());
            }
            if let Some(body) = &request.body {
                outgoing = outgoing.body(body.clone());
            }
            let sent = cancellable(&self.cancellation, outgoing.send()).await;
            let response = match sent {
                Ok(Ok(response)) => response,
                Ok(Err(_)) => {
                    return Err(self.error(Outcome::Failed, &domain, "request_failed"));
                }
                Err(reason) => return Err(self.error(Outcome::Denied, &domain, reason)),
            };
            let status = response.status();
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string);
            if status.is_redirection() && location.is_some() && hop < MAX_REDIRECTS {
                self.log(Outcome::Allowed, &domain, None);
                let next = parsed
                    .join(location.as_deref().unwrap_or_default())
                    .map_err(|_| self.error(Outcome::Failed, &domain, "invalid_redirect"))?;
                parsed = next;
                if parsed.scheme() != "https" {
                    return Err(self.error(Outcome::Denied, &domain, "https_required"));
                }
                url = parsed.to_string();
                continue;
            }
            if status.is_redirection() && location.is_some() {
                return Err(self.error(Outcome::Denied, &domain, "too_many_redirects"));
            }
            if response
                .content_length()
                .is_some_and(|length| length > MAX_RESPONSE as u64)
            {
                return Err(self.error(Outcome::Denied, &domain, "response_too_large"));
            }
            self.log(Outcome::Allowed, &domain, None);
            let headers = response
                .headers()
                .iter()
                .filter(|(name, _)| RETRYABLE_HEADERS.contains(&name.as_str()))
                .filter_map(|(name, value)| {
                    Some(Header {
                        name: name.as_str().to_string(),
                        value: value.to_str().ok()?.to_string(),
                    })
                })
                .collect();
            let id = self.next_response;
            self.next_response += 1;
            self.responses.insert(
                id,
                LiveResponse {
                    response,
                    read: 0,
                    pending: Default::default(),
                },
            );
            return Ok(HttpResponse {
                id,
                status: status.as_u16(),
                headers,
            });
        }
        Err(self.error(Outcome::Denied, &log_domain, "too_many_redirects"))
    }

    async fn read_async(&mut self, id: u32, max_len: u32) -> Result<Option<Vec<u8>>, String> {
        let Some(live) = self.responses.get_mut(&id) else {
            return Err("unknown HTTP response handle".into());
        };
        let domain = live
            .response
            .url()
            .host_str()
            .unwrap_or("invalid")
            .to_ascii_lowercase();
        if live.pending.is_empty() {
            let cancellation = self.cancellation.clone();
            match cancellable(&cancellation, live.response.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    if live.read.saturating_add(chunk.len()) > MAX_RESPONSE {
                        self.responses.remove(&id);
                        return Err(self.error(Outcome::Denied, &domain, "response_too_large"));
                    }
                    live.read += chunk.len();
                    live.pending.push_back(chunk.to_vec());
                }
                Ok(Ok(None)) => {
                    self.responses.remove(&id);
                    return Ok(None);
                }
                Ok(Err(_)) => {
                    self.responses.remove(&id);
                    return Err(self.error(Outcome::Failed, &domain, "response_failed"));
                }
                Err(reason) => {
                    self.responses.remove(&id);
                    return Err(self.error(Outcome::Denied, &domain, reason));
                }
            }
        }
        let Some(mut chunk) = live.pending.pop_front() else {
            return Ok(None);
        };
        if chunk.len() > max_len as usize {
            let rest = chunk.split_off(max_len as usize);
            live.pending.push_front(rest);
        }
        Ok(Some(chunk))
    }
}

impl SourceHost for PluginHttp {
    fn request(&mut self, request: HttpRequest) -> Result<HttpResponse, String> {
        let runtime = self.runtime.clone();
        runtime.block_on(self.request_async(request))
    }

    fn read(&mut self, id: u32, max_len: u32) -> Result<Option<Vec<u8>>, String> {
        let runtime = self.runtime.clone();
        runtime.block_on(self.read_async(id, max_len))
    }

    fn close(&mut self, id: u32) {
        self.responses.remove(&id);
    }

    fn sleep(&mut self, ms: u64) -> Result<(), String> {
        if ms > 60_000 {
            return Err("a host sleep is longer than 60 seconds".into());
        }
        let runtime = self.runtime.clone();
        let cancellation = self.cancellation.clone();
        runtime
            .block_on(cancellable(
                &cancellation,
                tokio::time::sleep(Duration::from_millis(ms)),
            ))
            .map(|_| ())
            .map_err(str::to_string)
    }

    fn progress(&mut self, _update: FileProgress) {}

    fn begin_file(&mut self, _path: &str) -> Result<u32, String> {
        Err("this network-only host has no file output".into())
    }

    fn append_file(&mut self, _id: u32, _bytes: &[u8]) -> Result<(), String> {
        Err("this network-only host has no file output".into())
    }

    fn finish_file(&mut self, _id: u32) -> Result<(), String> {
        Err("this network-only host has no file output".into())
    }

    fn abort_file(&mut self, _id: u32) {}
}

#[cfg(test)]
mod tests {
    use super::public_ip;

    #[test]
    fn addresses_that_reach_a_private_ipv4_address_are_not_public() {
        for local in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "2002:c0a8:101::1",
            "2001:0:4136:e378::1",
        ] {
            assert!(!public_ip(local.parse().unwrap()), "{local}");
        }
        for public in [
            "93.184.216.34",
            "64:ff9b::5db8:d822",
            "2002:5db8:d822::1",
            "2606:4700::1",
        ] {
            assert!(public_ip(public.parse().unwrap()), "{public}");
        }
    }
}
