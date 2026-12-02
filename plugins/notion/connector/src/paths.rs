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

pub(crate) struct DatabaseExport {
    pub(crate) source_id: String,
    pub(crate) path: String,
    pub(crate) properties: BTreeMap<String, Value>,
    pub(crate) rows: Vec<Item>,
}

pub(crate) fn parent_item<'a>(item: &Item, by_id: &'a HashMap<String, Item>) -> Option<&'a Item> {
    item.parent.as_ref().and_then(|parent| {
        by_id.get(parent).or_else(|| {
            by_id.values().find(|candidate| {
                candidate.root.kind == NotionRootKind::Database
                    && data_sources(&candidate.raw)
                        .iter()
                        .any(|source| &source.id == parent)
            })
        })
    })
}

pub(crate) fn source_paths(container: &str, sources: &[DataSource]) -> Vec<(String, String)> {
    let mut numbers: HashMap<String, u32> = HashMap::new();
    sources
        .iter()
        .map(|source| {
            let stem = safe_stem(&source.title);
            let number = numbers.entry(stem.to_ascii_lowercase()).or_insert(0);
            *number += 1;
            let suffix = if *number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            (source.id.clone(), format!("{container}/{stem}{suffix}.csv"))
        })
        .collect()
}

pub(crate) fn export_path(database: &Item, primary_path: &str, source_id: &str) -> String {
    let sources = data_sources(&database.raw);
    if sources.len() <= 1 {
        return primary_path.to_string();
    }
    let container = parent_path(primary_path);
    source_paths(container, &sources)
        .into_iter()
        .find(|(id, _)| id == source_id)
        .map(|(_, path)| path)
        .unwrap_or_else(|| primary_path.to_string())
}

pub(crate) struct PathAllocator<'a> {
    pub(crate) by_id: &'a HashMap<String, Item>,
    pub(crate) selected: &'a HashSet<String>,
    pub(crate) ancestors: &'a HashMap<String, Vec<Item>>,
    pub(crate) previous: &'a Cursor,
    pub(crate) paths: HashMap<String, String>,
    pub(crate) numbers: HashMap<String, u32>,
    pub(crate) folders: BTreeMap<String, CursorFolder>,
    pub(crate) used: HashSet<String>,
    pub(crate) assigning: HashSet<String>,
}

impl PathAllocator<'_> {
    fn assign_folder(&mut self, item: &Item, base: String) -> String {
        if let Some(existing) = self.folders.get(&item.root.id) {
            return format!("{}/", existing.path);
        }
        let previous = self.previous.folders.get(&item.root.id);
        let mut number = previous
            .filter(|old| old.title == item.title)
            .and_then(|old| old.number)
            .unwrap_or(1);
        let stem = safe_stem(&item.title);
        let path = loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            let candidate = format!("{base}{stem}{suffix}");
            let folder = format!("{candidate}/").to_ascii_lowercase();
            if !self.used.contains(&candidate.to_ascii_lowercase())
                && !self.used.iter().any(|path| path.starts_with(&folder))
            {
                break candidate;
            }
            number += 1;
        };
        self.used.insert(path.to_ascii_lowercase());
        self.folders.insert(
            item.root.id.clone(),
            CursorFolder {
                path: path.clone(),
                title: item.title.clone(),
                number: Some(number),
            },
        );
        format!("{path}/")
    }

    fn assign(&mut self, id: &str) {
        if self.paths.contains_key(id) || !self.assigning.insert(id.to_string()) {
            return;
        }
        let Some(item) = self.by_id.get(id).cloned() else {
            return;
        };
        let parent = parent_item(&item, self.by_id).cloned();
        let base = parent
            .filter(|parent| self.selected.contains(&parent.root.id))
            .and_then(|parent| {
                self.assign(&parent.root.id);
                let primary = self.paths.get(&parent.root.id)?.clone();
                if parent.root.kind == NotionRootKind::Database
                    && data_sources(&parent.raw).len() > 1
                {
                    let container = parent_path(&primary);
                    let source_id = item.parent.as_deref().unwrap_or_default();
                    source_paths(container, &data_sources(&parent.raw))
                        .into_iter()
                        .find(|(id, _)| id == source_id)
                        .map(|(_, path)| format!("{}/", without_extension(&path)))
                        .or_else(|| {
                            source_paths(container, &data_sources(&parent.raw))
                                .first()
                                .map(|(_, path)| format!("{}/", without_extension(path)))
                        })
                } else {
                    Some(format!("{}/", without_extension(&primary)))
                }
            })
            .unwrap_or_else(|| {
                let mut base = String::new();
                for ancestor in self.ancestors.get(id).into_iter().flatten() {
                    if self.selected.contains(&ancestor.root.id) {
                        self.assign(&ancestor.root.id);
                        base = self
                            .paths
                            .get(&ancestor.root.id)
                            .map(|path| format!("{}/", without_extension(path)))
                            .unwrap_or_default();
                    } else {
                        base = self.assign_folder(ancestor, base);
                    }
                }
                base
            });
        let stem = safe_stem(&item.title);
        let extension = match item.root.kind {
            NotionRootKind::Page => ".md",
            NotionRootKind::Database => ".csv",
        };
        let mut number = self
            .previous
            .items
            .get(id)
            .map(CursorItem::preferred_number)
            .unwrap_or(1);
        let nominal = loop {
            let suffix = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            let candidate = format!("{base}{stem}{suffix}{extension}");
            let folder = format!("{base}{stem}{suffix}/").to_ascii_lowercase();
            let collision = self
                .used
                .contains(&without_extension(&candidate).to_ascii_lowercase())
                || self.used.iter().any(|path| path.starts_with(&folder));
            if !collision {
                break candidate;
            }
            number += 1;
        };
        self.used
            .insert(without_extension(&nominal).to_ascii_lowercase());
        let path =
            if item.root.kind == NotionRootKind::Database && data_sources(&item.raw).len() > 1 {
                let container = without_extension(&nominal);
                let paths = source_paths(container, &data_sources(&item.raw));
                for (_, path) in &paths {
                    self.used
                        .insert(without_extension(path).to_ascii_lowercase());
                }
                paths
                    .first()
                    .map(|(_, path)| path.clone())
                    .unwrap_or(nominal)
            } else {
                nominal
            };
        self.numbers.insert(id.to_string(), number);
        self.assigning.remove(id);
        self.paths.insert(id.to_string(), path);
    }
}

pub(crate) fn allocate_paths(
    by_id: &HashMap<String, Item>,
    selected: &HashSet<String>,
    ancestors: &HashMap<String, Vec<Item>>,
    previous: &Cursor,
) -> (
    HashMap<String, String>,
    HashMap<String, u32>,
    BTreeMap<String, CursorFolder>,
) {
    let mut allocator = PathAllocator {
        by_id,
        selected,
        ancestors,
        previous,
        paths: HashMap::new(),
        numbers: HashMap::new(),
        folders: BTreeMap::new(),
        used: HashSet::new(),
        assigning: HashSet::new(),
    };
    let mut ids: Vec<&String> = selected.iter().collect();
    ids.sort_by_key(|id| {
        (
            !previous.items.contains_key(*id),
            previous
                .items
                .get(*id)
                .map(CursorItem::preferred_number)
                .unwrap_or(1),
            (*id).clone(),
        )
    });
    for id in ids {
        allocator.assign(id);
    }
    (allocator.paths, allocator.numbers, allocator.folders)
}
