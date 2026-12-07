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

//! How `oikome serve` runs as the desktop app's background service: one node
//! per data directory, the version for the shell, and a node that outlives
//! the shell that started it.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use oikome_server::runtime::{DataDirectoryLock, LOCK_FILE};

#[test]
fn one_data_directory_has_one_server_and_the_other_sees_its_address() {
    let root = tempfile::tempdir().unwrap();
    let mut first = DataDirectoryLock::acquire(root.path()).unwrap();
    first
        .publish(
            "https://127.0.0.1:50051".to_string(),
            Some("http://127.0.0.1:7340".to_string()),
            true,
        )
        .unwrap();
    let published: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(first.path()).unwrap()).unwrap();
    assert_eq!(published["pid"], std::process::id());
    assert_eq!(published["desktop_shell"], true);

    let error = DataDirectoryLock::acquire(root.path()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    let message = error.to_string();
    assert!(message.contains("already running"), "{message}");
    assert!(message.contains("http://127.0.0.1:7340"), "{message}");
    assert!(message.contains(env!("CARGO_PKG_VERSION")), "{message}");

    #[cfg(unix)]
    {
        let alias = root.path().join("alias");
        std::os::unix::fs::symlink(root.path(), &alias).unwrap();
        let error = DataDirectoryLock::acquire(&alias).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    }

    drop(first);
    let reacquired = DataDirectoryLock::acquire(root.path()).unwrap();
    assert!(reacquired.path().ends_with(LOCK_FILE));
}

#[test]
fn the_command_line_reports_its_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_oikome"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!("oikome {}", env!("CARGO_PKG_VERSION"))
    );
}

/// `oikome serve` on `root`, as the desktop shell starts it but on free
/// loopback ports, without mDNS, keeping credentials in a private file.
fn serve(root: &Path, log: &Path, desktop_shell: bool) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_oikome"));
    command
        .arg("--root")
        .arg(root)
        .arg("--extension-dir")
        .arg(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("duckdb-extensions"))
        .args([
            "serve",
            "--listen",
            "127.0.0.1:0",
            "--p2p-listen",
            "/ip4/127.0.0.1/tcp/0",
            "--no-mdns",
            "--no-port-mapping",
            "--web",
            "--web-listen",
            "127.0.0.1:0",
        ])
        .env("OIKOME_SECRET_STORE", "file")
        .env("RUST_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(log).unwrap());
    if desktop_shell {
        command.arg("--desktop-shell");
    }
    command.spawn().unwrap()
}

/// The web address the running node published in its lock file.
fn published_web(root: &Path, node: &mut Child, log: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(web) = std::fs::read_to_string(root.join(LOCK_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|info| info["web"].as_str().map(str::to_string))
        {
            return web;
        }
        if let Some(status) = node.try_wait().unwrap() {
            panic!(
                "the node stopped ({status}): {}",
                std::fs::read_to_string(log).unwrap_or_default()
            );
        }
        assert!(Instant::now() < deadline, "the node did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `GET /version` with `Host` naming the node, as the desktop shell asks.
fn version(web: &str) -> serde_json::Value {
    let address = web.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /version HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 "), "{head}");
    serde_json::from_str(body).unwrap()
}

/// Ask the node to stop as Ctrl-C does (SIGINT), or on Windows as the
/// desktop app does (its stop event), and wait until it has.
fn interrupt(node: &mut Child) {
    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .args(["-INT", &node.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(windows)]
    oikome_server::runtime::request_stop(node.id()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while node.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = node.kill();
            panic!("the node did not stop when asked");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_second_node_is_refused_and_the_first_outlives_its_desktop_shell() {
    let root = tempfile::tempdir().unwrap();
    let logs = tempfile::tempdir().unwrap();
    let first_log = logs.path().join("first.log");
    let mut first = serve(root.path(), &first_log, true);
    let web = published_web(root.path(), &mut first, &first_log);
    let reported = version(&web);
    assert_eq!(reported["name"], "oikome");
    assert_eq!(reported["version"], env!("CARGO_PKG_VERSION"));
    let lock: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.path().join(LOCK_FILE)).unwrap())
            .unwrap();
    assert_eq!(lock["pid"], first.id());
    assert_eq!(lock["desktop_shell"], true);

    // Another `serve` on the same directory, from the command line.
    let second_log = logs.path().join("second.log");
    let mut second = serve(root.path(), &second_log, false);
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = second.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = second.kill();
            panic!("the second node kept running");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(!status.success());
    let refused = std::fs::read_to_string(&second_log).unwrap();
    assert!(refused.contains("already running"), "{refused}");
    assert!(refused.contains(&web), "{refused}");

    // The shell goes away: its end of standard input closes.
    drop(first.stdin.take());
    std::thread::sleep(Duration::from_millis(500));
    assert!(first.try_wait().unwrap().is_none(), "the node stopped");
    assert_eq!(version(&web)["version"], env!("CARGO_PKG_VERSION"));
    let log = std::fs::read_to_string(&first_log).unwrap();
    assert!(log.contains("desktop shell detached"), "{log}");

    // Stopping cleanly removes the login link; the lock goes with the process.
    interrupt(&mut first);
    let login = root.path().join(".oikome").join("web").join("login");
    assert!(!login.exists());
    drop(DataDirectoryLock::acquire(root.path()).unwrap());
}
