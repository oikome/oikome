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

//! Real-account comparison of native and component sync. No Notion mock.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use iceberg::io::FileIO;
use oikome_api::{Caller, Empty};
use oikome_catalog::{OikomeCatalog, SourceTarget};
use oikome_connect::files::FileConnector;
use oikome_connect::network::{NetworkDeclaration, NetworkSecret};
use oikome_connect::notion::{NotionRoot, NotionRootKind};
use oikome_connect::SourceConfig;
use oikome_core::CreateSpaceRequest;
use oikome_node::access_log::{AccessLog, AccessQuery};
use oikome_node::{EngineRegistry, NodeConfig, OikomeSession, SessionConfig};
use oikome_plugin_notion::NotionSource;
use reqwest::header::HeaderMap;
use serde_json::{json, Value};
use zeroize::Zeroizing;

const EXTERNAL: &str = "https://www.notion.so/images/meta/default.png";
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

fn headers(token: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("Authorization", format!("Bearer {token}").parse().unwrap());
    headers.insert("Notion-Version", "2026-12-01".parse().unwrap());
    headers
}

async fn request(
    client: &reqwest::Client,
    token: &str,
    method: reqwest::Method,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    tokio::time::sleep(std::time::Duration::from_millis(340)).await;
    let response = client
        .request(method, format!("https://api.notion.com/v1{path}"))
        .headers(headers(token))
        .json(body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = response.status();
    let value: Value = response.json().await.map_err(|e| e.to_string())?;
    if status.is_success() {
        Ok(value)
    } else {
        Err(format!("Notion fixture request failed with HTTP {status}"))
    }
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, at: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_notion_native_and_wasm_sync_match_except_external_images() {
    let (Ok(token), Ok(sandbox)) = (
        std::env::var("OIKOME_TEST_NOTION_TOKEN"),
        std::env::var("OIKOME_TEST_NOTION_PAGE"),
    ) else {
        eprintln!("skipping real Notion test: OIKOME_TEST_NOTION_TOKEN or OIKOME_TEST_NOTION_PAGE is not set");
        return;
    };
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::new();
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let title = format!("Oikome Network Comparison {suffix}");
    let created = request(
        &client,
        &token,
        reqwest::Method::POST,
        "/pages",
        &json!({
            "parent": {"page_id": sandbox},
            "properties": {"title": [{"text": {"content": title}}]}
        }),
    )
    .await
    .unwrap();
    let page = created["id"].as_str().unwrap().to_string();
    let result: Result<(), String> = async {
        let upload = request(
            &client,
            &token,
            reqwest::Method::POST,
            "/file_uploads",
            &json!({
                "mode": "single_part",
                "filename": "oikome-network-probe.png",
                "content_type": "image/png"
            }),
        )
        .await?;
        let upload_id = upload["id"].as_str().unwrap();
        let png = BASE64.decode(PNG).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(340)).await;
        let sent = client
            .post(format!(
                "https://api.notion.com/v1/file_uploads/{upload_id}/send"
            ))
            .headers(headers(&token))
            .multipart(
                reqwest::multipart::Form::new().part(
                    "file",
                    reqwest::multipart::Part::bytes(png.clone())
                        .file_name("oikome-network-probe.png")
                        .mime_str("image/png")
                        .unwrap(),
                ),
            )
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !sent.status().is_success() {
            return Err("could not upload the Notion fixture image".into());
        }
        request(
            &client,
            &token,
            reqwest::Method::PATCH,
            &format!("/blocks/{page}/children"),
            &json!({
                "children": [
                    {"object": "block", "type": "image", "image": {
                        "type": "file_upload", "file_upload": {"id": upload_id}
                    }},
                    {"object": "block", "type": "image", "image": {
                        "type": "external", "external": {"url": EXTERNAL}
                    }}
                ]
            }),
        )
        .await?;

        let selected = NotionRoot {
            id: page.clone(),
            kind: NotionRootKind::Page,
            data_source_id: None,
            title: None,
        };
        let native = NotionSource::new(Zeroizing::new(token.clone()), vec![selected.clone()])
            .map_err(|e| e.to_string())?;
        let old = native.pull_files(None).await.map_err(|e| e.to_string())?;
        let old: BTreeMap<String, Vec<u8>> = old
            .writes
            .into_iter()
            .map(|write| (write.path, write.bytes))
            .collect();

        let dir = tempfile::tempdir().unwrap();
        let catalog = Arc::new(
            OikomeCatalog::open(FileIO::new_with_fs(), dir.path().to_str().unwrap()).unwrap(),
        );
        let engines = Arc::new(
            EngineRegistry::new(
                catalog.clone(),
                NodeConfig {
                    secret_backend: Some(Arc::new(oikome_node::MemorySecrets::default())),
                    ..Default::default()
                },
            )
            .unwrap(),
        );
        let api = oikome_api::Api::new(catalog.clone(), engines.clone());
        api.list_plugins(&Caller::Owner, Empty {}).await.unwrap();
        let declaration = NetworkDeclaration {
            domains: vec![
                "api.notion.com".into(),
                "prod-files-secure.s3.us-west-2.amazonaws.com".into(),
            ],
            secrets: vec![NetworkSecret {
                id: "token".into(),
                domains: vec!["api.notion.com".into()],
            }],
        };
        engines
            .plugin_network()
            .grant("notion", "did:key:test-notion", &declaration)
            .unwrap();
        let log = AccessLog::open(&catalog.oikome_dir()).unwrap();
        engines.plugin_network().set_access_log(log.clone());
        let owner = OikomeSession::new(catalog.clone(), engines, SessionConfig::default());
        let destination = dir.path().join("wasm");
        std::fs::create_dir(&destination).unwrap();
        owner
            .create_space(CreateSpaceRequest {
                name: "wasm".into(),
                place: Some(oikome_catalog::space::PLACE_LOCAL.into()),
                path: Some(destination.to_string_lossy().into_owned()),
                ..Default::default()
            })
            .await
            .unwrap();
        owner
            .add_file_source(
                "wasm",
                "wasm",
                SourceTarget {
                    table: None,
                    plugin: Some("notion".into()),
                    capability: Some("notion".into()),
                },
                SourceConfig::Notion {
                    roots: vec![selected],
                    folder: String::new(),
                },
                None,
                Some(Zeroizing::new(token.clone())),
            )
            .await
            .unwrap();
        let started = Instant::now();
        owner.pull_wasm_at("wasm", &destination).await.unwrap();
        let elapsed = started.elapsed();
        let new = files(&destination);
        let requests: u64 = log
            .list(&AccessQuery {
                limit: 500,
                ..Default::default()
            })
            .unwrap()
            .iter()
            .filter(|row| row.method == "plugin_network")
            .map(|row| row.count)
            .sum();
        eprintln!("real Notion component sync: {elapsed:?}, {requests} requests");

        let old_external: Vec<&String> = old
            .keys()
            .filter(|path| path.ends_with("default.png"))
            .collect();
        assert_eq!(
            old_external.len(),
            1,
            "the old external image was not downloaded"
        );
        assert!(!new.keys().any(|path| path.ends_with("default.png")));
        let old_markdown = old_external[0].replace(".assets/default.png", ".md");
        let old_body = String::from_utf8_lossy(&old[&old_markdown]).into_owned();
        let new_body = String::from_utf8_lossy(&new[&old_markdown]).into_owned();
        assert!(old_body.contains(".assets/default.png"));
        assert!(new_body.contains(EXTERNAL));
        assert!(!new_body.contains(".assets/default.png"));
        assert_eq!(old.len(), new.len() + 1);
        for (path, old_bytes) in &old {
            if path == &old_markdown || path == old_external[0] {
                continue;
            }
            assert_eq!(new.get(path), Some(old_bytes), "different bytes for {path}");
        }
        let uploaded: Vec<_> = new
            .iter()
            .filter(|(path, _)| path.ends_with("oikome-network-probe.png"))
            .collect();
        assert_eq!(uploaded.len(), 1);
        assert_eq!(uploaded[0].1, &png);
        Ok(())
    }
    .await;
    let _ = request(
        &client,
        &token,
        reqwest::Method::PATCH,
        &format!("/pages/{page}"),
        &json!({"in_trash": true}),
    )
    .await;
    result.unwrap();
}
