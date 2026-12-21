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

//! A skill's files in the Agent Skills format (<https://agentskills.io>):
//! its `SKILL.md` front matter, the digests the MCP Skills extension and the
//! peer protocol carry, folders walked and ZIPs unpacked within the
//! extension's limits (512 files, 16 MiB a skill).

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use oikome_node::knowledge::skills::{name_problem, problem};
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use yaml_rust2::{Yaml, YamlLoader};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::ApiError;

pub(crate) const SKILL_FILE: &str = "SKILL.md";
/// Files a skill may have, `SKILL.md` included.
pub(crate) const MAX_FILES: usize = 512;
/// Bytes a skill's files may have in all.
pub(crate) const MAX_BYTES: u64 = 16 << 20;
/// Largest `SKILL.md` read.
pub(crate) const MAX_SKILL_MD: u64 = 256 << 10;
/// Largest ZIP read, from this computer or a download address.
pub(crate) const MAX_ARCHIVE: usize = 64 << 20;
/// Entries a ZIP may have, the skill's and anything around it.
const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 16;
const MAX_PATH: usize = 1024;
/// A skill's folder has no `SKILL.md`.
pub(crate) const NO_SKILL_FILE: &str = "no_skill_file";

/// Files with their bytes, by path within the skill, `SKILL.md` first.
pub(crate) type Files = Vec<(String, Vec<u8>)>;

/// What a skill's `SKILL.md` says of it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    /// Its name; empty when `SKILL.md` gives none.
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    /// The front matter as written.
    pub frontmatter: Option<Map<String, Value>>,
    pub problem: Option<&'static str>,
}

/// The facts of a skill whose `SKILL.md` is `skill_md` (none when it has
/// none), in a folder called `folder` (`None`: its name alone is checked).
pub(crate) fn facts(skill_md: Option<&[u8]>, folder: Option<&str>) -> Facts {
    let Some(bytes) = skill_md else {
        return Facts {
            problem: Some(NO_SKILL_FILE),
            ..Facts::default()
        };
    };
    if bytes.len() as u64 > MAX_SKILL_MD {
        return Facts {
            problem: Some(problem::TOO_LARGE),
            ..Facts::default()
        };
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Facts {
            problem: Some(problem::UNREADABLE),
            ..Facts::default()
        };
    };
    let Some(frontmatter) = frontmatter(text) else {
        return Facts {
            problem: Some(problem::NO_FRONT_MATTER),
            ..Facts::default()
        };
    };
    let text_of = |key: &str| {
        frontmatter
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let name = text_of("name").unwrap_or_default();
    let description = text_of("description").unwrap_or_default();
    let chars = description.chars().count();
    let problem = name_problem(&name, folder)
        .or((chars == 0 || chars > 1024).then_some(problem::BAD_DESCRIPTION));
    Facts {
        license: text_of("license"),
        name,
        description,
        frontmatter: Some(frontmatter),
        problem,
    }
}

/// The YAML front matter of `text` (between a first line `---` and the next
/// `---`) as JSON, when it is a mapping.
pub(crate) fn frontmatter(text: &str) -> Option<Map<String, Value>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut yaml = String::new();
    for line in lines {
        if line.trim_end() == "---" {
            let parsed = YamlLoader::load_from_str(&yaml)
                .ok()
                .and_then(|docs| docs.into_iter().next());
            return match parsed.map(json_of) {
                Some(Value::Object(map)) => Some(map),
                Some(_) => None,
                None => simple_fields(&yaml),
            };
        }
        yaml.push_str(line);
    }
    None
}

/// The top-level `key: value` lines of front matter that isn't valid
/// YAML, such as a description with `: ` in it left unquoted, as skills
/// are often written.
fn simple_fields(yaml: &str) -> Option<Map<String, Value>> {
    let mut map = Map::new();
    for line in yaml.lines() {
        if line.starts_with([' ', '\t', '#']) {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            continue;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        map.insert(key.to_string(), Value::String(value.to_string()));
    }
    (!map.is_empty()).then_some(map)
}

fn json_of(yaml: Yaml) -> Value {
    match yaml {
        Yaml::String(s) => Value::String(s),
        Yaml::Integer(i) => Value::Number(i.into()),
        Yaml::Real(s) => s
            .parse::<f64>()
            .ok()
            .and_then(Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::String(s)),
        Yaml::Boolean(b) => Value::Bool(b),
        Yaml::Array(items) => Value::Array(items.into_iter().map(json_of).collect()),
        Yaml::Hash(hash) => Value::Object(
            hash.into_iter()
                .map(|(key, value)| {
                    let key = match key {
                        Yaml::String(s) | Yaml::Real(s) => s,
                        Yaml::Integer(i) => i.to_string(),
                        Yaml::Boolean(b) => b.to_string(),
                        _ => String::new(),
                    };
                    (key, json_of(value))
                })
                .collect(),
        ),
        Yaml::Null | Yaml::Alias(_) | Yaml::BadValue => Value::Null,
    }
}

/// The lowercase hex SHA-256 of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The digest of a whole skill: `sha256:` and the SHA-256 of one line per
/// file, sorted by path, `sha256:<hex> <size> <path>\n`.
pub(crate) fn whole_digest<'a>(files: impl IntoIterator<Item = (&'a str, u64, &'a str)>) -> String {
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by(|a, b| a.0.cmp(b.0));
    let mut lines = String::new();
    for (path, size, hex) in files {
        lines.push_str(&format!("sha256:{hex} {size} {path}\n"));
    }
    format!("sha256:{}", sha256_hex(lines.as_bytes()))
}

/// The whole-skill digest of `files`.
pub(crate) fn digest_of(files: &Files) -> String {
    let hashed: Vec<(String, u64, String)> = files
        .iter()
        .map(|(path, bytes)| (path.clone(), bytes.len() as u64, sha256_hex(bytes)))
        .collect();
    whole_digest(hashed.iter().map(|(p, s, h)| (p.as_str(), *s, h.as_str())))
}

/// Whether `path` is a program: under `scripts/`, or by its extension.
pub(crate) fn is_script(path: &str) -> bool {
    const PROGRAMS: [&str; 26] = [
        "sh",
        "bash",
        "zsh",
        "fish",
        "command",
        "py",
        "js",
        "mjs",
        "cjs",
        "ts",
        "rb",
        "pl",
        "php",
        "ps1",
        "psm1",
        "bat",
        "cmd",
        "exe",
        "com",
        "jar",
        "lua",
        "go",
        "rs",
        "swift",
        "scpt",
        "applescript",
    ];
    path.starts_with("scripts/")
        || path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| PROGRAMS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// A name left out of a skill: hidden files and macOS archive leftovers.
fn left_out(segment: &str) -> bool {
    segment.starts_with('.') || segment == "__MACOSX"
}

/// Whether `path` (`/`-separated, within a skill) names a file inside it.
pub(crate) fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && path.split('/').count() <= MAX_DEPTH
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && !segment.chars().any(|c| {
                    c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                })
        })
}

/// The files of the folder `dir`: hidden ones and links left out.
#[derive(Debug, Default)]
pub(crate) struct Walked {
    /// Path within the folder, path on disk, size, last change.
    pub files: Vec<(String, PathBuf, u64, SystemTime)>,
    pub bytes: u64,
    /// `too_many_files`, `too_large` or `unreadable`: the walk stopped.
    pub problem: Option<&'static str>,
}

/// Walk `dir` within the skill limits.
pub(crate) fn walk(dir: &Path) -> Walked {
    let mut walked = Walked::default();
    let mut stack = vec![(dir.to_path_buf(), String::new(), 0usize)];
    while let Some((at, prefix, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            walked.problem = Some(problem::UNREADABLE);
            break;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                walked.problem = Some(problem::UNREADABLE);
                continue;
            };
            if left_out(&name) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let path = format!("{prefix}{name}");
            if meta.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    stack.push((entry.path(), format!("{path}/"), depth + 1));
                }
            } else if meta.is_file() {
                walked.bytes += meta.len();
                walked.files.push((
                    path,
                    entry.path(),
                    meta.len(),
                    meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                ));
                if walked.files.len() > MAX_FILES {
                    walked.problem = Some(problem::TOO_MANY_FILES);
                    return walked;
                }
                if walked.bytes > MAX_BYTES {
                    walked.problem = Some(problem::TOO_LARGE);
                    return walked;
                }
            }
        }
    }
    walked
        .files
        .sort_by(|a, b| (a.0 != SKILL_FILE, &a.0).cmp(&(b.0 != SKILL_FILE, &b.0)));
    walked
}

/// The files of the folder `dir`, with their bytes; a problem (too many,
/// too large, unreadable) is the error.
pub(crate) fn read_folder(dir: &Path) -> Result<Files, &'static str> {
    let walked = walk(dir);
    if let Some(problem) = walked.problem {
        return Err(problem);
    }
    walked
        .files
        .into_iter()
        .map(|(path, on_disk, _, _)| {
            std::fs::read(on_disk)
                .map(|bytes| (path, bytes))
                .map_err(|_| problem::UNREADABLE)
        })
        .collect()
}

/// The skill in a ZIP: the folder with `SKILL.md` named `want` (or the one
/// whose `SKILL.md` gives that name), else the only or the top one, its
/// files only. Fails with why: `not_a_zip`, `no_skill`, `several_skills`,
/// `unsafe_path`, `too_many_files`, `too_large`.
pub(crate) fn unpack(bytes: &[u8], want: Option<&str>) -> Result<Files, &'static str> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "not_a_zip")?;
    if archive.len() > MAX_ENTRIES {
        return Err(problem::TOO_MANY_FILES);
    }
    let visible = |name: &str| !name.split('/').any(left_out);
    let names: Vec<String> = archive
        .file_names()
        .filter_map(|name| name.ok().map(|n| n.into_owned()))
        .collect();
    let roots: Vec<String> = names
        .iter()
        .filter(|name| visible(name))
        .filter_map(|name| {
            if name == SKILL_FILE {
                Some(String::new())
            } else {
                name.strip_suffix(&format!("/{SKILL_FILE}"))
                    .map(|dir| format!("{dir}/"))
            }
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let folder_name = |root: &str| {
        root.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let depth = |root: &str| root.matches('/').count();
    let root = match (want, roots.len()) {
        (_, 0) => return Err("no_skill"),
        (_, 1) => roots[0].clone(),
        (Some(want), _) => {
            let named: Vec<&String> = roots.iter().filter(|r| folder_name(r) == want).collect();
            match named.as_slice() {
                [one] => (*one).clone(),
                _ => {
                    let mut found = None;
                    for root in &roots {
                        let path = format!("{root}{SKILL_FILE}");
                        let mut text = Vec::new();
                        if let Ok(entry) = archive.by_name(&path) {
                            entry
                                .take(MAX_SKILL_MD + 1)
                                .read_to_end(&mut text)
                                .map_err(|_| "not_a_zip")?;
                        }
                        if facts(Some(&text), None).name == want {
                            found = Some(root.clone());
                            break;
                        }
                    }
                    found.ok_or("no_skill")?
                }
            }
        }
        (None, _) => {
            let top = roots.iter().map(|r| depth(r)).min().unwrap_or(0);
            let tops: Vec<&String> = roots.iter().filter(|r| depth(r) == top).collect();
            match tops.as_slice() {
                [one] => (*one).clone(),
                _ => return Err("several_skills"),
            }
        }
    };
    let mut files: Files = Vec::new();
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| "not_a_zip")?;
        if !entry.is_file() {
            continue;
        }
        let Ok(name) = entry.name().map(|n| n.into_owned()) else {
            return Err("unsafe_path");
        };
        let Some(relative) = name.strip_prefix(&root) else {
            continue;
        };
        if !visible(relative) {
            continue;
        }
        if !safe_relative(relative) {
            return Err("unsafe_path");
        }
        if !seen.insert(relative.to_string()) {
            continue;
        }
        if files.len() >= MAX_FILES {
            return Err(problem::TOO_MANY_FILES);
        }
        let mut contents = Vec::new();
        entry
            .by_ref()
            .take(MAX_BYTES + 1 - total)
            .read_to_end(&mut contents)
            .map_err(|_| "not_a_zip")?;
        total += contents.len() as u64;
        if total > MAX_BYTES {
            return Err(problem::TOO_LARGE);
        }
        files.push((relative.to_string(), contents));
    }
    files.sort_by(|a, b| (a.0 != SKILL_FILE, &a.0).cmp(&(b.0 != SKILL_FILE, &b.0)));
    Ok(files)
}

/// A ZIP of skill `name`: its files under a folder named after it, as
/// clients that take a skill as a ZIP expect.
pub(crate) fn zip_of(name: &str, files: &Files) -> Result<Vec<u8>, ApiError> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (path, bytes) in files {
        zip.start_file(format!("{name}/{path}"), options)
            .map_err(ApiError::internal)?;
        zip.write_all(bytes).map_err(ApiError::internal)?;
    }
    Ok(zip.finish().map_err(ApiError::internal)?.into_inner())
}

/// Write `files` into the new folder `dir` (its parent there already);
/// nothing is left of it when a write fails.
pub(crate) fn write_folder(dir: &Path, files: &Files) -> Result<(), ApiError> {
    std::fs::create_dir(dir).map_err(ApiError::internal)?;
    let written = files.iter().try_for_each(|(path, bytes)| {
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(target, bytes)
    });
    written.map_err(|e| {
        let _ = std::fs::remove_dir_all(dir);
        ApiError::internal(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill_md(front: &str) -> Vec<u8> {
        format!("---\n{front}\n---\n\n# Body\n").into_bytes()
    }

    #[test]
    fn front_matter_is_kept_as_written() {
        let text = "---\nname: trip-planner\ndescription: >\n  Plan a trip\n  day by day.\nlicense: MIT\nmetadata:\n  author: maya\n  version: \"1.2\"\nallowed-tools: [Read, Write]\n---\nbody";
        let map = frontmatter(text).unwrap();
        assert_eq!(map["name"], "trip-planner");
        assert_eq!(map["description"], "Plan a trip day by day.\n");
        assert_eq!(map["metadata"]["author"], "maya");
        assert_eq!(map["metadata"]["version"], "1.2");
        assert_eq!(map["allowed-tools"][1], "Write");
        assert!(frontmatter("no front matter").is_none());
        assert!(frontmatter("---\nname: x\n").is_none());
        assert!(frontmatter("---\n- a\n- b\n---\n").is_none());
    }

    #[test]
    fn front_matter_that_isnt_yaml_is_read_line_by_line() {
        let text = "---\nname: notes\ndescription: Keep notes: short and dated\nmetadata:\n  author: x\n---\n";
        let map = frontmatter(text).unwrap();
        assert_eq!(map["name"], "notes");
        assert_eq!(map["description"], "Keep notes: short and dated");
        assert!(!map.contains_key("author"));
    }

    #[test]
    fn facts_name_the_first_problem() {
        let ok = facts(
            Some(&skill_md("name: packing-list\ndescription: Pack")),
            Some("packing-list"),
        );
        assert_eq!((ok.name.as_str(), ok.problem), ("packing-list", None));
        type Case<'a> = (Option<Vec<u8>>, Option<&'a str>, &'a str);
        let cases: [Case; 6] = [
            (None, None, NO_SKILL_FILE),
            (
                Some(b"# no front matter".to_vec()),
                None,
                problem::NO_FRONT_MATTER,
            ),
            (
                Some(skill_md("name: Bad_Name\ndescription: x")),
                None,
                problem::BAD_NAME,
            ),
            (
                Some(skill_md("name: a\ndescription: x")),
                Some("b"),
                problem::NAME_MISMATCH,
            ),
            (Some(skill_md("name: a")), None, problem::BAD_DESCRIPTION),
            (Some(vec![0xff, 0xfe]), None, problem::UNREADABLE),
        ];
        for (text, folder, want) in cases {
            assert_eq!(facts(text.as_deref(), folder).problem, Some(want), "{want}");
        }
    }

    #[test]
    fn the_whole_digest_ignores_order_and_follows_every_byte() {
        let a: Files = vec![
            ("SKILL.md".into(), b"one".to_vec()),
            ("ref/a.md".into(), b"two".to_vec()),
        ];
        let mut b = a.clone();
        b.reverse();
        assert_eq!(digest_of(&a), digest_of(&b));
        assert!(digest_of(&a).starts_with("sha256:"));
        let mut c = a.clone();
        c[1].1 = b"twO".to_vec();
        assert_ne!(digest_of(&a), digest_of(&c));
    }

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_zip_gives_the_skill_folder_only() {
        let md = skill_md("name: packing-list\ndescription: Pack");
        let other = skill_md("name: other\ndescription: Other");
        let bytes = zip(&[
            ("repo-main/README.md", b"readme"),
            ("repo-main/skills/packing-list/SKILL.md", &md),
            ("repo-main/skills/packing-list/lists/beach.md", b"towel"),
            ("repo-main/skills/packing-list/.DS_Store", b"x"),
            ("__MACOSX/repo-main/skills/packing-list/._SKILL.md", b"x"),
            ("repo-main/skills/other/SKILL.md", &other),
        ]);
        let files = unpack(&bytes, Some("packing-list")).unwrap();
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["SKILL.md", "lists/beach.md"]);
        assert_eq!(unpack(&bytes, None).unwrap_err(), "several_skills");
        assert_eq!(unpack(&bytes, Some("missing")).unwrap_err(), "no_skill");
        let single = zip(&[("packing-list/SKILL.md", &md), ("packing-list/a.txt", b"a")]);
        assert_eq!(unpack(&single, None).unwrap().len(), 2);
        let renamed = zip(&[("download/SKILL.md", &md)]);
        assert_eq!(unpack(&renamed, Some("packing-list")).unwrap().len(), 1);
        assert_eq!(unpack(b"not a zip", None).unwrap_err(), "not_a_zip");
        let unsafe_zip = zip(&[("s/SKILL.md", &md), ("s/a\\..\\b", b"x")]);
        assert_eq!(unpack(&unsafe_zip, None).unwrap_err(), "unsafe_path");
        let back = unpack(
            &zip_of("packing-list", &files).unwrap(),
            Some("packing-list"),
        )
        .unwrap();
        assert_eq!(back, files);
    }

    #[test]
    fn scripts_are_marked() {
        for script in ["scripts/run", "tool.py", "a/b.SH", "x.ps1"] {
            assert!(is_script(script), "{script}");
        }
        for plain in ["SKILL.md", "references/guide.md", "assets/logo.png"] {
            assert!(!is_script(plain), "{plain}");
        }
    }
}
