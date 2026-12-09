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

//! The data center behind the window: the `oikome serve --web` already
//! serving the data directory, or the bundled one started as a background
//! service of its own. The shell knows it only as any other client does:
//! by its lock file and login link under `.oikome/`, and loopback HTTP.
//!
//! macOS stops it with SIGTERM; Windows, which has no signals, sets its stop
//! event (`oikome_server::runtime::stop_event_name`). Either way it stops
//! cleanly, and is killed if it has not after [`STOP_TIMEOUT`].

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

/// Where `oikome serve` holds its lock (`oikome_server::runtime::LOCK_FILE`).
const LOCK_FILE: &str = ".oikome/server.lock";
/// Where the node writes its one-time login link.
const LOGIN_FILE: &str = ".oikome/web/login";
const START_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a node has to stop cleanly before it is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// The log is started afresh, keeping one older file, past this size.
const LOG_LIMIT: u64 = 10 * 1024 * 1024;
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the running node publishes in its lock file.
#[derive(Default, Deserialize)]
struct LockInfo {
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    version: String,
    flight: Option<String>,
    web: Option<String>,
    #[serde(default)]
    desktop_shell: bool,
}

#[derive(Deserialize)]
struct SourceProgress {}

#[derive(Deserialize)]
struct NotionSummary {
    progress: Option<SourceProgress>,
}

#[derive(Deserialize)]
struct SourceSummary {
    space: String,
    progress: Option<SourceProgress>,
    notion: Option<NotionSummary>,
}

/// An invite waiting here, as `list_invites` gives it: what the system
/// notification says of it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingInvite {
    /// `collection` or `compute`.
    pub kind: String,
    pub from_name: String,
    /// The collection, by its name there; empty for a computer.
    pub space: String,
    #[serde(default)]
    ended: bool,
    #[serde(default)]
    pub received_at_ms: u64,
}

/// A page of the invites here, as `list_invites` gives it.
#[derive(Deserialize)]
struct InvitePage {
    invites: Vec<WaitingInvite>,
}

/// How many invites a look asks for: open ones come first, newest first,
/// so any that arrived since the last look are among them.
const INVITES_PAGE: &str = r#"{"limit":50}"#;

fn active_collection(sources: &[SourceSummary]) -> Option<&str> {
    sources
        .iter()
        .find(|source| {
            source.progress.is_some()
                || source
                    .notion
                    .as_ref()
                    .is_some_and(|notion| notion.progress.is_some())
        })
        .map(|source| source.space.as_str())
}

fn session_cookie(head: &str) -> Option<String> {
    head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("set-cookie") {
            return None;
        }
        value
            .trim()
            .split(';')
            .next()
            .filter(|cookie| cookie.contains('='))
            .map(str::to_string)
    })
}

fn request(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<(u16, String, String), ()> {
    let mut stream =
        TcpStream::connect_timeout(&address, Duration::from_millis(500)).map_err(|_| ())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| ())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| ())?;
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).map_err(|_| ())?;
    let mut bytes = Vec::new();
    stream
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    let response = String::from_utf8(bytes).map_err(|_| ())?;
    let (head, body) = response.split_once("\r\n\r\n").ok_or(())?;
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or(())?;
    Ok((status, head.to_string(), body.to_string()))
}

enum Probe {
    /// No data center holds the data directory.
    Free,
    /// One holds it, but its web app does not answer yet.
    Starting(LockInfo),
    /// One serves the web app.
    Ready {
        pid: u32,
        address: SocketAddr,
        desktop_shell: bool,
    },
}

/// Whether the data center serves, and why not when it does not.
pub enum Health {
    Running,
    Stopped(Option<String>),
}

/// The data center this app uses.
pub struct Service {
    root: PathBuf,
    pid: u32,
    address: SocketAddr,
    /// Whether quitting the app stops it: the app started it, this time or
    /// before a crash. One started on the command line is left running.
    owned: bool,
    /// The sidecar, when this run of the app started it.
    child: Option<Child>,
    log: PathBuf,
    /// Where this run's output starts in the log.
    log_from: u64,
    /// The shell's own owner session, kept only in memory.
    session: Option<String>,
}

/// The data directory: `OIKOME_ROOT`, as for the command line, or `Oikome`
/// in the home folder (`~/Oikome`, `C:\Users\<name>\Oikome`).
pub fn root() -> PathBuf {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os("OIKOME_ROOT")
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os(home).map(|home| PathBuf::from(home).join("Oikome")))
        .unwrap_or_else(|| PathBuf::from("Oikome"))
}

impl Service {
    /// Attach to the data center serving `root`, or start the bundled one
    /// with its output in `log`, and wait until its web app answers. Once
    /// `quitting` is set, give up, stopping the sidecar if it was started.
    pub fn connect(root: &Path, log: &Path, quitting: &AtomicBool) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|error| format!("{}: {error}", root.display()))?;
        let deadline = Instant::now() + START_TIMEOUT;
        let mut started: Option<(Child, u64)> = None;
        loop {
            if quitting.load(Ordering::Acquire) {
                if let Some((mut child, _)) = started {
                    stop_child(&mut child);
                }
                return Err("Oikome is quitting.".to_string());
            }
            let ours = started.as_ref().map(|(child, _)| child.id());
            match probe(root, ours)? {
                Probe::Ready {
                    pid,
                    address,
                    desktop_shell,
                } => {
                    let (child, log_from) = started.map_or((None, 0), |(c, from)| (Some(c), from));
                    return Ok(Self {
                        root: root.to_path_buf(),
                        pid,
                        address,
                        owned: desktop_shell || child.is_some(),
                        child,
                        log: log.to_path_buf(),
                        log_from,
                        session: None,
                    });
                }
                Probe::Starting(info) if ours.is_none() && info.web.is_none() => {
                    if info.flight.is_some() {
                        return Err(without_web(root, &info));
                    }
                }
                Probe::Free if ours.is_none() => started = Some(spawn(root, log)?),
                Probe::Free | Probe::Starting(_) => {}
            }
            if let Some((child, from)) = started.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(failure(log, *from, status));
                }
            }
            if Instant::now() >= deadline {
                if let Some((mut child, _)) = started {
                    stop_child(&mut child);
                }
                return Err(format!(
                    "The data center did not start within two minutes.\n\n{}{}",
                    crate::text::words().log,
                    log.display()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A fresh one-time login link for the window.
    pub fn login(&self) -> Result<String, String> {
        let path = self.root.join(LOGIN_FILE);
        let link = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let link = link.trim();
        let prefix = format!("http://127.0.0.1:{}/login?token=", self.address.port());
        let valid = link.strip_prefix(&prefix).is_some_and(|token| {
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        });
        if !valid {
            return Err(format!("{} does not hold a login link.", path.display()));
        }
        Ok(link.to_string())
    }

    fn session(&mut self) -> Result<String, ()> {
        if let Some(session) = &self.session {
            return Ok(session.clone());
        }
        let link = self.login().map_err(|_| ())?;
        let prefix = format!("http://{}", self.address);
        let path = link.strip_prefix(&prefix).ok_or(())?;
        let (status, head, _) = request(self.address, "GET", path, &[], "").map_err(|_| ())?;
        if status != 303 {
            return Err(());
        }
        let session = session_cookie(&head).ok_or(())?;
        self.session = Some(session.clone());
        Ok(session)
    }

    /// Call one of the node's own operations that takes nothing, as its owner.
    fn list<T: serde::de::DeserializeOwned>(
        &mut self,
        operation: &str,
        request_body: &str,
    ) -> Result<T, ()> {
        let session = self.session()?;
        let origin = format!("http://{}", self.address);
        let (status, _, body) = request(
            self.address,
            "POST",
            &format!("/api/{operation}"),
            &[
                ("Origin", origin.as_str()),
                ("Content-Type", "application/json"),
                ("Cookie", session.as_str()),
            ],
            request_body,
        )
        .map_err(|_| ())?;
        if status == 401 {
            self.session = None;
        }
        if status != 200 {
            return Err(());
        }
        serde_json::from_str(&body).map_err(|_| ())
    }

    /// The first collection whose source is syncing, from the node's own API.
    pub fn syncing(&mut self) -> Option<String> {
        self.list::<Vec<SourceSummary>>("list_sources", "{}")
            .ok()
            .and_then(|sources| active_collection(&sources).map(str::to_string))
    }

    /// The newest invites waiting here, ended ones left out; none when the
    /// node cannot be asked.
    pub fn invites(&mut self) -> Option<Vec<WaitingInvite>> {
        let page: InvitePage = self.list("list_invites", INVITES_PAGE).ok()?;
        Some(
            page.invites
                .into_iter()
                .filter(|invite| !invite.ended)
                .collect(),
        )
    }

    pub fn check(&mut self) -> Health {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(status)) = child.try_wait() {
                self.child = None;
                return Health::Stopped(Some(failure(&self.log, self.log_from, status)));
            }
        }
        match version(self.address) {
            Ok(_) => Health::Running,
            Err(_) => Health::Stopped(None),
        }
    }

    /// Stop the data center if the app started it; leave it otherwise.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            stop_child(&mut child);
            return;
        }
        if !self.owned {
            return;
        }
        // Started by the app before it crashed: signalled only while it still
        // holds the lock, so the signal cannot reach another process.
        let holds_lock = matches!(
            probe(&self.root, None),
            Ok(Probe::Ready { pid, .. } | Probe::Starting(LockInfo { pid, .. })) if pid == self.pid
        );
        if !holds_lock {
            return;
        }
        request_stop(self.pid);
        let deadline = Instant::now() + STOP_TIMEOUT;
        while alive(self.pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        if alive(self.pid) {
            kill(self.pid);
        }
    }
}

/// Stop the data center serving `root`, whoever started it, and wait until
/// it has ended: Windows cannot replace or delete a running program, so the
/// installer runs this first (`--stop-data-center`).
#[cfg(windows)]
pub fn stop_running(root: &Path) {
    let path = root.join(LOCK_FILE);
    let Ok(file) = File::open(&path) else {
        return;
    };
    if !locked(&file) {
        return;
    }
    let pid = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<LockInfo>(&text).ok())
        .map_or(0, |info| info.pid);
    if pid == 0 {
        return;
    }
    request_stop(pid);
    let deadline = Instant::now() + STOP_TIMEOUT;
    while alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if alive(pid) {
        kill(pid);
    }
}

/// Who holds `root`. `ours` is the sidecar this run started, which may not
/// have taken the lock yet: its file is then read without locking it.
fn probe(root: &Path, ours: Option<u32>) -> Result<Probe, String> {
    let path = root.join(LOCK_FILE);
    let Ok(file) = File::open(&path) else {
        return Ok(Probe::Free);
    };
    if ours.is_none() && !locked(&file) {
        return Ok(Probe::Free);
    }
    let info: LockInfo = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    if ours.is_some_and(|pid| pid != info.pid) {
        return Ok(Probe::Free);
    }
    let Some(address) = info.web.as_deref().and_then(loopback) else {
        return Ok(Probe::Starting(info));
    };
    match version(address) {
        Ok(version) if version == VERSION => Ok(Probe::Ready {
            pid: info.pid,
            address,
            desktop_shell: info.desktop_shell,
        }),
        Ok(version) => Err(format!(
            "The data center serving {} runs Oikome {version}, and this app is Oikome {VERSION}. Quit it and start it again from this app, or update the command-line tool to the same version.",
            root.display()
        )),
        Err(VersionError::Offline) => Ok(Probe::Starting(info)),
        Err(VersionError::Invalid(why)) => Err(format!(
            "The service at {address} that holds {} is not an Oikome data center this app can use ({why}).",
            root.display()
        )),
    }
}

/// Whether a process holds the lock `oikome serve` takes (`flock`, as `fs2`
/// takes it). Taking it shared, for a moment, is how to tell.
#[cfg(unix)]
fn locked(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is open for the whole call; flock takes no pointers.
    if unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) } == 0 {
        // SAFETY: as above; releases the lock just taken.
        unsafe { libc::flock(fd, libc::LOCK_UN) };
        return false;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK)
}

/// Where `oikome serve` takes its lock on Windows, past the file's content
/// (`oikome_server::runtime::LOCK_OFFSET`): Windows locks are mandatory.
#[cfg(windows)]
const LOCK_OFFSET: u64 = 1 << 62;

/// As on Unix: a shared lock on the byte `oikome serve` locks, for a moment.
#[cfg(windows)]
fn locked(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, UnlockFileEx, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    let handle = file.as_raw_handle();
    let mut at = OVERLAPPED::default();
    at.Anonymous.Anonymous.Offset = LOCK_OFFSET as u32;
    at.Anonymous.Anonymous.OffsetHigh = (LOCK_OFFSET >> 32) as u32;
    // SAFETY: the handle is open for the call and `at` lives through it;
    // with LOCKFILE_FAIL_IMMEDIATELY the call returns at once.
    if unsafe { LockFileEx(handle, LOCKFILE_FAIL_IMMEDIATELY, 0, 1, 0, &mut at) } != 0 {
        // SAFETY: as above; releases the lock just taken.
        unsafe { UnlockFileEx(handle, 0, 1, 0, &mut at) };
        return false;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32)
}

fn loopback(web: &str) -> Option<SocketAddr> {
    let address: SocketAddr = web.strip_prefix("http://")?.parse().ok()?;
    address.ip().is_loopback().then_some(address)
}

enum VersionError {
    Offline,
    Invalid(String),
}

/// `GET /version`, with `Host` naming the node as its check requires.
fn version(address: SocketAddr) -> Result<String, VersionError> {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(250))
        .map_err(|_| VersionError::Offline)?;
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .map_err(|_| VersionError::Offline)?;
    stream
        .write_all(
            format!("GET /version HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .map_err(|_| VersionError::Offline)?;
    let mut bytes = Vec::new();
    stream
        .take(16 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| VersionError::Offline)?;
    let response = String::from_utf8(bytes)
        .map_err(|_| VersionError::Invalid("its answer is not text".to_string()))?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| VersionError::Invalid("its answer is incomplete".to_string()))?;
    let mut status = head.split_whitespace();
    let http = status
        .next()
        .is_some_and(|version| version.starts_with("HTTP/1."));
    if !http || status.next() != Some("200") {
        return Err(VersionError::Invalid(
            head.lines().next().unwrap_or_default().to_string(),
        ));
    }
    let body: serde_json::Value = serde_json::from_str(body)
        .map_err(|_| VersionError::Invalid("its version is not JSON".to_string()))?;
    if body["name"] != "oikome" {
        return Err(VersionError::Invalid(
            "it does not say it is Oikome".to_string(),
        ));
    }
    body["version"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| VersionError::Invalid("it does not report a version".to_string()))
}

/// Start the bundled `oikome serve --web` as a background service: a process
/// group of its own, so it outlives the shell, with its output in `log`.
/// Its ports are the command line's defaults (the web app and MCP on
/// 127.0.0.1:7340), so MCP clients keep one address.
fn spawn(root: &Path, log: &Path) -> Result<(Child, u64), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = exe
        .parent()
        .ok_or_else(|| "The app has no directory.".to_string())?;
    let program = directory.join(format!("oikome{}", std::env::consts::EXE_SUFFIX));
    let output = open_log(log)?;
    let log_from = output.metadata().map_or(0, |metadata| metadata.len());
    let mut command = Command::new(&program);
    command
        .arg("--root")
        .arg(root)
        .args(["serve", "--web", "--desktop-shell"]);
    // Inside the Mac app the web build sits in Resources, beside the
    // Windows app's files in the folder it is installed in; elsewhere (a
    // build in `target/`) the node takes it from OIKOME_WEB_ROOT.
    if let Some(web) = [
        directory
            .parent()
            .map(|contents| contents.join("Resources").join("web")),
        Some(directory.join("web")),
    ]
    .into_iter()
    .flatten()
    .find(|web| web.join("index.html").is_file())
    {
        command.arg("--web-root").arg(web);
    }
    command
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(output.try_clone().map_err(|error| error.to_string())?)
        .stderr(output);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    // No console window for it, and a process group of its own: Windows
    // leaves it running when the shell ends.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    let child = command
        .spawn()
        .map_err(|error| format!("{}: {error}", program.display()))?;
    Ok((child, log_from))
}

fn open_log(log: &Path) -> Result<File, String> {
    if let Some(directory) = log.parent() {
        std::fs::create_dir_all(directory)
            .map_err(|error| format!("{}: {error}", directory.display()))?;
    }
    if std::fs::metadata(log).is_ok_and(|metadata| metadata.len() > LOG_LIMIT) {
        let _ = std::fs::rename(log, log.with_extension("log.1"));
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|error| format!("{}: {error}", log.display()))
}

/// Why the sidecar stopped: its last error, from this run's part of the log.
fn failure(log: &Path, from: u64, status: ExitStatus) -> String {
    let mut output = String::new();
    if let Ok(mut file) = File::open(log) {
        let _ = file.seek(SeekFrom::Start(from));
        let _ = file.take(1024 * 1024).read_to_string(&mut output);
    }
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let reason = lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("error: "))
        .or_else(|| lines.iter().rev().find(|line| !line.is_empty()).copied())
        .map_or_else(
            || format!("The data center stopped ({status})."),
            str::to_string,
        );
    format!("{reason}\n\n{}{}", crate::text::words().log, log.display())
}

/// A command-line node that serves without the web app cannot be shown.
fn without_web(root: &Path, info: &LockInfo) -> String {
    format!(
        "Oikome {} (process {}) already serves {} from the command line, without the web app. Stop it and open this app again, or start it with `oikome serve --web`.",
        info.version,
        info.pid,
        root.display()
    )
}

/// Ask the process `pid` to stop cleanly: SIGTERM, which the node takes as
/// Ctrl-C.
#[cfg(unix)]
fn request_stop(pid: u32) {
    signal(pid, libc::SIGTERM);
}

#[cfg(unix)]
fn kill(pid: u32) {
    signal(pid, libc::SIGKILL);
}

#[cfg(unix)]
fn signal(pid: u32, signal: libc::c_int) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    if pid > 0 {
        // SAFETY: kill takes no pointers; `pid` names one process, never a
        // group (it is positive).
        unsafe { libc::kill(pid, signal) };
    }
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 only checks that the process exists.
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// `text` as a null-terminated UTF-16 string.
#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Ask the node with process id `pid` to stop cleanly: set its stop event
/// (`oikome_server::runtime::stop_event_name`). A process without one is
/// left to the kill after the timeout.
#[cfg(windows)]
fn request_stop(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let name = wide(&format!(r"Local\oikome-stop-{pid}"));
    // SAFETY: `name` is null-terminated; the handle is closed below.
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if event.is_null() {
        return;
    }
    // SAFETY: `event` was opened above with the right to set it.
    unsafe {
        SetEvent(event);
        CloseHandle(event);
    }
}

#[cfg(windows)]
fn kill(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // SAFETY: the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if process.is_null() {
        return;
    }
    // SAFETY: `process` was opened above with the right to end it.
    unsafe {
        TerminateProcess(process, 1);
        CloseHandle(process);
    }
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    // SAFETY: the handle is closed below.
    let process = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            pid,
        )
    };
    if process.is_null() {
        // One this account may not open still exists.
        return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32);
    }
    // SAFETY: `process` was opened above with the right to wait on it.
    let running = unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT;
    // SAFETY: as above.
    unsafe { CloseHandle(process) };
    running
}

/// A clean stop, then a kill after the timeout.
fn stop_child(child: &mut Child) {
    request_stop(child.id());
    let deadline = Instant::now() + STOP_TIMEOUT;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_web_addresses_are_used() {
        assert_eq!(
            loopback("http://127.0.0.1:7340"),
            Some(SocketAddr::from(([127, 0, 0, 1], 7340)))
        );
        assert!(loopback("http://[::1]:7340").is_some());
        assert!(loopback("http://192.168.1.2:7340").is_none());
        assert!(loopback("https://127.0.0.1:7340").is_none());
        assert!(loopback("127.0.0.1:7340").is_none());
    }

    #[test]
    fn a_failure_names_the_last_error_of_this_run() {
        let directory = std::env::temp_dir().join(format!("oikome-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let log = directory.join("oikome.log");
        std::fs::write(&log, "error: an earlier run\n").unwrap();
        let from = std::fs::metadata(&log).unwrap().len();
        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(file, "INFO starting").unwrap();
        writeln!(file, "error: Address already in use (os error 48)").unwrap();
        #[cfg(unix)]
        let status = Command::new("/usr/bin/false").status().unwrap();
        #[cfg(windows)]
        let status = Command::new("cmd").args(["/C", "exit 1"]).status().unwrap();
        let message = failure(&log, from, status);
        assert!(
            message.starts_with("Address already in use (os error 48)"),
            "{message}"
        );
        assert!(message.contains(&log.display().to_string()), "{message}");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unlocked_or_missing_lock_file_means_no_data_center() {
        let directory =
            std::env::temp_dir().join(format!("oikome-desktop-lock-{}", std::process::id()));
        std::fs::create_dir_all(directory.join(".oikome")).unwrap();
        assert!(matches!(probe(&directory, None), Ok(Probe::Free)));
        std::fs::write(
            directory.join(LOCK_FILE),
            r#"{"pid":1,"version":"0.1.0","web":"http://127.0.0.1:1"}"#,
        )
        .unwrap();
        assert!(matches!(probe(&directory, None), Ok(Probe::Free)));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_syncing_source_names_its_collection() {
        let idle = SourceSummary {
            space: "Idle".to_string(),
            progress: None,
            notion: None,
        };
        assert_eq!(active_collection(std::slice::from_ref(&idle)), None);
        let file = SourceSummary {
            space: "Photos".to_string(),
            progress: Some(SourceProgress {}),
            notion: None,
        };
        assert_eq!(active_collection(&[idle, file]), Some("Photos"));
        let notion = SourceSummary {
            space: "Reading".to_string(),
            progress: None,
            notion: Some(NotionSummary {
                progress: Some(SourceProgress {}),
            }),
        };
        assert_eq!(active_collection(&[notion]), Some("Reading"));
    }

    #[test]
    fn the_login_cookie_is_read_by_name() {
        let head = "HTTP/1.1 303 See Other\r\nLocation: /\r\nSet-Cookie: oikome_session_7340=example; HttpOnly; Path=/\r\n";
        assert_eq!(
            session_cookie(head),
            Some("oikome_session_7340=example".to_string())
        );
        assert_eq!(session_cookie("HTTP/1.1 401 Unauthorized\r\n"), None);
    }

    #[test]
    fn an_invite_is_read_as_list_invites_gives_it() {
        let page: InvitePage = serde_json::from_str(
            r#"{"invites":[{"id":"a1","kind":"collection","fromDid":"did:key:z6Mk",
                "fromName":"Alice","fromContact":true,"space":"brand-deals","access":"read",
                "concurrent":null,"perHour":null,"expiresAt":1,"ended":true,
                "name":"brand-deals","renews":false,"receivedAtMs":7}],
                "waiting":0,"ended":1,"max":999}"#,
        )
        .unwrap();
        let invite = &page.invites[0];
        assert_eq!(
            (invite.kind.as_str(), invite.from_name.as_str()),
            ("collection", "Alice")
        );
        assert_eq!(invite.space, "brand-deals");
        assert!(invite.ended);
        assert_eq!(invite.received_at_ms, 7);
    }
}
