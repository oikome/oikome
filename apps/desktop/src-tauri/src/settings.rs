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

//! The app's own settings, kept for this Mac in the app's configuration
//! folder, and the commands Settings uses to show and change them.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

/// Where the command-line tool is linked: on every Mac's default `PATH`.
const CLI_LINK: &str = "/usr/local/bin/oikome";

#[derive(Deserialize, Serialize)]
struct Preferences {
    /// Closing the window leaves Oikome running in the menu bar.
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
    background: bool,
    launch_at_login: bool,
    cli_installed: bool,
}

fn cli_installed() -> bool {
    Path::new(CLI_LINK).exists()
}

/// `'…'` for `/bin/sh`.
fn shell_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// `"…"` for AppleScript.
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

/// Link the bundled `oikome` into `/usr/local/bin`. macOS asks for an
/// administrator's password in its own dialog; the app never sees it.
pub fn install_cli() -> Result<(), String> {
    if cli_installed() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let node = exe
        .parent()
        .map(|directory| directory.join("oikome"))
        .filter(|node| node.is_file())
        .ok_or_else(|| "The bundled command-line tool is missing.".to_string())?;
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
    #[cfg(not(target_os = "macos"))]
    {
        let _ = node;
        Err("The command-line tool can be installed on macOS only.".to_string())
    }
}

#[tauri::command]
pub fn info(app: AppHandle, state: State<'_, SettingsState>) -> Result<DesktopInfo, String> {
    Ok(DesktopInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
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
}
