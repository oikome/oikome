// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! A small source component exercising the host contract and its limits.

#[cfg(not(feature = "reaches-out"))]
wit_bindgen::generate!({ world: "source", path: "../../../wit/source.wit" });
#[cfg(feature = "reaches-out")]
wit_bindgen::generate!({ world: "reaching", path: "wit/reaching.wit" });

#[cfg(not(feature = "reaches-out"))]
use oikome::source::{network, output, runtime};
#[cfg(not(feature = "reaches-out"))]
use oikome::source::types::{
    FileMove, FileWrite, Header, HttpRequest, Progress as FileProgress,
};

struct Plugin;

#[cfg(not(feature = "reaches-out"))]
fn result(id: u32, path: String) -> PullResult {
    PullResult {
        writes: vec![FileWrite { id, path: path.clone() }],
        moves: vec![FileMove {
            old_path: "old.md".into(),
            new_path: path.clone(),
        }],
        paths: vec![path],
        cursor: Some("next-cursor".into()),
        complete: true,
        summary: Some("{\"pages\":1}".into()),
    }
}

#[cfg(not(feature = "reaches-out"))]
impl Guest for Plugin {
    fn discover(config: String) -> Result<String, String> {
        Ok(config)
    }

    fn check(_config: String) -> Result<String, String> {
        Ok("[]".into())
    }

    fn summarize(cursor: String) -> Result<String, String> {
        Ok(cursor)
    }

    fn pull(config: String, cursor: Option<String>) -> Result<PullResult, String> {
        match config.as_str() {
            "loop" => loop {},
            "hog" => {
                let mut memory = Vec::new();
                loop {
                    memory.extend_from_slice(&vec![0; 16 * 1024 * 1024]);
                    std::hint::black_box(&memory);
                }
            }
            "big-chunk" => {
                let id = output::begin_file("file.bin")?;
                output::append_file(id, &vec![0; 2 * 1024 * 1024])?;
                output::finish_file(id)?;
                Ok(result(id, "file.bin".into()))
            }
            "big-result" => Ok(PullResult {
                writes: Vec::new(),
                moves: Vec::new(),
                paths: Vec::new(),
                cursor: Some("x".repeat(2 * 1024 * 1024)),
                complete: true,
                summary: None,
            }),
            "slow-host" => {
                runtime::sleep(120_000)?;
                Ok(result(0, "never".into()))
            }
            "staged" | "wait-host" => {
                if config == "wait-host" {
                    runtime::sleep(400)?;
                }
                output::report_progress(&FileProgress {
                    discovered: 1,
                    processed: 0,
                    total: Some(1),
                    stage: "processing".into(),
                    current: Some("file".into()),
                });
                let id = output::begin_file("folder/file.bin")?;
                output::append_file(id, b"hello ")?;
                output::append_file(id, b"world")?;
                output::finish_file(id)?;
                Ok(result(id, "folder/file.bin".into()))
            }
            _ => {
                let response = network::request(&HttpRequest {
                    method: "GET".into(),
                    url: config,
                    headers: vec![Header {
                        name: "x-test".into(),
                        value: cursor.unwrap_or_default(),
                    }],
                    body: None,
                    secret_id: Some("token".into()),
                })?;
                let file = output::begin_file("download.bin")?;
                loop {
                    match network::http_read(response.id, u32::MAX)? {
                        Some(bytes) if !bytes.is_empty() => output::append_file(file, &bytes)?,
                        _ => break,
                    }
                }
                network::http_close(response.id);
                output::finish_file(file)?;
                Ok(result(file, "download.bin".into()))
            }
        }
    }
}

#[cfg(feature = "reaches-out")]
impl Guest for Plugin {
    fn discover(_config: String) -> Result<String, String> {
        oikome::source::files::read_environment("TOKEN")
    }
    fn check(_config: String) -> Result<String, String> {
        Ok(String::new())
    }
    fn summarize(_cursor: String) -> Result<String, String> {
        Ok(String::new())
    }
    fn pull(_config: String, _cursor: Option<String>) -> Result<oikome::source::types::PullResult, String> {
        unreachable!()
    }
}

export!(Plugin);
