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

//! The source world, exercised with a guest built from source.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use oikome_sandbox::source::{
    FileProgress, HttpRequest, HttpResponse, SourceHost, SourceLimits, SourcePlugin, MAX_CHUNK,
};
use oikome_sandbox::{Sandbox, SandboxError};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build(features: &[&str]) -> Vec<u8> {
    let dir = repo().join("crates/oikome-sandbox/tests/guests/source");
    let name = format!("source-{}", features.first().copied().unwrap_or("plain"));
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("guests")
        .join(name);
    let mut cargo = Command::new(env!("CARGO"));
    for (key, _) in std::env::vars() {
        if (key.starts_with("CARGO_") && key != "CARGO_HOME") || key == "RUSTFLAGS" {
            cargo.env_remove(key);
        }
    }
    cargo
        .current_dir(&dir)
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg("--target-dir")
        .arg(&target);
    if !features.is_empty() {
        cargo.args(["--features", &features.join(",")]);
    }
    let out = cargo.output().expect("cargo runs");
    assert!(
        out.status.success(),
        "building the source guest failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let built = std::fs::read_dir(target.join("wasm32-unknown-unknown/release"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "wasm"))
        .expect("a .wasm file is built");
    wit_component::ComponentEncoder::default()
        .module(&std::fs::read(built).unwrap())
        .unwrap()
        .validate(true)
        .encode()
        .unwrap()
}

fn plugin() -> &'static SourcePlugin {
    static PLUGIN: OnceLock<SourcePlugin> = OnceLock::new();
    PLUGIN.get_or_init(|| {
        Sandbox::shared()
            .unwrap()
            .source_plugin(&build(&[]))
            .unwrap()
    })
}

#[derive(Default)]
struct Host {
    files: Arc<Mutex<HashMap<u32, Vec<u8>>>>,
    requests: Arc<Mutex<Vec<HttpRequest>>>,
    responses: HashMap<u32, VecDeque<Vec<u8>>>,
    progress: Arc<Mutex<Vec<FileProgress>>>,
    sleeps: Arc<Mutex<Vec<u64>>>,
}

impl SourceHost for Host {
    fn request(&mut self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request);
        self.responses.insert(
            7,
            VecDeque::from(vec![b"first".to_vec(), b"-second".to_vec()]),
        );
        Ok(HttpResponse {
            id: 7,
            status: 200,
            headers: Vec::new(),
        })
    }

    fn read(&mut self, id: u32, max_len: u32) -> Result<Option<Vec<u8>>, String> {
        assert!(max_len <= MAX_CHUNK);
        let chunks = self.responses.get_mut(&id).unwrap();
        let Some(mut chunk) = chunks.pop_front() else {
            return Ok(None);
        };
        if chunk.len() > max_len as usize {
            let rest = chunk.split_off(max_len as usize);
            chunks.push_front(rest);
        }
        Ok(Some(chunk))
    }

    fn close(&mut self, id: u32) {
        self.responses.remove(&id);
    }

    fn sleep(&mut self, ms: u64) -> Result<(), String> {
        self.sleeps.lock().unwrap().push(ms);
        if ms > 60_000 {
            return Err("a host sleep is longer than 60 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(ms));
        Ok(())
    }

    fn progress(&mut self, update: FileProgress) {
        self.progress.lock().unwrap().push(update);
    }

    fn begin_file(&mut self, _path: &str) -> Result<u32, String> {
        Ok(11)
    }

    fn append_file(&mut self, id: u32, bytes: &[u8]) -> Result<(), String> {
        self.files
            .lock()
            .unwrap()
            .entry(id)
            .or_default()
            .extend_from_slice(bytes);
        Ok(())
    }

    fn finish_file(&mut self, _id: u32) -> Result<(), String> {
        Ok(())
    }

    fn abort_file(&mut self, id: u32) {
        self.files.lock().unwrap().remove(&id);
    }
}

fn limits() -> SourceLimits {
    SourceLimits {
        memory: 64 * 1024 * 1024,
        execution: Duration::from_millis(300),
        output: 1024 * 1024,
    }
}

#[test]
fn files_and_responses_stream_through_host_handles() {
    let staged = Host::default();
    let files = staged.files.clone();
    let progress = staged.progress.clone();
    let result = plugin()
        .pull(Box::new(staged), "staged", None, limits())
        .unwrap();
    assert_eq!(result.writes[0].id, 11);
    assert_eq!(result.paths, ["folder/file.bin"]);
    assert_eq!(result.cursor.as_deref(), Some("next-cursor"));
    assert_eq!(files.lock().unwrap()[&11], b"hello world");
    assert_eq!(progress.lock().unwrap().len(), 1);

    let download = Host::default();
    let files = download.files.clone();
    let requests = download.requests.clone();
    let result = plugin()
        .pull(
            Box::new(download),
            "https://allowed.test/file",
            Some("cursor"),
            limits(),
        )
        .unwrap();
    assert_eq!(result.writes[0].id, 11);
    assert_eq!(files.lock().unwrap()[&11], b"first-second");
    let requests = requests.lock().unwrap();
    assert_eq!(requests[0].secret_id.as_deref(), Some("token"));
    assert_eq!(requests[0].headers[0].value, "cursor");
}

#[test]
fn helper_calls_use_the_same_component_contract() {
    assert_eq!(
        plugin()
            .discover(Box::new(Host::default()), "choices", limits())
            .unwrap(),
        "choices"
    );
    assert_eq!(
        plugin()
            .check(Box::new(Host::default()), "config", limits())
            .unwrap(),
        "[]"
    );
    assert_eq!(
        plugin()
            .summarize(Box::new(Host::default()), "cursor", limits())
            .unwrap(),
        "cursor"
    );
}

#[test]
fn continuous_execution_and_memory_have_limits() {
    let failed = plugin().pull(Box::new(Host::default()), "loop", None, limits());
    assert!(matches!(failed, Err(SandboxError::Time(_))), "{failed:?}");
    let failed = plugin().pull(Box::new(Host::default()), "hog", None, limits());
    assert!(
        matches!(failed, Err(SandboxError::Memory(64))),
        "{failed:?}"
    );
}

#[test]
fn chunks_and_host_sleeps_are_bounded() {
    let failed = plugin().pull(Box::new(Host::default()), "big-chunk", None, limits());
    assert!(
        matches!(failed, Err(SandboxError::Refused(_))),
        "{failed:?}"
    );
    let failed = plugin().pull(Box::new(Host::default()), "slow-host", None, limits());
    assert!(
        matches!(failed, Err(SandboxError::Refused(_))),
        "{failed:?}"
    );
    let failed = plugin().pull(Box::new(Host::default()), "big-result", None, limits());
    assert!(matches!(failed, Err(SandboxError::Output(1))), "{failed:?}");
}

#[test]
fn host_waiting_is_not_continuous_plugin_execution() {
    let started = std::time::Instant::now();
    let result = plugin().pull(Box::new(Host::default()), "wait-host", None, limits());
    assert!(result.is_ok(), "{result:?}");
    assert!(started.elapsed() >= Duration::from_millis(400));
}

#[test]
fn unknown_environment_or_network_imports_do_not_load() {
    let failed = Sandbox::shared()
        .unwrap()
        .source_plugin(&build(&["reaches-out"]));
    let Err(SandboxError::Load(why)) = failed else {
        panic!("the component loaded");
    };
    assert!(why.contains("files"), "{why}");
}

#[test]
fn a_failure_does_not_poison_the_next_call() {
    let _ = plugin().pull(Box::new(Host::default()), "loop", None, limits());
    let result = plugin().pull(Box::new(Host::default()), "staged", None, limits());
    assert!(result.is_ok());
}
