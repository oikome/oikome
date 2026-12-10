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

//! Oikome's own plugins, taken from the plugin repository's catalog release
//! by the version and SHA-256 `built-in-plugins.json` names, and the example
//! files, both listed in OUT_DIR for the crate to build in.
//!
//! A package already downloaded is kept under the target directory and
//! checked again. `OIKOME_BUILT_IN_PLUGINS` names a folder of
//! `<id>-<version>.zip` packages to use first, such as the plugin
//! repository's `dist/` while working on one of them; a package taken from
//! there whose SHA-256 differs is used with a warning.

use std::io::Read;
use std::path::{Path, PathBuf};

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

/// Every file under `dir` but hidden ones: its path from `base`, written
/// with `/`, and where it is.
fn files_in(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            files_in(base, &path, out);
        } else {
            let from: Vec<_> = path
                .strip_prefix(base)
                .unwrap()
                .iter()
                .map(|part| part.to_str().expect("an example's path is UTF-8"))
                .collect();
            out.push((from.join("/"), path));
        }
    }
}

/// `examples.rs` in OUT_DIR: `FILES`, each example file's path under
/// `assets/examples` and its bytes.
fn list_examples() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/examples");
    watch_sources(&base);
    let mut files = Vec::new();
    files_in(&base, &base, &mut files);
    files.sort();
    let mut code = String::from("pub(crate) const FILES: &[(&str, &[u8])] = &[\n");
    for (from, path) in files {
        code.push_str(&format!(
            "    ({from:?}, include_bytes!({:?})),\n",
            path.display().to_string()
        ));
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("examples.rs");
    std::fs::write(out, code).expect("write the list of examples to OUT_DIR");
}

/// Where downloaded packages are kept between builds.
fn cache_dir() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    target.join("built-in-plugins")
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(bytes))
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
        }
        match ureq::get(url).call() {
            Ok(mut response) => {
                match response
                    .body_mut()
                    .with_config()
                    .limit(64 * 1024 * 1024)
                    .read_to_vec()
                {
                    Ok(bytes) => return Ok(bytes),
                    Err(e) => last = e.to_string(),
                }
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// The package `<id>-<version>.zip`, checked against `sha256`.
fn package(release: &str, id: &str, version: &str, expected: &str) -> Vec<u8> {
    let name = format!("{id}-{version}.zip");
    println!("cargo:rerun-if-env-changed=OIKOME_BUILT_IN_PLUGINS");
    if let Some(dir) = std::env::var_os("OIKOME_BUILT_IN_PLUGINS") {
        let path = PathBuf::from(dir).join(&name);
        if path.is_file() {
            watch(&path);
            let bytes = std::fs::read(&path).expect("read a built-in plugin package");
            if sha256(&bytes) != expected {
                println!(
                    "cargo:warning=built-in plugin {name} is taken from {} and differs from built-in-plugins.json",
                    path.display()
                );
            }
            return bytes;
        }
    }
    let cached = cache_dir().join(&name);
    if let Ok(bytes) = std::fs::read(&cached) {
        if sha256(&bytes) == expected {
            return bytes;
        }
    }
    let url = format!("{release}/{name}");
    let bytes = download(&url).unwrap_or_else(|e| {
        panic!(
            "could not download the built-in plugin {name} from {url}: {e}. \
             Building Oikome needs it once; set OIKOME_BUILT_IN_PLUGINS to a folder holding it to build offline"
        )
    });
    let got = sha256(&bytes);
    assert_eq!(
        got, expected,
        "the built-in plugin {name} from {url} has SHA-256 {got}, not the one built-in-plugins.json names"
    );
    std::fs::create_dir_all(cache_dir()).expect("create the built-in plugin cache");
    std::fs::write(&cached, &bytes).expect("keep the built-in plugin package");
    bytes
}

/// `built_in.rs` in OUT_DIR: `BUILT_IN`, each of Oikome's own plugins as its
/// files, unpacked into OUT_DIR from its package.
fn built_in_plugins() {
    let list = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("built-in-plugins.json");
    watch(&list);
    let list: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&list).expect("read built-in-plugins.json"))
            .expect("built-in-plugins.json is JSON");
    let release = list["release"]
        .as_str()
        .expect("built-in-plugins.json names its release");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("built-in");
    let _ = std::fs::remove_dir_all(&out);
    let mut code = String::from(
        "/// Oikome's own plugins, from `built-in-plugins.json`: each one's files.\n\
         pub(crate) const BUILT_IN: &[&[(&str, &[u8])]] = &[\n",
    );
    for plugin in list["plugins"]
        .as_array()
        .expect("built-in-plugins.json lists plugins")
    {
        let field = |key: &str| {
            plugin[key]
                .as_str()
                .unwrap_or_else(|| panic!("a built-in plugin has no {key}"))
                .to_string()
        };
        let (id, version, sha) = (field("id"), field("version"), field("sha256"));
        assert!(
            id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && version.bytes().all(|b| b.is_ascii_digit() || b == b'.'),
            "built-in plugin {id} {version}: an id is lowercase letters, digits and hyphens, a version x.y.z"
        );
        let bytes = package(release, &id, &version, &sha);
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .unwrap_or_else(|e| panic!("built-in plugin {id} is not a ZIP: {e}"));
        let mut files = Vec::new();
        for index in 0..archive.len() {
            let mut file = archive
                .by_index(index)
                .expect("read a built-in plugin's file");
            if file.is_dir() {
                continue;
            }
            let name = file
                .enclosed_name()
                .and_then(|path| path.to_str().map(|path| path.replace('\\', "/")))
                .unwrap_or_else(|| panic!("built-in plugin {id} has an unsafe file name"));
            let mut content = Vec::new();
            file.read_to_end(&mut content)
                .expect("read a built-in plugin's file");
            let path = out.join(&id).join(&name);
            std::fs::create_dir_all(path.parent().unwrap()).expect("unpack a built-in plugin");
            std::fs::write(&path, content).expect("unpack a built-in plugin");
            files.push((name, path));
        }
        files.sort();
        code.push_str("    &[\n");
        for (name, path) in files {
            code.push_str(&format!(
                "        ({name:?}, include_bytes!({:?})),\n",
                path.display().to_string()
            ));
        }
        code.push_str("    ],\n");
    }
    code.push_str("];\n");
    let file = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("built_in.rs");
    std::fs::write(file, code).expect("write the list of built-in plugins to OUT_DIR");
}

fn main() {
    list_examples();
    built_in_plugins();
}
