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

//! One node per data directory (architecture §13.4): `oikome serve` holds an
//! operating-system lock on `.oikome/server.lock` while it runs, and writes
//! into it what other processes need to find it. A second `serve`, from the
//! command line or the desktop app, is refused with the running node's
//! address; the desktop shell reads the same file to attach. The file holds
//! the process id, version and addresses only, never a login link or token.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fs2::FileExt;
use serde::{Deserialize, Serialize};

/// The lock file, relative to the data directory.
pub const LOCK_FILE: &str = ".oikome/server.lock";

/// What the running node publishes in its lock file.
#[derive(Debug, Default, Deserialize, Serialize)]
struct LockInfo {
    pid: u32,
    version: String,
    flight: Option<String>,
    web: Option<String>,
    /// Started by the desktop app, which may stop it when the app quits.
    #[serde(default)]
    desktop_shell: bool,
}

/// The exclusive operating-system lock of one served data directory.
///
/// The lock goes with the process: it is released when this value is dropped
/// or the process ends in any way, a crash included.
#[derive(Debug)]
pub struct DataDirectoryLock {
    file: File,
    path: PathBuf,
    info: LockInfo,
}

impl DataDirectoryLock {
    /// Lock `root` for one node, or fail with [`io::ErrorKind::AlreadyExists`]
    /// naming the running node's process, version and address.
    pub fn acquire(root: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let path = root.join(LOCK_FILE);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        if let Err(error) = file.try_lock_exclusive() {
            if error.kind() != io::ErrorKind::WouldBlock
                && error.raw_os_error() != fs2::lock_contended_error().raw_os_error()
            {
                return Err(error);
            }
            let info = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<LockInfo>(&text).ok())
                .unwrap_or_default();
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                already_running(&root, &info),
            ));
        }
        let mut lock = Self {
            file,
            path,
            info: LockInfo {
                pid: std::process::id(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                ..LockInfo::default()
            },
        };
        lock.write_info()?;
        Ok(lock)
    }

    /// Record the bound addresses, and whether the desktop app started this
    /// node, for other processes and the desktop shell.
    pub fn publish(
        &mut self,
        flight: String,
        web: Option<String>,
        desktop_shell: bool,
    ) -> io::Result<()> {
        self.info.flight = Some(flight);
        self.info.web = web;
        self.info.desktop_shell = desktop_shell;
        self.write_info()
    }

    /// The lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn write_info(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        serde_json::to_writer(&self.file, &self.info).map_err(io::Error::other)?;
        self.file.write_all(b"\n")?;
        self.file.sync_all()
    }
}

/// The message for a second node on the same data directory.
fn already_running(root: &Path, info: &LockInfo) -> String {
    let mut node = String::from("Oikome is already running on this data directory");
    let mut about = Vec::new();
    if info.pid != 0 {
        about.push(format!("process {}", info.pid));
    }
    if !info.version.is_empty() {
        about.push(format!("version {}", info.version));
    }
    if !about.is_empty() {
        node.push_str(&format!(" ({})", about.join(", ")));
    }
    let address = match (&info.web, &info.flight) {
        (Some(web), _) => format!("its web app is at {web}"),
        (None, Some(flight)) => format!("it serves {flight} without the web app"),
        (None, None) => "it is still starting".to_string(),
    };
    format!(
        "{node}: {}; {address}. Use that data center, or stop it first.",
        root.display()
    )
}
