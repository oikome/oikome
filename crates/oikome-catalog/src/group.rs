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

//! The owner's contact groups (#38): named sets of contacts, to find them
//! and share with them at once.
//!
//! A group grants nothing. Sharing with one gives each member at that time
//! a share of their own (an issued UCAN), recorded together as a group
//! share, so the owner sees it as one and is asked about it when the group
//! changes. Who is in the group later doesn't change who has the share.

use std::collections::BTreeSet;

use oikome_core::CatalogError;
use serde::{Deserialize, Serialize};

use crate::catalog::OikomeCatalog;
use crate::registry::now_ms;

/// Most contacts in one group.
pub const MAX_GROUP_MEMBERS: usize = 200;
/// Longest group name, in characters.
pub const MAX_GROUP_NAME_CHARS: usize = 64;

/// A named set of the owner's contacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactGroup {
    pub id: String,
    /// The name the owner gave it, unique among the groups (ignoring case).
    pub name: String,
    pub created_at_ms: u64,
    /// The members' DIDs, each a contact, in order.
    pub members: BTreeSet<String>,
}

/// One share with a group: the same Space, access and end for each member
/// it was given to, each by a share (UCAN) of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupShare {
    pub id: String,
    /// The group's id.
    pub group: String,
    /// The group's name, kept so the share is still named after the group
    /// is deleted.
    pub group_name: String,
    pub space: String,
    /// Members may keep a copy, not only query it here.
    pub copy: bool,
    /// When every member's share ends: seconds since the Unix epoch.
    pub expires_at: u64,
    pub created_at_ms: u64,
    pub members: Vec<GroupShareMember>,
}

/// A member a group share was given to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupShareMember {
    pub did: String,
    /// Their share: the id of the UCAN issued to them.
    pub share: String,
    /// Whether the invite reached their data center; none while it is
    /// being sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<bool>,
}

/// A trimmed, non-empty name of at most [`MAX_GROUP_NAME_CHARS`]
/// characters, without control characters.
pub fn validate_group_name(name: &str) -> Result<String, CatalogError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_GROUP_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(CatalogError::InvalidProperty(format!(
            "a group name has 1 to {MAX_GROUP_NAME_CHARS} characters and no control characters"
        )));
    }
    Ok(name.to_string())
}

/// Forget group shares left with no one in them, which would otherwise be
/// listed as a share with a group of nobody.
pub(crate) fn forget_empty_group_shares(reg: &mut crate::registry::Registry) {
    reg.group_shares.retain(|_, s| !s.members.is_empty());
}

fn not_found(id: &str) -> CatalogError {
    CatalogError::GroupNotFound(id.to_string())
}

fn too_many() -> CatalogError {
    CatalogError::InvalidProperty(format!("a group has at most {MAX_GROUP_MEMBERS} people"))
}

impl OikomeCatalog {
    /// Make a group of some of the contacts.
    pub fn create_group(
        &self,
        name: &str,
        members: &[String],
    ) -> Result<ContactGroup, CatalogError> {
        let name = validate_group_name(name)?;
        self.mutate_registry(|reg| {
            if reg
                .groups
                .values()
                .any(|g| g.name.to_lowercase() == name.to_lowercase())
            {
                return Err(CatalogError::GroupExists(name.clone()));
            }
            let members: BTreeSet<String> = members.iter().cloned().collect();
            if let Some(did) = members.iter().find(|did| !reg.contacts.contains_key(*did)) {
                return Err(CatalogError::ContactNotFound(did.clone()));
            }
            if members.len() > MAX_GROUP_MEMBERS {
                return Err(too_many());
            }
            let group = ContactGroup {
                id: uuid::Uuid::new_v4().simple().to_string(),
                name: name.clone(),
                created_at_ms: now_ms(),
                members,
            };
            reg.groups.insert(group.id.clone(), group.clone());
            Ok(group)
        })
    }

    /// Give a group another name; its shares follow it.
    pub fn rename_group(&self, id: &str, name: &str) -> Result<ContactGroup, CatalogError> {
        let name = validate_group_name(name)?;
        self.mutate_registry(|reg| {
            if reg
                .groups
                .values()
                .any(|g| g.id != id && g.name.to_lowercase() == name.to_lowercase())
            {
                return Err(CatalogError::GroupExists(name.clone()));
            }
            let group = reg.groups.get_mut(id).ok_or_else(|| not_found(id))?;
            group.name = name.clone();
            let group = group.clone();
            for share in reg.group_shares.values_mut().filter(|s| s.group == id) {
                share.group_name = name.clone();
            }
            Ok(group)
        })
    }

    /// Add contacts to a group; those already in it stay as they are.
    pub fn add_group_members(
        &self,
        id: &str,
        members: &[String],
    ) -> Result<ContactGroup, CatalogError> {
        self.mutate_registry(|reg| {
            if let Some(did) = members.iter().find(|did| !reg.contacts.contains_key(*did)) {
                return Err(CatalogError::ContactNotFound(did.clone()));
            }
            let group = reg.groups.get_mut(id).ok_or_else(|| not_found(id))?;
            let mut all = group.members.clone();
            all.extend(members.iter().cloned());
            if all.len() > MAX_GROUP_MEMBERS {
                return Err(too_many());
            }
            group.members = all;
            Ok(group.clone())
        })
    }

    /// Take a contact out of a group. Their shares from it stay; the
    /// caller stops or detaches them.
    pub fn remove_group_member(&self, id: &str, did: &str) -> Result<ContactGroup, CatalogError> {
        self.mutate_registry(|reg| {
            let group = reg.groups.get_mut(id).ok_or_else(|| not_found(id))?;
            if !group.members.remove(did) {
                return Err(CatalogError::ContactNotFound(did.to_string()));
            }
            Ok(group.clone())
        })
    }

    /// Delete a group; returns it and its shares. The shares are kept, still
    /// named after it, when `keep_records` (the caller stops them);
    /// otherwise they are forgotten, and each member's share becomes their
    /// own.
    pub fn delete_group(
        &self,
        id: &str,
        keep_records: bool,
    ) -> Result<(ContactGroup, Vec<GroupShare>), CatalogError> {
        self.mutate_registry(|reg| {
            let group = reg.groups.remove(id).ok_or_else(|| not_found(id))?;
            let shares: Vec<GroupShare> = reg
                .group_shares
                .values()
                .filter(|s| s.group == id)
                .cloned()
                .collect();
            if !keep_records {
                reg.group_shares.retain(|_, s| s.group != id);
            }
            Ok((group, shares))
        })
    }

    /// The group with this id, if any.
    pub fn get_group(&self, id: &str) -> Option<ContactGroup> {
        self.with_registry(|reg| reg.groups.get(id).cloned())
    }

    /// Every group, by id.
    pub fn list_groups(&self) -> Vec<ContactGroup> {
        self.with_registry(|reg| reg.groups.values().cloned().collect())
    }

    /// Keep a share with a group, under an id of its own; returns it.
    pub fn record_group_share(&self, mut share: GroupShare) -> Result<GroupShare, CatalogError> {
        share.id = uuid::Uuid::new_v4().simple().to_string();
        self.mutate_registry(|reg| {
            reg.group_shares.insert(share.id.clone(), share.clone());
            Ok(share)
        })
    }

    /// Give a group share to more members: each replaces what the share
    /// held for the same person.
    pub fn add_group_share_members(
        &self,
        id: &str,
        members: Vec<GroupShareMember>,
    ) -> Result<(), CatalogError> {
        self.mutate_registry(|reg| {
            let share = reg.group_shares.get_mut(id).ok_or_else(|| not_found(id))?;
            for member in members {
                share.members.retain(|m| m.did != member.did);
                share.members.push(member);
            }
            Ok(())
        })
    }

    /// Note whether the invites of a group share reached their members, by
    /// the members' share ids.
    pub fn set_group_share_delivery(
        &self,
        id: &str,
        delivered: &[(String, bool)],
    ) -> Result<(), CatalogError> {
        self.mutate_registry(|reg| {
            let Some(share) = reg.group_shares.get_mut(id) else {
                // Deleted with its group meanwhile, and kept by no one.
                return Ok(());
            };
            for member in &mut share.members {
                if let Some((_, reached)) = delivered.iter().find(|(s, _)| *s == member.share) {
                    member.delivered = Some(*reached);
                }
            }
            Ok(())
        })
    }

    /// Take a member out of a group's shares, so the shares they were given
    /// become their own; returns those shares' ids. A group share left with
    /// no one is forgotten.
    pub fn detach_group_shares(&self, group: &str, did: &str) -> Result<Vec<String>, CatalogError> {
        self.mutate_registry(|reg| {
            let mut ids = Vec::new();
            for share in reg.group_shares.values_mut().filter(|s| s.group == group) {
                ids.extend(
                    share
                        .members
                        .iter()
                        .filter(|m| m.did == did)
                        .map(|m| m.share.clone()),
                );
                share.members.retain(|m| m.did != did);
            }
            forget_empty_group_shares(reg);
            Ok(ids)
        })
    }

    /// The group share with this id, if any.
    pub fn get_group_share(&self, id: &str) -> Option<GroupShare> {
        self.with_registry(|reg| reg.group_shares.get(id).cloned())
    }

    /// Every group share, by id.
    pub fn list_group_shares(&self) -> Vec<GroupShare> {
        self.with_registry(|reg| reg.group_shares.values().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(validate_group_name("  Family ").unwrap(), "Family");
        assert!(validate_group_name("  ").is_err());
        assert!(validate_group_name("a\tb").is_err());
        assert!(validate_group_name(&"x".repeat(MAX_GROUP_NAME_CHARS + 1)).is_err());
    }
}
