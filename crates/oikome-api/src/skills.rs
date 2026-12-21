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

//! Agents › Skills: the owner's skills, the folders of `<data folder>/Skills`
//! in the Agent Skills format. Their agents get the ones turned on over MCP
//! (tools, resources and the MCP Skills extension), any agent can download
//! one as a ZIP, and contacts get the ones shown to them
//! (`contact_skills.rs`). Oikome never runs a skill's scripts.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use oikome_catalog::group::ContactGroup;
use oikome_node::knowledge::skills::{self as knowledge_skills, problem};
use oikome_node::PluginNetwork;
use serde::{Deserialize, Serialize};

use crate::invites::read_private;
use crate::skill_files::{
    self, digest_of, facts, is_script, read_folder, sha256_hex, unpack, walk, whole_digest,
    write_folder, zip_of, Facts, Files, MAX_ARCHIVE, SKILL_FILE,
};
use crate::{
    now_ms, Api, ApiError, Caller, Empty, NewSkill, OwnSkill, OwnSkillDetail, SaveSkillMd,
    SetSkillDownload, SetSkillEnabled, ShareSkill, ShowSkills, SkillAudience, SkillDownloadCheck,
    SkillDownloadState, SkillFileEntry, SkillName, SkillOrigin, SkillPerson, SkillSourcePath,
    SkillSourcePreview, SkillTicket, SkillVia,
};

/// The owner's skills, in the data folder.
pub(crate) const SKILLS_FOLDER: &str = "Skills";
const RECORDS_FILE: &str = "skills.json";
const MAX_URL: usize = 2048;
const TICKET_LIFE_MS: u64 = 10 * 60 * 1000;
const MAX_TICKETS: usize = 64;
/// Where a skill's one-time download links are served on the node's web
/// address.
pub const DOWNLOAD_PATH: &str = "/skills/download/";

/// What the node keeps of one of the owner's skills, by name.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Record {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "only_you")]
    pub audience: SkillAudience,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_check: Option<SkillDownloadCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SkillOrigin>,
    /// Contacts' copies, as their nodes said: DID → version.
    #[serde(default)]
    pub got_by: BTreeMap<String, Copy>,
    /// Agents that got it: DID → name and when.
    #[serde(default)]
    pub fetched_by: BTreeMap<String, Fetched>,
}

fn yes() -> bool {
    true
}

fn only_you() -> SkillAudience {
    SkillAudience::OnlyYou
}

impl Record {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            enabled: true,
            audience: SkillAudience::OnlyYou,
            download_url: None,
            download_check: None,
            origin: None,
            got_by: BTreeMap::new(),
            fetched_by: BTreeMap::new(),
        }
    }

    /// Whether the contact `did` may see it, its groups as they are now.
    pub fn shown_to(&self, did: &str, groups: &[ContactGroup]) -> bool {
        match &self.audience {
            SkillAudience::OnlyYou => false,
            SkillAudience::AllContacts => true,
            SkillAudience::Chosen {
                contacts,
                groups: chosen,
            } => {
                contacts.iter().any(|c| c == did)
                    || groups
                        .iter()
                        .any(|g| chosen.contains(&g.id) && g.members.contains(did))
            }
        }
    }
}

/// A contact's copy of a skill.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Copy {
    pub sha256: String,
    pub at_ms: u64,
}

/// An agent's getting a skill.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Fetched {
    pub name: String,
    pub at_ms: u64,
}

/// One file of a skill folder, with its digest.
#[derive(Debug, Clone)]
pub(crate) struct FileFact {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// A folder of Skills as it is now.
#[derive(Debug, Clone)]
pub(crate) struct Folder {
    pub name: String,
    pub facts: Facts,
    /// Every file, `SKILL.md` first; empty when the folder is over a limit.
    pub files: Vec<FileFact>,
    pub count: u32,
    pub bytes: u64,
    pub changed_ms: u64,
    pub sha256: String,
}

impl Folder {
    pub fn problem(&self) -> Option<&'static str> {
        self.facts.problem
    }
}

/// One-time download links, by their secret.
#[derive(Debug, Clone)]
struct Ticket {
    /// The agent it was made for; `None` for the owner.
    agent: Option<String>,
    collection: Option<String>,
    name: String,
    expires_at_ms: u64,
}

/// A file's SHA-256, with the size and modification time it was taken at.
type Hashed = (u64, SystemTime, String);

/// Skills' state in the serving process.
#[derive(Clone, Default)]
pub(crate) struct State {
    /// SHA-256 by file, its size and last change.
    hashes: Arc<Mutex<HashMap<PathBuf, Hashed>>>,
    tickets: Arc<Mutex<HashMap<String, Ticket>>>,
    /// Contacts' skills downloaded for a preview, kept a while.
    pub staged: crate::contact_skills::Staged,
    /// Where download addresses are fetched: the node's network boundary,
    /// or a test's.
    pub network: Option<Arc<PluginNetwork>>,
}

/// `url`, checked as a download address: HTTPS to a named host on the
/// default port, without user info.
fn checked_url(url: &str) -> Result<String, ApiError> {
    let url = url.trim();
    let bad = || {
        ApiError::invalid("a download address is an https:// address").because("skill_bad_address")
    };
    if url.len() > MAX_URL {
        return Err(bad());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| bad())?;
    let host = parsed.host_str().unwrap_or_default();
    if parsed.scheme() != "https"
        || parsed.port().is_some_and(|p| p != 443)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || host.parse::<std::net::IpAddr>().is_ok()
        || host
            .trim_start_matches('[')
            .parse::<std::net::Ipv6Addr>()
            .is_ok()
        || host.eq_ignore_ascii_case("localhost")
        || !host.contains('.')
    {
        return Err(bad());
    }
    Ok(parsed.to_string())
}

/// A name for a skill: the Agent Skills format's, and not Oikome's own.
pub(crate) fn checked_name(name: &str) -> Result<(), ApiError> {
    if knowledge_skills::name_problem(name, None).is_some() {
        return Err(ApiError::invalid(
            "a skill name is lowercase letters, digits and single hyphens, up to 64",
        )
        .because("skill_bad_name"));
    }
    if name == knowledge_skills::OIKOME_SKILL_NAME {
        return Err(
            ApiError::invalid("that name is Oikome's own skill's").because("skill_reserved")
        );
    }
    Ok(())
}

fn ms_of(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn entries(folder: &Folder) -> Vec<SkillFileEntry> {
    folder
        .files
        .iter()
        .map(|f| SkillFileEntry {
            path: f.path.clone(),
            size: f.size,
            sha256: format!("sha256:{}", f.sha256),
            script: is_script(&f.path),
        })
        .collect()
}

/// The entries of files with their bytes.
pub(crate) fn file_entries(files: &Files) -> Vec<SkillFileEntry> {
    files
        .iter()
        .map(|(path, bytes)| SkillFileEntry {
            path: path.clone(),
            size: bytes.len() as u64,
            sha256: format!("sha256:{}", sha256_hex(bytes)),
            script: is_script(path),
        })
        .collect()
}

impl Api {
    pub(crate) fn skills_dir(&self) -> PathBuf {
        Path::new(self.catalog.root_path()).join(SKILLS_FOLDER)
    }

    fn skill_records_path(&self) -> PathBuf {
        self.catalog.oikome_dir().join(RECORDS_FILE)
    }

    pub(crate) fn skill_records(&self) -> Result<Vec<Record>, ApiError> {
        read_private(&self.skill_records_path())
    }

    /// Change the record of skill `name` (a new one when there is none).
    pub(crate) fn change_skill_record<T>(
        &self,
        name: &str,
        change: impl FnOnce(&mut Record) -> T,
    ) -> Result<T, ApiError> {
        let skills = self.skills_dir();
        self.change_private(&self.skill_records_path(), |records: &mut Vec<Record>| {
            // Records of folders no longer there go.
            records.retain(|r| r.name == name || skills.join(&r.name).is_dir());
            let at = match records.iter().position(|r| r.name == name) {
                Some(at) => at,
                None => {
                    records.push(Record::new(name));
                    records.len() - 1
                }
            };
            change(&mut records[at])
        })
    }

    /// The record of skill `name`, or a new skill's.
    pub(crate) fn skill_record(&self, name: &str) -> Result<Record, ApiError> {
        Ok(self
            .skill_records()?
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| Record::new(name)))
    }

    /// The folder of skill `name` as it is now.
    pub(crate) fn skill_folder(&self, name: &str) -> Option<Folder> {
        let dir = self.skills_dir().join(name);
        let meta = std::fs::symlink_metadata(&dir).ok()?;
        meta.is_dir().then(|| self.read_skill_folder(&dir, name))
    }

    /// Every folder of Skills, by name.
    pub(crate) fn skill_folders(&self) -> Vec<Folder> {
        let Ok(entries) = std::fs::read_dir(self.skills_dir()) else {
            return Vec::new();
        };
        let mut folders: Vec<Folder> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_str()?.to_string();
                let meta = std::fs::symlink_metadata(entry.path()).ok()?;
                (!name.starts_with('.') && meta.is_dir())
                    .then(|| self.read_skill_folder(&entry.path(), &name))
            })
            .collect();
        folders.sort_by(|a, b| a.name.cmp(&b.name));
        folders
    }

    fn read_skill_folder(&self, dir: &Path, name: &str) -> Folder {
        let walked = walk(dir);
        let changed_ms = walked.files.iter().map(|f| ms_of(f.3)).max().unwrap_or(0);
        let mut folder = Folder {
            name: name.to_string(),
            facts: Facts::default(),
            files: Vec::new(),
            count: walked.files.len() as u32,
            bytes: walked.bytes,
            changed_ms,
            sha256: String::new(),
        };
        if let Some(problem) = walked.problem {
            folder.facts.problem = Some(problem);
            return folder;
        }
        let mut hashes = self
            .skills
            .hashes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (path, on_disk, size, modified) in &walked.files {
            let known = hashes
                .get(on_disk)
                .filter(|(s, m, _)| s == size && m == modified)
                .map(|(_, _, h)| h.clone());
            let sha256 = match known {
                Some(sha256) => sha256,
                None => match std::fs::read(on_disk) {
                    Ok(bytes) => {
                        let sha256 = sha256_hex(&bytes);
                        hashes.insert(on_disk.clone(), (*size, *modified, sha256.clone()));
                        sha256
                    }
                    Err(_) => {
                        folder.facts.problem = Some(problem::UNREADABLE);
                        return folder;
                    }
                },
            };
            folder.files.push(FileFact {
                path: path.clone(),
                size: *size,
                sha256,
            });
        }
        drop(hashes);
        folder.sha256 = whole_digest(
            folder
                .files
                .iter()
                .map(|f| (f.path.as_str(), f.size, f.sha256.as_str())),
        );
        let skill_md = folder
            .files
            .iter()
            .any(|f| f.path == SKILL_FILE)
            .then(|| std::fs::read(dir.join(SKILL_FILE)).ok())
            .flatten();
        folder.facts = facts(skill_md.as_deref(), Some(name));
        folder
    }

    /// What the owner sees of a skill.
    fn own_skill(
        &self,
        folder: &Folder,
        record: &Record,
        agents: &HashMap<String, String>,
    ) -> OwnSkill {
        let contacts = self.catalog.list_contacts();
        let copies: Vec<&Copy> = record
            .got_by
            .iter()
            .filter(|(did, _)| contacts.iter().any(|c| &c.did == *did))
            .map(|(_, copy)| copy)
            .collect();
        let mut fetched: Vec<(&String, &Fetched)> = record.fetched_by.iter().collect();
        fetched.sort_by_key(|(_, f)| std::cmp::Reverse(f.at_ms));
        OwnSkill {
            name: folder.name.clone(),
            description: folder.facts.description.clone(),
            problem: folder.problem().map(str::to_string),
            files: folder.count,
            bytes: folder.bytes,
            changed_at_ms: folder.changed_ms,
            sha256: folder.sha256.clone(),
            enabled: record.enabled,
            audience: record.audience.clone(),
            download_url: record.download_url.clone(),
            download_check: record.download_check.clone(),
            origin: record.origin.clone(),
            got_by: copies.len() as u32,
            got_by_older: copies.iter().filter(|c| c.sha256 != folder.sha256).count() as u32,
            fetched_by: fetched
                .into_iter()
                .map(|(did, f)| agents.get(did).cloned().unwrap_or_else(|| f.name.clone()))
                .collect(),
        }
    }

    fn agent_names(&self) -> HashMap<String, String> {
        self.assistant_names().into_iter().collect()
    }

    pub(crate) fn own_skill_now(&self, name: &str) -> Result<OwnSkill, ApiError> {
        let folder = self.skill_folder(name).ok_or_else(|| no_skill(name))?;
        let record = self.skill_record(name)?;
        Ok(self.own_skill(&folder, &record, &self.agent_names()))
    }

    /// The owner's skills, by name.
    pub async fn list_own_skills(
        &self,
        caller: &Caller,
        _req: Empty,
    ) -> Result<Vec<OwnSkill>, ApiError> {
        caller.require_owner()?;
        let records = self.skill_records()?;
        let agents = self.agent_names();
        Ok(self
            .skill_folders()
            .iter()
            .map(|folder| {
                let record = records
                    .iter()
                    .find(|r| r.name == folder.name)
                    .cloned()
                    .unwrap_or_else(|| Record::new(&folder.name));
                self.own_skill(folder, &record, &agents)
            })
            .collect())
    }

    /// One of the owner's skills with its files and `SKILL.md`.
    pub async fn own_skill_detail(
        &self,
        caller: &Caller,
        req: SkillName,
    ) -> Result<OwnSkillDetail, ApiError> {
        caller.require_owner()?;
        self.detail_of(&req.name)
    }

    fn detail_of(&self, name: &str) -> Result<OwnSkillDetail, ApiError> {
        checked_name(name).map_err(|_| no_skill(name))?;
        let dir = self.skills_dir().join(name);
        let folder = self.skill_folder(name).ok_or_else(|| no_skill(name))?;
        let record = self.skill_record(name)?;
        let skill_md = std::fs::read(dir.join(SKILL_FILE))
            .ok()
            .filter(|b| b.len() as u64 <= skill_files::MAX_SKILL_MD)
            .and_then(|b| String::from_utf8(b).ok());
        Ok(OwnSkillDetail {
            skill: self.own_skill(&folder, &record, &self.agent_names()),
            files: entries(&folder),
            skill_md,
            folder: dir.to_string_lossy().into_owned(),
        })
    }

    /// A new skill whose `SKILL.md` Oikome writes from its name and
    /// description; the owner's agents may use it.
    pub async fn create_skill(&self, caller: &Caller, req: NewSkill) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        checked_name(&req.name)?;
        let description = req.description.trim();
        let chars = description.chars().count();
        if chars == 0 || chars > 1024 {
            return Err(ApiError::invalid("a description is 1 to 1,024 characters")
                .because("skill_bad_description"));
        }
        let url = req
            .download_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .map(checked_url)
            .transpose()?;
        // A JSON string is a YAML double-quoted scalar: any description is
        // written safely.
        let quoted = serde_json::to_string(description).map_err(ApiError::internal)?;
        let text = format!(
            "---\nname: {}\ndescription: {quoted}\n---\n\n# {}\n\n{description}\n",
            req.name, req.name
        );
        self.install_new(
            &req.name,
            &vec![(SKILL_FILE.to_string(), text.into_bytes())],
        )?;
        self.change_skill_record(&req.name, |r| {
            *r = Record::new(&req.name);
            r.download_url = url.clone();
        })?;
        if url.is_some() {
            self.check_skill_download_now(&req.name).await?;
        }
        self.own_skill_now(&req.name)
    }

    /// The skill a folder or a ZIP on this computer holds.
    pub async fn inspect_skill_source(
        &self,
        caller: &Caller,
        req: SkillSourcePath,
    ) -> Result<SkillSourcePreview, ApiError> {
        caller.require_owner()?;
        Ok(match self.source_files(&req.path) {
            Ok(files) => {
                let skill_md = files
                    .iter()
                    .find(|(p, _)| p == SKILL_FILE)
                    .map(|(_, b)| b.as_slice());
                let facts = facts(skill_md, None);
                let named = !facts.name.is_empty()
                    && knowledge_skills::name_problem(&facts.name, None).is_none();
                SkillSourcePreview {
                    taken: named && self.skills_dir().join(&facts.name).exists(),
                    name: named.then(|| facts.name.clone()),
                    description: facts.description,
                    files: files.len() as u32,
                    bytes: files.iter().map(|(_, b)| b.len() as u64).sum(),
                    problem: facts.problem.map(str::to_string),
                }
            }
            Err(problem) => SkillSourcePreview {
                name: None,
                description: String::new(),
                files: 0,
                bytes: 0,
                problem: Some(problem.to_string()),
                taken: false,
            },
        })
    }

    /// The files of a skill folder, or of the skill in a ZIP, at `path`.
    fn source_files(&self, path: &str) -> Result<Files, &'static str> {
        let path = Path::new(path);
        if !path.is_absolute() {
            return Err("not_found");
        }
        let meta = std::fs::metadata(path).map_err(|_| "not_found")?;
        if meta.is_dir() {
            return read_folder(path);
        }
        if meta.len() > MAX_ARCHIVE as u64 {
            return Err(problem::TOO_LARGE);
        }
        let bytes = std::fs::read(path).map_err(|_| problem::UNREADABLE)?;
        unpack(&bytes, None)
    }

    /// Add the skill a folder or a ZIP on this computer holds: copied into
    /// Skills under the name its `SKILL.md` gives.
    pub async fn add_skill_from(
        &self,
        caller: &Caller,
        req: SkillSourcePath,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        let url = req
            .download_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .map(checked_url)
            .transpose()?;
        let files = self.source_files(&req.path).map_err(|problem| {
            ApiError::invalid(format!("there is no skill to add there ({problem})"))
                .because("skill_source")
                .with("problem", problem)
        })?;
        let skill_md = files
            .iter()
            .find(|(p, _)| p == SKILL_FILE)
            .map(|(_, b)| b.as_slice());
        let facts = facts(skill_md, None);
        if matches!(
            facts.problem,
            Some(
                skill_files::NO_SKILL_FILE
                    | problem::NO_FRONT_MATTER
                    | problem::BAD_NAME
                    | problem::UNREADABLE
                    | problem::TOO_LARGE
            )
        ) {
            let problem = facts.problem.unwrap_or_default();
            return Err(
                ApiError::invalid(format!("its SKILL.md can't be used ({problem})"))
                    .because("skill_source")
                    .with("problem", problem),
            );
        }
        checked_name(&facts.name)?;
        self.install_new(&facts.name, &files)?;
        self.change_skill_record(&facts.name, |r| {
            *r = Record::new(&facts.name);
            r.download_url = url.clone();
        })?;
        if url.is_some() {
            self.check_skill_download_now(&facts.name).await?;
        }
        self.own_skill_now(&facts.name)
    }

    /// Put `files` into Skills as the new skill `name`.
    pub(crate) fn install_new(&self, name: &str, files: &Files) -> Result<(), ApiError> {
        let skills = self.skills_dir();
        std::fs::create_dir_all(&skills).map_err(ApiError::internal)?;
        let target = skills.join(name);
        if target.exists() {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                format!("there is a skill {name} already"),
            )
            .because("skill_exists")
            .with("name", name));
        }
        let staging = self.skill_staging()?;
        write_folder(&staging, files)?;
        std::fs::rename(&staging, &target).map_err(|e| {
            let _ = std::fs::remove_dir_all(&staging);
            ApiError::internal(e)
        })
    }

    /// Replace skill `name`'s files with `files`.
    pub(crate) fn install_replacing(&self, name: &str, files: &Files) -> Result<(), ApiError> {
        let target = self.skills_dir().join(name);
        if !target.exists() {
            return self.install_new(name, files);
        }
        let staging = self.skill_staging()?;
        write_folder(&staging, files)?;
        let old = self.skill_staging()?;
        std::fs::rename(&target, &old).map_err(|e| {
            let _ = std::fs::remove_dir_all(&staging);
            ApiError::internal(e)
        })?;
        if let Err(e) = std::fs::rename(&staging, &target) {
            let _ = std::fs::rename(&old, &target);
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ApiError::internal(e));
        }
        let _ = std::fs::remove_dir_all(&old);
        Ok(())
    }

    /// A new path for a folder being written, on the data folder's disk and
    /// left out of backups.
    fn skill_staging(&self) -> Result<PathBuf, ApiError> {
        let dir = self.catalog.oikome_dir().join("tmp").join("skills");
        std::fs::create_dir_all(&dir).map_err(ApiError::internal)?;
        let mut id = [0u8; 12];
        getrandom::fill(&mut id).map_err(|e| ApiError::internal(e.to_string()))?;
        Ok(dir.join(hex::encode(id)))
    }

    /// Save the owner's edit of a skill's `SKILL.md`; refused when the
    /// skill changed since the edit began, or was got from a contact.
    pub async fn save_skill_md(
        &self,
        caller: &Caller,
        req: SaveSkillMd,
    ) -> Result<OwnSkillDetail, ApiError> {
        caller.require_owner()?;
        checked_name(&req.name).map_err(|_| no_skill(&req.name))?;
        let folder = self
            .skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        if self.skill_record(&req.name)?.origin.is_some() {
            return Err(ApiError::permission_denied(
                "a skill got from a contact is kept as they shared it",
            )
            .because("skill_not_yours"));
        }
        if folder.sha256 != req.base {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                "the skill changed since you began editing",
            )
            .because("skill_changed"));
        }
        if req.text.len() as u64 > skill_files::MAX_SKILL_MD {
            return Err(
                ApiError::invalid("SKILL.md is limited to 256 KB").because("skill_md_too_large")
            );
        }
        let dir = self.skills_dir().join(&req.name);
        let tmp = dir.join(format!(".{SKILL_FILE}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, req.text.as_bytes()).map_err(ApiError::internal)?;
        std::fs::rename(&tmp, dir.join(SKILL_FILE)).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            ApiError::internal(e)
        })?;
        if self.skill_record(&req.name)?.download_url.is_some() {
            self.check_skill_download_now(&req.name).await?;
        }
        self.detail_of(&req.name)
    }

    /// Whether the owner's agents may get skill `name`.
    pub async fn set_skill_enabled(
        &self,
        caller: &Caller,
        req: SetSkillEnabled,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        self.skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        self.change_skill_record(&req.name, |r| r.enabled = req.enabled)?;
        self.own_skill_now(&req.name)
    }

    /// Who can see skill `name` and get a copy. Contacts and groups must
    /// be the owner's; a group counts with its members as they are when a
    /// contact asks. Nothing is sent: contacts see it when their Oikome
    /// next asks.
    pub async fn share_skill(
        &self,
        caller: &Caller,
        req: ShareSkill,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        self.skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        let audience = match req.audience {
            SkillAudience::Chosen { contacts, groups } => {
                let mut contacts: Vec<String> = contacts;
                contacts.sort();
                contacts.dedup();
                for did in &contacts {
                    self.catalog.get_contact(did).ok_or_else(|| {
                        ApiError::not_found(format!("{did} is not one of your contacts"))
                    })?;
                }
                let mut groups: Vec<String> = groups;
                groups.sort();
                groups.dedup();
                for id in &groups {
                    self.catalog
                        .get_group(id)
                        .ok_or_else(|| ApiError::not_found(format!("there is no group {id}")))?;
                }
                if contacts.is_empty() && groups.is_empty() {
                    SkillAudience::OnlyYou
                } else {
                    SkillAudience::Chosen { contacts, groups }
                }
            }
            other => other,
        };
        self.change_skill_record(&req.name, |r| r.audience = audience)?;
        self.own_skill_now(&req.name)
    }

    /// Where contacts download skill `name` (`None`: from this computer),
    /// checked against the copy here.
    pub async fn set_skill_download(
        &self,
        caller: &Caller,
        req: SetSkillDownload,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        self.skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        if self.skill_record(&req.name)?.origin.is_some() {
            return Err(ApiError::permission_denied(
                "a skill got from a contact keeps their download address",
            )
            .because("skill_not_yours"));
        }
        let url = req
            .url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .map(checked_url)
            .transpose()?;
        self.change_skill_record(&req.name, |r| {
            r.download_url = url.clone();
            r.download_check = None;
        })?;
        if url.is_some() {
            self.check_skill_download_now(&req.name).await?;
        }
        self.own_skill_now(&req.name)
    }

    /// Check skill `name`'s download address against the copy here again.
    pub async fn check_skill_download(
        &self,
        caller: &Caller,
        req: SkillName,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        self.skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        self.check_skill_download_now(&req.name).await?;
        self.own_skill_now(&req.name)
    }

    async fn check_skill_download_now(&self, name: &str) -> Result<(), ApiError> {
        let Some(url) = self.skill_record(name)?.download_url else {
            return Ok(());
        };
        let folder = self.skill_folder(name).ok_or_else(|| no_skill(name))?;
        let check = match self.download_skill_files(&url, name).await {
            Ok(files) => SkillDownloadCheck {
                state: if digest_of(&files) == folder.sha256 {
                    SkillDownloadState::Matches
                } else {
                    SkillDownloadState::Differs
                },
                checked_at_ms: now_ms(),
                reason: None,
            },
            Err(reason) => SkillDownloadCheck {
                state: SkillDownloadState::Failed,
                checked_at_ms: now_ms(),
                reason: Some(reason),
            },
        };
        self.change_skill_record(name, |r| {
            if r.download_url.as_deref() == Some(url.as_str()) {
                r.download_check = Some(check);
            }
        })
    }

    /// Skill `name` downloaded from `url`, a ZIP; why not when it can't be.
    pub(crate) async fn download_skill_files(
        &self,
        url: &str,
        name: &str,
    ) -> Result<Files, String> {
        let network = self
            .skills
            .network
            .clone()
            .unwrap_or_else(|| self.engines.plugin_network());
        let bytes = network.fetch_public(url, MAX_ARCHIVE).await?;
        unpack(&bytes, Some(name)).map_err(str::to_string)
    }

    /// Remove skill `name` from Skills, its folder and all.
    pub async fn delete_skill(&self, caller: &Caller, req: SkillName) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        checked_name(&req.name).map_err(|_| no_skill(&req.name))?;
        let dir = self.skills_dir().join(&req.name);
        if !dir.is_dir() {
            return Err(no_skill(&req.name));
        }
        std::fs::remove_dir_all(&dir).map_err(ApiError::internal)?;
        self.change_private(&self.skill_records_path(), |records: &mut Vec<Record>| {
            records.retain(|r| r.name != req.name);
        })?;
        Ok(Empty {})
    }

    /// Show Skills, or one skill's folder, in this computer's file manager.
    pub async fn show_skills_folder(
        &self,
        caller: &Caller,
        req: ShowSkills,
    ) -> Result<Empty, ApiError> {
        caller.require_owner()?;
        let skills = self.skills_dir();
        std::fs::create_dir_all(&skills).map_err(ApiError::internal)?;
        let target = match &req.name {
            Some(name) => {
                checked_name(name).map_err(|_| no_skill(name))?;
                let dir = skills.join(name);
                if !dir.is_dir() {
                    return Err(no_skill(name));
                }
                dir
            }
            None => skills,
        };
        crate::sources::reveal(&target, true).map_err(ApiError::internal)?;
        Ok(Empty {})
    }

    /// A one-time link to a ZIP of skill `name`, for the owner.
    pub async fn skill_download_link(
        &self,
        caller: &Caller,
        req: SkillName,
    ) -> Result<SkillTicket, ApiError> {
        caller.require_owner()?;
        let folder = self
            .skill_folder(&req.name)
            .ok_or_else(|| no_skill(&req.name))?;
        self.ticket(None, None, &req.name, folder.count, folder.bytes)
    }

    pub(crate) fn ticket(
        &self,
        agent: Option<String>,
        collection: Option<String>,
        name: &str,
        files: u32,
        bytes: u64,
    ) -> Result<SkillTicket, ApiError> {
        let mut secret = [0u8; 24];
        getrandom::fill(&mut secret).map_err(|e| ApiError::internal(e.to_string()))?;
        let secret = hex::encode(secret);
        let now = now_ms();
        let expires_at_ms = now + TICKET_LIFE_MS;
        let mut tickets = self
            .skills
            .tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tickets.retain(|_, t| t.expires_at_ms > now);
        if tickets.len() >= MAX_TICKETS {
            return Err(ApiError::new(
                crate::ErrorCode::Conflict,
                "too many download links are waiting; try again in a few minutes",
            ));
        }
        tickets.insert(
            secret.clone(),
            Ticket {
                agent,
                collection,
                name: name.to_string(),
                expires_at_ms,
            },
        );
        Ok(SkillTicket {
            path: format!("{DOWNLOAD_PATH}{secret}/{name}.zip"),
            expires_at_ms,
            name: name.to_string(),
            files,
            bytes,
        })
    }

    /// The ZIP a download link gives, once: the skill's name and bytes.
    pub async fn skill_zip(&self, secret: &str) -> Result<(String, Vec<u8>), ApiError> {
        let ticket = {
            let mut tickets = self
                .skills
                .tickets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            tickets.remove(secret)
        };
        let gone = || ApiError::not_found("this download link was used or has expired");
        let ticket = ticket
            .filter(|t| t.expires_at_ms > now_ms())
            .ok_or_else(gone)?;
        let files = match &ticket.agent {
            None => read_folder(&self.skills_dir().join(&ticket.name))
                .map_err(|_| no_skill(&ticket.name))?,
            Some(did) => {
                let caller = Caller::Principal { did: did.clone() };
                self.assistant_skill_files(
                    &caller,
                    ticket.collection.clone(),
                    &ticket.name,
                    "download",
                )
                .await?
            }
        };
        Ok((ticket.name.clone(), zip_of(&ticket.name, &files)?))
    }
}

pub(crate) fn no_skill(name: &str) -> ApiError {
    ApiError::not_found(format!("there is no skill {name}"))
        .because("skill_not_found")
        .with("name", name)
}

/// The person a contact is, by the name the owner gave them.
pub(crate) fn person(did: &str, name: &str) -> SkillPerson {
    SkillPerson {
        did: did.to_string(),
        name: name.to_string(),
    }
}

/// A got skill's origin.
pub(crate) fn origin(
    from: SkillPerson,
    author: Option<SkillPerson>,
    sha256: String,
    via: SkillVia,
) -> SkillOrigin {
    SkillOrigin {
        from,
        author,
        sha256,
        got_at_ms: now_ms(),
        via,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_addresses_are_https_to_a_named_host() {
        assert!(checked_url("https://files.example.com/skills/a.zip").is_ok());
        for bad in [
            "http://files.example.com/a.zip",
            "https://127.0.0.1/a.zip",
            "https://[::1]/a.zip",
            "https://localhost/a.zip",
            "https://files.example.com:8443/a.zip",
            "https://user:pw@files.example.com/a.zip",
            "files.example.com/a.zip",
        ] {
            assert!(checked_url(bad).is_err(), "{bad}");
        }
    }
}
