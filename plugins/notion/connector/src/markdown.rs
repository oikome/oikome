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

use super::*;
use crate::api::*;

pub(crate) fn without_extension(path: &str) -> &str {
    path.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(path)
}

pub(crate) fn parent_path(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

pub(crate) fn relative_link(from: &str, to: &str) -> String {
    let from: Vec<&str> = parent_path(from)
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let to: Vec<&str> = to.split('/').filter(|p| !p.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts = vec![".."; from.len() - common];
    parts.extend(to[common..].iter().copied());
    let path = parts.join("/");
    path.replace('%', "%25")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('?', "%3F")
}

pub(crate) fn url_id(url: &str) -> Option<String> {
    let compact = normalize_id(url);
    (compact.len() >= 32).then(|| compact[compact.len() - 32..].to_string())
}

pub(crate) fn markdown_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

pub(crate) fn tag_parts(tag: &str) -> (&str, &str, bool) {
    let inner = tag
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    let inner = inner.trim_start_matches('/').trim();
    let self_closing = inner.ends_with('/');
    let inner = inner.trim_end_matches('/').trim();
    let split = inner.find(char::is_whitespace).unwrap_or(inner.len());
    (&inner[..split], &inner[split..], self_closing)
}

pub(crate) fn attributes(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'=' {
            at += 1;
        }
        let key = &text[start..at];
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= bytes.len() || bytes[at] != b'=' {
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            continue;
        }
        at += 1;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        let quote = bytes[at];
        let value = if matches!(quote, b'\'' | b'"') {
            at += 1;
            let start = at;
            while at < bytes.len() && bytes[at] != quote {
                at += 1;
            }
            let value = &text[start..at];
            at = (at + 1).min(bytes.len());
            value
        } else {
            let start = at;
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            &text[start..at]
        };
        out.insert(
            key.to_string(),
            value
                .replace("&amp;", "&")
                .replace("&quot;", "\"")
                .replace("&lt;", "<")
                .replace("&gt;", ">"),
        );
    }
    out
}

pub(crate) fn matching_tag<'a>(
    input: &'a str,
    content_start: usize,
    name: &str,
    self_closing: bool,
) -> (&'a str, &'a str) {
    if self_closing {
        return ("", &input[content_start..]);
    }
    let close = format!("</{name}>");
    let open = format!("<{name}");
    let mut depth = 1usize;
    let mut cursor = content_start;
    while let Some(relative_close) = input[cursor..].find(&close) {
        let close_at = cursor + relative_close;
        let mut open_at = input[cursor..close_at].find(&open).map(|at| cursor + at);
        while let Some(at) = open_at {
            let valid = input[at + open.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '>' | '/'));
            if valid {
                break;
            }
            open_at = input[at + open.len()..close_at]
                .find(&open)
                .map(|next| at + open.len() + next);
        }
        if let Some(at) = open_at {
            depth += 1;
            cursor = at + open.len();
            continue;
        }
        depth -= 1;
        if depth == 0 {
            return (
                &input[content_start..close_at],
                &input[close_at + close.len()..],
            );
        }
        cursor = close_at + close.len();
    }
    ("", &input[content_start..])
}

pub(crate) fn fenced_code_end(input: &str) -> Option<usize> {
    let marker = input.chars().next()?;
    let count = input.chars().take_while(|c| *c == marker).count();
    let first_line = input.find('\n').unwrap_or(input.len());
    let mut at = first_line;
    for line in input[first_line..].split_inclusive('\n') {
        at += line.len();
        let closing = line.trim();
        if closing.chars().all(|c| c == marker) && closing.chars().count() >= count {
            return Some(at);
        }
    }
    None
}

pub(crate) fn markdown_link(input: &str, image: bool) -> Option<(&str, &str, &str)> {
    let prefix = if image { "![" } else { "[" };
    if !input.starts_with(prefix) {
        return None;
    }
    let middle = input.find("](")?;
    let end = input[middle + 2..].find(')').map(|end| middle + 2 + end)?;
    Some((
        &input[prefix.len()..middle],
        &input[middle + 2..end],
        &input[end + 1..],
    ))
}

pub(crate) fn plain_title(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find('>').map(|end| start + end + 1) {
            rest = &rest[end..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out.replace("**", "")
        .replace("~~", "")
        .replace(['*', '\\'], "")
}

fn notion_hosted(source: &str) -> bool {
    source.starts_with("https://prod-files-secure.s3.us-west-2.amazonaws.com/")
}

pub(crate) struct MarkdownConverter<'a> {
    pub(crate) client: &'a dyn NotionTransport,
    pub(crate) paths: &'a HashMap<String, String>,
    pub(crate) titles: &'a HashMap<String, String>,
    pub(crate) page_path: &'a str,
    pub(crate) previous: Option<&'a CursorItem>,
    pub(crate) reuse_assets: bool,
    pub(crate) output: &'a mut dyn FileOutput,
    pub(crate) moves: Vec<FileMove>,
    pub(crate) links: BTreeSet<String>,
    pub(crate) asset_names: HashSet<String>,
}

impl<'a> MarkdownConverter<'a> {
    fn link(&mut self, url: &str, title: &str, database: bool) -> String {
        if let Some((id, path)) = url_id(url).and_then(|id| {
            self.paths
                .get_key_value(&id)
                .map(|(id, path)| (id.clone(), path.clone()))
        }) {
            let title = self
                .titles
                .get(&id)
                .filter(|current| plain_title(title) != plain_title(current))
                .map(String::as_str)
                .unwrap_or(title);
            let title = markdown_text(title);
            self.links.insert(id);
            let target = if database && !path.ends_with(".csv") {
                format!("{}.csv", without_extension(&path))
            } else {
                path
            };
            return format!("[{title}]({})", relative_link(self.page_path, &target));
        }
        let title = markdown_text(title);
        if url.starts_with("https://") || url.starts_with("http://") {
            format!("[{title}]({url})")
        } else {
            title
        }
    }

    async fn attachment(
        &mut self,
        source: &str,
        caption: &str,
        image: bool,
    ) -> Result<String, ConnectError> {
        if !notion_hosted(source) && self.client.preserve_external() {
            let label = markdown_text(if caption.is_empty() { source } else { caption });
            return Ok(if image {
                format!("![{label}]({source})")
            } else {
                format!("[{label}]({source})")
            });
        }
        let fallback = if image { "image" } else { "attachment" };
        let name = source
            .split('?')
            .next()
            .and_then(|url| url.rsplit('/').next())
            .filter(|name| !name.is_empty())
            .unwrap_or(fallback);
        let name = std::path::Path::new(&name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(fallback);
        let name = safe_stem(name);
        let extension = PathExtension::of(source);
        let mut candidate = format!("{name}{extension}");
        let mut number = 2;
        while !self.asset_names.insert(candidate.clone()) {
            candidate = format!("{name} {number}{extension}");
            number += 1;
        }
        let folder = format!("{}.assets", without_extension(self.page_path));
        let path = format!("{folder}/{candidate}");
        let old_path = self
            .previous
            .map(|previous| format!("{}.assets/{candidate}", without_extension(&previous.path)));
        if let Some(old_path) = old_path.filter(|old| {
            self.reuse_assets
                && self
                    .previous
                    .is_some_and(|previous| previous.files.contains(old))
        }) {
            if old_path != path {
                self.moves.push(FileMove {
                    from: old_path,
                    to: path.clone(),
                });
            }
        } else {
            self.client.download(source, &path, self.output).await?;
        }
        let label = markdown_text(if caption.is_empty() {
            &candidate
        } else {
            caption
        });
        let link = relative_link(self.page_path, &path);
        Ok(if image {
            format!("![{label}]({link})")
        } else {
            format!("[{label}]({link})")
        })
    }

    fn convert_list_item<'b>(
        &'b mut self,
        inner: &'b str,
        prefix: &'b str,
    ) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let (title, body) = inner.split_once("\n\n").unwrap_or((inner, ""));
            let mut out = format!("{prefix}{}", self.convert(title.trim()).await?);
            let body = self.convert(body.trim()).await?;
            if !body.is_empty() {
                out.push('\n');
                for line in body.lines() {
                    out.push_str("  ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
            Ok(out)
        })
    }

    fn convert_list<'b>(
        &'b mut self,
        input: &'b str,
        ordered: bool,
    ) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let mut out = String::new();
            let mut rest = input;
            let mut index = 1usize;
            while let Some(start) = rest.find("<li") {
                let item = &rest[start..];
                let Some(end) = item.find('>') else {
                    break;
                };
                let (inner, after) = matching_tag(item, end + 1, "li", false);
                let prefix = if ordered {
                    format!("{index}. ")
                } else {
                    "- ".to_string()
                };
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&self.convert_list_item(inner, &prefix).await?);
                index += 1;
                rest = after;
            }
            Ok(out)
        })
    }

    pub(crate) fn convert<'b>(
        &'b mut self,
        input: &'b str,
    ) -> BoxFuture<'b, Result<String, ConnectError>> {
        Box::pin(async move {
            let mut out = String::new();
            let mut rest = input;
            while !rest.is_empty() {
                let Some((start, _)) = rest
                    .char_indices()
                    .find(|(_, c)| matches!(c, '<' | '`' | '[' | '!'))
                else {
                    out.push_str(rest);
                    break;
                };
                out.push_str(&rest[..start]);
                rest = &rest[start..];
                if rest.starts_with('`') {
                    let ticks = rest.chars().take_while(|c| *c == '`').count();
                    if ticks >= 3 {
                        let end = fenced_code_end(rest).unwrap_or(rest.len());
                        out.push_str(&rest[..end]);
                        rest = &rest[end..];
                        continue;
                    }
                    let marker = "`".repeat(ticks);
                    if let Some(end) = rest[ticks..].find(&marker) {
                        let end = ticks + end + ticks;
                        out.push_str(&rest[..end]);
                        rest = &rest[end..];
                    } else {
                        out.push_str(&marker);
                        rest = &rest[ticks..];
                    }
                    continue;
                }
                if rest.starts_with("![") {
                    if let Some((caption, source, after)) = markdown_link(rest, true) {
                        if source.starts_with("https://") {
                            out.push_str(&self.attachment(source, caption, true).await?);
                        } else {
                            out.push_str(&rest[..rest.len() - after.len()]);
                        }
                        rest = after;
                        continue;
                    }
                }
                if rest.starts_with("[^") {
                    if let Some(end) = rest.find(']') {
                        let url = &rest[2..end];
                        if url.starts_with("https://") || url.starts_with("http://") {
                            out.push_str(&self.link(url, url, false));
                            rest = &rest[end + 1..];
                            continue;
                        }
                    }
                }
                if rest.starts_with('[') {
                    if let Some((title, url, after)) = markdown_link(rest, false) {
                        out.push_str(&self.link(url, title, false));
                        rest = after;
                        continue;
                    }
                }
                if !rest.starts_with('<') {
                    let c = rest.chars().next().unwrap_or('!');
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                    continue;
                }
                let Some(end) = rest.find('>') else {
                    out.push_str(rest);
                    break;
                };
                let tag = &rest[..=end];
                if tag.starts_with("</") {
                    out.push_str(tag);
                    rest = &rest[end + 1..];
                    continue;
                }
                let (name, attribute_text, self_closing) = tag_parts(tag);
                let lower = name.to_ascii_lowercase();
                let known = matches!(
                    lower.as_str(),
                    "page"
                        | "database"
                        | "image"
                        | "file"
                        | "pdf"
                        | "audio"
                        | "video"
                        | "bookmark"
                        | "embed"
                        | "link-preview"
                        | "mention"
                        | "toggle"
                        | "callout"
                        | "columns"
                        | "column"
                        | "tabs"
                        | "tab"
                        | "equation"
                        | "date"
                        | "table-of-contents"
                        | "unknown"
                        | "custom-block"
                        | "folder"
                        | "external_object_instance"
                        | "p"
                        | "br"
                        | "b"
                        | "i"
                        | "s"
                        | "u"
                        | "span"
                        | "quote"
                        | "todo"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "ul"
                        | "ol"
                        | "li"
                        | "synced-block"
                        | "synced-block-reference"
                        | "meeting-notes"
                        | "meeting-notes-section-notes"
                        | "meeting-notes-section-summary"
                        | "meeting-notes-section-transcript"
                        | "mail"
                        | "table"
                        | "colgroup"
                        | "col"
                        | "tr"
                        | "th"
                        | "td"
                );
                if !known {
                    out.push_str(tag);
                    rest = &rest[end + 1..];
                    continue;
                }
                let attrs = attributes(attribute_text);
                let (inner, after) = matching_tag(rest, end + 1, name, self_closing);
                match lower.as_str() {
                    "page" | "database" | "folder" => {
                        let title = self.convert(inner.trim()).await?;
                        out.push_str(&self.link(
                            attrs.get("url").map(String::as_str).unwrap_or_default(),
                            &title,
                            lower == "database",
                        ));
                    }
                    "mention" => {
                        let title = if inner.trim().is_empty() {
                            attrs.get("url").cloned().unwrap_or_default()
                        } else {
                            self.convert(inner.trim()).await?
                        };
                        out.push_str(&self.link(
                            attrs.get("url").map(String::as_str).unwrap_or_default(),
                            &title,
                            attrs.get("type").is_some_and(|kind| kind == "database"),
                        ));
                    }
                    "image" | "file" | "pdf" | "audio" | "video" => {
                        let source = attrs.get("source").map(String::as_str).unwrap_or_default();
                        if source.starts_with("https://") {
                            out.push_str(
                                &self
                                    .attachment(source, inner.trim(), lower == "image")
                                    .await?,
                            );
                        } else {
                            out.push_str(&markdown_text(inner.trim()));
                        }
                    }
                    "bookmark" | "embed" | "link-preview" => {
                        let url = attrs
                            .get("url")
                            .or_else(|| attrs.get("source"))
                            .map(String::as_str)
                            .unwrap_or_default();
                        let title = if inner.is_empty() {
                            url.to_string()
                        } else {
                            self.convert(inner.trim()).await?
                        };
                        out.push_str(&self.link(url, &title, false));
                    }
                    "toggle" => {
                        let (summary, body) = inner.split_once("\n\n").unwrap_or((inner, ""));
                        out.push_str("<details><summary>");
                        out.push_str(&self.convert(summary.trim()).await?);
                        out.push_str("</summary>\n\n");
                        out.push_str(&self.convert(body).await?);
                        out.push_str("\n\n</details>");
                    }
                    "callout" => {
                        out.push_str("> [!note]");
                        let body = self.convert(inner.trim()).await?;
                        for line in body.lines() {
                            out.push_str("\n> ");
                            out.push_str(line);
                        }
                    }
                    "columns"
                    | "column"
                    | "tabs"
                    | "tab"
                    | "synced-block"
                    | "synced-block-reference"
                    | "meeting-notes"
                    | "meeting-notes-section-notes"
                    | "meeting-notes-section-summary"
                    | "meeting-notes-section-transcript"
                    | "mail" => out.push_str(&self.convert(inner).await?),
                    "equation" => out.push_str(&format!("$$\n{}\n$$", inner.trim())),
                    "date" => {
                        let start = attrs.get("start").map(String::as_str).unwrap_or_default();
                        out.push_str(start);
                        if let Some(time) = attrs.get("start-time") {
                            out.push_str(&format!(" {time}"));
                        }
                        if let Some(end) = attrs.get("end") {
                            out.push_str(&format!(" → {end}"));
                            if let Some(time) = attrs.get("end-time") {
                                out.push_str(&format!(" {time}"));
                            }
                        }
                        if let Some(zone) = attrs.get("time-zone") {
                            out.push_str(&format!(" ({zone})"));
                        }
                    }
                    "quote" => {
                        let body = self.convert(inner.trim()).await?;
                        for line in body.lines() {
                            out.push_str("> ");
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                    "todo" => {
                        let prefix = if attrs.get("checked").is_some_and(|v| v == "true") {
                            "- [x] "
                        } else {
                            "- [ ] "
                        };
                        out.push_str(&self.convert_list_item(inner, prefix).await?);
                    }
                    "h1" | "h2" | "h3" | "h4" => {
                        out.push_str(&"#".repeat(lower[1..].parse().unwrap_or(1)));
                        out.push(' ');
                        out.push_str(&self.convert(inner.trim()).await?);
                    }
                    "li" => out.push_str(&self.convert_list_item(inner, "- ").await?),
                    "ul" | "ol" => out.push_str(&self.convert_list(inner, lower == "ol").await?),
                    "table" => {
                        for (index, row) in html_table_rows(inner).into_iter().enumerate() {
                            let mut cells = Vec::new();
                            for cell in row {
                                let cell = cell.replace("<br />", " ").replace("<br/>", " ");
                                cells.push(
                                    self.convert(cell.trim())
                                        .await?
                                        .replace('|', "\\|")
                                        .replace('\n', " "),
                                );
                            }
                            out.push_str(&format!("| {} |\n", cells.join(" | ")));
                            if index == 0 {
                                out.push_str(&format!(
                                    "| {} |\n",
                                    vec!["---"; cells.len()].join(" | ")
                                ));
                            }
                        }
                    }
                    "tr" | "th" | "td" => out.push_str(&self.convert(inner).await?),
                    "colgroup" | "col" => {}
                    "b" => out.push_str(&format!("**{}**", self.convert(inner).await?)),
                    "i" => out.push_str(&format!("*{}*", self.convert(inner).await?)),
                    "s" => out.push_str(&format!("~~{}~~", self.convert(inner).await?)),
                    "u" | "span" => out.push_str(&self.convert(inner).await?),
                    "br" => out.push_str("\\\n"),
                    "p" => {
                        if self_closing {
                            out.push('\n');
                        } else {
                            out.push_str(&self.convert(inner).await?);
                        }
                    }
                    "external_object_instance" => out.push_str(&markdown_text(inner.trim())),
                    "table-of-contents" | "unknown" | "custom-block" => {}
                    _ => {}
                }
                rest = after;
            }
            Ok(out)
        })
    }
}

pub(crate) struct PathExtension;
impl PathExtension {
    fn of(url: &str) -> String {
        let path = url.split('?').next().unwrap_or_default();
        std::path::Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| !extension.is_empty() && extension.len() <= 12)
            .map(|extension| format!(".{extension}"))
            .unwrap_or_default()
    }
}

pub(crate) fn html_table_rows(table: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut rest = table;
    while let Some(start) = rest.find("<tr") {
        let Some(end) = rest[start..].find("</tr>").map(|end| start + end) else {
            break;
        };
        let row = &rest[start..end];
        let mut cells = Vec::new();
        let mut cell_rest = row;
        while let Some(cell_start) = cell_rest.find(['<']) {
            let cell = &cell_rest[cell_start..];
            if !(cell.starts_with("<th") || cell.starts_with("<td")) {
                cell_rest = &cell[1..];
                continue;
            }
            let Some(open_end) = cell.find('>') else {
                break;
            };
            let name = if cell.starts_with("<th") { "th" } else { "td" };
            let close = format!("</{name}>");
            let Some(cell_end) = cell[open_end + 1..]
                .find(&close)
                .map(|at| open_end + 1 + at)
            else {
                break;
            };
            let text = cell[open_end + 1..cell_end].to_string();
            cells.push(text.trim().to_string());
            cell_rest = &cell[cell_end + close.len()..];
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
        rest = &rest[end + 5..];
    }
    rows
}

pub(crate) fn property_value(property: &Value) -> Value {
    let Some(kind) = property.get("type").and_then(Value::as_str) else {
        return Value::Null;
    };
    let value = property.get(kind).unwrap_or(&Value::Null);
    match kind {
        "title" | "rich_text" => json!(plain_text(value)),
        "number" => value.clone(),
        "select" | "status" => value.get("name").cloned().unwrap_or(Value::Null),
        "multi_select" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option.get("name").cloned())
            .collect::<Vec<_>>()),
        "checkbox" => value.clone(),
        "date" => json!(value.get("start").and_then(Value::as_str).map(|start| value
            .get("end")
            .and_then(Value::as_str)
            .map(|end| format!("{start}/{end}"))
            .unwrap_or_else(|| start.to_string()))),
        "people" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|person| person.get("name").cloned())
            .collect::<Vec<_>>()),
        "files" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .map(|file| file.get("name").cloned().unwrap_or(Value::Null))
            .collect::<Vec<_>>()),
        "relation" => json!(value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|page| page.get("id").and_then(Value::as_str))
            .collect::<Vec<_>>()),
        "formula" => property_value(value),
        "rollup" => {
            if value.get("type").and_then(Value::as_str) == Some("array") {
                json!(value
                    .get("array")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(property_value)
                    .collect::<Vec<_>>())
            } else {
                property_value(value)
            }
        }
        "unique_id" => json!(format!(
            "{}{}",
            value
                .get("prefix")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            value
                .get("number")
                .and_then(Value::as_i64)
                .unwrap_or_default()
        )),
        "created_by" | "last_edited_by" => value
            .get("name")
            .or_else(|| value.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
        _ => value
            .as_str()
            .map(|text| json!(text))
            .unwrap_or_else(|| value.clone()),
    }
}

pub(crate) fn csv_cell(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(csv_cell).collect::<Vec<_>>().join("; "),
        _ => value.to_string(),
    }
}

pub(crate) fn csv_escape(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// YAML front matter and CSV rows use the same property values. JSON strings
/// and arrays are valid YAML flow values, so no second serializer is needed.
pub(crate) fn row_properties(raw: &Value) -> BTreeMap<String, Value> {
    raw.get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, property)| (name.clone(), property_value(property)))
        .collect()
}

pub(crate) fn front_matter(properties: &BTreeMap<String, Value>) -> String {
    let mut out = String::from("---\n");
    for (name, value) in properties {
        out.push_str(&serde_json::to_string(name).unwrap_or_else(|_| "\"property\"".into()));
        out.push_str(": ");
        out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".into()));
        out.push('\n');
    }
    out.push_str("---\n\n");
    out
}

pub(crate) fn database_csv(properties: &BTreeMap<String, Value>, rows: &[&Item]) -> String {
    let mut names = BTreeSet::new();
    for name in properties.keys() {
        names.insert(name.clone());
    }
    for row in rows {
        for name in row_properties(&row.raw).keys() {
            names.insert(name.clone());
        }
    }
    let names: Vec<String> = names.into_iter().collect();
    let mut out = names
        .iter()
        .map(|name| csv_escape(name))
        .collect::<Vec<_>>()
        .join(",");
    out.push('\n');
    for row in rows {
        let values = row_properties(&row.raw);
        out.push_str(
            &names
                .iter()
                .map(|name| csv_escape(&csv_cell(values.get(name).unwrap_or(&Value::Null))))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    out
}
