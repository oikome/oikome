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

//! Build the bundled Notion source component from source. The component is
//! never checked in; its only destination is this crate's OUT_DIR.

use std::path::{Path, PathBuf};
use std::process::Command;

fn watch(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}

fn watch_sources(path: &Path) {
    watch(path);
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            watch_sources(&entry.unwrap().path());
        }
    }
}

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let guest = root.join("plugins/notion/guest");
    let target = root.join("target/plugin-guests");
    for path in [
        guest.join("Cargo.toml"),
        guest.join("Cargo.lock"),
        root.join("plugins/notion/connector/Cargo.toml"),
        root.join("crates/oikome-connect/Cargo.toml"),
        root.join("crates/oikome-sandbox/wit/source.wit"),
        root.join("rust-toolchain.toml"),
    ] {
        watch(&path);
    }
    for path in [
        guest.join("src"),
        root.join("plugins/notion/connector/src"),
        root.join("crates/oikome-connect/src"),
    ] {
        watch_sources(&path);
    }

    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    for (key, _) in std::env::vars() {
        if (key.starts_with("CARGO_") && key != "CARGO_HOME")
            || matches!(key.as_str(), "RUSTFLAGS" | "CARGO_ENCODED_RUSTFLAGS")
        {
            cargo.env_remove(key);
        }
    }
    let output = cargo
        .current_dir(&guest)
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg("--target-dir")
        .arg(&target)
        .output()
        .expect("run the Notion guest's cargo build");
    assert!(
        output.status.success(),
        "building the Notion guest failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let module = target.join("wasm32-unknown-unknown/release/oikome_notion_guest.wasm");
    let component = wit_component::ComponentEncoder::default()
        .module(&std::fs::read(&module).expect("read the built Notion module"))
        .expect("read the Notion module as a core module")
        .validate(true)
        .encode()
        .expect("encode the Notion component");
    assert!(
        component.len() <= 8 * 1024 * 1024,
        "the Notion component is larger than 8 MiB: {}",
        component.len()
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("notion-connector.wasm");
    std::fs::write(&out, &component).expect("write the Notion component to OUT_DIR");
}
