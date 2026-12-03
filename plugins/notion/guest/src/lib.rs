// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! The Notion source component. Business logic lives in the connector crate;
//! this file only adapts it to the host's source world.

wit_bindgen::generate!({ world: "source", path: "../../../crates/oikome-sandbox/wit/source.wit" });

use std::time::Duration;

use async_trait::async_trait;
use oikome_connect::files::{FileMove, FileProgress};
use oikome_connect::notion::NotionRoot;
use oikome_connect::ConnectError;
use oikome_plugin_notion::{
    notion_sync_summary, notion_sync_summary as summary_of, FileOutput, NotionSource,
    NotionTransport, ProducedFile,
};
use oikome_plugin_notion::{API, NOTION_VERSION};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use oikome::source::{network, output, runtime};
use oikome::source::types::{
    FileMove as WitMove, FileWrite as WitWrite, Header, HttpRequest, HttpResponse, Progress,
};

#[derive(Debug, Default, Serialize, Deserialize)]
struct Config {
    #[serde(default)]
    roots: Vec<NotionRoot>,
}

struct WitClient;

fn remote(message: impl Into<String>) -> ConnectError {
    ConnectError::Remote(message.into())
}

fn read_all(response: &HttpResponse) -> Result<Vec<u8>, ConnectError> {
    let mut bytes = Vec::new();
    loop {
        match network::http_read(response.id, 1024 * 1024).map_err(remote)? {
            Some(chunk) if !chunk.is_empty() => {
                if bytes.len().saturating_add(chunk.len()) > 64 * 1024 * 1024 {
                    return Err(remote("a Notion response is larger than 64 MiB"));
                }
                bytes.extend_from_slice(&chunk);
            }
            _ => break,
        }
    }
    network::http_close(response.id);
    Ok(bytes)
}

fn retry_after(response: &HttpResponse) -> u64 {
    response
        .headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case("retry-after"))
        .and_then(|header| header.value.parse::<u64>().ok())
        .unwrap_or(1)
        .min(10)
}

#[async_trait]
impl NotionTransport for WitClient {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ConnectError> {
        for attempt in 0..4 {
            let mut headers = vec![Header {
                name: "Notion-Version".into(),
                value: NOTION_VERSION.into(),
            }];
            if body.is_some() {
                headers.push(Header {
                    name: "Content-Type".into(),
                    value: "application/json".into(),
                });
            }
            let body_bytes = body.map(serde_json::to_vec).transpose().map_err(|e| {
                ConnectError::Format(format!("could not encode the Notion request: {e}"))
            })?;
            let response = network::request(&HttpRequest {
                method: method.into(),
                url: format!("{API}{path}"),
                headers,
                body: body_bytes,
                secret_id: Some("token".into()),
            });
            let response = match response {
                Ok(response) => response,
                Err(_) if method == "GET" && attempt < 3 => {
                    self.sleep(Duration::from_secs(attempt + 1)).await?;
                    continue;
                }
                Err(error) => return Err(remote(error)),
            };
            let status = response.status;
            let wait = retry_after(&response);
            let bytes = read_all(&response)?;
            if (200..300).contains(&status) {
                return serde_json::from_slice(&bytes)
                    .map_err(|e| ConnectError::Format(format!("Notion returned invalid JSON: {e}")));
            }
            if matches!(status, 429 | 503) && attempt < 3 {
                self.sleep(Duration::from_secs(wait)).await?;
                continue;
            }
            let detail: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let message = detail
                .get("message")
                .and_then(Value::as_str)
                .map(|message| message.chars().take(300).collect::<String>())
                .unwrap_or_else(|| format!("HTTP {status}"));
            return Err(match status {
                401 => ConnectError::TokenRejected(format!(
                    "Notion rejected the API token (401); update the token in source settings: {message}"
                )),
                403 => ConnectError::Remote(format!(
                    "Notion denied access (403); share the selected content with this connection: {message}"
                )),
                404 => ConnectError::NotFound(format!(
                    "Notion content is not found or not shared (404): {message}"
                )),
                _ => ConnectError::Remote(format!("Notion could not read this content: {message}")),
            });
        }
        unreachable!("the retry loop returns or retries")
    }

    async fn download(
        &self,
        url: &str,
        path: &str,
        output: &mut dyn FileOutput,
    ) -> Result<(), ConnectError> {
        let response = network::request(&HttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: Vec::new(),
            body: None,
            secret_id: None,
        })
        .map_err(remote)?;
        if !(200..300).contains(&response.status) {
            return Err(remote(format!(
                "a Notion attachment could not be downloaded ({})",
                response.status
            )));
        }
        if response
            .headers
            .iter()
            .find(|header| header.name.eq_ignore_ascii_case("content-length"))
            .and_then(|header| header.value.parse::<usize>().ok())
            .is_some_and(|length| length > 64 * 1024 * 1024)
        {
            return Err(ConnectError::Format(
                "a Notion attachment is larger than 64 MiB".into(),
            ));
        }
        let id = output.begin(path)?;
        let mut total = 0usize;
        loop {
            match network::http_read(response.id, 1024 * 1024).map_err(remote)? {
                Some(chunk) if !chunk.is_empty() => {
                    total = total.saturating_add(chunk.len());
                    if total > 64 * 1024 * 1024 {
                        return Err(ConnectError::Format(
                            "a Notion attachment is larger than 64 MiB".into(),
                        ));
                    }
                    output.append(id, &chunk)?;
                }
                _ => break,
            }
        }
        network::http_close(response.id);
        output.finish(id)
    }

    async fn sleep(&self, duration: Duration) -> Result<(), ConnectError> {
        runtime::sleep(duration.as_millis() as u64).map_err(remote)
    }
}

#[derive(Default)]
struct HostOutput {
    files: Vec<ProducedFile>,
}

impl FileOutput for HostOutput {
    fn begin(&mut self, path: &str) -> Result<u32, ConnectError> {
        let id = output::begin_file(path).map_err(remote)?;
        self.files.push(ProducedFile {
            id,
            path: path.to_string(),
            bytes: Vec::new(),
        });
        Ok(id)
    }

    fn append(&mut self, id: u32, bytes: &[u8]) -> Result<(), ConnectError> {
        output::append_file(id, bytes).map_err(remote)
    }

    fn finish(&mut self, id: u32) -> Result<(), ConnectError> {
        output::finish_file(id).map_err(remote)
    }

    fn drain(&mut self) -> Vec<ProducedFile> {
        std::mem::take(&mut self.files)
    }
}

struct Plugin;

fn config(input: &str) -> Result<Config, String> {
    serde_json::from_str(input).map_err(|e| format!("the source configuration is unreadable: {e}"))
}

fn connect_error(error: ConnectError) -> String {
    error.to_string()
}

impl Guest for Plugin {
    fn discover(_input: String) -> Result<String, String> {
        futures::executor::block_on(async {
            let items = NotionSource::search_client(WitClient)
                .await
                .map_err(connect_error)?;
            serde_json::to_string(&items).map_err(|e| e.to_string())
        })
    }

    fn check(input: String) -> Result<String, String> {
        let config = config(&input)?;
        futures::executor::block_on(async {
            let unreadable = NotionSource::unreadable_roots_client(WitClient, &config.roots)
                .await
                .map_err(connect_error)?;
            serde_json::to_string(&unreadable).map_err(|e| e.to_string())
        })
    }

    fn summarize(cursor: String) -> Result<String, String> {
        let summary = notion_sync_summary(&cursor).map_err(connect_error)?;
        serde_json::to_string(&summary).map_err(|e| e.to_string())
    }

    fn pull(input: String, cursor: Option<String>) -> Result<PullResult, String> {
        let config = config(&input)?;
        futures::executor::block_on(async {
            let source = NotionSource::with_transport(WitClient, config.roots);
            let mut output = HostOutput::default();
            let progress = |update: FileProgress| {
                output::report_progress(&Progress {
                    discovered: update.discovered,
                    processed: update.processed,
                    total: update.total,
                    stage: update.stage,
                    current: update.current,
                });
            };
            let pulled = source
                .pull_output_with_progress(cursor.as_deref(), &progress, &mut output)
                .await
                .map_err(connect_error)?;
            let cursor_text = pulled.cursor.clone();
            let summary = cursor_text
                .as_deref()
                .map(summary_of)
                .transpose()
                .map_err(connect_error)?;
            Ok(PullResult {
                writes: pulled
                    .writes
                    .into_iter()
                    .map(|file| WitWrite {
                        id: file.id,
                        path: file.path,
                    })
                    .collect(),
                moves: pulled
                    .moves
                    .into_iter()
                    .map(|movement: FileMove| WitMove {
                        old_path: movement.from,
                        new_path: movement.to,
                    })
                    .collect(),
                paths: pulled.paths,
                cursor: pulled.cursor,
                complete: pulled.complete,
                summary: summary
                    .map(|summary| serde_json::to_string(&summary).map_err(|e| e.to_string()))
                    .transpose()?,
            })
        })
    }
}

export!(Plugin);
