// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! The plugin catalog (plugin management): kept and browsed offline,
//! installing and updating catalog plugins, turning plugins off, the block
//! list, statuses and plugins written for another plugin interface. The
//! catalog is served from this machine, as the repository's release would.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use iceberg::io::FileIO;
use oikome_api::*;
use oikome_catalog::OikomeCatalog;
use oikome_node::{EngineRegistry, MemorySecrets, NodeConfig, OikomeSession, SessionConfig};
use serde_json::{json, Value};
use sha2::Digest;

const OWNER: Caller = Caller::Owner;

struct Node {
    _dir: tempfile::TempDir,
    catalog: Arc<OikomeCatalog>,
    engines: Arc<EngineRegistry>,
    api: Api,
}

/// Files served over HTTP, which a test can change between checks.
#[derive(Clone, Default)]
struct Served {
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    catalog_reads: Arc<AtomicUsize>,
}

impl Served {
    fn put(&self, path: &str, bytes: Vec<u8>) {
        self.files.lock().unwrap().insert(path.into(), bytes);
    }

    fn remove(&self, path: &str) {
        self.files.lock().unwrap().remove(path);
    }

    async fn start(&self) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let served = self.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let served = served.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 1024];
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        let Ok(n) = socket.read(&mut buffer).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        request.extend_from_slice(&buffer[..n]);
                    }
                    let line = String::from_utf8_lossy(&request);
                    let path = line.split(' ').nth(1).unwrap_or_default().to_string();
                    if path == "/catalog.json" {
                        served.catalog_reads.fetch_add(1, Ordering::SeqCst);
                    }
                    let body = served.files.lock().unwrap().get(&path).cloned();
                    let Some(body) = body else {
                        let response = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response).await;
                        return;
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });
        (base, server)
    }
}

async fn node_with_catalog() -> (Node, Served, String, tokio::task::JoinHandle<()>) {
    let served = Served::default();
    let (base, server) = served.start().await;
    let dir = tempfile::tempdir().unwrap();
    let catalog =
        Arc::new(OikomeCatalog::open(FileIO::new_with_fs(), dir.path().to_str().unwrap()).unwrap());
    let config = NodeConfig {
        secret_backend: Some(Arc::new(MemorySecrets::default())),
        ..NodeConfig::default()
    };
    let engines = Arc::new(EngineRegistry::new(catalog.clone(), config).unwrap());
    let api = Api::new(catalog.clone(), engines.clone())
        .with_plugin_catalog(format!("{base}/catalog.json"), format!("{base}/"));
    let node = Node {
        _dir: dir,
        catalog,
        engines,
        api,
    };
    (node, served, base, server)
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A Home card package: Photo memories, as this Oikome comes with it
/// (build.rs), under another id and version.
fn card(id: &str, version: &str, edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut manifest: Value = serde_json::from_slice(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/built-in/photo-memories/oikome-plugin.json"
    )))
    .unwrap();
    manifest["id"] = id.into();
    manifest["version"] = version.into();
    edit(&mut manifest);
    zip(&[
        (
            "oikome-plugin.json",
            &serde_json::to_vec(&manifest).unwrap(),
        ),
        (
            "index.html",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/built-in/photo-memories/index.html"
            )),
        ),
        (
            "main.js",
            include_bytes!(concat!(env!("OUT_DIR"), "/built-in/photo-memories/main.js")),
        ),
        (
            "style.css",
            include_bytes!(concat!(
                env!("OUT_DIR"),
                "/built-in/photo-memories/style.css"
            )),
        ),
    ])
}

/// A source package that connects to `domains`, with the Notion
/// connector's component as its code.
fn networked(n: &Node, id: &str, version: &str, domains: &[&str]) -> Vec<u8> {
    let wasm = std::fs::read(n.catalog.oikome_dir().join("plugins/notion/connector.wasm")).unwrap();
    let manifest = json!({
        "id": id,
        "name": "Networked",
        "by": "Someone",
        "version": version,
        "capabilities": {
            "sources": [{ "id": "pull", "name": "Pull", "kind": "notion", "entry": "connector.wasm" }]
        },
        "network": { "domains": domains }
    });
    zip(&[
        (
            "oikome-plugin.json",
            &serde_json::to_vec(&manifest).unwrap(),
        ),
        ("connector.wasm", &wasm),
    ])
}

fn days_ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
}

/// A version entry for `package`, which is served at `/<id>-<version>.zip`.
fn version(served: &Served, base: &str, id: &str, version: &str, package: Vec<u8>) -> Value {
    let path = format!("/{id}-{version}.zip");
    let entry = json!({
        "version": version,
        "minAppVersion": "0.1.0",
        "platforms": { "macos": "stable", "windows": "stable", "linux": "stable" },
        "domains": [],
        "notes": format!("What changed in {version}."),
        "publishedAt": days_ago(1),
        "download": format!("{base}{path}"),
        "sha256": format!("{:x}", sha2::Sha256::digest(&package)),
        "bytes": package.len(),
    });
    served.put(&path, package);
    entry
}

fn listed(id: &str, official: bool, listed_days_ago: i64, versions: Vec<Value>) -> Value {
    json!({
        "id": id,
        "name": id.replace('-', " "),
        "by": if official { "Oikome" } else { "Someone" },
        "description": format!("The {id} plugin."),
        "category": "photos",
        "tags": [],
        "kinds": ["cards"],
        "reads": ["Photos"],
        "official": official,
        "source": format!(
            "https://github.com/oikome/oikome-plugins/tree/main/{}/{id}",
            if official { "official" } else { "community" }
        ),
        "translations": {},
        "listedAt": days_ago(listed_days_ago),
        "updatedAt": days_ago(1),
        "versions": versions,
    })
}

fn publish(served: &Served, plugins: Vec<Value>, status: Value, downloads: Value) {
    served.put(
        "/catalog.json",
        serde_json::to_vec(&json!({
            "schemaVersion": 2,
            "generatedAt": days_ago(0),
            "categories": [
                { "id": "photos", "names": { "en": "Photos", "zh-Hans": "照片" } },
                { "id": "Not Valid", "names": { "en": "Broken" } },
                { "names": { "en": "No id" } }
            ],
            "plugins": plugins,
        }))
        .unwrap(),
    );
    served.put("/status.json", serde_json::to_vec(&status).unwrap());
    served.put(
        "/downloads.json",
        serde_json::to_vec(&json!({ "downloads": downloads })).unwrap(),
    );
}

fn no_status() -> Value {
    json!({ "deprecated": [], "removed": [], "blocked": [] })
}

async fn installed(n: &Node, id: &str) -> Plugin {
    n.api
        .list_plugins(&OWNER, Empty {})
        .await
        .unwrap()
        .into_iter()
        .find(|plugin| plugin.id == id && plugin.installed)
        .unwrap_or_else(|| panic!("{id} is not installed"))
}

fn management(plugin: &Plugin) -> &PluginManagement {
    plugin.management.as_ref().unwrap()
}

async fn browse(n: &Node, req: BrowsePlugins) -> PluginBrowse {
    n.api.browse_plugins(&OWNER, req).await.unwrap()
}

/// The catalog's own plugins on a page, without Oikome's built-ins.
fn catalog_ids(page: &PluginBrowse) -> Vec<&str> {
    page.plugins
        .iter()
        .filter(|plugin| !plugin.built_in)
        .map(|plugin| plugin.id.as_str())
        .collect()
}

fn ids(page: &PluginBrowse) -> Vec<&str> {
    page.plugins
        .iter()
        .map(|plugin| plugin.id.as_str())
        .collect()
}

async fn install(n: &Node, id: &str, version: &str) -> Result<Plugin, ApiError> {
    n.api
        .install_catalog_plugin(
            &OWNER,
            CatalogPluginRef {
                id: id.into(),
                version: version.into(),
                allow_network: None,
            },
        )
        .await
}

#[tokio::test]
async fn the_catalog_is_kept_and_browsed_offline() {
    let (n, served, base, server) = node_with_catalog().await;
    let one = |id: &str, v: &str| {
        let package = card(id, v, |_| {});
        version(&served, &base, id, v, package)
    };
    // Its newest version needs a later Oikome: the one before is offered.
    let mut later = one("alpha-card", "2.0.0");
    later["minAppVersion"] = "999.0.0".into();
    let alpha = listed(
        "alpha-card",
        true,
        2,
        vec![later, one("alpha-card", "1.0.0")],
    );
    let mut beta = listed("beta-card", false, 30, vec![one("beta-card", "1.0.0")]);
    beta["translations"] = json!({ "zh-Hans": { "name": "贝塔卡片" } });
    let mut future = one("future-card", "1.0.0");
    future["minAppVersion"] = "999.0.0".into();
    let mut next_interface = one("next-interface", "1.0.0");
    next_interface["manifestVersion"] = 2.into();
    let mut bad_sha = one("bad-sha", "1.0.0");
    bad_sha["sha256"] = "not a digest".into();
    // A download that would leave the release once resolved.
    let mut elsewhere = one("elsewhere", "1.0.0");
    elsewhere["download"] = format!("{base}/../elsewhere.zip").into();
    // Only for a system this isn't.
    let other_system = match std::env::consts::OS {
        "macos" => "windows",
        _ => "macos",
    };
    let mut elsewhere_only = one("other-system", "1.0.0");
    elsewhere_only["platforms"] = json!({ other_system: "stable" });
    // Fields this Oikome does not know are ignored, not refused.
    let mut later = listed(
        "later-fields",
        false,
        40,
        vec![one("later-fields", "1.0.0")],
    );
    later["signature"] = "for a later Oikome".into();
    later["versions"][0]["attestation"] = json!({ "anything": true });
    let mut plugins = vec![
        alpha,
        beta,
        listed("future-card", true, 30, vec![future]),
        listed("next-interface", true, 30, vec![next_interface]),
        listed("old-card", true, 30, vec![one("old-card", "1.0.0")]),
        listed("bad-card", false, 30, vec![one("bad-card", "1.0.0")]),
        listed("bad-sha", false, 30, vec![bad_sha]),
        listed("elsewhere", false, 30, vec![elsewhere]),
        listed("other-system", false, 30, vec![elsewhere_only]),
        later,
        "not an entry".into(),
    ];
    for i in 0..30 {
        let id = format!("filler-{i:02}");
        plugins.push(listed(&id, false, 20, vec![one(&id, "1.0.0")]));
    }
    publish(
        &served,
        plugins,
        json!({
            "deprecated": [{ "id": "old-card", "reason": "No longer maintained.", "replacement": "alpha-card" }],
            "blocked": [{ "id": "bad-card", "reason": "It sent data it shouldn't." }],
            "removed": [{ "id": "not-there", "reason": "Gone." }, "not a listing"],
        }),
        json!({ "alpha-card": 50, "beta-card": 5, "filler-00": "many" }),
    );

    // Nothing kept yet, and Browse never waits on the network: it offers
    // Oikome's own plugins, which are never downloaded.
    let empty = browse(&n, BrowsePlugins::default()).await;
    assert_eq!(empty.checked_at_ms, None);
    let own = empty.total;
    assert!(own > 0);
    assert!(empty
        .plugins
        .iter()
        .all(|plugin| plugin.built_in && plugin.official && plugin.downloads == 0));
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert_eq!(checked.waiting, 0);

    let first = browse(&n, BrowsePlugins::default()).await;
    // Not offered: later Oikome, other interface, no longer maintained,
    // blocked, unreadable.
    assert_eq!(first.total, 33 + own);
    assert_eq!(
        (first.plugins.len(), first.per_page, first.page),
        (24, 24, 1)
    );
    assert_eq!(ids(&first)[..2], ["alpha-card", "beta-card"]);
    assert_eq!(first.plugins[0].version, "1.0.0");
    assert_eq!(first.plugins[0].downloads, 50);
    assert_eq!(first.plugins[0].notes, "What changed in 1.0.0.");
    assert_eq!(first.categories.len(), 1);
    assert_eq!(first.categories[0].names["zh-Hans"], "照片");
    assert_eq!(first.plugins[0].min_app_version.as_deref(), Some("0.1.0"));
    assert!(first.checked_at_ms.is_some());
    let second = browse(
        &n,
        BrowsePlugins {
            page: Some(2),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(second.plugins.len() as u32, 9 + own);
    let past = browse(
        &n,
        BrowsePlugins {
            page: Some(9),
            ..Default::default()
        },
    )
    .await;
    assert!(past.plugins.is_empty() && past.total == 33 + own);
    let large = browse(
        &n,
        BrowsePlugins {
            per_page: Some(500),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(large.per_page, 48);

    // Words in any language, the maker, filters and sorting.
    let search = |query: &str| BrowsePlugins {
        query: Some(query.into()),
        ..Default::default()
    };
    assert_eq!(ids(&browse(&n, search("贝塔")).await), ["beta-card"]);
    assert_eq!(
        ids(&browse(&n, search("ALPHA oikome")).await),
        ["alpha-card"]
    );
    assert!(browse(&n, search("nothing like it"))
        .await
        .plugins
        .is_empty());
    let official = browse(
        &n,
        BrowsePlugins {
            publisher: Some(PluginPublisher::Oikome),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(catalog_ids(&official), ["alpha-card"]);
    assert_eq!(official.total, 1 + own);
    let community = browse(
        &n,
        BrowsePlugins {
            publisher: Some(PluginPublisher::Community),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(community.total, 32);
    let new = browse(
        &n,
        BrowsePlugins {
            new_only: Some(true),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ids(&new), ["alpha-card"]);
    let previews = browse(
        &n,
        BrowsePlugins {
            kind: Some(PluginKind::Preview),
            ..Default::default()
        },
    )
    .await;
    assert!(catalog_ids(&previews).is_empty());
    let by_name = browse(
        &n,
        BrowsePlugins {
            sort: Some(PluginSort::Name),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        catalog_ids(&by_name)[..3],
        ["alpha-card", "beta-card", "filler-00"]
    );
    let added = browse(
        &n,
        BrowsePlugins {
            sort: Some(PluginSort::Added),
            per_page: Some(48),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(ids(&added)[0], "alpha-card");
    assert_eq!(*catalog_ids(&added).last().unwrap(), "later-fields");

    // Offline: the kept catalog is still there.
    server.abort();
    let offline = browse(&n, BrowsePlugins::default()).await;
    assert_eq!(offline.total, 33 + own);
    assert!(n.api.check_plugins(&OWNER, Empty {}).await.is_err());
    assert_eq!(browse(&n, BrowsePlugins::default()).await.total, 33 + own);
}

#[tokio::test]
async fn a_catalog_without_its_status_list_is_not_kept() {
    let (n, served, base, server) = node_with_catalog().await;
    let package = card("alpha-card", "1.0.0", |_| {});
    let alpha = listed(
        "alpha-card",
        true,
        2,
        vec![version(&served, &base, "alpha-card", "1.0.0", package)],
    );
    publish(&served, vec![alpha], no_status(), json!({}));
    served.remove("/status.json");
    assert!(n.api.check_plugins(&OWNER, Empty {}).await.is_err());
    assert_eq!(
        browse(&n, BrowsePlugins::default()).await.checked_at_ms,
        None
    );
    // Download counts are not needed.
    publish(&served, vec![], no_status(), json!({}));
    served.remove("/downloads.json");
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    server.abort();
}

#[tokio::test]
async fn the_catalog_is_read_when_due() {
    let (n, served, _, server) = node_with_catalog().await;
    publish(&served, vec![], no_status(), json!({}));
    n.api.check_plugins_when_due().await;
    assert_eq!(served.catalog_reads.load(Ordering::SeqCst), 1);
    // Read once at start, then not again for 12 hours.
    n.api.check_plugins_when_due().await;
    assert_eq!(served.catalog_reads.load(Ordering::SeqCst), 1);
    // Read before the owner first looked: Oikome's own plugins still come.
    let plugins = n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    assert!(plugins
        .iter()
        .any(|plugin| plugin.id == "photo-memories" && plugin.installed));
    server.abort();
}

#[tokio::test]
async fn catalog_plugins_install_and_update() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    let card_version = |v: &str| {
        let package = card("alpha-card", v, |_| {});
        version(&served, &base, "alpha-card", v, package)
    };
    let mut wrong_sha = {
        let package = card("broken-card", "1.0.0", |_| {});
        version(&served, &base, "broken-card", "1.0.0", package)
    };
    wrong_sha["sha256"] = "0".repeat(64).into();
    // The catalog says it connects somewhere; its package says it doesn't.
    let mut mismatched = {
        let package = card("mismatched", "1.0.0", |_| {});
        version(&served, &base, "mismatched", "1.0.0", package)
    };
    mismatched["domains"] = json!(["api.example.com"]);
    let built_in = {
        let package = card("photo-memories", "9.0.0", |_| {});
        version(&served, &base, "photo-memories", "9.0.0", package)
    };
    // A community plugin under the id of one of Oikome's own.
    let impostor = {
        let package = card("codex", "9.0.0", |_| {});
        version(&served, &base, "codex", "9.0.0", package)
    };
    // A community plugin that would also set up an AI client.
    let sets_up_a_client = {
        let package = card("sets-up-a-client", "1.0.0", |manifest| {
            manifest["capabilities"]["mcpClients"] = json!([{
                "id": "cli",
                "name": "Some CLI",
                "command": "some-cli mcp add {url} --token {token}"
            }]);
        });
        version(&served, &base, "sets-up-a-client", "1.0.0", package)
    };
    let mut published = vec![
        listed("alpha-card", true, 2, vec![card_version("1.0.0")]),
        listed("broken-card", false, 2, vec![wrong_sha]),
        listed("mismatched", false, 2, vec![mismatched]),
        listed("photo-memories", true, 2, vec![built_in]),
        listed("sets-up-a-client", false, 2, vec![sets_up_a_client]),
        listed("codex", false, 2, vec![impostor]),
    ];
    publish(&served, published.clone(), no_status(), json!({}));

    let added = install(&n, "alpha-card", "1.0.0").await.unwrap();
    let m = management(&added);
    assert_eq!(m.origin, PluginOrigin::Catalog);
    assert!(m.official && m.enabled && m.auto_update);
    assert_eq!(m.state, PluginState::Ready);
    assert!(m.updated.is_none() && m.update.is_none());
    let error = install(&n, "broken-card", "1.0.0").await.unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_registry_checksum"));
    let error = install(&n, "mismatched", "1.0.0").await.unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_catalog_invalid"));
    let error = install(&n, "sets-up-a-client", "1.0.0").await.unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_catalog_invalid"));
    assert!(!n
        .api
        .list_plugins(&OWNER, Empty {})
        .await
        .unwrap()
        .iter()
        .any(|plugin| plugin.id == "sets-up-a-client" && plugin.installed));
    // What comes with Oikome updates from the catalog and stays Oikome's own.
    let memories = install(&n, "photo-memories", "9.0.0").await.unwrap();
    let m = management(&memories);
    assert_eq!(m.origin, PluginOrigin::BuiltIn);
    assert!(memories.built_in);
    assert_eq!(memories.version, "9.0.0");
    assert_eq!(m.updated.as_ref().unwrap().to, "9.0.0");
    // Adding it from Oikome again doesn't take it back to Oikome's version.
    let again = n
        .api
        .install_plugin(
            &OWNER,
            InstallPlugin {
                built_in: Some("photo-memories".into()),
                path: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(again.version, "9.0.0");
    // Only Oikome's own version updates one of Oikome's own.
    let error = install(&n, "codex", "9.0.0").await.unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_built_in"));
    assert!(management(&installed(&n, "codex").await).update.is_none());
    let error = install(&n, "alpha-card", "7.0.0").await.unwrap_err();
    assert_eq!(
        error.reason.as_deref(),
        Some("plugin_catalog_version_unknown")
    );

    // A new version goes in by itself, with its notes.
    published[0] = listed(
        "alpha-card",
        true,
        2,
        vec![card_version("1.1.0"), card_version("1.0.0")],
    );
    publish(&served, published.clone(), no_status(), json!({}));
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert_eq!(checked.updated.len(), 1);
    assert_eq!(
        (
            checked.updated[0].from.as_str(),
            checked.updated[0].to.as_str()
        ),
        ("1.0.0", "1.1.0")
    );
    let alpha = installed(&n, "alpha-card").await;
    assert_eq!(alpha.version, "1.1.0");
    assert_eq!(
        management(&alpha).updated.as_ref().unwrap().notes,
        "What changed in 1.1.0."
    );
    let page = browse(&n, BrowsePlugins::default()).await;
    let offered = page.plugins.iter().find(|p| p.id == "alpha-card").unwrap();
    assert_eq!(offered.installed_version.as_deref(), Some("1.1.0"));

    // With automatic updates off, it waits for the owner.
    n.api
        .set_plugin_auto_update(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: false,
            },
        )
        .await
        .unwrap();
    published[0] = listed(
        "alpha-card",
        true,
        2,
        vec![card_version("1.2.0"), card_version("1.1.0")],
    );
    publish(&served, published.clone(), no_status(), json!({}));
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert!(checked.updated.is_empty());
    assert_eq!(checked.waiting, 1);
    let alpha = installed(&n, "alpha-card").await;
    let update = management(&alpha).update.clone().unwrap();
    assert_eq!(update.version, "1.2.0");
    assert!(!update.needs_approval);
    install(&n, "alpha-card", "1.2.0").await.unwrap();
    assert_eq!(installed(&n, "alpha-card").await.version, "1.2.0");

    // Turned off, it isn't updated; turned back on, it is.
    n.api
        .set_plugin_auto_update(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: true,
            },
        )
        .await
        .unwrap();
    n.api
        .set_plugin_enabled(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: false,
            },
        )
        .await
        .unwrap();
    published[0] = listed(
        "alpha-card",
        true,
        2,
        vec![card_version("1.3.0"), card_version("1.2.0")],
    );
    publish(&served, published.clone(), no_status(), json!({}));
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert!(checked.updated.is_empty());
    assert_eq!(installed(&n, "alpha-card").await.version, "1.2.0");
    let on = n
        .api
        .set_plugin_enabled(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(on.version, "1.3.0");
    assert_eq!(management(&on).state, PluginState::Ready);

    // A plugin added from a folder is never replaced from the catalog.
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../oikome-sandbox/tests/plugins/stored-picture");
    n.api
        .install_plugin(
            &OWNER,
            InstallPlugin {
                built_in: None,
                path: Some(folder.to_string_lossy().into_owned()),
            },
        )
        .await
        .unwrap();
    published.push(listed(
        "stored-picture",
        false,
        2,
        vec![{
            let package = card("stored-picture", "9.0.0", |_| {});
            version(&served, &base, "stored-picture", "9.0.0", package)
        }],
    ));
    publish(&served, published, no_status(), json!({}));
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    let stored = installed(&n, "stored-picture").await;
    assert_eq!(stored.version, "1.0.0");
    assert_eq!(management(&stored).origin, PluginOrigin::Folder);
    assert!(management(&stored).update.is_none());
    server.abort();
}

#[tokio::test]
async fn an_update_to_new_sites_waits_for_the_owner() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    let net = |v: &str, domains: &[&str]| {
        let package = networked(&n, "networked", v, domains);
        let mut entry = version(&served, &base, "networked", v, package);
        entry["domains"] = json!(domains);
        entry
    };
    let first = net("1.0.0", &["api.example.com"]);
    publish(
        &served,
        vec![listed("networked", false, 2, vec![first.clone()])],
        no_status(),
        json!({}),
    );
    n.api
        .install_catalog_plugin(
            &OWNER,
            CatalogPluginRef {
                id: "networked".into(),
                version: "1.0.0".into(),
                allow_network: Some(true),
            },
        )
        .await
        .unwrap();
    assert!(installed(&n, "networked").await.network.unwrap().allowed);

    publish(
        &served,
        vec![listed(
            "networked",
            false,
            2,
            vec![
                net("1.1.0", &["api.example.com", "files.example.com"]),
                first,
            ],
        )],
        no_status(),
        json!({}),
    );
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert!(checked.updated.is_empty());
    assert_eq!(checked.waiting, 1);
    let waiting = installed(&n, "networked").await;
    assert_eq!(waiting.version, "1.0.0");
    let update = management(&waiting).update.clone().unwrap();
    assert!(update.needs_approval);
    assert_eq!(update.new_domains, ["files.example.com"]);
    // Allowed with the update, there's no moment without network access.
    let updated = n
        .api
        .install_catalog_plugin(
            &OWNER,
            CatalogPluginRef {
                id: "networked".into(),
                version: "1.1.0".into(),
                allow_network: Some(true),
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.version, "1.1.0");
    assert!(updated.network.unwrap().allowed);
    server.abort();
}

#[tokio::test]
async fn a_plugin_turned_off_does_nothing_and_keeps_its_grants() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    let package = card("alpha-card", "1.0.0", |_| {});
    let entry = version(&served, &base, "alpha-card", "1.0.0", package);
    publish(
        &served,
        vec![listed("alpha-card", true, 2, vec![entry])],
        no_status(),
        json!({}),
    );
    install(&n, "alpha-card", "1.0.0").await.unwrap();
    n.api
        .create_space(
            &OWNER,
            NewSpace {
                name: "photos".into(),
                kind: None,
                storage: None,
            },
        )
        .await
        .unwrap();
    n.api
        .set_plugin_collections(
            &OWNER,
            PluginCollections {
                id: "alpha-card".into(),
                collections: vec!["photos".into()],
            },
        )
        .await
        .unwrap();
    let session = OikomeSession::new(
        n.catalog.clone(),
        n.engines.clone(),
        SessionConfig::default(),
    );
    assert!(n.api.plugin_file("alpha-card", "index.html").is_some());
    assert!(session.plugin_runs("alpha-card").unwrap());

    let off = n
        .api
        .set_plugin_enabled(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(management(&off).state, PluginState::Disabled);
    assert_eq!(off.collections, ["photos"]);
    assert!(n.api.plugin_file("alpha-card", "index.html").is_none());
    assert!(!session.plugin_runs("alpha-card").unwrap());
    let error = n
        .api
        .plugin_read(
            &OWNER,
            PluginRead {
                plugin: "alpha-card".into(),
                space: "photos".into(),
                limit: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_disabled"));

    let on = n
        .api
        .set_plugin_enabled(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(management(&on).state, PluginState::Ready);
    assert_eq!(on.collections, ["photos"]);
    assert!(n.api.plugin_file("alpha-card", "index.html").is_some());
    assert!(session.plugin_runs("alpha-card").unwrap());
    server.abort();
}

#[tokio::test]
async fn the_block_list_turns_plugins_off_until_it_no_longer_names_them() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    let v1 = {
        let package = card("alpha-card", "1.0.0", |_| {});
        version(&served, &base, "alpha-card", "1.0.0", package)
    };
    let alpha = listed("alpha-card", false, 2, vec![v1.clone()]);
    publish(&served, vec![alpha.clone()], no_status(), json!({}));
    install(&n, "alpha-card", "1.0.0").await.unwrap();

    let blocked = json!({ "blocked": [{
        "id": "alpha-card",
        "reason": "It sent data it shouldn't.",
        "translations": { "zh-Hans": "它发送了不该发送的数据。" }
    }] });
    publish(&served, vec![alpha.clone()], blocked, json!({}));
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    let plugin = installed(&n, "alpha-card").await;
    let m = management(&plugin);
    assert_eq!(m.state, PluginState::Blocked);
    assert!(m.enabled);
    assert_eq!(
        m.blocked.as_ref().unwrap().translations["zh-Hans"],
        "它发送了不该发送的数据。"
    );
    assert!(n.api.plugin_file("alpha-card", "index.html").is_none());
    let error = n
        .api
        .set_plugin_enabled(
            &OWNER,
            PluginSwitch {
                id: "alpha-card".into(),
                on: true,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_blocked"));
    assert!(catalog_ids(&browse(&n, BrowsePlugins::default()).await).is_empty());

    // Taken off the list, it is back as the owner had it.
    publish(&served, vec![alpha], no_status(), json!({}));
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert_eq!(
        management(&installed(&n, "alpha-card").await).state,
        PluginState::Ready
    );

    // Only one version blocked: it moves on to one that isn't.
    let v2 = {
        let package = card("alpha-card", "1.1.0", |_| {});
        version(&served, &base, "alpha-card", "1.1.0", package)
    };
    publish(
        &served,
        vec![listed("alpha-card", false, 2, vec![v2, v1])],
        json!({ "blocked": [{ "id": "alpha-card", "reason": "Broken.", "versions": ["1.0.0"] }] }),
        json!({}),
    );
    let checked = n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    assert_eq!(checked.updated.len(), 1);
    let plugin = installed(&n, "alpha-card").await;
    assert_eq!(plugin.version, "1.1.0");
    assert_eq!(management(&plugin).state, PluginState::Ready);

    // A blocked plugin can be removed.
    publish(
        &served,
        vec![],
        json!({ "blocked": [{ "id": "alpha-card", "reason": "Harmful." }] }),
        json!({}),
    );
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    n.api
        .remove_plugin(
            &OWNER,
            PluginRef {
                id: "alpha-card".into(),
            },
        )
        .await
        .unwrap();
    server.abort();
}

#[tokio::test]
async fn deprecated_and_removed_plugins_keep_working() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    let v = |id: &str, version_: &str| {
        let package = card(id, version_, |_| {});
        version(&served, &base, id, version_, package)
    };
    let old = listed("old-card", false, 2, vec![v("old-card", "1.0.0")]);
    let gone = listed("gone-card", false, 2, vec![v("gone-card", "1.0.0")]);
    publish(&served, vec![old, gone], no_status(), json!({}));
    install(&n, "old-card", "1.0.0").await.unwrap();
    install(&n, "gone-card", "1.0.0").await.unwrap();

    // No longer maintained: still updated. Removed: no longer updated.
    let old = listed(
        "old-card",
        false,
        2,
        vec![v("old-card", "1.1.0"), v("old-card", "1.0.0")],
    );
    publish(
        &served,
        vec![old],
        json!({
            "deprecated": [{ "id": "old-card", "reason": "No longer maintained.", "replacement": "new-card" }],
            "removed": [{ "id": "gone-card", "reason": "Its maker took it down." }],
        }),
        json!({}),
    );
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    let old = installed(&n, "old-card").await;
    assert_eq!(old.version, "1.1.0");
    let deprecated = management(&old).deprecated.clone().unwrap();
    assert_eq!(deprecated.replacement.as_deref(), Some("new-card"));
    assert_eq!(management(&old).state, PluginState::Ready);
    let gone = installed(&n, "gone-card").await;
    assert_eq!(
        management(&gone).removed.as_ref().unwrap().reason,
        "Its maker took it down."
    );
    assert_eq!(management(&gone).state, PluginState::Ready);
    assert!(n.api.plugin_file("gone-card", "index.html").is_some());
    // Neither is offered.
    assert!(catalog_ids(&browse(&n, BrowsePlugins::default()).await).is_empty());
    server.abort();
}

#[tokio::test]
async fn a_plugin_for_another_interface_waits_for_a_version_that_runs() {
    let (n, served, base, server) = node_with_catalog().await;
    n.api.list_plugins(&OWNER, Empty {}).await.unwrap();
    // A package written for an interface this Oikome doesn't run.
    let folder = tempfile::tempdir().unwrap();
    let mut manifest: Value = serde_json::from_slice(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/built-in/photo-memories/oikome-plugin.json"
    )))
    .unwrap();
    manifest["id"] = "next-card".into();
    manifest["manifestVersion"] = 2.into();
    std::fs::write(
        folder.path().join("oikome-plugin.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(folder.path().join("index.html"), "<p>next</p>").unwrap();
    let error = n
        .api
        .install_plugin(
            &OWNER,
            InstallPlugin {
                built_in: None,
                path: Some(folder.path().to_string_lossy().into_owned()),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason.as_deref(), Some("plugin_not_compatible"));

    let v = |version_: &str| {
        let package = card("alpha-card", version_, |_| {});
        version(&served, &base, "alpha-card", version_, package)
    };
    publish(
        &served,
        vec![listed("alpha-card", false, 2, vec![v("1.0.0")])],
        no_status(),
        json!({}),
    );
    install(&n, "alpha-card", "1.0.0").await.unwrap();
    // As if a later Oikome stopped running the interface it is written for.
    let path = n.catalog.oikome_dir().join("plugins.json");
    let mut records: Vec<Value> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for record in records.iter_mut().filter(|r| r["id"] == "alpha-card") {
        record["manifest_version"] = 0.into();
    }
    std::fs::write(&path, serde_json::to_vec(&records).unwrap()).unwrap();
    let plugin = installed(&n, "alpha-card").await;
    assert_eq!(management(&plugin).state, PluginState::NotCompatible);
    assert!(n.api.plugin_file("alpha-card", "index.html").is_none());
    let session = OikomeSession::new(
        n.catalog.clone(),
        n.engines.clone(),
        SessionConfig::default(),
    );
    assert!(!session.plugin_runs("alpha-card").unwrap());

    // A version that runs comes in as an update.
    publish(
        &served,
        vec![listed("alpha-card", false, 2, vec![v("1.1.0"), v("1.0.0")])],
        no_status(),
        json!({}),
    );
    n.api.check_plugins(&OWNER, Empty {}).await.unwrap();
    let plugin = installed(&n, "alpha-card").await;
    assert_eq!(plugin.version, "1.1.0");
    assert_eq!(management(&plugin).state, PluginState::Ready);
    server.abort();
}
