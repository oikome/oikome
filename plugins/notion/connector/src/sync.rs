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
use crate::discovery::*;
use crate::markdown::*;
use crate::paths::*;

/// One pull before the native or component adapter chooses its file handles.
pub struct PullOutput {
    pub writes: Vec<ProducedFile>,
    pub moves: Vec<FileMove>,
    pub paths: Vec<String>,
    pub cursor: Option<String>,
    pub complete: bool,
}

#[cfg(feature = "native")]
#[async_trait]
impl FileConnector for NotionSource<NotionClient> {
    fn kind(&self) -> &'static str {
        KIND
    }

    async fn pull_files(&self, cursor: Option<&str>) -> Result<FilePull, ConnectError> {
        self.pull_files_with_progress(cursor, &|_| {}).await
    }

    async fn pull_files_with_progress(
        &self,
        cursor: Option<&str>,
        progress: &(dyn Fn(FileProgress) + Send + Sync),
    ) -> Result<FilePull, ConnectError> {
        let mut output = CollectOutput::default();
        let pulled = self
            .pull_output_with_progress(cursor, progress, &mut output)
            .await?;
        Ok(FilePull {
            writes: pulled
                .writes
                .into_iter()
                .map(|file| FileWrite {
                    path: file.path,
                    bytes: file.bytes,
                })
                .collect(),
            moves: pulled.moves,
            paths: pulled.paths,
            cursor: pulled.cursor,
            complete: pulled.complete,
        })
    }
}

impl<T: NotionTransport> NotionSource<T> {
    pub async fn pull_output_with_progress(
        &self,
        cursor: Option<&str>,
        progress: &(dyn Fn(FileProgress) + Send + Sync),
        output: &mut dyn FileOutput,
    ) -> Result<PullOutput, ConnectError> {
        let progress = Some(progress);
        if self.roots.is_empty() {
            return Err(ConnectError::Config("choose Notion content to sync".into()));
        }
        let previous: Cursor = cursor
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| ConnectError::Format(format!("the Notion cursor is unreadable: {e}")))?
            .unwrap_or_default();
        let Discovery {
            by_id,
            bodies,
            mut exports,
            ancestors,
        } = self.discover(&previous, progress).await?;
        if by_id.is_empty() {
            return Err(ConnectError::Remote(
                "none of the selected Notion pages or databases can be read; nothing was deleted"
                    .into(),
            ));
        }
        confirm_missing(&self.client, &previous, &by_id).await?;
        let selected: HashSet<String> = by_id.keys().cloned().collect();
        let (paths, numbers, folders) = allocate_paths(&by_id, &selected, &ancestors, &previous);
        let path_changed: HashSet<String> = previous
            .items
            .iter()
            .filter(|(id, old)| paths.get(*id).is_some_and(|path| path != &old.path))
            .map(|(id, _)| id.clone())
            .collect();
        for (database_id, database_exports) in &mut exports {
            let database = &by_id[database_id];
            for export in database_exports {
                export.path = export_path(database, &paths[database_id], &export.source_id);
            }
        }

        let titles: HashMap<String, String> = by_id
            .iter()
            .map(|(id, item)| (id.clone(), item.title.clone()))
            .collect();
        let mut writes = Vec::new();
        let mut moves = Vec::new();
        let mut next = Cursor {
            folders,
            roots: self
                .roots
                .iter()
                .map(|root| {
                    let mut root = root.clone();
                    if let Some(item) = by_id.get(&normalize_id(&root.id)) {
                        root.title = Some(item.title.clone());
                    }
                    root
                })
                .collect(),
            pages: by_id
                .values()
                .filter(|item| item.root.kind == NotionRootKind::Page)
                .count() as u64,
            databases: by_id
                .values()
                .filter(|item| item.root.kind == NotionRootKind::Database)
                .count() as u64,
            ..Default::default()
        };
        let mut readable = 0usize;
        let mut ids: Vec<&String> = selected.iter().collect();
        ids.sort();
        for id in ids {
            let item = &by_id[id];
            report_progress(
                progress,
                FileProgress {
                    discovered: selected.len() as u64,
                    processed: readable as u64,
                    total: Some(selected.len() as u64),
                    stage: "processing".into(),
                    current: Some(item.title.clone()),
                },
            );
            let path = paths[id].clone();
            let old = previous.items.get(id);
            let unchanged = old.is_some_and(|old| old.edited == item.edited);
            let links_changed =
                old.is_some_and(|old| old.links.iter().any(|linked| path_changed.contains(linked)));
            let legacy_refresh = unchanged && old.is_some_and(|old| old.markdown.is_none());
            if unchanged
                && item.root.kind == NotionRootKind::Page
                && old.is_some_and(|old| old.path == path)
                && !links_changed
                && !legacy_refresh
            {
                let mut carried = old.cloned().unwrap_or_default();
                carried.number = numbers.get(id).copied();
                next.items.insert(id.clone(), carried);
                readable += 1;
                report_progress(
                    progress,
                    FileProgress {
                        discovered: selected.len() as u64,
                        processed: readable as u64,
                        total: Some(selected.len() as u64),
                        stage: "processing".into(),
                        current: Some(item.title.clone()),
                    },
                );
                continue;
            }
            match item.root.kind {
                NotionRootKind::Page => {
                    let reuse_assets = unchanged && old.is_some_and(|old| old.markdown.is_some());
                    let markdown = bodies.get(id).cloned().unwrap_or_default();
                    let mut converter = MarkdownConverter {
                        client: &self.client,
                        paths: &paths,
                        titles: &titles,
                        page_path: &path,
                        previous: if reuse_assets { old } else { None },
                        reuse_assets,
                        output,
                        moves: Vec::new(),
                        links: BTreeSet::new(),
                        asset_names: HashSet::new(),
                    };
                    let body = converter.convert(&markdown).await?;
                    let properties = if parent_item(item, &by_id)
                        .is_some_and(|parent| parent.root.kind == NotionRootKind::Database)
                    {
                        row_properties(&item.raw)
                    } else {
                        Default::default()
                    };
                    let contents = if properties.is_empty() {
                        body
                    } else {
                        format!("{}{body}", front_matter(&properties))
                    };
                    if let Some(old) = old.filter(|old| old.path != path) {
                        moves.push(FileMove {
                            from: old.path.clone(),
                            to: path.clone(),
                        });
                    }
                    let moved_assets: Vec<String> = converter
                        .moves
                        .iter()
                        .map(|movement| movement.to.clone())
                        .collect();
                    moves.extend(converter.moves);
                    let links = converter.links;
                    let mut files = vec![output.write(&path, contents.into_bytes())?];
                    files.extend(output.drain());
                    writes.extend(files.iter().cloned());
                    next.items.insert(
                        id.clone(),
                        CursorItem {
                            path: path.clone(),
                            edited: item.edited.clone(),
                            files: files
                                .into_iter()
                                .map(|file| file.path)
                                .chain(moved_assets)
                                .collect(),
                            markdown: Some(markdown),
                            links,
                            number: numbers.get(id).copied(),
                        },
                    );
                    readable += 1;
                }
                NotionRootKind::Database => {
                    let database_exports = exports.get(id).map(Vec::as_slice).unwrap_or_default();
                    let mut files = Vec::new();
                    for (index, export) in database_exports.iter().enumerate() {
                        files.push(export.path.clone());
                        if let Some(old_path) = old
                            .and_then(|old| old.files.get(index))
                            .filter(|old_path| *old_path != &export.path)
                        {
                            moves.push(FileMove {
                                from: old_path.clone(),
                                to: export.path.clone(),
                            });
                        }
                        let current_rows: HashSet<&str> =
                            export.rows.iter().map(|row| row.root.id.as_str()).collect();
                        let rows_changed = export.rows.iter().any(|row| {
                            previous.items.get(&row.root.id).is_none_or(|old| {
                                old.edited != row.edited || paths[&row.root.id] != old.path
                            })
                        }) || previous.items.iter().any(|(old_id, old)| {
                            old_id != id
                                && !current_rows.contains(old_id.as_str())
                                && parent_path(&old.path) == without_extension(&export.path)
                        });
                        let changed = old.is_none_or(|old| {
                            old.edited != item.edited
                                || old.path != path
                                || !old.files.contains(&export.path)
                        }) || rows_changed;
                        if changed {
                            let mut rows: Vec<&Item> = export.rows.iter().collect();
                            rows.sort_by(|a, b| a.root.id.cmp(&b.root.id));
                            writes.push(output.write(
                                &export.path,
                                database_csv(&export.properties, &rows).into_bytes(),
                            )?);
                        }
                    }
                    next.items.insert(
                        id.clone(),
                        CursorItem {
                            path,
                            edited: item.edited.clone(),
                            files,
                            markdown: None,
                            links: BTreeSet::new(),
                            number: numbers.get(id).copied(),
                        },
                    );
                    readable += 1;
                }
            }
            report_progress(
                progress,
                FileProgress {
                    discovered: selected.len() as u64,
                    processed: readable as u64,
                    total: Some(selected.len() as u64),
                    stage: "processing".into(),
                    current: Some(item.title.clone()),
                },
            );
        }
        if readable == 0 {
            return Err(ConnectError::Remote(
                "Notion returned none of the selected content; nothing was deleted".into(),
            ));
        }
        let paths = next
            .items
            .values()
            .flat_map(|item| item.files.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(PullOutput {
            writes,
            moves,
            paths,
            cursor: Some(
                serde_json::to_string(&next).map_err(|e| ConnectError::Format(e.to_string()))?,
            ),
            complete: true,
        })
    }
}

pub(crate) async fn query_rows(
    client: &dyn NotionTransport,
    source: &str,
) -> Result<Vec<Value>, ConnectError> {
    let mut cursor: Option<String> = None;
    let mut rows = Vec::new();
    loop {
        let mut body = json!({"page_size": 100, "result_type": "page"});
        if let Some(cursor) = &cursor {
            body["start_cursor"] = json!(cursor);
        }
        let page = client
            .post(&format!("/data_sources/{source}/query"), &body)
            .await?;
        if page
            .get("request_status")
            .and_then(|status| status.get("type"))
            .and_then(Value::as_str)
            == Some("incomplete")
        {
            return Err(ConnectError::Remote(
                "this Notion database has more than 10,000 rows; its query was incomplete".into(),
            ));
        }
        rows.extend(
            page.get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .cloned(),
        );
        cursor = page
            .get("next_cursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if page.get("has_more").and_then(Value::as_bool) != Some(true) || cursor.is_none() {
            break;
        }
    }
    Ok(rows)
}
