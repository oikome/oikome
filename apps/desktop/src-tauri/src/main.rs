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

//! The Oikome desktop app, for macOS and Windows: a thin shell around the
//! data center, which runs as a background service of its own (`oikome
//! serve --web`). The shell starts it or attaches to the one already serving
//! the data directory, shows its web app in a window, keeps an icon in the
//! menu bar (the notification area on Windows), tells of an invite that
//! arrives while its window is away with the system's notification, and
//! stops the service on quit only when the app started it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod glyph;
mod node;
mod settings;
mod text;
mod updates;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_window_state::StateFlags;

use node::{Health, Service, WaitingInvite};
use settings::SettingsState;

/// Passed by the login item: start in the menu bar, without a window.
const BACKGROUND: &str = "--background";
/// Quit the running app, as its Quit menu item does: for scripts, and the
/// Windows smoke test (`e2e/windows-smoke.mjs`).
const QUIT: &str = "--quit";
/// Passed by the Windows uninstaller: take the app's folder off the
/// account's `PATH`, then exit.
#[cfg(windows)]
const REMOVE_COMMAND_LINE: &str = "--remove-command-line";
/// Passed by the Windows installer and uninstaller: stop the data center
/// serving the data directory, then exit (`installer-hooks.nsh`).
#[cfg(windows)]
const STOP_DATA_CENTER: &str = "--stop-data-center";
const WINDOW: &str = "main";
/// How often the menu's status line looks at the data center.
const HEALTH_EVERY: Duration = Duration::from_secs(3);
/// Invites are looked for every this many looks: every 15 seconds.
const INVITES_EVERY: u32 = 5;
/// How long quitting waits for a connection under way to give up: longer
/// than a sidecar takes to stop.
const QUIT_WAIT: Duration = Duration::from_secs(15);

/// The data center the app uses, once connected.
#[derive(Default)]
struct NodeState {
    service: Mutex<Option<Service>>,
    /// A connection is being made; another request waits for it.
    connecting: AtomicBool,
    /// The window was asked for while connecting.
    show_when_connected: AtomicBool,
    /// The app is quitting: a connection under way gives up.
    quitting: AtomicBool,
}

impl NodeState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Service>> {
        self.service
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The status line of the menu-bar menu.
struct StatusState {
    item: MenuItem<tauri::Wry>,
    text: Mutex<String>,
}

fn set_status(app: &AppHandle, text: &str) {
    let Some(status) = app.try_state::<StatusState>() else {
        return;
    };
    let mut current = status.text.lock().unwrap_or_else(|p| p.into_inner());
    if *current != text {
        *current = text.to_string();
        // Posted, not waited for: the main thread may be waiting on this one.
        let item = status.item.clone();
        let text = text.to_string();
        let _ = app.run_on_main_thread(move || {
            let _ = item.set_text(text);
        });
    }
}

/// "Error: …" with the first line of `error`, short enough for a menu.
fn error_status(error: &str) -> String {
    let line = error.lines().next().unwrap_or_default();
    let mut short: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        short.push('…');
    }
    format!("{}{short}", text::words().error)
}

fn log_path(app: &AppHandle) -> std::path::PathBuf {
    app.path()
        .app_log_dir()
        .unwrap_or_else(|_| node::root().join(".oikome"))
        .join("oikome.log")
}

/// Connect to the data center, unless the app already uses one that serves;
/// a fresh login link for the window.
fn connect(app: &AppHandle) -> Result<String, String> {
    let state = app.state::<NodeState>();
    {
        let mut service = state.lock();
        if let Some(current) = service.as_mut() {
            if matches!(current.check(), Health::Running) {
                return current.login();
            }
            *service = None;
        }
    }
    set_status(app, text::words().starting);
    let service = Service::connect(&node::root(), &log_path(app), &state.quitting)?;
    let login = service.login();
    *state.lock() = Some(service);
    login
}

/// Connect off the main thread, then show the window when `show` is set.
fn start(app: &AppHandle, show: bool) {
    let state = app.state::<NodeState>();
    if show {
        state.show_when_connected.store(true, Ordering::Release);
    }
    if state.connecting.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let connected = connect(&app);
        let state = app.state::<NodeState>();
        state.connecting.store(false, Ordering::Release);
        let show = state.show_when_connected.swap(false, Ordering::AcqRel);
        match connected {
            Ok(login) => {
                set_status(&app, text::words().running);
                if show {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        if let Err(error) = show_window(&handle, &login) {
                            show_error(&handle, &error.to_string());
                        }
                    });
                }
            }
            Err(_) if state.quitting.load(Ordering::Acquire) => {}
            Err(error) => {
                set_status(&app, &error_status(&error));
                show_error(&app, &error);
            }
        }
    });
}

/// The window, or the menu bar alone after it closes: bring the window
/// back, opening it on a new login when it was closed.
fn open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        if window.is_visible().unwrap_or(false) {
            let _ = window.unminimize();
            let _ = window.set_focus();
            return;
        }
    }
    start(app, true);
}

/// Pages of the node stay in the window; anything else opens in the browser.
fn same_node(url: &Url, port: Option<u16>) -> bool {
    url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && url.port() == port
}

/// Open a link in the default browser (or mail app), passing it as one
/// argument, never through a shell.
fn open_outside(url: &Url) {
    if !matches!(url.scheme(), "http" | "https" | "mailto") {
        return;
    }
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut command = std::process::Command::new("xdg-open");
    let _ = command.arg(url.as_str()).spawn();
}

fn show_window(app: &AppHandle, login: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url = Url::parse(login)?;
    #[cfg(target_os = "macos")]
    app.set_dock_visibility(true)?;
    if let Some(window) = app.get_webview_window(WINDOW) {
        window.navigate(url)?;
        window.show()?;
        window.unminimize()?;
        window.set_focus()?;
        return Ok(());
    }
    let port = url.port();
    let navigation = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(url))
        .title("Oikome")
        .inner_size(1_280.0, 860.0)
        .min_inner_size(390.0, 600.0)
        .center()
        .on_navigation(move |url| {
            if same_node(url, port) || matches!(url.scheme(), "about" | "blob" | "data") {
                return true;
            }
            open_outside(url);
            false
        })
        .on_new_window(move |url, _| {
            open_outside(&url);
            NewWindowResponse::Deny
        })
        .on_download(|_, _| true);
    let window = navigation.build()?;
    let for_close = window.clone();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            let app = for_close.app_handle();
            if app.state::<SettingsState>().background() {
                api.prevent_close();
                let _ = for_close.hide();
                #[cfg(target_os = "macos")]
                let _ = app.set_dock_visibility(false);
            } else {
                app.exit(0);
            }
        }
    });
    window.show()?;
    window.set_focus()?;
    ask_about_cli(app);
    Ok(())
}

/// Once, with the first window: offer the command-line tool.
fn ask_about_cli(app: &AppHandle) {
    if !app.state::<SettingsState>().should_prompt_cli() {
        return;
    }
    let words = text::words();
    let handle = app.clone();
    app.dialog()
        .message(words.cli_body)
        .title(words.cli_title)
        .buttons(MessageDialogButtons::OkCancelCustom(
            words.install.to_string(),
            words.not_now.to_string(),
        ))
        .show(move |install| {
            let _ = handle.state::<SettingsState>().mark_cli_prompted();
            if install {
                std::thread::spawn(move || {
                    if let Err(error) = settings::install_cli() {
                        show_error(&handle, &error);
                    }
                });
            }
        });
}

fn show_error(app: &AppHandle, error: &str) {
    eprintln!("{error}");
    app.dialog()
        .message(error)
        .title(text::words().start_failed)
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

/// Stop the data center if the app started it, and forget it.
pub fn stop_service(app: &AppHandle) {
    let Some(state) = app.try_state::<NodeState>() else {
        return;
    };
    // A connection under way gives up and stops the sidecar it started; one
    // that just finished leaves its service here to stop.
    state.quitting.store(true, Ordering::Release);
    let deadline = std::time::Instant::now() + QUIT_WAIT;
    while state.connecting.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let service = state.lock().take();
    if let Some(mut service) = service {
        service.stop();
    }
}

/// Keep the status line true: the data center may stop on its own, or be
/// stopped from the command line. Every [`INVITES_EVERY`] looks, tell of
/// invites that arrived.
fn watch(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut looks = 0_u32;
        // When the newest invite seen arrived; none before the first look,
        // which tells of nothing, as the page's first look does not.
        let mut seen: Option<u64> = None;
        loop {
            std::thread::sleep(HEALTH_EVERY);
            let state = app.state::<NodeState>();
            if state.connecting.load(Ordering::Acquire) {
                continue;
            }
            let health = state.lock().as_mut().map(Service::check);
            match health {
                Some(Health::Running) => {
                    let collection = state.lock().as_mut().and_then(Service::syncing);
                    if let Some(collection) = collection {
                        set_status(&app, &(text::words().syncing)(&collection));
                    } else {
                        set_status(&app, text::words().running);
                    }
                    looks = looks.wrapping_add(1);
                    if looks.is_multiple_of(INVITES_EVERY) {
                        // The node is asked under the lock; the window, which
                        // waits on the main thread, after it is let go.
                        let invites = state.lock().as_mut().and_then(Service::invites);
                        if let Some(invites) = invites {
                            tell_of_invites(&app, &mut seen, invites);
                        }
                    }
                }
                Some(Health::Stopped(Some(reason))) => set_status(&app, &error_status(&reason)),
                Some(Health::Stopped(None)) => set_status(&app, text::words().stopped),
                None => {}
            }
        }
    });
}

/// Invites that arrived since the last look: by when, as a look sees only
/// the newest of a long list.
fn arrived(seen: &mut Option<u64>, invites: Vec<WaitingInvite>) -> Vec<WaitingInvite> {
    let newest = invites.iter().map(|invite| invite.received_at_ms).max();
    match seen.replace(newest.max(*seen).unwrap_or(0)) {
        Some(before) => invites
            .into_iter()
            .filter(|invite| invite.received_at_ms > before)
            .collect(),
        None => Vec::new(),
    }
}

/// What the notification says of the invites that arrived.
fn invites_title(arrived: &[WaitingInvite]) -> Option<String> {
    let words = text::words();
    match arrived {
        [] => None,
        [one] if one.kind == "compute" => Some((words.lends)(&one.from_name)),
        [one] => Some((words.invited)(&one.from_name, &one.space)),
        many => Some((words.new_invites)(many.len())),
    }
}

/// With the system's notification, unless the window is in front, where the
/// page tells of them itself. A click only brings Oikome forward: the desktop
/// notification takes no action; the sidebar's Sharing shows how many wait.
fn tell_of_invites(app: &AppHandle, seen: &mut Option<u64>, invites: Vec<WaitingInvite>) {
    let Some(title) = invites_title(&arrived(seen, invites)) else {
        return;
    };
    let in_front = app.get_webview_window(WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false)
            && window.is_focused().unwrap_or(false)
            && !window.is_minimized().unwrap_or(false)
    });
    if in_front {
        return;
    }
    let shown = app
        .notification()
        .builder()
        .title(title)
        .body(text::words().invite_where)
        .show();
    if let Err(error) = shown {
        eprintln!("could not show a notification: {error}");
    }
}

/// SIGTERM (`kill`, or a logout that the app did not answer) quits as Quit
/// Oikome does, stopping the data center the app started. The handler only
/// writes a byte to a pipe; a thread reads it and quits.
#[cfg(unix)]
fn quit_on_terminate(app: &AppHandle) {
    use std::sync::atomic::AtomicI32;
    static WRITE_END: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn terminate(_: libc::c_int) {
        let byte = 1_u8;
        // SAFETY: write is async-signal-safe; the buffer is one live byte.
        unsafe {
            libc::write(
                WRITE_END.load(Ordering::Relaxed),
                (&raw const byte).cast(),
                1,
            )
        };
    }
    let mut ends = [0 as libc::c_int; 2];
    // SAFETY: `ends` has room for the two descriptors pipe writes.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return;
    }
    for end in ends {
        // SAFETY: `end` is a descriptor just opened; children do not inherit it.
        unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    WRITE_END.store(ends[1], Ordering::Relaxed);
    // SAFETY: the handler only calls write on a descriptor that stays open.
    unsafe { libc::signal(libc::SIGTERM, terminate as *const () as libc::sighandler_t) };
    let app = app.clone();
    std::thread::spawn(move || {
        let mut byte = 0_u8;
        // SAFETY: reads one byte into `byte` from the pipe's read end.
        if unsafe { libc::read(ends[0], (&raw mut byte).cast(), 1) } == 1 {
            app.exit(0);
        }
    });
}

fn tray(app: &tauri::App) -> tauri::Result<()> {
    let words = text::words();
    let status = MenuItem::with_id(app, "status", words.starting, false, None::<&str>)?;
    let open_item = MenuItem::with_id(app, "open", words.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", words.quit, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &open_item, &quit])?;
    app.manage(StatusState {
        item: status,
        text: Mutex::new(words.starting.to_string()),
    });
    let builder = TrayIconBuilder::with_id("oikome")
        .tooltip("Oikome")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open(app),
            "quit" => app.exit(0),
            _ => {}
        });
    // macOS: a template glyph the menu bar tints, its menu on a click.
    #[cfg(target_os = "macos")]
    let builder = {
        const SIZE: u32 = 44;
        builder
            .icon_templated(Image::new_owned(
                glyph::template_icon(SIZE as usize),
                SIZE,
                SIZE,
            ))
            .show_menu_on_left_click(true)
    };
    // Windows: the app icon in colour, as the notification area shows apps;
    // a click opens the window and the menu is on the right button.
    #[cfg(not(target_os = "macos"))]
    let builder = {
        const SIZE: u32 = 32;
        builder
            .icon(Image::new_owned(glyph::app_icon(SIZE as usize), SIZE, SIZE))
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    open(tray.app_handle());
                }
            })
    };
    builder.build(app)?;
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusNotice {
    id: String,
    title: String,
    detail: String,
}

/// A new Needs attention issue from the web app's Status feed. The window
/// is in front only to answer for itself; when it is away, show the system
/// notification and report which issues it showed. An issue is sent only
/// once until its fingerprint changes: the screen remembers what was shown.
#[tauri::command]
fn notify_status(app: AppHandle, notices: Vec<StatusNotice>) -> Vec<String> {
    let in_front = app.get_webview_window(WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false)
            && window.is_focused().unwrap_or(false)
            && !window.is_minimized().unwrap_or(false)
    });
    if in_front {
        return Vec::new();
    }
    let mut shown = Vec::new();
    for notice in notices {
        match app
            .notification()
            .builder()
            .title(notice.title)
            .body(notice.detail)
            .show()
        {
            Ok(()) => shown.push(notice.id),
            Err(error) => eprintln!("could not show a status notification: {error}"),
        }
    }
    shown
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let background = std::env::args().any(|arg| arg == BACKGROUND);
    let quit = std::env::args().any(|arg| arg == QUIT);
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            settings::info,
            settings::set_background,
            settings::set_launch_at_login,
            settings::install_command_line,
            notify_status
        ])
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|arg| arg == QUIT) {
                app.exit(0);
            } else {
                open(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::all() - StateFlags::VISIBLE)
                .build(),
        )
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![BACKGROUND]),
        ))
        .setup(move |app| {
            // Asked to quit, and no app was running to pass it on to.
            if quit {
                app.handle().exit(0);
                return Ok(());
            }
            let settings = SettingsState::load(app.handle())?;
            if settings.first_login_item()? {
                if let Err(error) = app.autolaunch().enable() {
                    eprintln!("could not turn on launch at login: {error}");
                }
            }
            app.manage(settings);
            app.manage(NodeState::default());
            tray(app)?;
            #[cfg(target_os = "macos")]
            app.handle().set_dock_visibility(!background)?;
            #[cfg(unix)]
            quit_on_terminate(app.handle());
            updates::start(app.handle());
            start(app.handle(), !background);
            watch(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())?;
    app.run(|app, event| match event {
        // Quit Oikome, Cmd+Q and SIGTERM; Exit as well, in case a quit
        // skips ExitRequested.
        RunEvent::ExitRequested { .. } | RunEvent::Exit => stop_service(app),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => open(app),
        _ => {}
    });
    Ok(())
}

fn main() {
    #[cfg(windows)]
    if std::env::args().any(|arg| arg == STOP_DATA_CENTER) {
        node::stop_running(&node::root());
        return;
    }
    #[cfg(windows)]
    if std::env::args().any(|arg| arg == REMOVE_COMMAND_LINE) {
        if let Err(error) = settings::remove_cli() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invite(space: &str, at: u64) -> WaitingInvite {
        serde_json::from_value(serde_json::json!({
            "id": "x", "kind": "collection", "fromName": "Alice", "space": space,
            "receivedAtMs": at
        }))
        .unwrap()
    }

    #[test]
    fn only_invites_after_the_first_look_are_told_of() {
        let mut seen = None;
        assert!(arrived(&mut seen, vec![invite("a", 1)]).is_empty());
        let new = arrived(&mut seen, vec![invite("b", 2), invite("a", 1)]);
        assert_eq!(
            new.iter().map(|i| i.space.as_str()).collect::<Vec<_>>(),
            ["b"]
        );
        assert!(arrived(&mut seen, vec![invite("b", 2)]).is_empty());
        // An older one coming into view, once a newer one was declined, is
        // not new; one sent again is.
        assert!(arrived(&mut seen, vec![invite("a", 1)]).is_empty());
        assert_eq!(arrived(&mut seen, vec![invite("a", 3)]).len(), 1);
    }

    #[test]
    fn a_first_look_at_none_tells_of_the_next() {
        let mut seen = None;
        assert!(arrived(&mut seen, Vec::new()).is_empty());
        assert_eq!(arrived(&mut seen, vec![invite("a", 1)]).len(), 1);
    }
}
