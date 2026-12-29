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

//! Collections, folders and files pinned to Home. Each pin is a card of its
//! own, kept with the others in `node.json`; the apps read what it shows
//! through the reads they already have, so a pin grants nothing. A card
//! whose collection, folder or file is gone keeps its place, and shows it
//! again when it is back.

use oikome_node::inplace;

use crate::{
    home_full, new_card_id, Api, ApiError, Caller, ContentView, Empty, FileKind, FileRef, HomeCard,
    HomePin, ListFiles, NodeInfo, NodeSettings, PinKind, PinRef, MAX_HOME_CARDS,
};

/// Columns a pinned card spans at first: a picture or a list of things is
/// narrow, text to read or rows to scan is wider.
const NARROW: u8 = 4;
const WIDE: u8 = 6;

/// Whether Home has a card pinned from `space`, or from a folder or file in it.
pub(crate) fn home_pins_of(settings: &NodeSettings, space: &str) -> bool {
    settings
        .home_cards
        .as_deref()
        .unwrap_or_default()
        .iter()
        .any(|card| card.pin.as_ref().is_some_and(|pin| pin.space == space))
}

/// The path of a folder or file in a collection, as pins keep it: without
/// leading or trailing slashes, `None` for the collection itself.
fn path_of(req: &PinRef) -> Result<Option<String>, ApiError> {
    let Some(path) = req.path.as_deref().map(|p| p.trim_matches('/')) else {
        return Ok(None);
    };
    if path.is_empty() {
        return Ok(None);
    }
    if !inplace::is_path_within(path) {
        return Err(ApiError::invalid(format!(
            "{path} is not a folder or file in it"
        )));
    }
    Ok(Some(path.to_string()))
}

fn same(pin: &HomePin, space: &str, path: Option<&str>) -> bool {
    pin.space == space && pin.path.as_deref() == path
}

impl Api {
    /// What pinning `req` puts on Home, and how wide: the collection, or a
    /// folder or file the collection has now.
    async fn pin_of(&self, caller: &Caller, req: &PinRef) -> Result<(HomePin, u8), ApiError> {
        self.catalog.get_space(&req.space)?;
        let Some(path) = path_of(req)? else {
            let pin = HomePin {
                space: req.space.clone(),
                path: None,
                kind: PinKind::Collection,
                name: req.space.clone(),
            };
            return Ok((pin, NARROW));
        };
        let name = path.rsplit('/').next().unwrap_or(&path).to_string();
        let file = self
            .read_file(
                caller,
                FileRef {
                    space: req.space.clone(),
                    path: path.clone(),
                },
            )
            .await;
        if let Ok(file) = file {
            let wide = matches!(
                file.kind,
                FileKind::Note | FileKind::Table | FileKind::Dataset
            ) || file.content.views.iter().any(|view| {
                matches!(
                    view,
                    ContentView::Read | ContentView::Source | ContentView::Table | ContentView::Pdf
                )
            });
            let pin = HomePin {
                space: req.space.clone(),
                path: Some(path),
                kind: PinKind::File,
                name,
            };
            return Ok((pin, if wide { WIDE } else { NARROW }));
        }
        let listing = self
            .list_files(
                caller,
                ListFiles {
                    space: req.space.clone(),
                    folder: Some(path.clone()),
                    offset: None,
                    limit: Some(1),
                    deep: None,
                    kind: None,
                    sort: None,
                    descending: None,
                    tags: None,
                    favorite: None,
                    taken_on: None,
                },
            )
            .await?;
        if listing.total == 0 && listing.folders.is_empty() {
            return Err(ApiError::not_found(format!(
                "{} has no folder or file {path}",
                req.space
            )));
        }
        let pin = HomePin {
            space: req.space.clone(),
            path: Some(path),
            kind: PinKind::Folder,
            name,
        };
        Ok((pin, NARROW))
    }

    /// Pin a collection, or a folder or file in it, to Home: a card of its
    /// own, last on Home. Pinned already, Home stays as it is.
    pub async fn pin_to_home(&self, caller: &Caller, req: PinRef) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let (pin, width) = self.pin_of(caller, &req).await?;
        let outcome = self.update_settings(|settings| {
            let cards = settings.home_cards.get_or_insert_with(Vec::new);
            let pinned = cards.iter().any(|card| {
                card.pin
                    .as_ref()
                    .is_some_and(|old| same(old, &pin.space, pin.path.as_deref()))
            });
            if pinned {
                return Ok(());
            }
            if cards.len() >= MAX_HOME_CARDS {
                return Err(home_full());
            }
            let id = new_card_id(cards, "pin")?;
            cards.push(HomeCard {
                id,
                width: Some(width),
                chart: None,
                pin: Some(pin),
            });
            Ok(())
        })?;
        outcome?;
        self.node_info(caller, Empty {}).await
    }

    /// Take a pinned collection, folder or file off Home, whether or not it
    /// is still there.
    pub async fn unpin_from_home(
        &self,
        caller: &Caller,
        req: PinRef,
    ) -> Result<NodeInfo, ApiError> {
        caller.require_owner()?;
        let path = path_of(&req)?;
        self.update_settings(|settings| {
            if let Some(cards) = &mut settings.home_cards {
                cards.retain(|card| {
                    !card
                        .pin
                        .as_ref()
                        .is_some_and(|pin| same(pin, &req.space, path.as_deref()))
                });
            }
        })?;
        self.node_info(caller, Empty {}).await
    }
}
