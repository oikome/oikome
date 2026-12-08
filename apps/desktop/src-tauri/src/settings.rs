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

//! The app's own settings, kept for this computer in the app's
//! configuration folder, and the commands Settings uses to show and change
//! them.

#[cfg(target_os = "macos")]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

/// Where the command-line tool is linked on macOS: on every Mac's default
/// `PATH`.
#[cfg(target_os = "macos")]
const CLI_LINK: &str = "/usr/local/bin/oikome";

#[derive(Deserialize, Serialize)]
struct Preferences {
    /// Closing the window leaves Oikome running in the menu bar (the
    /// notification area on Windows).
    #[serde(default = "default_true")]
    background: bool,
    /// The first launch asked about the command-line tool.
    #[serde(default)]
    cli_prompted: bool,
    /// The first launch turned on launch at login; later launches leave the
    /// owner's choice alone.
    #[serde(default)]
    login_item_set: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            background: true,
            cli_prompted: false,
            login_item_set: false,
        }
    }
}

pub struct SettingsState {
    path: PathBuf,
    preferences: Mutex<Preferences>,
}

impl SettingsState {
    pub fn load(app: &AppHandle) -> Result<Self, String> {
        let directory = app
            .path()
            .app_config_dir()
            .map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let path = directory.join("settings.json");
        let preferences = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Ok(Self {
            path,
            preferences: Mutex::new(preferences),
        })
    }

    pub fn background(&self) -> bool {
        self.lock().background
    }

    pub fn should_prompt_cli(&self) -> bool {
        !self.lock().cli_prompted && !cli_installed()
    }

    pub fn mark_cli_prompted(&self) -> Result<(), String> {
        let mut preferences = self.lock();
        preferences.cli_prompted = true;
        self.save(&preferences)
    }

    /// True once, on the first launch: launch at login is on by default.
    pub fn first_login_item(&self) -> Result<bool, String> {
        let mut preferences = self.lock();
        if preferences.login_item_set {
            return Ok(false);
        }
        preferences.login_item_set = true;
        self.save(&preferences)?;
        Ok(true)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Preferences> {
        self.preferences
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, preferences: &Preferences) -> Result<(), String> {
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(
            &temporary,
            serde_json::to_vec(preferences).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        std::fs::rename(temporary, &self.path).map_err(|error| error.to_string())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopInfo {
    version: String,
    /// `macos` or `windows`, for the words Settings uses.
    platform: &'static str,
    background: bool,
    launch_at_login: bool,
    cli_installed: bool,
}

/// The bundled `oikome`, beside the app's own program.
fn bundled_cli() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    exe.parent()
        .map(|directory| directory.join(format!("oikome{}", std::env::consts::EXE_SUFFIX)))
        .filter(|node| node.is_file())
        .ok_or_else(|| "The bundled command-line tool is missing.".to_string())
}

#[cfg(target_os = "macos")]
fn cli_installed() -> bool {
    Path::new(CLI_LINK).exists()
}

/// On Windows the command is installed when the app's folder is on the
/// account's own `PATH`.
#[cfg(windows)]
fn cli_installed() -> bool {
    bundled_cli().is_ok_and(|node| {
        node.parent().is_some_and(|folder| {
            user_path::read().is_ok_and(|path| user_path::holds(&path, folder))
        })
    })
}

#[cfg(not(any(target_os = "macos", windows)))]
fn cli_installed() -> bool {
    false
}

/// `'…'` for `/bin/sh`.
#[cfg(target_os = "macos")]
fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `"…"` for AppleScript.
#[cfg(target_os = "macos")]
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

/// macOS: link the bundled `oikome` into `/usr/local/bin`. macOS asks for an
/// administrator's password in its own dialog; the app never sees it.
/// Windows: put the app's folder on the account's own `PATH`, which needs
/// no administrator; terminals opened afterwards find `oikome`.
pub fn install_cli() -> Result<(), String> {
    if cli_installed() {
        return Ok(());
    }
    let node = bundled_cli()?;
    #[cfg(target_os = "macos")]
    {
        let command = format!(
            "/bin/mkdir -p /usr/local/bin && /bin/ln -sf {} {CLI_LINK}",
            shell_quoted(&node.to_string_lossy())
        );
        let script = format!(
            "do shell script {} with administrator privileges",
            applescript_string(&command)
        );
        let status = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(script)
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() || !cli_installed() {
            return Err("The command-line tool was not installed.".to_string());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let folder = node
            .parent()
            .ok_or_else(|| "The app has no folder.".to_string())?;
        let path = user_path::read()?;
        user_path::write(&user_path::with(&path, folder))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = node;
        Err("The command-line tool can be installed on macOS and Windows only.".to_string())
    }
}

/// Windows: take the app's folder off the account's `PATH` again, as the
/// uninstaller asks (`--remove-command-line`).
#[cfg(windows)]
pub fn remove_cli() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = exe
        .parent()
        .ok_or_else(|| "The app has no folder.".to_string())?;
    let path = user_path::read()?;
    let without = user_path::without(&path, folder);
    if without != path {
        user_path::write(&without)?;
    }
    Ok(())
}

/// The account's own `PATH` (`HKEY_CURRENT_USER\Environment`), kept as
/// written: `%USERPROFILE%` and the like stay unexpanded.
#[cfg_attr(not(windows), allow(dead_code))]
mod user_path {
    use std::path::Path;

    fn same(entry: &str, folder: &Path) -> bool {
        let folder = folder.to_string_lossy();
        entry
            .trim()
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(folder.trim_end_matches('\\'))
    }

    /// Whether `path` lists `folder`.
    pub fn holds(path: &str, folder: &Path) -> bool {
        path.split(';').any(|entry| same(entry, folder))
    }

    /// `path` with `folder` added at the end, once.
    pub fn with(path: &str, folder: &Path) -> String {
        if holds(path, folder) {
            return path.to_string();
        }
        let path = path.trim_end_matches(';');
        let folder = folder.to_string_lossy();
        if path.is_empty() {
            folder.into_owned()
        } else {
            format!("{path};{folder}")
        }
    }

    /// `path` without `folder`, the other entries as they were.
    pub fn without(path: &str, folder: &Path) -> String {
        path.split(';')
            .filter(|entry| !same(entry, folder))
            .collect::<Vec<_>>()
            .join(";")
    }

    #[cfg(windows)]
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[cfg(windows)]
    pub fn read() -> Result<String, String> {
        use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA};
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_CURRENT_USER, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
        };
        let key = wide("Environment");
        let name = wide("Path");
        let mut buffer = vec![0_u16; 4096];
        loop {
            let mut bytes = (buffer.len() * 2) as u32;
            // SAFETY: the names are null-terminated and `buffer` holds
            // `bytes` bytes; the type is not asked for.
            let error = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            match error {
                0 => {
                    let length = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
                    return Ok(String::from_utf16_lossy(&buffer[..length]));
                }
                ERROR_FILE_NOT_FOUND => return Ok(String::new()),
                ERROR_MORE_DATA => buffer.resize((bytes as usize).div_ceil(2) + 1, 0),
                error => return Err(std::io::Error::from_raw_os_error(error as i32).to_string()),
            }
        }
    }

    /// Write `path` and tell running programs the environment changed, so
    /// terminals opened afterwards see it.
    #[cfg(windows)]
    pub fn write(path: &str) -> Result<(), String> {
        use windows_sys::Win32::System::Registry::{
            RegSetKeyValueW, HKEY_CURRENT_USER, REG_EXPAND_SZ,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
        };
        let key = wide("Environment");
        let name = wide("Path");
        let value = wide(path);
        // SAFETY: the names are null-terminated and `value` holds the size
        // given, its terminating null included.
        let error = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_EXPAND_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        };
        if error != 0 {
            return Err(std::io::Error::from_raw_os_error(error as i32).to_string());
        }
        let mut result = 0_usize;
        // SAFETY: the message's text is null-terminated and outlives the
        // call, which waits at most five seconds for each window.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                key.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                5_000,
                &mut result,
            )
        };
        Ok(())
    }
}

#[tauri::command]
pub fn info(app: AppHandle, state: State<'_, SettingsState>) -> Result<DesktopInfo, String> {
    Ok(DesktopInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS,
        background: state.background(),
        launch_at_login: app
            .autolaunch()
            .is_enabled()
            .map_err(|error| error.to_string())?,
        cli_installed: cli_installed(),
    })
}

#[tauri::command]
pub fn set_background(state: State<'_, SettingsState>, enabled: bool) -> Result<(), String> {
    let mut preferences = state.lock();
    preferences.background = enabled;
    state.save(&preferences)
}

#[tauri::command]
pub fn set_launch_at_login(app: AppHandle, enabled: bool) -> Result<(), String> {
    if enabled {
        app.autolaunch().enable()
    } else {
        app.autolaunch().disable()
    }
    .map_err(|error| error.to_string())
}

/// Async, so the password dialog does not hold up the window.
#[tauri::command]
pub async fn install_command_line(state: State<'_, SettingsState>) -> Result<(), String> {
    install_cli()?;
    state.mark_cli_prompted()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_link_command_quotes_the_path_for_the_shell_then_applescript() {
        let path = r#"/Users/a "b"/it's\Oikome.app/Contents/MacOS/oikome"#;
        let command = format!("/bin/ln -sf {} {CLI_LINK}", shell_quoted(path));
        assert_eq!(
            command,
            r#"/bin/ln -sf '/Users/a "b"/it'\''s\Oikome.app/Contents/MacOS/oikome' /usr/local/bin/oikome"#
        );
        assert_eq!(
            applescript_string(&command),
            r#""/bin/ln -sf '/Users/a \"b\"/it'\\''s\\Oikome.app/Contents/MacOS/oikome' /usr/local/bin/oikome""#
        );
    }

    #[test]
    fn the_app_folder_is_added_to_and_taken_off_the_path_once() {
        let folder = std::path::Path::new(r"C:\Users\a\AppData\Local\Oikome");
        let path = r"%USERPROFILE%\bin;C:\Tools\";
        let added = user_path::with(path, folder);
        assert_eq!(
            added,
            r"%USERPROFILE%\bin;C:\Tools\;C:\Users\a\AppData\Local\Oikome"
        );
        assert!(user_path::holds(&added, folder));
        assert_eq!(user_path::with(&added, folder), added);
        assert!(user_path::holds(
            r"c:\users\a\appdata\local\oikome\",
            folder
        ));
        assert_eq!(user_path::without(&added, folder), path);
        assert_eq!(user_path::with("", folder), folder.to_string_lossy());
    }
}
