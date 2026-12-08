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

//! The examples a new data center starts with: a travel creator's year of
//! filming Xinjiang, as a short guide (`getting-started`), their brand deals
//! as a spreadsheet, a PDF, a logo and linked notes (`brand-deals`), a year
//! of TikTok numbers (`tiktok-analytics`) and a photo library
//! (`photo-library`).
//!
//! They are the files under `assets/examples`, built into the program, in
//! English only. Each folder is written once, as it is, into the
//! `Examples` folder where the owner keeps their data, and viewed in place
//! as the collection of its name. What was made of them is there too, as
//! the node keeps it: the analysis tables and their charts
//! (`analysis/<collection>.json`), and Home with two of the charts
//! (`home.json`).

include!(concat!(env!("OUT_DIR"), "/examples.rs"));

/// The collections, in the order they are added: the guide last, so that
/// it is the newest and comes first in Collections.
pub(crate) const COLLECTIONS: [&str; 4] = [
    "brand-deals",
    "tiktok-analytics",
    "photo-library",
    "getting-started",
];

/// A file of the examples, by its path under `assets/examples`.
pub(crate) fn file(path: &str) -> Option<&'static [u8]> {
    FILES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, bytes)| *bytes)
}

/// A collection's files: each one's path in its folder, and its bytes.
pub(crate) fn files_of(
    collection: &str,
) -> impl Iterator<Item = (&'static str, &'static [u8])> + '_ {
    FILES.iter().filter_map(move |(path, bytes)| {
        let inside = path.strip_prefix(collection)?.strip_prefix('/')?;
        Some((inside, *bytes))
    })
}
