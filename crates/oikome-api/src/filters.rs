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

//! Collections saved from a file filter. A Keep Updated filter is evaluated
//! again whenever its page is read; Only These Files keeps the paths it had
//! when it was saved.

use crate::{
    Api, ApiError, Caller, Empty, FileKind, FileRef, FilterPage, FilterRef, ListFiles, SaveFilter,
    SavedFilter, TaggedFile, UpdateFilter,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredFilter {
    name: String,
    source: String,
    folder: Option<String>,
    tags: Vec<String>,
    favorite: bool,
    kind: Option<FileKind>,
    updated: bool,
    paths: Option<Vec<String>>,
    created_at_ms: u64,
    /// The assistant that saved it, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
}

impl StoredFilter {
    fn summary(&self, files: u64) -> SavedFilter {
        SavedFilter {
            name: self.name.clone(),
            source: self.source.clone(),
            folder: self.folder.clone(),
            tags: self.tags.clone(),
            favorite: self.favorite,
            kind: self.kind,
            updated: self.updated,
            files,
            created_at_ms: self.created_at_ms,
        }
    }
}

/// A filter's criteria, without paging: the collection and folder it is in,
/// the tags it requires, and so on.
struct Criteria<'a> {
    source: &'a str,
    folder: Option<&'a str>,
    tags: &'a [String],
    favorite: bool,
    kind: Option<FileKind>,
}

impl Api {
    fn filter_one(&self, name: &str) -> Result<Option<StoredFilter>, ApiError> {
        let name = name.trim();
        Ok(self
            .settings()?
            .saved_filters
            .into_iter()
            .find(|filter| filter.name == name))
    }

    fn filter_by_name(&self, name: &str) -> Result<StoredFilter, ApiError> {
        self.filter_one(name)?
            .ok_or_else(|| ApiError::not_found(format!("there is no filter collection '{name}'")))
    }

    /// All files of one folder that meet the conditions, across pages.
    async fn matching_filter_files(
        &self,
        caller: &Caller,
        criteria: Criteria<'_>,
    ) -> Result<Vec<TaggedFile>, ApiError> {
        let mut files = Vec::new();
        let mut offset = 0u64;
        loop {
            let page = self
                .list_files(
                    caller,
                    ListFiles {
                        space: criteria.source.to_string(),
                        folder: criteria.folder.map(str::to_string),
                        offset: Some(offset),
                        limit: Some(1000),
                        deep: None,
                        kind: criteria.kind,
                        sort: None,
                        descending: None,
                        tags: (!criteria.tags.is_empty()).then(|| criteria.tags.to_vec()),
                        favorite: criteria.favorite.then_some(true),
                        taken_on: None,
                    },
                )
                .await?;
            let total = page.total;
            let got = page.files.len() as u64;
            files.extend(page.files.into_iter().map(|file| TaggedFile {
                space: criteria.source.to_string(),
                file,
            }));
            offset += got;
            if got == 0 || offset >= total {
                break;
            }
        }
        Ok(files)
    }

    async fn stored_filter_files(
        &self,
        caller: &Caller,
        filter: &StoredFilter,
    ) -> Result<Vec<TaggedFile>, ApiError> {
        if filter.updated {
            return self
                .matching_filter_files(
                    caller,
                    Criteria {
                        source: &filter.source,
                        folder: filter.folder.as_deref(),
                        tags: &filter.tags,
                        favorite: filter.favorite,
                        kind: filter.kind,
                    },
                )
                .await;
        }
        let mut files = Vec::new();
        for path in filter.paths.as_deref().unwrap_or_default() {
            match self
                .read_file(
                    caller,
                    FileRef {
                        space: filter.source.clone(),
                        path: path.clone(),
                    },
                )
                .await
            {
                Ok(file) => files.push(TaggedFile {
                    space: filter.source.clone(),
                    file,
                }),
                Err(error) if error.code == crate::ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(files)
    }

    /// Save the current filter of a collection as its own collection.
    pub async fn save_filter(
        &self,
        caller: &Caller,
        req: SaveFilter,
    ) -> Result<SavedFilter, ApiError> {
        caller.require_owner()?;
        Ok(self.save_filter_inner(caller, req, None).await?.0)
    }

    /// Save a filter collection; `by` names the assistant saving it.
    pub(crate) async fn save_filter_inner(
        &self,
        caller: &Caller,
        req: SaveFilter,
        by: Option<&str>,
    ) -> Result<(SavedFilter, StoredFilter), ApiError> {
        let name = req.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err(ApiError::invalid(
                "a saved filter's name is 1 to 64 characters, on one line",
            ));
        }
        self.catalog.get_space(&req.source)?;
        self.in_place_of(&req.source)?;
        if self.catalog.get_space(&name).is_ok()
            || self.catalog.get_location(&name).is_ok()
            || self.filter_one(&name)?.is_some()
        {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                format!("{name} is taken; choose another name"),
            ));
        }
        let folder = req
            .folder
            .as_deref()
            .map(|f| f.trim_matches('/').to_string())
            .filter(|f| !f.is_empty());
        if let Some(folder) = &folder {
            if !oikome_node::inplace::is_path_within(folder) {
                return Err(ApiError::invalid(format!("{folder} is not a folder in it")));
            }
        }
        let criteria = Criteria {
            source: &req.source,
            folder: folder.as_deref(),
            tags: &req.tags,
            favorite: req.favorite,
            kind: req.kind,
        };
        let given: Option<Vec<String>> = match &req.paths {
            Some(paths) => {
                if req.updated {
                    return Err(ApiError::invalid(
                        "explicit files are for Only These Files, not Keep Updated",
                    ));
                }
                let mut out: Vec<String> = Vec::new();
                for raw in paths {
                    let path = raw.trim_matches('/').to_string();
                    if path.is_empty() || !oikome_node::inplace::is_path_within(&path) {
                        return Err(ApiError::invalid(format!("{path} is not a file in it")));
                    }
                    if !out.contains(&path) {
                        out.push(path);
                    }
                }
                Some(out)
            }
            None => None,
        };
        let current = if given.is_none() {
            Some(self.matching_filter_files(caller, criteria).await?)
        } else {
            None
        };
        let paths = if req.updated {
            None
        } else if given.is_some() {
            given
        } else {
            current.as_ref().map(|files| {
                files
                    .iter()
                    .map(|item| item.file.path.clone())
                    .collect::<Vec<_>>()
            })
        };
        let stored = StoredFilter {
            name: name.clone(),
            source: req.source.clone(),
            folder,
            tags: req.tags,
            favorite: req.favorite,
            kind: req.kind,
            updated: req.updated,
            paths,
            created_at_ms: oikome_identity::unix_now(),
            by: by.map(str::to_string),
        };
        let count = match (&current, &stored.paths) {
            (Some(files), _) => files.len() as u64,
            (None, Some(paths)) => paths.len() as u64,
            (None, None) => 0,
        };
        self.update_settings(|settings| settings.saved_filters.push(stored.clone()))?;
        Ok((stored.summary(count), stored))
    }

    /// Change a saved filter's conditions. Keep Updated evaluates the new
    /// conditions at once; Only These Files keeps the paths it was saved
    /// with, unless it was Keep Updated before and is now fixed.
    pub async fn update_filter(
        &self,
        caller: &Caller,
        req: UpdateFilter,
    ) -> Result<SavedFilter, ApiError> {
        caller.require_owner()?;
        let mut filter = self.filter_by_name(&req.name)?;
        let was_updated = filter.updated;
        filter.tags = req.tags;
        filter.favorite = req.favorite;
        filter.kind = req.kind;
        filter.updated = req.updated;
        if filter.updated {
            filter.paths = None;
        } else if was_updated || filter.paths.is_none() {
            let files = self
                .matching_filter_files(
                    caller,
                    Criteria {
                        source: &filter.source,
                        folder: filter.folder.as_deref(),
                        tags: &filter.tags,
                        favorite: filter.favorite,
                        kind: filter.kind,
                    },
                )
                .await?;
            filter.paths = Some(files.into_iter().map(|item| item.file.path).collect());
        }
        self.update_settings(|settings| {
            if let Some(saved) = settings
                .saved_filters
                .iter_mut()
                .find(|saved| saved.name == filter.name)
            {
                *saved = filter.clone();
            }
        })?;
        let files = self.stored_filter_files(caller, &filter).await?.len() as u64;
        Ok(filter.summary(files))
    }

    /// Every saved filter collection, with how many files each has now.
    pub async fn list_filters(
        &self,
        caller: &Caller,
        _: Empty,
    ) -> Result<Vec<SavedFilter>, ApiError> {
        caller.require_read()?;
        let filters = self.settings()?.saved_filters;
        let mut out = Vec::new();
        for filter in filters {
            let files = self.stored_filter_files(caller, &filter).await?.len() as u64;
            out.push(filter.summary(files));
        }
        Ok(out)
    }

    /// The collections an assistant saved, with how many files each holds.
    pub(crate) async fn saved_filters_for_assistant(
        &self,
        did: &str,
    ) -> Result<Vec<SavedFilter>, ApiError> {
        let filters = self.settings()?.saved_filters;
        let mut out = Vec::new();
        for filter in filters.into_iter().filter(|f| f.by.as_deref() == Some(did)) {
            let files = self
                .stored_filter_files(&Caller::Owner, &filter)
                .await?
                .len() as u64;
            out.push(filter.summary(files));
        }
        Ok(out)
    }

    /// The saved filter, and the files it holds now.
    pub async fn list_filter_files(
        &self,
        caller: &Caller,
        req: FilterRef,
    ) -> Result<FilterPage, ApiError> {
        caller.require_read()?;
        let filter = self.filter_by_name(&req.name)?;
        let files = self.stored_filter_files(caller, &filter).await?;
        Ok(FilterPage {
            filter: filter.summary(files.len() as u64),
            files,
        })
    }

    /// Remove a saved filter collection. Its files are untouched.
    pub async fn delete_filter(&self, caller: &Caller, req: FilterRef) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let found = self.filter_by_name(&req.name)?;
        self.update_settings(|settings| {
            settings
                .saved_filters
                .retain(|filter| filter.name != found.name);
        })?;
        Ok(Empty {})
    }
}
