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

//! The schemes the app's web views load: `oikome-file` (a file of the data
//! center, read through the session) and `oikome-plugin` (an official plugin
//! page bundled with the app, under its own CSP).

use std::path::Path;

use percent_encoding::percent_decode_str;
use serde::Serialize;

use crate::{commands, AppState};

/// The web server's plugin policy, with this scheme named where it says
/// `'self'`: under `'self'`, WKWebView loaded none of a sandboxed plugin
/// page's own scripts and styles.
const PLUGIN_CSP: &str = "default-src 'none'; script-src oikome-plugin://localhost; style-src oikome-plugin://localhost 'unsafe-inline'; img-src oikome-plugin://localhost data: blob:; font-src oikome-plugin://localhost; connect-src 'none'; frame-src 'none'; child-src 'none'; worker-src 'none'; object-src 'none'; media-src 'none'; manifest-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self' oikome-app://app; sandbox allow-scripts";
const PLUGIN_PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), display-capture=(), usb=(), serial=(), hid=(), bluetooth=(), payment=(), publickey-credentials-get=(), clipboard-read=(), clipboard-write=()";

/// An answer for a web view's scheme handler.
#[derive(Debug, Serialize)]
pub struct Page {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    #[serde(skip)]
    pub body: Vec<u8>,
}

fn page(status: u16, content_type: &str, body: Vec<u8>) -> Page {
    Page {
        status,
        headers: vec![
            ("Content-Type".to_string(), content_type.to_string()),
            ("Content-Length".to_string(), body.len().to_string()),
        ],
        body,
    }
}

fn not_found() -> Page {
    page(404, "text/plain", b"not found".to_vec())
}

/// `bytes=<start>-<end>`, the end optional.
fn range(value: &str) -> Option<(u64, Option<u64>)> {
    let (start, end) = value.strip_prefix("bytes=")?.split_once('-')?;
    let start = start.parse().ok()?;
    let end: Option<u64> = if end.is_empty() {
        None
    } else {
        end.parse::<u64>().ok()
    };
    Some((start, end))
}

/// `/files/<thumb|preview|original>/<collection>/<path>`, percent-encoded.
pub async fn file(state: &AppState, path: &str, range_header: Option<&str>) -> Page {
    let Some(rest) = path.strip_prefix("/files/") else {
        return not_found();
    };
    let mut parts = rest.splitn(3, '/');
    let (Some(kind), Some(space), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
        return page(400, "text/plain", b"invalid file".to_vec());
    };
    let decode = |text: &str| {
        percent_decode_str(text)
            .decode_utf8()
            .map(|value| value.into_owned())
    };
    let (Ok(kind), Ok(space), Ok(path)) = (decode(kind), decode(space), decode(path)) else {
        return page(400, "text/plain", b"invalid file".to_vec());
    };
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return page(400, "text/plain", b"invalid file".to_vec());
    }
    let operation = match kind.as_str() {
        "thumb" => "file_thumbnail",
        "preview" => "file_preview",
        "original" => "file_original",
        _ => return not_found(),
    };
    let requested_range = range_header.and_then(range);
    match commands::call(
        state,
        operation,
        serde_json::json!({ "space": space, "path": path, "range": requested_range }),
    )
    .await
    {
        Ok(answer) => {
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
            let status = if requested_range.is_some() { 206 } else { 200 };
            let mut answer = page(status, &answer.reply.content_type, answer.body);
            answer
                .headers
                .push(("Accept-Ranges".to_string(), "bytes".to_string()));
            answer.headers.push((
                "Content-Range".to_string(),
                format!("bytes {start}-{end}/{total}"),
            ));
            answer
        }
        Err(error) => page(
            403,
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

/// `/plugins/<id>/<file>` or `/assets/<file>` from the app's bundled web
/// resources, never outside them; HTML gets the plugin SDK first.
pub async fn plugin(resources: &Path, path: &str) -> Page {
    let rest = path.trim_start_matches('/');
    let Ok(rest) = percent_decode_str(rest).decode_utf8() else {
        return page(400, "text/plain", b"invalid plugin path".to_vec());
    };
    if rest
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return page(400, "text/plain", b"invalid plugin path".to_vec());
    }
    let Ok(resources) = resources.canonicalize() else {
        return page(500, "text/plain", b"no resources".to_vec());
    };
    let file = if let Some(path) = rest.strip_prefix("assets/") {
        resources.join("assets").join(path)
    } else if let Some(path) = rest.strip_prefix("plugins/") {
        resources.join("plugins").join(path)
    } else {
        return not_found();
    };
    let Ok(file) = file.canonicalize() else {
        return not_found();
    };
    if !file.starts_with(&resources) || !file.is_file() {
        return not_found();
    }
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return not_found();
    };
    let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("");
    let body = if extension == "html" {
        with_sdk(&String::from_utf8_lossy(&bytes)).into_bytes()
    } else {
        bytes
    };
    let mut answer = page(200, content_type(&file.to_string_lossy()), body);
    answer.headers.extend([
        (
            "Content-Security-Policy".to_string(),
            PLUGIN_CSP.to_string(),
        ),
        (
            "Permissions-Policy".to_string(),
            PLUGIN_PERMISSIONS.to_string(),
        ),
        ("X-DNS-Prefetch-Control".to_string(), "off".to_string()),
    ]);
    if extension == "woff2" {
        answer
            .headers
            .push(("Access-Control-Allow-Origin".to_string(), "*".to_string()));
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn plugin_pages_stay_inside_the_resources() {
        let root = tempfile::tempdir().unwrap();
        let plugins = root.path().join("web/plugins/flomo");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("index.html"), "<html><head></head></html>").unwrap();
        std::fs::write(root.path().join("secret.txt"), "no").unwrap();
        let web = root.path().join("web");

        let found = plugin(&web, "/plugins/flomo/index.html").await;
        assert_eq!(found.status, 200);
        assert!(
            String::from_utf8_lossy(&found.body).starts_with("<script src=\"/plugins/sdk.js\">")
        );
        assert!(found
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Security-Policy"
                && v.contains("sandbox allow-scripts")
                && v.contains("script-src oikome-plugin://localhost;")));
        for outside in [
            "/plugins/../../secret.txt",
            "/plugins/%2e%2e/%2e%2e/secret.txt",
            "/secret.txt",
            "/plugins/flomo/.hidden",
        ] {
            assert_ne!(plugin(&web, outside).await.status, 200, "{outside}");
        }
    }

    #[test]
    fn ranges_are_read_as_written() {
        assert_eq!(range("bytes=2-11"), Some((2, Some(11))));
        assert_eq!(range("bytes=5-"), Some((5, None)));
        assert_eq!(range("items=1-2"), None);
    }
}
