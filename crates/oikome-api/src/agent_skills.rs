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

//! What agents get of skills over MCP: the Skills extension's entries,
//! `skill://` URIs, and the files and download links an agent may have.

use serde::Serialize;
use serde_json::{Map, Value};

use oikome_node::knowledge::skills as knowledge_skills;
use oikome_node::{AccessEntry, Outcome};

use crate::skill_files::{self, read_folder, sha256_hex, Files, SKILL_FILE};
use crate::skills::{no_skill, Fetched, Folder, Record};
use crate::{
    now_ms, Api, ApiError, Caller, GetSkill, SkillContent, SkillFileInfo, SkillInfo, SkillSource,
    SkillTicket,
};

/// How often an agent's getting a skill is written down again.
const FETCHED_EVERY_MS: u64 = 60 * 60 * 1000;
/// Largest file an agent's `get_skill` returns.
const MAX_GET: u64 = 1 << 20;
/// Activity: an agent got one of the owner's skills (`detail`: its name).
pub(crate) const SKILL_METHOD: &str = "assistant_skill";

/// A skill entry of the MCP Skills extension (`skills/list`, `skills/get`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct McpSkill {
    pub uri: String,
    /// `SKILL.md`'s front matter as written.
    pub frontmatter: Map<String, Value>,
    /// Every file; `None` when one has no digest (`"dynamic"`).
    pub resources: Option<Vec<McpSkillResource>>,
    /// Kept for `resources/list`.
    #[serde(skip)]
    pub description: String,
}

/// One file of an [`McpSkill`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpSkillResource {
    pub uri: String,
    /// `sha256:` and the lowercase hex SHA-256 of its bytes.
    pub digest: String,
    pub size: u64,
}

/// A file of a skill read over MCP's `resources/read`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpSkillFile {
    pub uri: String,
    pub mime_type: String,
    pub text: Option<String>,
    pub base64: Option<String>,
}

/// `skill://` and `segments` with each segment percent-encoded.
fn skill_uri(segments: &[&str]) -> String {
    let encode = |segment: &str| {
        segment
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    let path: Vec<String> = segments
        .iter()
        .flat_map(|s| s.split('/'))
        .map(encode)
        .collect();
    format!("skill://{}", path.join("/"))
}

/// The skill and file a `skill://` URI names, as an agent's `get_skill`.
pub(crate) fn parse_skill_uri(uri: &str) -> Option<GetSkill> {
    let rest = uri.strip_prefix("skill://")?;
    let decode = |segment: &str| -> Option<String> {
        let bytes = segment.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).ok()
    };
    let segments: Vec<String> = rest.split('/').map(decode).collect::<Option<_>>()?;
    let (collection, name, file) = match segments.as_slice() {
        [first, second, file @ ..]
            if first == "oikome" && second == knowledge_skills::OIKOME_SKILL_NAME =>
        {
            (None, second.clone(), file)
        }
        [first, second, name, file @ ..] if first == "oikome" && second == "skills" => {
            (None, name.clone(), file)
        }
        [collection, name, file @ ..] if collection != "oikome" => {
            (Some(collection.clone()), name.clone(), file)
        }
        _ => return None,
    };
    if file.is_empty() {
        return None;
    }
    Some(GetSkill {
        collection,
        name,
        file: Some(file.join("/")),
    })
}

/// The URI of file `path` of the owner's skill `name`.
pub fn owner_skill_uri(name: &str, path: &str) -> String {
    skill_uri(&["oikome", "skills", name, path])
}

/// The URI of a file of a collection's skill, or of Oikome's own.
pub fn other_skill_uri(collection: Option<&str>, name: &str, path: &str) -> String {
    skill_uri(&[collection.unwrap_or("oikome"), name, path])
}

/// The media type of a skill file by its name; one of no known kind is
/// taken as text.
pub fn mime_of_path(path: &str) -> &'static str {
    mime_of(path, true)
}

/// The media type of a skill file.
pub(crate) fn mime_of(path: &str, text: bool) -> &'static str {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "py" => "text/x-python",
        "sh" | "bash" | "zsh" => "text/x-shellscript",
        "js" | "mjs" | "cjs" => "text/javascript",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        _ if text => "text/plain",
        _ => "application/octet-stream",
    }
}

impl Api {
    /// The owner's skills the agents may get: turned on, nothing wrong.
    pub(crate) fn offered_skills(&self) -> Vec<(Folder, Record)> {
        let records = self.skill_records().unwrap_or_default();
        self.skill_folders()
            .into_iter()
            .filter(|f| f.problem().is_none())
            .filter_map(|f| {
                let record = records
                    .iter()
                    .find(|r| r.name == f.name)
                    .cloned()
                    .unwrap_or_else(|| Record::new(&f.name));
                record.enabled.then_some((f, record))
            })
            .collect()
    }

    /// The owner's skill as an agent lists it.
    pub(crate) fn owner_skill_info(folder: &Folder, record: &Record) -> SkillInfo {
        SkillInfo {
            source: SkillSource::Owner,
            collection: None,
            name: folder.name.clone(),
            description: folder.facts.description.clone(),
            license: folder.facts.license.clone(),
            dir: String::new(),
            uri: owner_skill_uri(&folder.name, SKILL_FILE),
            files: folder
                .files
                .iter()
                .map(|f| SkillFileInfo {
                    path: f.path.clone(),
                    size: f.size,
                    sha256: Some(f.sha256.clone()),
                })
                .collect(),
            problem: None,
            from: record.origin.as_ref().map(|o| o.from.name.clone()),
        }
    }

    /// Write down that the agent `did` got the owner's skill `name`, and
    /// say so in Activity.
    pub(crate) fn note_skill_fetched(&self, did: &str, agent: &str, name: &str, how: &str) {
        let now = now_ms();
        let due = self
            .skill_record(name)
            .map(|r| {
                r.fetched_by
                    .get(did)
                    .is_none_or(|f| now - f.at_ms > FETCHED_EVERY_MS)
            })
            .unwrap_or(false);
        if due {
            let _ = self.change_skill_record(name, |r| {
                r.fetched_by.insert(
                    did.to_string(),
                    Fetched {
                        name: agent.to_string(),
                        at_ms: now,
                    },
                );
            });
        }
        if let Some(log) = &self.access_log {
            log.record(AccessEntry {
                at_ms: now,
                caller: Some(did.to_string()),
                method: SKILL_METHOD.to_string(),
                spaces: Vec::new(),
                token_id: None,
                outcome: Outcome::Allowed,
                reason: None,
                detail: Some(format!("{name}/{how}")),
                merge: true,
            });
        }
    }

    /// The files of a skill the calling agent may get, read as it may:
    /// one of the owner's turned on, Oikome's own, or one of a collection
    /// given to it.
    pub(crate) async fn assistant_skill_files(
        &self,
        caller: &Caller,
        collection: Option<String>,
        name: &str,
        how: &str,
    ) -> Result<Files, ApiError> {
        let me = self.assistant_of(caller)?;
        match collection {
            None if name == knowledge_skills::OIKOME_SKILL_NAME => {
                let t = knowledge_skills::oikome_skill_text();
                Ok(vec![(t.path, t.text.into_bytes())])
            }
            None => {
                let (folder, _) = self
                    .offered_skills()
                    .into_iter()
                    .find(|(f, _)| f.name == name)
                    .ok_or_else(|| no_skill(name))?;
                let files = read_folder(&self.skills_dir().join(&folder.name))
                    .map_err(|_| no_skill(name))?;
                self.note_skill_fetched(&me.did, &me.name, name, how);
                Ok(files)
            }
            Some(collection) => {
                oikome_core::validate_space_name(&collection)?;
                if !me.collections.contains(&collection) {
                    return Err(ApiError::not_found(format!(
                        "there is no collection {collection}"
                    )));
                }
                let session = self.session(None);
                let skill = session
                    .knowledge_skills(&collection)
                    .await?
                    .into_iter()
                    .find(|s| s.name == name && s.problem.is_none())
                    .ok_or_else(|| no_skill(name))?;
                let mut files = Vec::new();
                for f in &skill.files {
                    let bytes = session
                        .read_skill_bytes(&collection, name, &f.path, knowledge_skills::MAX_DIGEST)
                        .await?;
                    files.push((f.path.clone(), bytes));
                }
                self.record(AccessEntry {
                    detail: Some(format!("{name}/{how}")),
                    merge: true,
                    ..crate::assistants::entry(
                        &me,
                        crate::assistants::READ_METHOD,
                        vec![collection],
                    )
                });
                Ok(files)
            }
        }
    }

    /// One file of a skill for the calling agent: text when it is UTF-8,
    /// else base64.
    pub(crate) async fn assistant_owner_skill_file(
        &self,
        caller: &Caller,
        name: &str,
        path: &str,
    ) -> Result<SkillContent, ApiError> {
        let me = self.assistant_of(caller)?;
        let (folder, _) = self
            .offered_skills()
            .into_iter()
            .find(|(f, _)| f.name == name)
            .ok_or_else(|| no_skill(name))?;
        let fact = folder
            .files
            .iter()
            .find(|f| f.path == path)
            .ok_or_else(|| ApiError::not_found(format!("skill {name} has no file {path}")))?;
        if fact.size > MAX_GET {
            return Err(ApiError::invalid(format!(
                "{path} is larger than 1 MB; download_skill gives the whole skill as a ZIP"
            )));
        }
        let bytes =
            std::fs::read(self.skills_dir().join(name).join(path)).map_err(ApiError::internal)?;
        self.note_skill_fetched(&me.did, &me.name, name, path);
        Ok(content_of(None, name, path, bytes))
    }

    /// A one-time link to a ZIP of a skill the calling agent may get.
    pub async fn assistant_download_skill(
        &self,
        caller: &Caller,
        req: GetSkill,
    ) -> Result<SkillTicket, ApiError> {
        self.refresh()?;
        let me = self.assistant_of(caller)?;
        let files = self
            .assistant_skill_files(caller, req.collection.clone(), &req.name, "link")
            .await?;
        self.ticket(
            Some(me.did),
            req.collection,
            &req.name,
            files.len() as u32,
            files.iter().map(|(_, b)| b.len() as u64).sum(),
        )
    }

    /// Every skill the calling agent may get, as MCP Skills extension
    /// entries: Oikome's own, the owner's turned on, its collections'.
    pub async fn assistant_skill_entries(
        &self,
        caller: &Caller,
    ) -> Result<Vec<McpSkill>, ApiError> {
        let listed = self
            .assistant_list_skills(caller, crate::ListSkills { collection: None })
            .await?;
        let mut out = Vec::new();
        for info in listed {
            let resources = info
                .files
                .iter()
                .map(|f| {
                    Some(McpSkillResource {
                        uri: match info.source {
                            SkillSource::Owner => owner_skill_uri(&info.name, &f.path),
                            _ => other_skill_uri(info.collection.as_deref(), &info.name, &f.path),
                        },
                        digest: format!("sha256:{}", f.sha256.clone()?),
                        size: f.size,
                    })
                })
                .collect::<Option<Vec<_>>>();
            let frontmatter = match info.source {
                SkillSource::Owner => self
                    .skill_folder(&info.name)
                    .and_then(|f| f.facts.frontmatter),
                SkillSource::Oikome => {
                    skill_files::frontmatter(&knowledge_skills::oikome_skill_text().text)
                }
                SkillSource::Collection => match &info.collection {
                    Some(collection) => self
                        .session(None)
                        .read_skill(collection, &info.name, None)
                        .await
                        .ok()
                        .and_then(|t| skill_files::frontmatter(&t.text)),
                    None => None,
                },
            };
            let Some(frontmatter) = frontmatter else {
                continue;
            };
            out.push(McpSkill {
                uri: info.uri.clone(),
                frontmatter,
                resources,
                description: info.description.clone(),
            });
        }
        Ok(out)
    }

    /// A skill file an agent reads by its `skill://` URI.
    pub async fn assistant_read_skill_uri(
        &self,
        caller: &Caller,
        uri: &str,
    ) -> Result<McpSkillFile, ApiError> {
        let req = parse_skill_uri(uri)
            .ok_or_else(|| ApiError::invalid(format!("no skill is served at {uri}")))?;
        let content = self.assistant_get_skill(caller, req).await?;
        Ok(McpSkillFile {
            uri: uri.to_string(),
            mime_type: mime_of(&content.path, content.text.is_some()).to_string(),
            text: content.text,
            base64: content.base64,
        })
    }
}

/// A file as `get_skill` returns it.
pub(crate) fn content_of(
    collection: Option<String>,
    name: &str,
    path: &str,
    bytes: Vec<u8>,
) -> SkillContent {
    use base64::Engine as _;
    let sha256 = sha256_hex(&bytes);
    let size = bytes.len() as u64;
    let (text, base64) = match String::from_utf8(bytes) {
        Ok(text) => (Some(text), None),
        Err(e) => (
            None,
            Some(base64::engine::general_purpose::STANDARD.encode(e.into_bytes())),
        ),
    };
    SkillContent {
        collection,
        name: name.to_string(),
        path: path.to_string(),
        size,
        sha256,
        text,
        base64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_uris_round_trip() {
        let uri = owner_skill_uri("trip-planner", "references/day plan.md");
        assert_eq!(
            uri,
            "skill://oikome/skills/trip-planner/references/day%20plan.md"
        );
        let got = parse_skill_uri(&uri).unwrap();
        assert_eq!(
            (got.collection, got.name.as_str(), got.file.as_deref()),
            (None, "trip-planner", Some("references/day plan.md"))
        );
        let own = parse_skill_uri("skill://oikome/oikome-knowledge/SKILL.md").unwrap();
        assert_eq!(
            (own.collection, own.name.as_str()),
            (None, "oikome-knowledge")
        );
        let k2 = parse_skill_uri(&other_skill_uri(Some("trips"), "packing", "SKILL.md")).unwrap();
        assert_eq!(
            (k2.collection.as_deref(), k2.name.as_str()),
            (Some("trips"), "packing")
        );
        for bad in [
            "skill://oikome/skills/x",
            "skill://trips/x",
            "https://x/y/z",
            "skill://oikome/other/SKILL.md",
        ] {
            assert!(parse_skill_uri(bad).is_none(), "{bad}");
        }
    }
}
