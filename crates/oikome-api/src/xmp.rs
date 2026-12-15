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

//! Lightroom's keywords for camera RAW files. A RAW file has no embedded
//! XMP that Lightroom reads: the keywords live beside it in
//! `<basename>.xmp`, with `dc:subject` and `lr:hierarchicalSubject` making
//! up Lightroom's keyword list.

use std::collections::BTreeMap;
use std::path::Path;

use roxmltree::{Document, Node};

const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const LR_NS: &str = "http://ns.adobe.com/lightroom/1.0/";
const DIGIKAM_NS: &str = "http://www.digikam.org/ns/1.0/";
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// Camera RAW extensions: Lightroom reads their keywords from an XMP
/// sidecar. DNG and ordinary images keep XMP inside the image itself.
const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "ari", "arw", "bay", "cr2", "cr3", "crw", "dcr", "erf", "fff", "iiq", "k25", "kdc",
    "mef", "mos", "mrw", "nef", "nrw", "orf", "ori", "pef", "raf", "raw", "rw2", "rwl", "sr2",
    "srf", "srw", "x3f",
];

/// Whether Lightroom uses a sidecar for this file: a camera RAW, not DNG.
pub(crate) fn is_raw(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| RAW_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// The sidecar's path in the collection: Lightroom names it after the
/// RAW file's stem, without the RAW extension.
pub(crate) fn sidecar_path(path: &str) -> Option<String> {
    let (folder, name) = path
        .rsplit_once('/')
        .map_or(("", path), |(folder, name)| (folder, name));
    let stem = Path::new(name).file_stem()?.to_str()?;
    if stem.is_empty() {
        return None;
    }
    Some(if folder.is_empty() {
        format!("{stem}.xmp")
    } else {
        format!("{folder}/{stem}.xmp")
    })
}

/// Formats where another app keeps its keywords inside the file itself.
pub(crate) fn has_embedded(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "jpe" | "png" | "cr2" | "tif" | "tiff" | "dng" | "psd"
            )
        })
}

/// Tags in a Markdown note's front matter. The note is the source: these
/// are read, not written back.
pub(crate) fn note_tags(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return Vec::new();
    };
    let Some(end) = rest.find("\n---") else {
        return Vec::new();
    };
    let mut tags = Vec::new();
    let mut lines = rest[..end].lines().peekable();
    while let Some(line) = lines.next() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("tags") {
            continue;
        }
        let value = value.trim();
        if value.is_empty() {
            while let Some(next) = lines.peek().map(|line| line.trim()) {
                let Some(name) = next.strip_prefix("- ").or_else(|| next.strip_prefix("-")) else {
                    break;
                };
                lines.next();
                push_note_tag(&mut tags, name);
            }
        } else if value.starts_with('[') && value.ends_with(']') {
            for part in value[1..value.len() - 1].split(',') {
                push_note_tag(&mut tags, part);
            }
        } else {
            for part in value.split(',') {
                push_note_tag(&mut tags, part);
            }
        }
    }
    tags
}

fn push_note_tag(tags: &mut Vec<String>, raw: &str) {
    let tag = raw
        .trim()
        .trim_matches(['"', '\''])
        .trim_start_matches('#')
        .trim();
    if !tag.is_empty()
        && tag.chars().count() <= 64
        && !tag.chars().any(char::is_control)
        && !tags
            .iter()
            .any(|old| old.to_lowercase() == tag.to_lowercase())
    {
        tags.push(tag.to_string());
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// XMP keywords embedded in an image file (not in a sidecar). Parsing only;
/// the image itself is never changed.
pub(crate) fn embedded_keywords(bytes: &[u8]) -> Option<Vec<String>> {
    let (start, close) = if let Some(start) = find(bytes, b"<x:xmpmeta") {
        (start, b"</x:xmpmeta>".as_slice())
    } else {
        (find(bytes, b"<rdf:RDF")?, b"</rdf:RDF>".as_slice())
    };
    let end = find(&bytes[start..], close)? + start + close.len();
    let xml = std::str::from_utf8(&bytes[start..end]).ok()?;
    keywords(xml)
}

/// The tags an XMP sidecar tells Lightroom about. `None` when the XML cannot
/// be read. Hierarchical paths are kept by their leaf, as Oikome has no
/// hierarchy.
pub(crate) fn keywords(xml: &str) -> Option<Vec<String>> {
    let document = Document::parse(xml).ok()?;
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for node in document.descendants() {
        let Some(namespace) = node.tag_name().namespace() else {
            continue;
        };
        let name = node.tag_name().name();
        let hierarchical = match (namespace, name) {
            (DC_NS, "subject") => false,
            (LR_NS, "hierarchicalSubject") => true,
            (DIGIKAM_NS, "TagsList") => true,
            _ => continue,
        };
        for element in node.descendants() {
            if element.tag_name().namespace() != Some(RDF_NS) || element.tag_name().name() != "li" {
                continue;
            }
            let value = element.text().unwrap_or_default().trim();
            let value = if hierarchical {
                value.rsplit(['|', '/']).next().unwrap_or(value)
            } else {
                value
            };
            let value = value.trim();
            if !value.is_empty() {
                found
                    .entry(value.to_lowercase())
                    .or_insert_with(|| value.to_string());
            }
        }
    }
    Some(found.into_values().collect())
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

fn bag(prefix: &str, namespace: &str, local: &str, tags: &[String]) -> String {
    let items: String = tags
        .iter()
        .map(|tag| format!("      <rdf:li>{}</rdf:li>\n", escape(tag)))
        .collect();
    format!(
        "<{prefix}:{local} xmlns:{prefix}=\"{namespace}\" xmlns:rdf=\"{RDF_NS}\">\n    <rdf:Bag>\n{items}    </rdf:Bag>\n  </{prefix}:{local}>"
    )
}

fn has_field(document: &Document, namespace: &str, local: &str) -> bool {
    document.descendants().any(|node| {
        node.tag_name().namespace() == Some(namespace) && node.tag_name().name() == local
    })
}

fn replace_field(
    xml: &str,
    namespace: &str,
    local: &str,
    prefix: &str,
    tags: &[String],
) -> Option<String> {
    let document = Document::parse(xml).ok()?;
    let node = document.descendants().find(|node| {
        node.tag_name().namespace() == Some(namespace) && node.tag_name().name() == local
    })?;
    let range = node.range();
    let mut out = String::with_capacity(xml.len() + 256);
    out.push_str(&xml[..range.start]);
    out.push_str(&bag(prefix, namespace, local, tags));
    out.push_str(&xml[range.end..]);
    Some(out)
}

fn make_new(tags: &[String]) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
          <rdf:RDF xmlns:rdf=\"{RDF_NS}\">\n\
           <rdf:Description rdf:about=\"\" xmlns:dc=\"{DC_NS}\" xmlns:lr=\"{LR_NS}\" xmlns:digiKam=\"{DIGIKAM_NS}\">\n\
            {}\n            {}\n            {}\n\
           </rdf:Description>\n\
          </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"w\"?>\n",
        bag("dc", DC_NS, "subject", tags),
        bag("lr", LR_NS, "hierarchicalSubject", tags),
        bag("digiKam", DIGIKAM_NS, "TagsList", tags),
    )
}

/// An XMP sidecar with these tags written into all three keyword fields;
/// parts of `existing` that are not keyword fields are kept as they were.
pub(crate) fn with_keywords(existing: Option<&str>, tags: &[String]) -> Option<String> {
    let Some(existing) = existing else {
        return Some(make_new(tags));
    };
    let mut xml = existing.to_string();
    for (namespace, local, prefix) in [
        (DC_NS, "subject", "dc"),
        (LR_NS, "hierarchicalSubject", "lr"),
        (DIGIKAM_NS, "TagsList", "digiKam"),
    ] {
        if has_field(&Document::parse(&xml).ok()?, namespace, local) {
            xml = replace_field(&xml, namespace, local, prefix, tags)?;
        }
    }
    let document = Document::parse(&xml).ok()?;
    let missing: Vec<(String, String, String)> = [
        (DC_NS, "subject", "dc"),
        (LR_NS, "hierarchicalSubject", "lr"),
        (DIGIKAM_NS, "TagsList", "digiKam"),
    ]
    .into_iter()
    .filter(|(namespace, local, _)| !has_field(&document, namespace, local))
    .map(|(namespace, local, prefix)| {
        (namespace.to_string(), local.to_string(), prefix.to_string())
    })
    .collect();
    if missing.is_empty() {
        return Some(xml);
    }
    let rdf = find_rdf(&document)?;
    let range = rdf.range();
    let open = range.start + xml[range.clone()].rfind("</")?;
    let mut block = String::from("\n<rdf:Description rdf:about=\"\"");
    for (namespace, _, prefix) in &missing {
        block.push_str(&format!(" xmlns:{prefix}=\"{namespace}\""));
    }
    block.push_str(&format!(" xmlns:rdf=\"{RDF_NS}\">\n"));
    for (namespace, local, prefix) in &missing {
        block.push_str(&format!("  {}\n", bag(prefix, namespace, local, tags)));
    }
    block.push_str("</rdf:Description>\n");
    xml.replace_range(open..open, &block);
    Some(xml)
}

fn find_rdf<'a, 'input>(document: &'a Document<'input>) -> Option<Node<'a, 'input>> {
    document
        .descendants()
        .find(|node| node.tag_name().namespace() == Some(RDF_NS) && node.tag_name().name() == "RDF")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sidecar_keeps_lightrooms_other_fields() {
        let original = "<?xml version=\"1.0\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n  <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\">\n   <dc:subject><rdf:Bag><rdf:li>travel</rdf:li></rdf:Bag></dc:subject>\n   <crs:Exposure2012>+1.10</crs:Exposure2012>\n  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n";
        let changed = with_keywords(Some(original), &["travel".into(), "to read".into()]).unwrap();
        assert!(changed.contains("<crs:Exposure2012>+1.10</crs:Exposure2012>"));
        let mut tags = keywords(&changed).unwrap();
        tags.sort();
        assert_eq!(tags, vec!["to read", "travel"]);
        let again = with_keywords(Some(&changed), &[]).unwrap();
        assert!(keywords(&again).unwrap().is_empty());
        assert!(again.contains("<crs:Exposure2012>+1.10</crs:Exposure2012>"));
    }

    #[test]
    fn sidecars_use_the_raw_stem_and_hierarchical_tags_keep_their_leaf() {
        assert!(is_raw("Shoot/Day 1/IMG_0001.CR3"));
        assert!(!is_raw("Shoot/IMG_0001.dng"));
        assert!(!is_raw("Shoot/IMG_0001.jpg"));
        assert_eq!(
            sidecar_path("Shoot/Day 1/IMG_0001.CR3").unwrap(),
            "Shoot/Day 1/IMG_0001.xmp"
        );
        let xml = "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\"><lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Xinjiang</rdf:li></rdf:Bag></lr:hierarchicalSubject></rdf:Description></rdf:RDF>";
        assert_eq!(keywords(xml).unwrap(), vec!["Xinjiang"]);
    }
    #[test]
    fn note_front_matter_tags_are_read_from_the_note() {
        let text = "---\ntitle: Plan\ntags: [Work, Reading]\n---\n# Plan\n";
        let mut tags = note_tags(text);
        tags.sort();
        assert_eq!(tags, vec!["Reading", "Work"]);
        let text = "---\ntags:\n  - travel\n  - \"#photo\"\n---\nBody";
        let mut tags = note_tags(text);
        tags.sort();
        assert_eq!(tags, vec!["photo", "travel"]);
        assert!(note_tags("No front matter\ntags: no").is_empty());
    }
}
