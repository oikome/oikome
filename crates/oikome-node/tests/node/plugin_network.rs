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

//! Generic local TLS services for the plugin network policy, never a Notion mock.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use oikome_connect::network::{NetworkDeclaration, NetworkSecret};
use oikome_node::plugin_network::{
    PluginDial, PluginDns, PluginHttp, PluginNetwork, PluginSecrets,
};
use oikome_sandbox::source::{HttpRequest, SourceHost};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;
use zeroize::Zeroizing;

#[derive(Debug, Clone)]
struct SeenRequest {
    path: String,
    authorization: Option<String>,
    at: Instant,
}

struct TestServer {
    address: SocketAddr,
    certificate: reqwest::Certificate,
    seen: Arc<Mutex<Vec<SeenRequest>>>,
    stop: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl TestServer {
    async fn start() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let names = vec![
            "allowed.test".to_string(),
            "files.test".to_string(),
            "rebind.test".to_string(),
        ];
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(names).unwrap();
        let certificate = reqwest::Certificate::from_der(cert.der()).unwrap();
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(signing_key.serialize_der())),
            )
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let task = {
            let seen = seen.clone();
            let stop = stop.clone();
            tokio::spawn(async move {
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok((stream, _)) = listener.accept().await else {
                        break;
                    };
                    let Ok(mut stream) = acceptor.accept(stream).await else {
                        continue;
                    };
                    let mut bytes = vec![0; 16 * 1024];
                    let mut used = 0;
                    let headers_end = loop {
                        let Ok(read) = stream.read(&mut bytes[used..]).await else {
                            break None;
                        };
                        if read == 0 || used + read >= bytes.len() {
                            break None;
                        }
                        used += read;
                        if let Some(at) = bytes[..used].windows(4).position(|w| w == b"\r\n\r\n") {
                            break Some(at);
                        }
                    };
                    let Some(_) = headers_end else {
                        continue;
                    };
                    let text = String::from_utf8_lossy(&bytes[..used]);
                    let mut lines = text.lines();
                    let path = lines
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let authorization = lines
                        .find_map(|line| {
                            line.strip_prefix("Authorization: ")
                                .or_else(|| line.strip_prefix("authorization: "))
                        })
                        .map(str::to_string);
                    seen.lock().unwrap().push(SeenRequest {
                        path: path.clone(),
                        authorization,
                        at: Instant::now(),
                    });
                    match path.as_str() {
                        "/redirect" => {
                            let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://files.test/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        "/redirect-self" => {
                            let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://rebind.test/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        "/redirect-local" => {
                            let _ = stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1/file\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        "/slow" => {
                            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nab").await;
                            let _ = stream.flush().await;
                            tokio::time::sleep(Duration::from_secs(60)).await;
                        }
                        "/large-header" => {
                            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 67108865\r\nConnection: close\r\n\r\n").await;
                        }
                        "/large-chunked" | "/exact" => {
                            if path == "/exact" {
                                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 67108864\r\nConnection: close\r\n\r\n").await;
                            } else {
                                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").await;
                            }
                            let count = if path == "/exact" { 64 } else { 65 };
                            let chunk = vec![b'x'; 1024 * 1024];
                            for _ in 0..count {
                                if path == "/large-chunked" {
                                    let _ = stream.write_all(b"100000\r\n").await;
                                }
                                if stream.write_all(&chunk).await.is_err() {
                                    break;
                                }
                                if path == "/large-chunked" {
                                    let _ = stream.write_all(b"\r\n").await;
                                }
                            }
                            if path == "/large-chunked" {
                                let _ = stream.write_all(b"0\r\n\r\n").await;
                            }
                        }
                        _ => {
                            let body: &[u8] = if path == "/file" { b"file" } else { b"ok" };
                            let _ = stream
                                .write_all(
                                    format!(
                                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                        body.len()
                                    )
                                    .as_bytes(),
                                )
                                .await;
                            let _ = stream.write_all(body).await;
                        }
                    }
                    let _ = stream.shutdown().await;
                }
            })
        };
        Self {
            address,
            certificate,
            seen,
            stop,
            task,
        }
    }

    fn seen(&self) -> Vec<SeenRequest> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.task.abort();
    }
}

#[derive(Debug, Default)]
struct TestDns {
    answers: Mutex<HashMap<String, VecDeque<Vec<IpAddr>>>>,
}

impl TestDns {
    fn with(mut self, domain: &str, answers: &[&[IpAddr]]) -> Self {
        self.answers.get_mut().unwrap().insert(
            domain.to_string(),
            answers.iter().map(|answer| answer.to_vec()).collect(),
        );
        self
    }
}

#[async_trait]
impl PluginDns for TestDns {
    async fn lookup(&self, domain: &str, _port: u16) -> Result<Vec<IpAddr>, String> {
        let public: IpAddr = "93.184.216.34".parse().unwrap();
        let mut answers = self.answers.lock().unwrap();
        let Some(queue) = answers.get_mut(domain) else {
            return Ok(vec![public]);
        };
        if queue.len() > 1 {
            Ok(queue.pop_front().unwrap())
        } else {
            Ok(queue.front().cloned().unwrap_or_default())
        }
    }
}

#[derive(Debug)]
struct TestDial {
    address: SocketAddr,
    certificate: reqwest::Certificate,
}

impl PluginDial for TestDial {
    fn client(&self, domain: &str, _address: SocketAddr) -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .resolve(domain, self.address)
            .add_root_certificate(self.certificate.clone())
            // The test service is on this computer; a proxy set in the
            // environment must not carry the request elsewhere.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(60))
            .user_agent("Oikome-test")
            .build()
            .map_err(|e| e.to_string())
    }
}

#[derive(Default)]
struct TestSecrets;

impl PluginSecrets for TestSecrets {
    fn secret(&mut self, id: &str) -> Result<Option<Zeroizing<String>>, String> {
        Ok((id == "token").then(|| Zeroizing::new("synthetic-test-token".to_string())))
    }
}

fn declaration() -> NetworkDeclaration {
    NetworkDeclaration {
        domains: ["allowed.test", "files.test", "rebind.test", "local.test"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        secrets: vec![NetworkSecret {
            id: "token".into(),
            domains: vec!["allowed.test".into()],
        }],
    }
}

fn network(root: &std::path::Path, server: &TestServer, dns: Arc<TestDns>) -> Arc<PluginNetwork> {
    let network = PluginNetwork::with_transport(
        root,
        dns,
        Arc::new(TestDial {
            address: server.address,
            certificate: server.certificate.clone(),
        }),
    );
    network
        .grant("test-plugin", "did:key:test", &declaration())
        .unwrap();
    network
}

fn host(network: &Arc<PluginNetwork>) -> PluginHttp {
    network.host(
        "test-plugin",
        "did:key:test",
        declaration(),
        Box::new(TestSecrets),
    )
}

fn request(url: &str, secret: bool) -> HttpRequest {
    HttpRequest {
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: None,
        secret_id: secret.then(|| "token".into()),
    }
}

async fn get(mut host: PluginHttp, url: &str, secret: bool) -> Result<Vec<u8>, String> {
    let request = request(url, secret);
    tokio::task::spawn_blocking(move || {
        let response = host.request(request)?;
        let mut out = Vec::new();
        while let Some(chunk) = host.read(response.id, 1024 * 1024)? {
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secrets_stay_on_their_bound_host_and_redirects_recheck() {
    let server = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let network = network(dir.path(), &server, Arc::new(TestDns::default()));
    assert_eq!(
        get(host(&network), "https://allowed.test/ok", true)
            .await
            .unwrap(),
        b"ok"
    );
    assert_eq!(
        get(host(&network), "https://allowed.test/redirect", true)
            .await
            .unwrap(),
        b"file"
    );
    assert_eq!(
        get(host(&network), "https://files.test/file", false)
            .await
            .unwrap(),
        b"file"
    );
    let seen = server.seen();
    assert!(seen[0].authorization.as_deref() == Some("Bearer synthetic-test-token"));
    assert_eq!(
        seen[1].authorization.as_deref(),
        Some("Bearer synthetic-test-token")
    );
    assert_eq!(seen[2].authorization, None);
    assert_eq!(seen[3].authorization, None);

    let failed = get(host(&network), "https://files.test/file", true).await;
    assert!(failed.unwrap_err().contains("secret_not_allowed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undeclared_ip_port_and_nonpublic_addresses_are_refused() {
    let server = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let local: IpAddr = "127.0.0.1".parse().unwrap();
    let dns = Arc::new(TestDns::default().with("local.test", &[&[local]]));
    let network = network(dir.path(), &server, dns);
    for (url, reason) in [
        ("https://other.test/", "undeclared_domain"),
        ("https://allowed.test:444/", "port_not_allowed"),
        ("http://allowed.test/", "https_required"),
        ("https://127.0.0.1/", "ip_literal"),
        ("https://local.test/", "local_address"),
    ] {
        let failed = get(host(&network), url, false).await;
        assert!(failed.unwrap_err().contains(reason), "{url}");
    }
    assert!(server.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redirect_cannot_rebind_to_a_private_address() {
    let server = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let public: IpAddr = "93.184.216.34".parse().unwrap();
    let private: IpAddr = "127.0.0.1".parse().unwrap();
    let dns = Arc::new(TestDns::default().with("rebind.test", &[&[public], &[private]]));
    let network = network(dir.path(), &server, dns);
    let failed = get(host(&network), "https://rebind.test/redirect-self", false).await;
    assert!(failed.unwrap_err().contains("local_address"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn response_limits_and_rate_limits_are_enforced() {
    let server = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let network = network(dir.path(), &server, Arc::new(TestDns::default()));
    let failed = get(host(&network), "https://allowed.test/large-header", false).await;
    assert!(failed.unwrap_err().contains("response_too_large"));
    let failed = get(host(&network), "https://allowed.test/large-chunked", false).await;
    assert!(failed.unwrap_err().contains("response_too_large"));

    get(host(&network), "https://allowed.test/ok", false)
        .await
        .unwrap();
    get(host(&network), "https://allowed.test/ok", false)
        .await
        .unwrap();
    let seen = server.seen();
    let times: Vec<_> = seen
        .iter()
        .filter(|seen| seen.path == "/ok")
        .map(|seen| seen.at)
        .collect();
    assert!(times[1].duration_since(times[0]) >= Duration::from_millis(300));

    let exact = get(host(&network), "https://allowed.test/exact", false)
        .await
        .unwrap();
    assert_eq!(exact.len(), 64 * 1024 * 1024);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revocation_interrupts_a_blocked_response() {
    let server = TestServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let network = network(dir.path(), &server, Arc::new(TestDns::default()));
    let running = tokio::spawn(get(host(&network), "https://allowed.test/slow", false));
    for _ in 0..100 {
        if server.seen().iter().any(|seen| seen.path == "/slow") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    network.revoke("test-plugin").unwrap();
    let failed = running.await.unwrap();
    assert!(failed.unwrap_err().contains("cancelled"));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(!network.allows("test-plugin", &declaration()).unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_address_someone_gave_is_fetched_under_the_same_checks() {
    let server = TestServer::start().await;
    let root = tempfile::tempdir().unwrap();
    let local: IpAddr = "10.0.0.8".parse().unwrap();
    let dns = Arc::new(TestDns::default().with("rebind.test", &[&[local]]));
    // No consent: an address the owner gave isn't a plugin's request.
    let network = PluginNetwork::with_transport(
        root.path(),
        dns,
        Arc::new(TestDial {
            address: server.address,
            certificate: server.certificate.clone(),
        }),
    );
    let max = 64 << 20;
    assert_eq!(
        network
            .fetch_public("https://files.test/file", max)
            .await
            .unwrap(),
        b"file"
    );
    assert_eq!(
        network
            .fetch_public("https://files.test/redirect", max)
            .await
            .unwrap(),
        b"file"
    );
    for (url, reason) in [
        ("http://files.test/file", "https_required"),
        ("https://files.test:8443/file", "port_not_allowed"),
        ("https://user:pass@files.test/file", "userinfo_not_allowed"),
        ("https://127.0.0.1/file", "ip_literal"),
        ("https://localhost/file", "invalid_domain"),
        ("https://rebind.test/file", "local_address"),
        ("https://files.test/redirect-self", "local_address"),
        ("https://files.test/redirect-local", "ip_literal"),
        ("https://files.test/large-header", "response_too_large"),
        ("not a url", "invalid_url"),
    ] {
        assert_eq!(
            network.fetch_public(url, max).await.unwrap_err(),
            reason,
            "{url}"
        );
    }
    assert_eq!(
        network
            .fetch_public("https://files.test/file", 3)
            .await
            .unwrap_err(),
        "response_too_large"
    );
}
