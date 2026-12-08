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
//!
//! Windows locks are mandatory: a lock on the whole file, as `fs2` takes it,
//! would stop the others reading it. There the lock covers one byte far
//! past the end ([`LOCK_OFFSET`]), which no one reads.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[cfg(not(windows))]
use fs2::FileExt;
use serde::{Deserialize, Serialize};

/// The lock file, relative to the data directory.
pub const LOCK_FILE: &str = ".oikome/server.lock";
/// Where in the lock file the Windows lock is taken: past any content.
pub const LOCK_OFFSET: u64 = 1 << 62;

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
        let root = oikome_core::paths::canonical(root)?;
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
        #[cfg(windows)]
        if let Some(oikome) = path.parent() {
            if let Err(error) = oikome_core::owner_only::protect_folder(oikome) {
                tracing::warn!(%error, folder = %oikome.display(), "other accounts on this computer may read the node's private files");
            }
        }
        if let Err(error) = try_lock(&file) {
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

/// Take the lock without waiting.
#[cfg(not(windows))]
fn try_lock(file: &File) -> io::Result<()> {
    file.try_lock_exclusive()
}

/// Take the lock without waiting, on [`LOCK_OFFSET`] only.
#[cfg(windows)]
fn try_lock(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    let mut at = OVERLAPPED::default();
    at.Anonymous.Anonymous.Offset = LOCK_OFFSET as u32;
    at.Anonymous.Anonymous.OffsetHigh = (LOCK_OFFSET >> 32) as u32;
    // SAFETY: the handle is open for the call and `at` lives through it;
    // with LOCKFILE_FAIL_IMMEDIATELY the call returns at once.
    let locked = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut at,
        )
    };
    if locked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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

/// The name of the event that stops the node with process id `pid` on
/// Windows, which has no SIGTERM: the desktop app sets it to quit the node
/// cleanly, as SIGTERM does elsewhere. `Local\` keeps it to the sign-in
/// session.
pub fn stop_event_name(pid: u32) -> String {
    format!(r"Local\oikome-stop-{pid}")
}

/// Resolves once another process sets this process's stop event
/// ([`stop_event_name`]). The wait runs on a thread of its own, not tokio's
/// blocking pool, so a node stopped another way exits without waiting on it.
#[cfg(windows)]
pub fn stop_requested() -> io::Result<impl std::future::Future<Output = ()>> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

    struct Event(HANDLE);
    // SAFETY: an event handle may be waited on from any thread.
    unsafe impl Send for Event {}

    let name: Vec<u16> = std::ffi::OsStr::new(&stop_event_name(std::process::id()))
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is null-terminated; default security keeps the event
    // to this account. Manual reset: once set, it stays set. The handle is
    // never closed: it lives as long as the process.
    let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let event = Event(handle);
    let (set, was_set) = tokio::sync::oneshot::channel::<()>();
    std::thread::Builder::new()
        .name("oikome-stop-event".to_string())
        .spawn(move || {
            let event = event;
            // SAFETY: the handle stays open for the life of the process.
            unsafe { WaitForSingleObject(event.0, INFINITE) };
            let _ = set.send(());
        })?;
    Ok(async move {
        let _ = was_set.await;
    })
}

/// Set the stop event of the node with process id `pid`, which then stops
/// cleanly ([`stop_requested`]).
#[cfg(windows)]
pub fn request_stop(pid: u32) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};

    let name: Vec<u16> = std::ffi::OsStr::new(&stop_event_name(pid))
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is null-terminated; the handle is closed below.
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `event` was opened above with the right to set it.
    let set = unsafe { SetEvent(event) };
    let error = io::Error::last_os_error();
    // SAFETY: as above.
    unsafe { CloseHandle(event) };
    if set == 0 {
        return Err(error);
    }
    Ok(())
}
