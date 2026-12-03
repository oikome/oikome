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
use crate::markdown::*;
use crate::paths::*;
use crate::sync::query_rows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoveryKind {
    Page,
    Database,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChildReference {
    pub(crate) id: String,
    pub(crate) kind: DiscoveryKind,
}

pub(crate) struct DiscoveryTask {
    pub(crate) id: String,
    pub(crate) kind: DiscoveryKind,
    pub(crate) parent: Option<String>,
    pub(crate) item: Option<Item>,
}

#[derive(Default)]
pub(crate) struct Discovery {
    pub(crate) by_id: HashMap<String, Item>,
    pub(crate) bodies: HashMap<String, String>,
    pub(crate) exports: HashMap<String, Vec<DatabaseExport>>,
    pub(crate) ancestors: HashMap<String, Vec<Item>>,
}

pub(crate) fn without_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
        let marker = "`".repeat(ticks);
        let after = &rest[start + ticks..];
        if let Some(end) = after.find(&marker) {
            rest = &after[end + ticks..];
        } else {
            out.push_str(&rest[start..]);
            return out;
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn child_references(markdown: &str) -> Vec<ChildReference> {
    let mut references = Vec::new();
    let mut fence = None;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let fence_marker = marker.filter(|marker| trimmed.chars().take(3).all(|c| c == *marker));
        if let Some(active) = fence {
            if fence_marker == Some(active) {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = fence_marker {
            fence = Some(marker);
            continue;
        }
        let line = without_inline_code(line);
        let mut rest = line.as_str();
        while let Some(start) = rest.find('<') {
            let Some(end) = rest[start..].find('>').map(|end| start + end + 1) else {
                break;
            };
            let tag = &rest[start..end];
            rest = &rest[end..];
            if tag.starts_with("</") {
                continue;
            }
            let (name, attribute_text, _) = tag_parts(tag);
            let kind = match name {
                "page" => DiscoveryKind::Page,
                "database" => DiscoveryKind::Database,
                "folder" => DiscoveryKind::Folder,
                _ => continue,
            };
            let attrs = attributes(attribute_text);
            if let Some(id) = attrs.get("url").and_then(|url| url_id(url)) {
                references.push(ChildReference { id, kind });
            }
        }
    }
    references
}

pub(crate) async fn child_blocks(
    client: &dyn NotionTransport,
    id: &str,
) -> Result<(Vec<ChildReference>, bool), ConnectError> {
    let mut cursor: Option<String> = None;
    let mut references = Vec::new();
    let mut needs_markdown = false;
    loop {
        let mut path = format!("/blocks/{id}/children?page_size=100");
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&start_cursor={cursor}"));
        }
        let page = client.get(&path).await?;
        for raw in page
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let kind = raw.get("type").and_then(Value::as_str);
            if kind == Some("unsupported")
                && raw.get("has_children").and_then(Value::as_bool) == Some(true)
            {
                needs_markdown = true;
            }
            let kind = match kind {
                Some("child_page") => DiscoveryKind::Page,
                Some("child_database") => DiscoveryKind::Database,
                Some("folder") => DiscoveryKind::Folder,
                _ => continue,
            };
            if let Some(id) = raw.get("id").and_then(Value::as_str).map(normalize_id) {
                references.push(ChildReference { id, kind });
            }
        }
        cursor = page
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if page.get("has_more").and_then(Value::as_bool) != Some(true) || cursor.is_none() {
            break;
        }
    }
    Ok((references, needs_markdown))
}

pub(crate) async fn readable_ancestors(
    client: &dyn NotionTransport,
    item: &Item,
) -> Result<Vec<Item>, ConnectError> {
    let mut ancestors = Vec::new();
    let mut parent = item.parent.clone();
    let mut seen = HashSet::from([item.root.id.clone()]);
    'ancestors: while let Some(id) = parent {
        if !seen.insert(id.clone()) {
            break;
        }
        let mut found = None;
        for endpoint in [
            format!("/pages/{id}"),
            format!("/databases/{id}"),
            format!("/data_sources/{id}"),
            format!("/blocks/{id}"),
        ] {
            match client.get(&endpoint).await {
                Ok(raw) => {
                    if raw.get("object").and_then(Value::as_str) == Some("block") {
                        parent = parent_id(&raw);
                        continue 'ancestors;
                    }
                    found = item_from_raw(client, &raw).await?;
                    if found.is_some() {
                        break;
                    }
                }
                Err(error) if is_not_found(&error) => {}
                Err(error) => return Err(error),
            }
        }
        let Some(ancestor) = found else { break };
        parent = ancestor.parent.clone();
        ancestors.push(ancestor);
    }
    ancestors.reverse();
    Ok(ancestors)
}

impl<T: NotionTransport> NotionSource<T> {
    pub(crate) async fn discover(
        &self,
        previous: &Cursor,
        progress: Progress<'_>,
    ) -> Result<Discovery, ConnectError> {
        let metadata = inventory(&self.client)
            .await?
            .into_iter()
            .map(|item| (item.root.id.clone(), item))
            .collect::<HashMap<_, _>>();
        let mut pending = VecDeque::new();
        let mut discovery = Discovery::default();
        let mut discovered = 0u64;
        for root in &self.roots {
            let id = normalize_id(&root.id);
            let endpoint = match root.kind {
                NotionRootKind::Page => format!("/pages/{id}"),
                NotionRootKind::Database => format!("/databases/{id}"),
            };
            let raw = match self.client.get(&endpoint).await {
                Ok(raw) => raw,
                Err(error) if is_not_found(&error) => continue,
                Err(error) => return Err(error),
            };
            let kind = match root.kind {
                NotionRootKind::Page => DiscoveryKind::Page,
                NotionRootKind::Database => DiscoveryKind::Database,
            };
            let item = item_from_raw(&self.client, &raw).await?;
            if let Some(item) = &item {
                discovery
                    .ancestors
                    .insert(id.clone(), readable_ancestors(&self.client, item).await?);
            }
            discovered += 1;
            report_progress(
                progress,
                FileProgress {
                    discovered,
                    total: Some(discovered),
                    stage: "discovering".into(),
                    current: item
                        .as_ref()
                        .map(|item| item.title.clone())
                        .or_else(|| root.title.clone()),
                    ..Default::default()
                },
            );
            pending.push_back(DiscoveryTask {
                id,
                kind,
                parent: None,
                item,
            });
        }

        let mut folders = HashSet::new();
        while let Some(task) = pending.pop_front() {
            if task.kind == DiscoveryKind::Folder {
                if !folders.insert(task.id.clone()) {
                    continue;
                }
                let markdown = match self.markdown(&task.id).await {
                    Ok(markdown) => markdown,
                    Err(error) if is_not_found(&error) => continue,
                    Err(error) => return Err(error),
                };
                for child in child_references(&markdown) {
                    discovered += 1;
                    report_progress(
                        progress,
                        FileProgress {
                            discovered,
                            total: Some(discovered),
                            stage: "discovering".into(),
                            current: Some(task.id.clone()),
                            ..Default::default()
                        },
                    );
                    pending.push_back(DiscoveryTask {
                        id: child.id,
                        kind: child.kind,
                        parent: task.parent.clone(),
                        item: None,
                    });
                }
                continue;
            }
            if discovery.by_id.contains_key(&task.id) {
                continue;
            }
            let expected = match task.kind {
                DiscoveryKind::Page => NotionRootKind::Page,
                DiscoveryKind::Database => NotionRootKind::Database,
                DiscoveryKind::Folder => unreachable!(),
            };
            let item = match task.item {
                Some(item) => Some(item),
                None => {
                    let endpoint = match expected {
                        NotionRootKind::Page => format!("/pages/{}", task.id),
                        NotionRootKind::Database => format!("/databases/{}", task.id),
                    };
                    match self.client.get(&endpoint).await {
                        Ok(raw) => item_from_raw(&self.client, &raw).await?,
                        Err(error) if is_not_found(&error) => None,
                        Err(error) => return Err(error),
                    }
                }
            };
            let Some(mut item) = item else {
                continue;
            };
            if item.edited.is_empty() {
                if let Some(hint) = metadata.get(&task.id) {
                    item.edited = hint.edited.clone();
                }
            }
            if item.root.kind != expected {
                continue;
            }
            item.parent = task.parent;
            let id = item.root.id.clone();
            discovery.by_id.insert(id.clone(), item.clone());
            match expected {
                NotionRootKind::Page => {
                    let (mut references, mut needs_markdown) =
                        match child_blocks(&self.client, &id).await {
                            Ok(references) => references,
                            Err(error) if is_not_found(&error) => {
                                discovery.by_id.remove(&id);
                                continue;
                            }
                            Err(error) => return Err(error),
                        };
                    let old = previous.items.get(&id);
                    let cached_children = old
                        .and_then(|old| old.markdown.as_deref())
                        .map(child_references);
                    needs_markdown |= cached_children.as_ref().is_some_and(|children| {
                        children
                            .iter()
                            .any(|child| child.kind == DiscoveryKind::Folder)
                    });
                    let structure_changed =
                        needs_markdown || cached_children.as_ref() != Some(&references);
                    let cached = old
                        .filter(|old| old.edited == item.edited && !structure_changed)
                        .and_then(|old| old.markdown.clone());
                    let markdown = match cached {
                        Some(markdown) => markdown,
                        None => match self.markdown(&id).await {
                            Ok(markdown) => markdown,
                            Err(error) if is_not_found(&error) => {
                                discovery.by_id.remove(&id);
                                continue;
                            }
                            Err(error) => return Err(error),
                        },
                    };
                    for child in child_references(&markdown)
                        .into_iter()
                        .filter(|child| child.kind == DiscoveryKind::Folder)
                    {
                        if !references.contains(&child) {
                            references.push(child);
                        }
                    }
                    for child in references {
                        discovered += 1;
                        report_progress(
                            progress,
                            FileProgress {
                                discovered,
                                total: Some(discovered),
                                stage: "discovering".into(),
                                current: Some(item.title.clone()),
                                ..Default::default()
                            },
                        );
                        pending.push_back(DiscoveryTask {
                            id: child.id,
                            kind: child.kind,
                            parent: Some(id.clone()),
                            item: None,
                        });
                    }
                    discovery.bodies.insert(id, markdown);
                }
                NotionRootKind::Database => {
                    for source in data_sources(&item.raw) {
                        let schema = self
                            .client
                            .get(&format!("/data_sources/{}", source.id))
                            .await?;
                        let properties = schema
                            .get("properties")
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        let properties = properties
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(name, value)| (name.clone(), value.clone()))
                            .collect();
                        let mut rows = Vec::new();
                        for raw in query_rows(&self.client, &source.id).await? {
                            if let Some(row) = item_from_raw(&self.client, &raw).await? {
                                discovered += 1;
                                report_progress(
                                    progress,
                                    FileProgress {
                                        discovered,
                                        total: Some(discovered),
                                        stage: "discovering".into(),
                                        current: Some(row.title.clone()),
                                        ..Default::default()
                                    },
                                );
                                pending.push_back(DiscoveryTask {
                                    id: row.root.id.clone(),
                                    kind: DiscoveryKind::Page,
                                    parent: Some(source.id.clone()),
                                    item: Some(row.clone()),
                                });
                                rows.push(row);
                            }
                        }
                        discovery
                            .exports
                            .entry(id.clone())
                            .or_default()
                            .push(DatabaseExport {
                                source_id: source.id,
                                path: String::new(),
                                properties,
                                rows,
                            });
                    }
                }
            }
        }
        for exports in discovery.exports.values_mut() {
            for export in exports {
                export
                    .rows
                    .retain(|row| discovery.by_id.contains_key(&row.root.id));
            }
        }
        Ok(discovery)
    }
}
