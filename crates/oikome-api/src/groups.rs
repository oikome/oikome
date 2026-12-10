// Copyright 2025 The Oikome Authors
// SPDX-License-Identifier: Apache-2.0

//! Contact groups (#38): named sets of contacts, to find them and share
//! with them at once.
//!
//! A group only helps the owner keep their contacts in order; it grants
//! nothing, and sharing stays with each person. Sharing with a group gives
//! each member at that time a share of their own, the same for each, and
//! sends each invite once, several at a time, in the background: one that
//! doesn't arrive isn't sent again, and that member isn't given the share
//! (the owner can share with them on their own later). Who joins or leaves
//! the group later doesn't change who has its shares; the owner is asked,
//! and says so here (`share`, `stop`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use oikome_catalog::group as record;
use oikome_identity::ucan::{ABILITY_QUERY, ABILITY_READ};
use oikome_identity::unix_now;
use oikome_node::IssuedToken;
use oikome_semantic::IssueUcanRequest;

use crate::{
    invites, network, now_ms, parse_did, Api, ApiError, Caller, DeleteGroup, Empty, Group,
    GroupChanged, GroupMemberState, GroupMembers, GroupRename, GroupShare, GroupShareMember,
    GroupShareRef, ListShares, NewGroup, ReachChoice, RemoveGroupMember, Share, ShareAccess,
    ShareStatus, ShareWithGroup, StoppedGroupShare, DEFAULT_SHARE_DAYS, MAX_SHARE_DAYS,
};

/// How many invites of a group share are on their way at once.
const SENT_AT_ONCE: usize = 16;

/// Invites of group shares on their way from this process, by the member's
/// share id: none while sending, then whether it arrived, until that is
/// kept with the group share.
pub(crate) type Sending = Arc<Mutex<HashMap<String, Option<bool>>>>;

fn group_of(group: record::ContactGroup) -> Group {
    Group {
        id: group.id,
        name: group.name,
        created_at_ms: group.created_at_ms,
        members: group.members.into_iter().collect(),
    }
}

fn ability(copy: bool) -> &'static str {
    if copy {
        ABILITY_READ
    } else {
        ABILITY_QUERY
    }
}

fn member(did: &str, token: &IssuedToken) -> record::GroupShareMember {
    record::GroupShareMember {
        did: did.to_string(),
        share: token.id.clone(),
        delivered: None,
    }
}

/// Where a member is, from whether the invite reached them and their share.
fn state_of(delivered: Option<bool>, share: Option<&Share>) -> GroupMemberState {
    match (delivered, share) {
        (None, _) => GroupMemberState::Sending,
        (Some(false), _) => GroupMemberState::NotDelivered,
        (Some(true), Some(share)) => match share.status {
            ShareStatus::Active if share.waiting => GroupMemberState::Waiting,
            ShareStatus::Active => GroupMemberState::Accepted,
            ShareStatus::Expired => GroupMemberState::Expired,
            ShareStatus::Revoked => GroupMemberState::Stopped,
        },
        (Some(true), None) => GroupMemberState::Stopped,
    }
}

impl Api {
    /// Contacts' DIDs, checked.
    fn member_dids(&self, dids: &[String]) -> Result<Vec<String>, ApiError> {
        let mut out = Vec::with_capacity(dids.len());
        for did in dids {
            let did = parse_did(did)?;
            if self.catalog.get_contact(&did).is_none() {
                return Err(ApiError::not_found(format!(
                    "{did} is not a contact; add it before putting it in a group"
                )));
            }
            if !out.contains(&did) {
                out.push(did);
            }
        }
        Ok(out)
    }

    /// Every group, by name.
    pub async fn list_groups(&self, caller: &Caller, _: Empty) -> Result<Vec<Group>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        let mut groups: Vec<Group> = self
            .catalog
            .list_groups()
            .into_iter()
            .map(group_of)
            .collect();
        groups.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.id.cmp(&b.id))
        });
        Ok(groups)
    }

    /// Make a group of some contacts.
    pub async fn create_group(&self, caller: &Caller, req: NewGroup) -> Result<Group, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let members = self.member_dids(&req.members.unwrap_or_default())?;
        Ok(group_of(self.catalog.create_group(&req.name, &members)?))
    }

    /// Give a group another name.
    pub async fn rename_group(&self, caller: &Caller, req: GroupRename) -> Result<Group, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        Ok(group_of(self.catalog.rename_group(&req.id, &req.name)?))
    }

    /// Add contacts to a group, and give them its active shares too when
    /// the owner said so.
    pub async fn add_group_members(
        &self,
        caller: &Caller,
        req: GroupMembers,
    ) -> Result<Group, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let before = self
            .catalog
            .get_group(&req.id)
            .ok_or_else(|| ApiError::not_found(format!("Group not found: {}", req.id)))?;
        let dids = self.member_dids(&req.members)?;
        let group = self.catalog.add_group_members(&req.id, &dids)?;
        if req.share == Some(true) {
            let joined: Vec<String> = dids
                .into_iter()
                .filter(|did| !before.members.contains(did))
                .collect();
            self.give_group_shares(&group.id, &joined).await?;
        }
        Ok(group_of(group))
    }

    /// Take a contact out of a group. The shares they have through it are
    /// stopped (and still listed with the group) when the owner said so;
    /// otherwise they become shares of their own.
    pub async fn remove_group_member(
        &self,
        caller: &Caller,
        req: RemoveGroupMember,
    ) -> Result<GroupChanged, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let group = self.catalog.remove_group_member(&req.id, &req.did)?;
        let stopped_shares = if req.stop == Some(true) {
            let theirs: BTreeSet<String> = self
                .catalog
                .list_group_shares()
                .into_iter()
                .filter(|s| s.group == req.id)
                .flat_map(|s| s.members)
                .filter(|m| m.did == req.did)
                .map(|m| m.share)
                .collect();
            self.stop_shares(&theirs)?
        } else {
            self.catalog.detach_group_shares(&req.id, &req.did)?;
            0
        };
        Ok(GroupChanged {
            group: group_of(group),
            stopped_shares,
        })
    }

    /// Delete a group. Its shares are stopped (and still listed under its
    /// name) when the owner said so; otherwise each member's becomes their
    /// own.
    pub async fn delete_group(
        &self,
        caller: &Caller,
        req: DeleteGroup,
    ) -> Result<GroupChanged, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let stop = req.stop == Some(true);
        let (group, shares) = self.catalog.delete_group(&req.id, stop)?;
        let stopped_shares = if stop {
            let ids: BTreeSet<String> = shares
                .into_iter()
                .flat_map(|s| s.members)
                .map(|m| m.share)
                .collect();
            self.stop_shares(&ids)?
        } else {
            0
        };
        Ok(GroupChanged {
            group: group_of(group),
            stopped_shares,
        })
    }

    /// Share a whole Space with each member of a group: a share of their
    /// own each, the same for all. The invites go out in the background;
    /// the share comes back at once, its members being sent theirs.
    pub async fn share_with_group(
        &self,
        caller: &Caller,
        req: ShareWithGroup,
    ) -> Result<GroupShare, ApiError> {
        caller.require_owner()?;
        let days = req.expires_in_days.unwrap_or(DEFAULT_SHARE_DAYS);
        if !(1..=MAX_SHARE_DAYS).contains(&days) {
            return Err(ApiError::invalid(format!(
                "a share lasts 1 to {MAX_SHARE_DAYS} days"
            )));
        }
        self.refresh()?;
        let group = self
            .catalog
            .get_group(&req.group)
            .ok_or_else(|| ApiError::not_found(format!("Group not found: {}", req.group)))?;
        if group.members.is_empty() {
            return Err(ApiError::invalid(format!(
                "{} has no one in it yet",
                group.name
            )));
        }
        let copy = req.allow_copy.unwrap_or(false);
        self.check_shareable(&req.space, copy)?;
        let members: Vec<String> = group.members.iter().cloned().collect();
        let issued = self.issue_shares(&req.space, &members, copy, u64::from(days) * 86_400)?;
        // On their way from here on, so a listing meanwhile doesn't take
        // them for invites a stopped process left behind.
        self.mark_sending(&issued);
        let expires_at = issued
            .iter()
            .map(|(_, token)| token.expires_at)
            .max()
            .unwrap_or_default();
        let made = match self.catalog.record_group_share(record::GroupShare {
            id: String::new(),
            group: group.id.clone(),
            group_name: group.name.clone(),
            space: req.space.clone(),
            copy,
            expires_at,
            created_at_ms: now_ms(),
            members: issued
                .iter()
                .map(|(did, token)| member(did, token))
                .collect(),
        }) {
            Ok(made) => made,
            Err(e) => {
                self.unsend(None, &issued);
                return Err(e.into());
            }
        };
        let keys: Vec<String> = issued
            .iter()
            .map(|(_, token)| network::share_key(&token.id))
            .collect();
        if let Err(e) = self.reach_for(req.reach, &keys).await {
            self.unsend(Some(&made.id), &issued);
            return Err(e);
        }
        self.send_group_invites(&made.id, issued);
        self.group_shares(Some(&made.id), None)
            .await?
            .pop()
            .ok_or_else(|| ApiError::not_found(format!("Group share not found: {}", made.id)))
    }

    /// Shares with groups, newest first, optionally of one Space.
    pub async fn list_group_shares(
        &self,
        caller: &Caller,
        req: ListShares,
    ) -> Result<Vec<GroupShare>, ApiError> {
        caller.require_read()?;
        self.refresh()?;
        self.group_shares(None, req.space.as_deref()).await
    }

    /// Stop a share with a group: every member's share of it.
    pub async fn stop_group_share(
        &self,
        caller: &Caller,
        req: GroupShareRef,
    ) -> Result<StoppedGroupShare, ApiError> {
        caller.require_owner()?;
        self.refresh()?;
        let share = self
            .catalog
            .get_group_share(&req.id)
            .ok_or_else(|| ApiError::not_found(format!("Group share not found: {}", req.id)))?;
        let ids: BTreeSet<String> = share.members.into_iter().map(|m| m.share).collect();
        Ok(StoppedGroupShare {
            id: req.id,
            stopped_shares: self.stop_shares(&ids)?,
        })
    }

    /// Give members who just joined a group its active shares: each the
    /// same access, ending when it ends for the rest, sent once. Someone who
    /// still has one keeps it as it is.
    async fn give_group_shares(&self, group: &str, joined: &[String]) -> Result<(), ApiError> {
        if joined.is_empty() {
            return Ok(());
        }
        let settings = self.settings()?;
        let now = unix_now();
        for view in self.group_shares(None, None).await? {
            if view.group != group || view.status != ShareStatus::Active {
                continue;
            }
            let holding = |did: &String| {
                view.members.iter().any(|m| {
                    &m.did == did
                        && matches!(
                            m.state,
                            GroupMemberState::Sending
                                | GroupMemberState::Waiting
                                | GroupMemberState::Accepted
                        )
                })
            };
            let fresh: Vec<String> = joined.iter().filter(|did| !holding(did)).cloned().collect();
            // A minute at least, so the share doesn't end on its way.
            if fresh.is_empty() || view.expires_at <= now + 60 {
                continue;
            }
            let copy = view.access == ShareAccess::Copy;
            let issued = match self.issue_shares(&view.space, &fresh, copy, view.expires_at - now) {
                Ok(issued) => issued,
                Err(error) => {
                    tracing::warn!(%error, space = %view.space, "a group's share could not be given to who joined it");
                    continue;
                }
            };
            self.mark_sending(&issued);
            if let Err(e) = self.catalog.add_group_share_members(
                &view.id,
                issued
                    .iter()
                    .map(|(did, token)| member(did, token))
                    .collect(),
            ) {
                self.unsend(None, &issued);
                return Err(e.into());
            }
            // Reached from outside as the others' shares are.
            let open = view
                .members
                .iter()
                .any(|m| network::allowed(&settings, &network::share_key(&m.share)));
            if open {
                let keys: Vec<String> = issued
                    .iter()
                    .map(|(_, token)| network::share_key(&token.id))
                    .collect();
                let choice = ReachChoice {
                    allow: true,
                    remember: None,
                };
                if let Err(e) = self.reach_for(Some(choice), &keys).await {
                    self.unsend(Some(&view.id), &issued);
                    return Err(e);
                }
            }
            self.send_group_invites(&view.id, issued);
        }
        Ok(())
    }

    /// Grant each of `dids` the whole Space and issue each a token of its
    /// own; all or none.
    fn issue_shares(
        &self,
        space: &str,
        dids: &[String],
        copy: bool,
        lifetime_secs: u64,
    ) -> Result<Vec<(String, IssuedToken)>, ApiError> {
        let session = self.session(None);
        let had: BTreeSet<&String> = dids
            .iter()
            .filter(|did| self.catalog.has_space_grant(did, space))
            .collect();
        session.grant_space(space, dids)?;
        let mut issued = Vec::with_capacity(dids.len());
        for did in dids {
            let request = IssueUcanRequest {
                spaces: vec![space.to_string()],
                audience: did.clone(),
                ability: ability(copy).to_string(),
                lifetime_secs,
            };
            match session.issue_token(&request) {
                Ok(token) => issued.push((did.clone(), token)),
                Err(e) => {
                    for (_, token) in &issued {
                        let _ = session.revoke_token(&token.id);
                    }
                    let fresh: Vec<String> = dids
                        .iter()
                        .filter(|did| !had.contains(did))
                        .cloned()
                        .collect();
                    let _ = session.revoke_space(space, &fresh);
                    return Err(e.into());
                }
            }
        }
        Ok(issued)
    }

    /// Stop the active ones of these shares: their tokens revoked, and a
    /// contact's grant on a Space removed when no other active share of it
    /// is left them. Returns how many were stopped.
    pub(crate) fn stop_shares(&self, ids: &BTreeSet<String>) -> Result<u32, ApiError> {
        if ids.is_empty() {
            return Ok(0);
        }
        let shares = self.shares()?;
        let session = self.session(None);
        let mut stopped = 0;
        let mut touched = BTreeSet::new();
        for share in shares
            .iter()
            .filter(|s| ids.contains(&s.id) && s.status == ShareStatus::Active)
        {
            session.revoke_token(&share.id)?;
            stopped += 1;
            touched.insert((share.did.clone(), share.space.clone()));
        }
        for (did, space) in touched {
            let others = shares.iter().any(|s| {
                !ids.contains(&s.id)
                    && s.did == did
                    && s.space == space
                    && s.status == ShareStatus::Active
            });
            if !others && self.catalog.has_space_grant(&did, &space) {
                session.revoke_space(&space, std::slice::from_ref(&did))?;
            }
        }
        if stopped > 0 {
            self.update_reach();
        }
        Ok(stopped)
    }

    /// Count these invites as on their way.
    fn mark_sending(&self, issued: &[(String, IssuedToken)]) {
        if let Ok(mut sending) = self.group_sends.lock() {
            for (_, token) in issued {
                sending.insert(token.id.clone(), None);
            }
        }
    }

    /// Invites that won't be sent after all: their shares are taken back
    /// and, when the group share was kept, kept as not arrived.
    fn unsend(&self, group_share: Option<&str>, issued: &[(String, IssuedToken)]) {
        let sent: Vec<(String, bool)> = issued
            .iter()
            .map(|(_, token)| (token.id.clone(), false))
            .collect();
        match group_share {
            Some(id) => self.finish_group_send(id, &sent),
            None => {
                let ids: BTreeSet<String> = sent.iter().map(|(id, _)| id.clone()).collect();
                if let Err(error) = self.stop_shares(&ids) {
                    tracing::warn!(%error, "shares that won't be sent could not be taken back");
                }
                if let Ok(mut sending) = self.group_sends.lock() {
                    for id in &ids {
                        sending.remove(id);
                    }
                }
            }
        }
    }

    /// Send the invites of a group share, several at a time, each once, in
    /// the background. One that doesn't arrive: that member isn't given
    /// the share. The caller has counted them as on their way.
    fn send_group_invites(&self, group_share: &str, issued: Vec<(String, IssuedToken)>) {
        let api = self.clone();
        let id = group_share.to_string();
        tokio::spawn(async move {
            let name = api.settings().map(|s| s.name).unwrap_or_default();
            let sent: Vec<(String, bool)> = futures::stream::iter(issued)
                .map(|(did, token)| {
                    let (api, name) = (api.clone(), name.clone());
                    async move {
                        let invite = invites::invite_code(
                            &token.token,
                            api.flight_url.as_deref(),
                            &name,
                            None,
                            api.address_record(),
                        );
                        let reached = api.deliver_invite(&did, &token.token, &invite).await
                            == invites::Delivery::Delivered;
                        if let Ok(mut sending) = api.group_sends.lock() {
                            sending.insert(token.id.clone(), Some(reached));
                        }
                        (token.id, reached)
                    }
                })
                .buffer_unordered(SENT_AT_ONCE)
                .collect()
                .await;
            api.finish_group_send(&id, &sent);
        });
    }

    /// Keep how the invites of a group share went; those that didn't
    /// arrive have their share taken back, so no one holds one they don't
    /// know of.
    fn finish_group_send(&self, group_share: &str, sent: &[(String, bool)]) {
        let missed: BTreeSet<String> = sent
            .iter()
            .filter(|(_, reached)| !reached)
            .map(|(id, _)| id.clone())
            .collect();
        if let Err(error) = self.stop_shares(&missed) {
            tracing::warn!(%error, "invites that didn't arrive could not be taken back");
        }
        if let Err(error) = self.catalog.set_group_share_delivery(group_share, sent) {
            tracing::warn!(%error, "could not keep how a group's invites went");
        }
        if let Ok(mut sending) = self.group_sends.lock() {
            for (id, _) in sent {
                sending.remove(id);
            }
        }
    }

    /// Group shares as listed, newest first: one, or all (of one Space).
    /// Invites left on their way by a process that stopped are taken as
    /// not arrived.
    async fn group_shares(
        &self,
        only: Option<&str>,
        space: Option<&str>,
    ) -> Result<Vec<GroupShare>, ApiError> {
        let on_way = self
            .group_sends
            .lock()
            .map(|sending| sending.clone())
            .unwrap_or_default();
        let mut stale: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
        for share in self.catalog.list_group_shares() {
            for m in share.members.iter().filter(|m| m.delivered.is_none()) {
                if !on_way.contains_key(&m.share) {
                    stale
                        .entry(share.id.clone())
                        .or_default()
                        .push((m.share.clone(), false));
                }
            }
        }
        for (id, sent) in &stale {
            self.finish_group_send(id, sent);
        }
        let shares: HashMap<String, Share> = self
            .listed_shares()
            .await?
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        let names: HashMap<String, String> = self
            .catalog
            .list_contacts()
            .into_iter()
            .map(|c| (c.did, c.name))
            .collect();
        let now = unix_now();
        let mut out: Vec<(u64, GroupShare)> = self
            .catalog
            .list_group_shares()
            .into_iter()
            .filter(|s| only.is_none_or(|id| s.id == id))
            .filter(|s| space.is_none_or(|space| s.space == space))
            .map(|s| {
                let mut members: Vec<GroupShareMember> = s
                    .members
                    .iter()
                    .map(|m| {
                        // Sent by now, but not yet kept: as it went.
                        let delivered = m
                            .delivered
                            .or_else(|| on_way.get(&m.share).copied().flatten());
                        GroupShareMember {
                            did: m.did.clone(),
                            name: names.get(&m.did).cloned(),
                            share: m.share.clone(),
                            state: state_of(delivered, shares.get(&m.share)),
                        }
                    })
                    .collect();
                members.sort_by(|a, b| {
                    let key =
                        |m: &GroupShareMember| m.name.clone().unwrap_or_default().to_lowercase();
                    key(a).cmp(&key(b)).then(a.did.cmp(&b.did))
                });
                let live = members.iter().any(|m| {
                    matches!(
                        m.state,
                        GroupMemberState::Sending
                            | GroupMemberState::Waiting
                            | GroupMemberState::Accepted
                    )
                });
                let status = if s.expires_at <= now {
                    ShareStatus::Expired
                } else if live {
                    ShareStatus::Active
                } else {
                    ShareStatus::Revoked
                };
                let view = GroupShare {
                    id: s.id,
                    space: s.space,
                    group: s.group,
                    group_name: s.group_name,
                    access: if s.copy {
                        ShareAccess::Copy
                    } else {
                        ShareAccess::Query
                    },
                    issued_at_ms: s.created_at_ms,
                    expires_at: s.expires_at,
                    status,
                    members,
                };
                (s.created_at_ms, view)
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
        Ok(out.into_iter().map(|(_, view)| view).collect())
    }
}
