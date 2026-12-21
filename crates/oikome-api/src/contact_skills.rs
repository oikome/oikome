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

//! Skills between contacts. A contact's node asks this one for the skills
//! its owner shows them (`oikome.list_skills`) and gets one, files and all
//! (`oikome.get_skill`); this one asks its contacts the same way. A skill
//! got is downloaded from the address its owner gave when there is one,
//! else (or when that copy isn't the one listed) from their computer, and
//! kept in Skills, turned off for agents until the owner turns it on.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oikome_catalog::contact::Contact;
use oikome_engine::EngineError;
use oikome_network::protocol::{
    GotSkill, ListSkillsRequest, SharedSkill, SharedSkillFile, SkillAuthor, MAX_GOT_SKILLS,
};
use oikome_node::SessionError;
use serde::{Deserialize, Serialize};

use crate::invites::read_private;
use crate::skill_files::{
    digest_of, facts, read_folder, safe_relative, sha256_hex, Files, MAX_BYTES, SKILL_FILE,
};
use crate::skills::{checked_name, file_entries, no_skill, origin, person, Copy, Folder, Record};
use crate::{
    now_ms, Api, ApiError, Caller, ContactSkill, ContactSkillGroup, ContactSkillRef,
    ContactSkillState, ContactSkills, ContactSkillsQuery, ErrorCode, GetContactSkill, OwnSkill,
    SkillCheck, SkillPerson, SkillPreview, SkillVia,
};

const LISTINGS_FILE: &str = "contact-skills.json";
/// Contacts asked at once.
const ASKED_AT_ONCE: usize = 16;
/// How long a contact's node has to list its skills.
const ASK_FOR: Duration = Duration::from_secs(5);
/// How long a contact's node has to send a skill.
const GET_FOR: Duration = Duration::from_secs(60);
/// How long a skill downloaded for a preview is kept for getting it.
const STAGED_FOR_MS: u64 = 10 * 60 * 1000;
const MAX_STAGED: usize = 16;
/// How often a contact's copy is written down again when it is unchanged.
const COPY_EVERY_MS: u64 = 24 * 60 * 60 * 1000;

/// Contacts' skills downloaded for a preview, by contact and name.
pub(crate) type Staged = Arc<Mutex<HashMap<(String, String), Downloaded>>>;

/// A contact's skill downloaded and checked.
#[derive(Debug, Clone)]
pub(crate) struct Downloaded {
    files: Files,
    via: SkillVia,
    url: Option<String>,
    check: SkillCheck,
    online: bool,
    /// What the contact lists, or what their computer sent.
    listed: SharedSkill,
    at_ms: u64,
}

/// What a contact said when last asked.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Listing {
    did: String,
    asked_at_ms: u64,
    online: bool,
    #[serde(default)]
    skills: Vec<SharedSkill>,
}

/// A skill as a contact sees it.
fn shared(folder: &Folder, record: &Record) -> SharedSkill {
    SharedSkill {
        name: folder.name.clone(),
        description: folder.facts.description.clone(),
        files: folder
            .files
            .iter()
            .map(|f| SharedSkillFile {
                path: f.path.clone(),
                size: f.size,
                sha256: format!("sha256:{}", f.sha256),
            })
            .collect(),
        sha256: folder.sha256.clone(),
        changed_ms: folder.changed_ms,
        download_url: record.download_url.clone(),
        author: record.origin.as_ref().map(|o| {
            let author = o.author.clone().unwrap_or_else(|| o.from.clone());
            SkillAuthor {
                did: author.did,
                name: author.name,
            }
        }),
    }
}

/// `files` checked against what a contact's computer said they are.
fn verified(skill: &SharedSkill, bytes: Vec<Vec<u8>>) -> Result<Files, ApiError> {
    let bad = || ApiError::internal("a contact's computer sent a skill that isn't what it listed");
    if skill.files.len() != bytes.len() || skill.files.len() > crate::skill_files::MAX_FILES {
        return Err(bad());
    }
    let mut seen = BTreeSet::new();
    let mut files = Vec::with_capacity(bytes.len());
    for (file, bytes) in skill.files.iter().zip(bytes) {
        if !safe_relative(&file.path)
            || !seen.insert(file.path.clone())
            || bytes.len() as u64 != file.size
            || format!("sha256:{}", sha256_hex(&bytes)) != file.sha256
        {
            return Err(bad());
        }
        files.push((file.path.clone(), bytes));
    }
    if digest_of(&files) != skill.sha256 {
        return Err(bad());
    }
    Ok(files)
}

impl Api {
    fn listings_path(&self) -> std::path::PathBuf {
        self.catalog.oikome_dir().join(LISTINGS_FILE)
    }

    fn listings(&self) -> Vec<Listing> {
        read_private(&self.listings_path()).unwrap_or_default()
    }

    /// The skills shown to the contact `from`, each with its folder.
    fn shown_skills(&self, from: &str) -> Result<Vec<(Folder, Record)>, ApiError> {
        if self.catalog.get_contact(from).is_none() {
            return Err(
                ApiError::permission_denied("skills are shown only to contacts")
                    .because("not_contact"),
            );
        }
        let groups = self.catalog.list_groups();
        let records = self.skill_records()?;
        Ok(self
            .skill_folders()
            .into_iter()
            .filter(|f| f.problem().is_none())
            .filter_map(|f| {
                let record = records.iter().find(|r| r.name == f.name)?.clone();
                record.shown_to(from, &groups).then_some((f, record))
            })
            .collect())
    }

    /// For the contact `from`'s node: the skills shown to them. What they
    /// say they got is written down, so the owner sees who has which
    /// version, wherever they got it.
    pub async fn skills_for_contact(
        &self,
        from: &str,
        req: ListSkillsRequest,
    ) -> Result<Vec<SharedSkill>, ApiError> {
        let shown = self.shown_skills(from)?;
        let got: Vec<GotSkill> = req.got.into_iter().take(MAX_GOT_SKILLS).collect();
        self.note_copies(from, &got)?;
        Ok(shown.iter().map(|(f, r)| shared(f, r)).collect())
    }

    /// For the contact `from`'s node: one skill shown to them, files and
    /// all, as it is now.
    pub async fn skill_for_contact(
        &self,
        from: &str,
        name: &str,
    ) -> Result<(SharedSkill, Vec<Vec<u8>>), ApiError> {
        let (folder, record) = self
            .shown_skills(from)?
            .into_iter()
            .find(|(f, _)| f.name == name)
            .ok_or_else(|| no_skill(name))?;
        let files =
            read_folder(&self.skills_dir().join(&folder.name)).map_err(|_| no_skill(name))?;
        let sha256 = digest_of(&files);
        let skill = SharedSkill {
            files: files
                .iter()
                .map(|(path, bytes)| SharedSkillFile {
                    path: path.clone(),
                    size: bytes.len() as u64,
                    sha256: format!("sha256:{}", sha256_hex(bytes)),
                })
                .collect(),
            sha256: sha256.clone(),
            ..shared(&folder, &record)
        };
        self.note_copies(
            from,
            &[GotSkill {
                name: name.to_string(),
                sha256,
            }],
        )?;
        Ok((skill, files.into_iter().map(|(_, bytes)| bytes).collect()))
    }

    /// Write down the copies the contact `from` has of the owner's skills.
    fn note_copies(&self, from: &str, got: &[GotSkill]) -> Result<(), ApiError> {
        let now = now_ms();
        let records = self.skill_records()?;
        let due: Vec<&GotSkill> = got
            .iter()
            .filter(|g| self.skills_dir().join(&g.name).is_dir() && checked_name(&g.name).is_ok())
            .filter(|g| {
                records
                    .iter()
                    .find(|r| r.name == g.name)
                    .and_then(|r| r.got_by.get(from))
                    .is_none_or(|c| c.sha256 != g.sha256 || now - c.at_ms > COPY_EVERY_MS)
            })
            .collect();
        for g in due {
            self.change_skill_record(&g.name, |r| {
                r.got_by.insert(
                    from.to_string(),
                    Copy {
                        sha256: g.sha256.clone(),
                        at_ms: now,
                    },
                );
            })?;
        }
        Ok(())
    }

    /// The skills contacts show the owner, by contact; with `refresh`,
    /// every contact is asked first (16 at a time, 5 seconds each), and one
    /// that doesn't answer keeps what it said last.
    pub async fn contact_skills(
        &self,
        caller: &Caller,
        req: ContactSkillsQuery,
    ) -> Result<ContactSkills, ApiError> {
        caller.require_owner()?;
        let mut contacts = self.catalog.list_contacts();
        if req.refresh {
            self.ask_contacts(&contacts).await?;
        }
        contacts.sort_by_key(|contact| contact.name.to_lowercase());
        let listings = self.listings();
        let records = self.skill_records()?;
        let folders: BTreeSet<String> = self.skill_folders().into_iter().map(|f| f.name).collect();
        let mut out = Vec::new();
        for contact in contacts {
            let Some(listing) = listings.iter().find(|l| l.did == contact.did) else {
                continue;
            };
            if listing.skills.is_empty() {
                continue;
            }
            let mut skills: Vec<ContactSkill> = listing
                .skills
                .iter()
                .map(|s| {
                    let got = records
                        .iter()
                        .filter(|r| folders.contains(&r.name))
                        .find(|r| {
                            r.name == s.name
                                && r.origin.as_ref().is_some_and(|o| o.from.did == contact.did)
                        });
                    let state = match got.and_then(|r| r.origin.as_ref()) {
                        Some(o) if o.sha256 == s.sha256 => ContactSkillState::Got,
                        Some(_) => ContactSkillState::Update,
                        None if s.download_url.is_some() || listing.online => {
                            ContactSkillState::Available
                        }
                        None => ContactSkillState::Unavailable,
                    };
                    ContactSkill {
                        name: s.name.clone(),
                        description: s.description.clone(),
                        files: s.files.len() as u32,
                        bytes: s.files.iter().map(|f| f.size).sum(),
                        sha256: s.sha256.clone(),
                        changed_at_ms: s.changed_ms,
                        download_url: s.download_url.clone(),
                        author: s.author.as_ref().map(|a| person(&a.did, &a.name)),
                        state,
                        got_at_ms: got.and_then(|r| r.origin.as_ref()).map(|o| o.got_at_ms),
                        enabled: got.map(|r| r.enabled),
                        taken: got.is_none() && folders.contains(&s.name),
                    }
                })
                .collect();
            skills.sort_by(|a, b| a.name.cmp(&b.name));
            out.push(ContactSkillGroup {
                did: contact.did.clone(),
                name: contact.name.clone(),
                online: Some(listing.online),
                asked_at_ms: Some(listing.asked_at_ms),
                skills,
            });
        }
        Ok(ContactSkills { contacts: out })
    }

    /// Ask `contacts` for the skills they show the owner, and keep what
    /// each said.
    async fn ask_contacts(&self, contacts: &[Contact]) -> Result<(), ApiError> {
        let folders = self.skill_folders();
        let records = self.skill_records()?;
        let got_from = |did: &str| -> Vec<GotSkill> {
            records
                .iter()
                .filter(|r| r.origin.as_ref().is_some_and(|o| o.from.did == did))
                .filter_map(|r| {
                    let folder = folders.iter().find(|f| f.name == r.name)?;
                    Some(GotSkill {
                        name: r.name.clone(),
                        sha256: folder.sha256.clone(),
                    })
                })
                .collect()
        };
        let asks: Vec<(String, Vec<GotSkill>)> = contacts
            .iter()
            .map(|c| (c.did.clone(), got_from(&c.did)))
            .collect();
        let mut answers: Vec<(String, bool, Option<Vec<SharedSkill>>)> = Vec::new();
        for batch in asks.chunks(ASKED_AT_ONCE) {
            let calls = batch
                .iter()
                .map(|(did, got)| self.ask_contact(did.clone(), got.clone()));
            answers.extend(futures::future::join_all(calls).await);
        }
        let now = now_ms();
        let dids: BTreeSet<&str> = contacts.iter().map(|c| c.did.as_str()).collect();
        let all: BTreeSet<String> = self
            .catalog
            .list_contacts()
            .into_iter()
            .map(|c| c.did)
            .collect();
        self.change_private(&self.listings_path(), |listings: &mut Vec<Listing>| {
            listings.retain(|l| all.contains(&l.did));
            for (did, online, skills) in answers {
                debug_assert!(dids.contains(did.as_str()));
                match listings.iter_mut().find(|l| l.did == did) {
                    Some(listing) => {
                        listing.asked_at_ms = now;
                        listing.online = online;
                        if let Some(skills) = skills {
                            listing.skills = skills;
                        }
                    }
                    None => listings.push(Listing {
                        did,
                        asked_at_ms: now,
                        online,
                        skills: skills.unwrap_or_default(),
                    }),
                }
            }
        })
    }

    /// Ask the contact `did` for its skills: whether it answered, and what
    /// it shows when it did.
    async fn ask_contact(
        &self,
        did: String,
        got: Vec<GotSkill>,
    ) -> (String, bool, Option<Vec<SharedSkill>>) {
        let session = self.session(None);
        let answer = tokio::time::timeout(ASK_FOR, session.contact_skills(&did, got)).await;
        let (online, skills) = match answer {
            Ok(Ok(skills)) => (true, Some(skills)),
            // Reached, and they show nothing.
            Ok(Err(SessionError::Engine(EngineError::PermissionDenied(_)))) => {
                (true, Some(Vec::new()))
            }
            _ => (false, None),
        };
        (did, online, skills)
    }

    /// Download a contact's skill and check it, for the owner to look at
    /// before keeping it; kept ten minutes for getting it.
    pub async fn preview_contact_skill(
        &self,
        caller: &Caller,
        req: ContactSkillRef,
    ) -> Result<SkillPreview, ApiError> {
        caller.require_owner()?;
        let contact = self.contact_of(&req.did)?;
        let downloaded = self.download_contact_skill(&contact, &req.name).await?;
        let preview = self.preview_of(&contact, &req.name, &downloaded)?;
        let now = now_ms();
        let mut staged = self
            .skills
            .staged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        staged.retain(|_, d| now - d.at_ms < STAGED_FOR_MS);
        if staged.len() >= MAX_STAGED {
            if let Some(oldest) = staged
                .iter()
                .min_by_key(|(_, d)| d.at_ms)
                .map(|(k, _)| k.clone())
            {
                staged.remove(&oldest);
            }
        }
        staged.insert((req.did.clone(), req.name.clone()), downloaded);
        Ok(preview)
    }

    fn preview_of(
        &self,
        contact: &Contact,
        name: &str,
        d: &Downloaded,
    ) -> Result<SkillPreview, ApiError> {
        let skill_md = d
            .files
            .iter()
            .find(|(p, _)| p == SKILL_FILE)
            .map(|(_, b)| b.as_slice());
        Ok(SkillPreview {
            from: person(&contact.did, &contact.name),
            name: name.to_string(),
            description: facts(skill_md, None).description,
            via: d.via,
            download_url: d.url.clone(),
            check: d.check,
            online: d.online,
            files: file_entries(&d.files),
            taken: self.taken_by_other(&contact.did, name)?,
        })
    }

    /// Whether Skills has a skill `name` that wasn't got from `did`.
    fn taken_by_other(&self, did: &str, name: &str) -> Result<bool, ApiError> {
        if !self.skills_dir().join(name).exists() {
            return Ok(false);
        }
        let record = self.skill_record(name)?;
        Ok(!record.origin.as_ref().is_some_and(|o| o.from.did == did))
    }

    fn contact_of(&self, did: &str) -> Result<Contact, ApiError> {
        self.catalog.get_contact(did).ok_or_else(|| {
            ApiError::not_found(format!("{did} is not one of your contacts")).because("not_contact")
        })
    }

    /// What `contact` lists of skill `name`, asking them when it isn't
    /// known yet.
    async fn listed(&self, contact: &Contact, name: &str) -> Result<(SharedSkill, bool), ApiError> {
        let find = |api: &Api| {
            api.listings()
                .into_iter()
                .find(|l| l.did == contact.did)
                .and_then(|l| Some((l.skills.into_iter().find(|s| s.name == name)?, l.online)))
        };
        if let Some(found) = find(self) {
            return Ok(found);
        }
        self.ask_contacts(std::slice::from_ref(contact)).await?;
        find(self).ok_or_else(|| {
            ApiError::not_found(format!("{} doesn't show you a skill {name}", contact.name))
                .because("skill_not_shown")
                .with("name", name)
        })
    }

    /// A contact's skill: from its download address when that gives what
    /// they list, else from their computer, else (their computer off) what
    /// the address gave, marked as not matching.
    async fn download_contact_skill(
        &self,
        contact: &Contact,
        name: &str,
    ) -> Result<Downloaded, ApiError> {
        let (listed, online) = self.listed(contact, name).await?;
        let mut from_address = None;
        let mut failure = None;
        if let Some(url) = &listed.download_url {
            match self.download_skill_files(url, name).await {
                Ok(files) if digest_of(&files) == listed.sha256 => {
                    return Ok(Downloaded {
                        files,
                        via: SkillVia::Address,
                        url: Some(url.clone()),
                        check: SkillCheck::Matches,
                        online,
                        listed,
                        at_ms: now_ms(),
                    });
                }
                Ok(files) => from_address = Some(files),
                Err(reason) => failure = Some(reason),
            }
        }
        let asked = tokio::time::timeout(
            GET_FOR,
            self.session(None)
                .contact_skill(&contact.did, name, MAX_BYTES),
        )
        .await;
        if let Ok(Ok((skill, bytes))) = asked {
            let files = verified(&skill, bytes)?;
            if skill.sha256 != listed.sha256 {
                self.relist(&contact.did, &skill)?;
            }
            return Ok(Downloaded {
                files,
                via: SkillVia::Computer,
                url: None,
                check: SkillCheck::Matches,
                online: true,
                listed: skill,
                at_ms: now_ms(),
            });
        }
        match from_address {
            Some(files) => Ok(Downloaded {
                files,
                via: SkillVia::Address,
                url: listed.download_url.clone(),
                check: SkillCheck::Differs,
                online: false,
                listed,
                at_ms: now_ms(),
            }),
            None => Err(ApiError::new(
                ErrorCode::Conflict,
                format!("{name} couldn't be downloaded now"),
            )
            .because("skill_unreachable")
            .with("name", name)
            .with("reason", failure.unwrap_or_else(|| "offline".to_string()))),
        }
    }

    /// Keep what a contact's computer sent as their listing of it.
    fn relist(&self, did: &str, skill: &SharedSkill) -> Result<(), ApiError> {
        self.change_private(&self.listings_path(), |listings: &mut Vec<Listing>| {
            if let Some(listing) = listings.iter_mut().find(|l| l.did == did) {
                listing.online = true;
                match listing.skills.iter_mut().find(|s| s.name == skill.name) {
                    Some(s) => *s = skill.clone(),
                    None => listing.skills.push(skill.clone()),
                }
            }
        })
    }

    /// Keep a contact's skill in Skills: new ones turned off for agents and
    /// shown to no one; an update keeps both settings. One that doesn't
    /// match what the contact listed is kept only with `anyway`.
    pub async fn get_contact_skill(
        &self,
        caller: &Caller,
        req: GetContactSkill,
    ) -> Result<OwnSkill, ApiError> {
        caller.require_owner()?;
        checked_name(&req.name)?;
        let contact = self.contact_of(&req.did)?;
        let staged = self
            .skills
            .staged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(req.did.clone(), req.name.clone()))
            .filter(|d| now_ms() - d.at_ms < STAGED_FOR_MS);
        let downloaded = match staged {
            Some(d) => d,
            None => self.download_contact_skill(&contact, &req.name).await?,
        };
        if downloaded.check == SkillCheck::Differs && !req.anyway {
            return Err(
                ApiError::new(ErrorCode::Conflict, "it isn't what the contact listed")
                    .because("skill_differs"),
            );
        }
        let skill_md = downloaded
            .files
            .iter()
            .find(|(p, _)| p == SKILL_FILE)
            .map(|(_, b)| b.as_slice());
        let got = facts(skill_md, None);
        if got.name != req.name {
            return Err(ApiError::invalid("its SKILL.md doesn't name this skill")
                .because("skill_source")
                .with("problem", got.problem.unwrap_or("bad_name")));
        }
        if self.taken_by_other(&req.did, &req.name)? {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("you have a skill {} already", req.name),
            )
            .because("skill_name_taken")
            .with("name", &req.name));
        }
        let updating = self.skills_dir().join(&req.name).exists();
        self.install_replacing(&req.name, &downloaded.files)?;
        let from: SkillPerson = person(&contact.did, &contact.name);
        let author = downloaded
            .listed
            .author
            .as_ref()
            .map(|a| person(&a.did, &a.name));
        let came = origin(
            from,
            author,
            downloaded.listed.sha256.clone(),
            downloaded.via,
        );
        self.change_skill_record(&req.name, |r| {
            if !updating {
                *r = Record::new(&req.name);
                r.enabled = false;
            }
            r.origin = Some(came);
            r.download_url = downloaded.listed.download_url.clone();
            r.download_check = None;
        })?;
        self.own_skill_now(&req.name)
    }
}
