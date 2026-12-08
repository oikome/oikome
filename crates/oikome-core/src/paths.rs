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

//! Paths on this computer as Oikome keeps, compares and shows them.

use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

/// `path` made absolute with every link, `.` and `..` resolved, as
/// [`std::fs::canonicalize`] does, in the form people and other programs
/// use.
///
/// On Windows `canonicalize` gives a verbatim path (`\\?\C:\Users\…`). It
/// shows oddly, never equals the same folder written plainly, and Windows
/// takes no `/` in it, so a relative path such as `orders/data/1.parquet`
/// joined to it names no file (DuckDB cannot open it). So a path on a drive
/// or a network share comes back plain (`C:\Users\…`, `\\server\share\…`),
/// unless only the verbatim form can name it. On macOS and Linux the result
/// is `canonicalize`'s, unchanged.
pub fn canonical(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    std::fs::canonicalize(path).map(plain)
}

/// `path` without Windows's verbatim prefix when the plain form names the
/// same file, else `path` as it is. A path without a prefix, as every path
/// on macOS and Linux is, comes back unchanged.
fn plain(path: PathBuf) -> PathBuf {
    let mut parts = path.components();
    let mut out = match parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(drive) => format!("{}:", char::from(drive)),
            Prefix::VerbatimUNC(server, share) => match (server.to_str(), share.to_str()) {
                (Some(server), Some(share)) => format!(r"\\{server}\{share}"),
                _ => return path,
            },
            _ => return path,
        },
        _ => return path,
    };
    for part in parts {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => match name.to_str() {
                Some(name) if plain_name(name) => {
                    out.push('\\');
                    out.push_str(name);
                }
                _ => return path,
            },
            // In a verbatim path `.` and `..` are names of their own.
            _ => return path,
        }
    }
    // A drive's root, not the drive's current folder.
    if out.ends_with(':') {
        out.push('\\');
    }
    // Past MAX_PATH (260 UTF-16 units with the closing NUL) a plain path
    // opens only where long paths are turned on; the verbatim one opens
    // everywhere.
    if out.encode_utf16().count() >= 260 {
        return path;
    }
    PathBuf::from(out)
}

/// Whether Windows reads `name` as itself in a plain path: none of the
/// characters it refuses there, no dot or space at the end (it drops them),
/// and no device name such as `NUL` or `COM1`, with an extension or not.
fn plain_name(name: &str) -> bool {
    let refused = |c: char| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    };
    if name.is_empty() || name.ends_with(['.', ' ']) || name.chars().any(refused) {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    );
    let numbered = ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port).is_some_and(|n| {
            let mut n = n.chars();
            matches!(
                (n.next(), n.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    });
    !device && !numbered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_comes_back_absolute_and_plain() {
        let here = canonical(".").unwrap();
        assert!(here.is_absolute() && here.is_dir(), "{}", here.display());
        #[cfg(not(windows))]
        assert_eq!(here, std::fs::canonicalize(".").unwrap());
        #[cfg(windows)]
        assert!(
            !here.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            here.display()
        );
    }

    #[test]
    fn names_windows_reads_otherwise_are_told_apart() {
        for name in ["Oikome", "2025.csv", "Café (all)", "com10", "console.txt"] {
            assert!(plain_name(name), "{name}");
        }
        for name in [
            "", "nul", "NUL.txt", "com1", "LPT9.log", "aux ", "a.", "a ", "a:b", "a?", "a*",
        ] {
            assert!(!plain_name(name), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_paths_come_back_plain_where_they_can() {
        let plain_of = |path: &str| plain(PathBuf::from(path));
        assert_eq!(
            plain_of(r"\\?\C:\Users\me\Oikome"),
            Path::new(r"C:\Users\me\Oikome")
        );
        assert_eq!(plain_of(r"\\?\C:\"), Path::new(r"C:\"));
        assert_eq!(
            plain_of(r"\\?\UNC\nas\photos\2025"),
            Path::new(r"\\nas\photos\2025")
        );
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        for kept in [
            r"\\?\C:\a\NUL",
            r"\\?\C:\a\com1.txt",
            r"\\?\C:\a\b.",
            r"\\?\C:\a\..\b",
            r"\\?\Volume{0}\a",
            r"C:\Users\me",
            long.as_str(),
        ] {
            assert_eq!(plain_of(kept), Path::new(kept), "{kept}");
        }
    }
}
