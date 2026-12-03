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

//! Read-only native file and plugin schemes.

use http::{Response, StatusCode};
use percent_encoding::percent_decode_str;
use tauri::Manager;

use crate::{commands, AppState};

const PLUGIN_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; object-src 'none'; media-src 'none'; manifest-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self' tauri://localhost; sandbox allow-scripts";
const PLUGIN_PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), display-capture=(), usb=(), serial=(), hid=(), bluetooth=(), payment=(), publickey-credentials-get=(), clipboard-read=(), clipboard-write=()";

fn response(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Content-Length", body.len().to_string())
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn range(request: &http::Request<Vec<u8>>) -> Option<(u64, Option<u64>)> {
    let value = request.headers().get("range")?.to_str().ok()?;
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.parse().ok()?;
    let end: Option<u64> = if end.is_empty() {
        None
    } else {
        end.parse::<u64>().ok()
    };
    Some((start, end))
}

async fn file(state: &AppState, request: http::Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(rest) = request.uri().path().strip_prefix("/files/") else {
        return response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    };
    let mut parts = rest.splitn(3, '/');
    let (Some(kind), Some(space), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
        return response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid file".to_vec(),
        );
    };
    let decode = |text: &str| {
        percent_decode_str(text)
            .decode_utf8()
            .map(|value| value.into_owned())
    };
    let (Ok(kind), Ok(space), Ok(path)) = (decode(kind), decode(space), decode(path)) else {
        return response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid file".to_vec(),
        );
    };
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid file".to_vec(),
        );
    }
    let operation = match kind.as_str() {
        "thumb" => "file_thumbnail",
        "preview" => "file_preview",
        "original" => "file_original",
        _ => return response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec()),
    };
    let requested_range = range(&request);
    match commands::call(
        state,
        operation,
        serde_json::json!({ "space": space, "path": path, "range": requested_range }),
    )
    .await
    {
        Ok(answer) => {
            let partial = requested_range.is_some();
            let start = answer.reply.start.unwrap_or(0);
            let total = answer
                .reply
                .total
                .unwrap_or(start + answer.body.len() as u64);
            let end = if answer.body.is_empty() {
                start
            } else {
                start + answer.body.len() as u64 - 1
            };
            let mut response = response(
                if partial {
                    StatusCode::PARTIAL_CONTENT
                } else {
                    StatusCode::OK
                },
                &answer.reply.content_type,
                answer.body,
            );
            response
                .headers_mut()
                .insert("Accept-Ranges", "bytes".parse().unwrap());
            response.headers_mut().insert(
                "Content-Range",
                format!("bytes {start}-{end}/{total}").parse().unwrap(),
            );
            response
        }
        Err(error) => response(
            StatusCode::FORBIDDEN,
            "application/json",
            serde_json::to_vec(&error).unwrap_or_default(),
        ),
    }
}

fn content_type(path: &str) -> &str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn with_sdk(html: &str) -> String {
    const TAG: &str = "<script src=\"/plugins/sdk.js\"></script>";
    let lower = html.to_ascii_lowercase();
    if lower.contains("<head") {
        return format!("{TAG}{html}");
    }
    if let Some(at) = lower.find("<html") {
        let after = html[at..]
            .find('>')
            .map(|end| at + end + 1)
            .unwrap_or(html.len());
        return format!("{}{}{}", &html[..after], TAG, &html[after..]);
    }
    format!("{TAG}{html}")
}

async fn plugin(app: &tauri::AppHandle, request: http::Request<Vec<u8>>) -> Response<Vec<u8>> {
    let rest = request.uri().path().trim_start_matches('/');
    let decoded = percent_decode_str(rest)
        .decode_utf8()
        .map(|value| value.into_owned());
    let Ok(rest) = decoded else {
        return response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid plugin path".to_vec(),
        );
    };
    if rest
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return response(
            StatusCode::BAD_REQUEST,
            "text/plain",
            b"invalid plugin path".to_vec(),
        );
    }
    let Ok(resources) = app.path().resource_dir() else {
        return response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "text/plain",
            b"no resources".to_vec(),
        );
    };
    let file = if let Some(path) = rest.strip_prefix("assets/") {
        resources.join(path)
    } else if let Some(path) = rest.strip_prefix("plugins/") {
        resources.join("plugins").join(path)
    } else {
        return response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    };
    let Ok(file) = file.canonicalize() else {
        return response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    };
    if !file.starts_with(&resources) || !file.is_file() {
        return response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec());
    }
    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let html = file
                .extension()
                .is_some_and(|extension| extension == "html");
            let body = if html {
                with_sdk(&String::from_utf8_lossy(&bytes)).into_bytes()
            } else {
                bytes
            };
            let mut response =
                response(StatusCode::OK, content_type(&file.to_string_lossy()), body);
            let headers = response.headers_mut();
            headers.insert("Content-Security-Policy", PLUGIN_CSP.parse().unwrap());
            headers.insert("Permissions-Policy", PLUGIN_PERMISSIONS.parse().unwrap());
            headers.insert("X-DNS-Prefetch-Control", "off".parse().unwrap());
            if file
                .extension()
                .is_some_and(|extension| extension == "woff2")
            {
                headers.insert("Access-Control-Allow-Origin", "*".parse().unwrap());
            }
            response
        }
        Err(_) => response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec()),
    }
}

pub fn register(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .register_asynchronous_uri_scheme_protocol("oikome-file", |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                responder.respond(file(&state, request).await);
            });
        })
        .register_asynchronous_uri_scheme_protocol(
            "oikome-plugin",
            |context, request, responder| {
                let app = context.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    responder.respond(plugin(&app, request).await);
                });
            },
        )
}
