//! Application settings Integration page, ported from `app_settings/integration.rs`, `startup.rs`, and
//! `integration.rs` (#2009). Reuses `sharex-app`'s XDG, launchd, and Linux file manager modules directly.

use std::path::{Path, PathBuf};

use nsh_core::prelude::*;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, section_heading, setting_toggle_row,
    setting_toggle_row_live,
};

use crate::{settings_task::hint_text, store_settings::headless};

pub use startup_impl::{SILENT_ARGUMENT, StartupState, StartupTarget};

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[path = "sys/startup/launchd.rs"]
pub mod launchd;
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
#[path = "sys/startup/xdg.rs"]
pub mod xdg;

pub mod startup {
    pub use super::StartupState;
    #[cfg(windows)]
    pub(crate) use super::startup_impl::windows_shortcut_target;
    pub use super::startup_impl::{appimage_variables, own_appimage, set, state};
}

mod startup_impl {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    pub const SILENT_ARGUMENT: &str = "-silent";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum StartupState {
        Disabled,
        DisabledByUser,
        Enabled,
        #[allow(dead_code)]
        DisabledByPolicy,
        #[allow(dead_code)]
        EnabledByPolicy,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct StartupTarget {
        pub path: PathBuf,
        pub case_insensitive: bool,
    }

    impl StartupTarget {
        pub fn matches(&self, program: &Path) -> bool {
            if self.case_insensitive {
                program.to_string_lossy().to_lowercase()
                    == self.path.to_string_lossy().to_lowercase()
            } else {
                program == self.path
            }
        }

        pub fn current() -> std::io::Result<Self> {
            let (appimage, appdir) = appimage_variables();
            let current = std::env::current_exe();
            let own = current
                .as_ref()
                .ok()
                .and_then(|exe| own_appimage(appimage, appdir, exe));
            let path = match own {
                Some(appimage) => appimage,
                None => match sharex_core::paths::launcher_path() {
                    Some(launcher) => launcher,
                    None => current?,
                },
            };
            Ok(Self {
                path,
                case_insensitive: cfg!(windows),
            })
        }
    }

    pub fn appimage_variables() -> (Option<OsString>, Option<OsString>) {
        if cfg!(all(unix, not(target_os = "macos"))) {
            (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR"))
        } else {
            (None, None)
        }
    }

    pub fn own_appimage(
        appimage: Option<OsString>,
        appdir: Option<OsString>,
        exe: &Path,
    ) -> Option<PathBuf> {
        let appimage = PathBuf::from(appimage?);
        let appdir = PathBuf::from(appdir?);
        if !appimage.is_absolute() || !appdir.is_absolute() {
            return None;
        }
        let appdir = appdir.canonicalize().ok()?;
        appdir.parent()?;
        let inside = exe.canonicalize().ok()?.starts_with(&appdir);
        (inside && appimage.metadata().ok()?.is_file()).then_some(appimage)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn sandboxed() -> bool {
        Path::new("/.flatpak-info").exists()
            || std::env::var_os("SNAP").is_some_and(|s| !s.is_empty())
    }

    pub fn state() -> Result<StartupState, String> {
        let target = StartupTarget::current().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        {
            let folder = super::launchd::folder().ok_or("no home folder")?;
            Ok(super::launchd::state_in(&folder, &target))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if sandboxed() {
                return Err(
                    "starting with the system is not available in a Flatpak or Snap sandbox yet"
                        .into(),
                );
            }
            let folder = super::xdg::folder().ok_or("no configuration folder")?;
            Ok(super::xdg::state_in(&folder, &target))
        }
        #[cfg(windows)]
        {
            windows_startup_state(&target)
        }
    }

    pub fn set(enable: bool) -> Result<(), String> {
        let target = StartupTarget::current().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        {
            let folder = super::launchd::folder().ok_or("no home folder")?;
            super::launchd::set_in(&folder, &target, enable).map_err(|e| e.to_string())
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if sandboxed() {
                return Err(
                    "starting with the system is not available in a Flatpak or Snap sandbox yet"
                        .into(),
                );
            }
            let folder = super::xdg::folder().ok_or("no configuration folder")?;
            super::xdg::set_in(&folder, &target, enable).map_err(|e| e.to_string())
        }
        #[cfg(windows)]
        {
            windows_startup_set(&target, enable)
        }
    }

    #[cfg(windows)]
    const STARTUP_SHORTCUT: &str = "ShareX.lnk";

    /// Platform operations for Windows startup shortcut + legacy `Run` management,
    /// factored behind a trait so ordering, ownership guards, and error paths are unit-tested.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) trait WindowsStartupOps {
        fn startup_shortcut_path(&self) -> Option<PathBuf>;
        fn file_exists(&self, path: &Path) -> bool;
        fn read_shortcut_target(&self, lnk: &Path) -> Option<String>;
        fn is_csharp_sharex(&self, exe: &str, own: &Path) -> bool;
        fn write_shortcut(&self, lnk: &Path, exe: &Path) -> Result<(), String>;
        fn remove_shortcut(&self, lnk: &Path) -> Result<(), String>;
        fn startup_folder_disabled_by_user(&self) -> bool;
        fn read_legacy_run_entry(&self) -> Option<String>;
        fn run_disabled_by_user(&self) -> bool;
        fn delete_legacy_run_entry(&self) -> Result<(), String>;
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn windows_startup_state_with(
        target: &StartupTarget,
        ops: &dyn WindowsStartupOps,
    ) -> Result<StartupState, String> {
        if let Some(lnk) = ops.startup_shortcut_path()
            && let Some(exe) = ops.read_shortcut_target(&lnk)
            && target.matches(Path::new(&exe))
        {
            return Ok(if ops.startup_folder_disabled_by_user() {
                StartupState::DisabledByUser
            } else {
                StartupState::Enabled
            });
        }
        if let Some(cmd) = ops.read_legacy_run_entry()
            && crate::csharp_takeover::command_program(&cmd)
                .is_some_and(|prog| target.matches(Path::new(prog)))
        {
            return Ok(if ops.run_disabled_by_user() {
                StartupState::DisabledByUser
            } else {
                StartupState::Enabled
            });
        }
        Ok(StartupState::Disabled)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn windows_startup_set_with(
        target: &StartupTarget,
        enable: bool,
        ops: &dyn WindowsStartupOps,
    ) -> Result<(), String> {
        if !enable {
            if let Some(lnk) = ops.startup_shortcut_path()
                && let Some(existing) = ops.read_shortcut_target(&lnk)
                && target.matches(Path::new(&existing))
            {
                ops.remove_shortcut(&lnk)?;
            }
            if let Some(cmd) = ops.read_legacy_run_entry()
                && crate::csharp_takeover::command_program(&cmd)
                    .is_some_and(|prog| target.matches(Path::new(prog)))
            {
                ops.delete_legacy_run_entry()?;
            }
            return Ok(());
        }

        let lnk = ops
            .startup_shortcut_path()
            .ok_or("Startup folder not found")?;

        // Refuse to overwrite an existing Startup/ShareX.lnk unless it belongs to us or a
        // confirmed C# ShareX installation.
        if ops.file_exists(&lnk) || ops.read_shortcut_target(&lnk).is_some() {
            let owned = ops.read_shortcut_target(&lnk).is_some_and(|existing| {
                target.matches(Path::new(&existing))
                    || ops.is_csharp_sharex(&existing, &target.path)
            });
            if !owned {
                return Err("refusing to overwrite unrelated startup shortcut".into());
            }
        }

        // Write and verify the replacement Startup/ShareX.lnk BEFORE retiring any legacy
        // HKCU\...\Run\ShareX entry so a failed write never loses the user's prior login entry.
        ops.write_shortcut(&lnk, &target.path)?;
        match ops.read_shortcut_target(&lnk) {
            Some(after) if target.matches(Path::new(&after)) => {}
            _ => return Err("startup shortcut verification failed".into()),
        }
        if ops.startup_folder_disabled_by_user() {
            return Err("startup shortcut is disabled in Windows Startup Apps".into());
        }

        // Retire the old ShareX entry only when its executable belongs to us or C# ShareX.
        if let Some(cmd) = ops.read_legacy_run_entry()
            && crate::csharp_takeover::command_program(&cmd).is_some_and(|prog| {
                target.matches(Path::new(prog)) || ops.is_csharp_sharex(prog, &target.path)
            })
        {
            ops.delete_legacy_run_entry()?;
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) fn windows_startup_shortcut_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("Startup")
                .join(STARTUP_SHORTCUT),
        )
    }

    #[cfg(windows)]
    pub(crate) fn windows_shortcut_target(lnk: &Path) -> Option<String> {
        if !lnk.is_file() {
            return None;
        }
        let escaped = lnk.to_string_lossy().replace('\'', "''");
        let script =
            format!("(New-Object -ComObject WScript.Shell).CreateShortcut('{escaped}').TargetPath");
        let out = sharex_core::sys::hidden_command("powershell")
            .stdin(std::process::Stdio::null())
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let target = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!target.is_empty()).then_some(target)
    }

    #[cfg(windows)]
    fn windows_startup_approved_disabled(subkey: &str, value_name: &str) -> bool {
        let key = format!(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{subkey}"
        );
        let out = sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args(["query", &key, "/v", value_name])
            .output();
        let Ok(out) = out else { return false };
        if !out.status.success() {
            return false;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(hex) = stdout.lines().find_map(|l| l.split("REG_BINARY").nth(1)) {
            let hex = hex.trim();
            if hex.len() >= 2 {
                if let Ok(first) = u8::from_str_radix(&hex[..2], 16) {
                    return first != 0x02 && first != 0x06;
                }
            }
        }
        false
    }

    #[cfg(windows)]
    fn windows_read_legacy_run_entry() -> Option<String> {
        let out = sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "ShareX",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        stdout.lines().find_map(|line| {
            line.split("REG_SZ")
                .nth(1)
                .or_else(|| line.split("REG_EXPAND_SZ").nth(1))
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        })
    }

    #[cfg(windows)]
    fn windows_delete_legacy_run_entry() -> Result<(), String> {
        let out = sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "ShareX",
                "/f",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let msg = if !stderr.is_empty() { stderr } else { stdout };
            Err(if msg.is_empty() {
                "failed to delete legacy Run\\ShareX entry".into()
            } else {
                msg
            })
        }
    }

    #[cfg(windows)]
    struct WindowsOsStartupOps;

    #[cfg(windows)]
    impl WindowsStartupOps for WindowsOsStartupOps {
        fn startup_shortcut_path(&self) -> Option<PathBuf> {
            windows_startup_shortcut_path()
        }

        fn file_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn read_shortcut_target(&self, lnk: &Path) -> Option<String> {
            windows_shortcut_target(lnk)
        }

        fn is_csharp_sharex(&self, exe: &str, own: &Path) -> bool {
            crate::csharp_takeover::sys_reads()
                .is_some_and(|reads| crate::csharp_takeover::is_csharp_sharex(&*reads, exe, own))
        }

        fn write_shortcut(&self, lnk: &Path, exe: &Path) -> Result<(), String> {
            if let Some(parent) = lnk.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let lnk_esc = lnk.to_string_lossy().replace('\'', "''");
            let exe_esc = exe.to_string_lossy().replace('\'', "''");
            let work_esc = exe
                .parent()
                .map(|p| p.to_string_lossy().replace('\'', "''"))
                .unwrap_or_default();
            let script = format!(
                "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk_esc}');$s.TargetPath='{exe_esc}';$s.Arguments='{SILENT_ARGUMENT}';$s.WorkingDirectory='{work_esc}';$s.Save()"
            );
            let out = sharex_core::sys::hidden_command("powershell")
                .stdin(std::process::Stdio::null())
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
            }
            Ok(())
        }

        fn remove_shortcut(&self, lnk: &Path) -> Result<(), String> {
            std::fs::remove_file(lnk).map_err(|e| e.to_string())
        }

        fn startup_folder_disabled_by_user(&self) -> bool {
            windows_startup_approved_disabled("StartupFolder", STARTUP_SHORTCUT)
        }

        fn read_legacy_run_entry(&self) -> Option<String> {
            windows_read_legacy_run_entry()
        }

        fn run_disabled_by_user(&self) -> bool {
            windows_startup_approved_disabled("Run", "ShareX")
        }

        fn delete_legacy_run_entry(&self) -> Result<(), String> {
            windows_delete_legacy_run_entry()
        }
    }

    #[cfg(windows)]
    fn windows_startup_state(target: &StartupTarget) -> Result<StartupState, String> {
        windows_startup_state_with(target, &WindowsOsStartupOps)
    }

    #[cfg(windows)]
    fn windows_startup_set(target: &StartupTarget, enable: bool) -> Result<(), String> {
        windows_startup_set_with(target, enable, &WindowsOsStartupOps)
    }
}

use crate::settings_file_manager as file_manager;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Firefox,
}

impl Browser {
    fn store_url(self) -> &'static str {
        match self {
            Browser::Chrome => {
                "https://chrome.google.com/webstore/detail/sharex/nlkoigbdolhchiicbonbihbphgamnaoc"
            }
            Browser::Firefox => "https://addons.mozilla.org/en-US/firefox/addon/sharex/",
        }
    }

    fn host_name(self) -> &'static str {
        match self {
            Browser::Chrome => "com.getsharex.sharex",
            Browser::Firefox => "ShareX",
        }
    }

    fn asset(self) -> &'static str {
        match self {
            Browser::Chrome => {
                include_str!("../../sharex-native-messaging-host/assets/host-manifest-chrome.json")
            }
            Browser::Firefox => {
                include_str!("../../sharex-native-messaging-host/assets/host-manifest-firefox.json")
            }
        }
    }
}

fn startup_section_title() -> &'static str {
    if cfg!(windows) {
        tr(m::ApplicationSettingsWindow_Windows)
    } else {
        tr(m::ApplicationSettingsWindow_System)
    }
}

fn startup_default_label() -> &'static str {
    if cfg!(windows) {
        tr(m::ApplicationSettingsForm_cbStartWithWindows_Text)
    } else {
        tr(m::StartScreen_RunAtLogin)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct StartupUi {
    pub(crate) checked: bool,
    pub(crate) enabled: bool,
    pub(crate) label: String,
}

pub(crate) fn read_startup_ui(checked_before: bool) -> StartupUi {
    if headless() {
        return StartupUi {
            checked: false,
            enabled: false,
            label: startup_default_label().to_owned(),
        };
    }
    startup_ui_for(startup::state(), checked_before, cfg!(windows))
}

/// The run-at-login row for the system's `state` (GPUI `startup::option`): checked when the system runs ShareX at
/// login, switchable only when the user can change it, and worded after who holds it.
pub(crate) fn startup_ui_for(
    state: Result<startup::StartupState, String>,
    checked_before: bool,
    windows: bool,
) -> StartupUi {
    let default_label = if windows {
        tr(m::ApplicationSettingsForm_cbStartWithWindows_Text)
    } else {
        tr(m::StartScreen_RunAtLogin)
    };
    match state {
        Err(_) => StartupUi {
            checked: checked_before,
            enabled: false,
            label: default_label.to_owned(),
        },
        Ok(state) => {
            let checked = matches!(
                state,
                startup::StartupState::Enabled | startup::StartupState::EnabledByPolicy
            );
            let (enabled, label) = match state {
                startup::StartupState::DisabledByUser if windows => (
                    false,
                    tr(m::ApplicationSettingsForm_cbStartWithWindows_DisabledByUser_Text)
                        .to_owned(),
                ),
                startup::StartupState::DisabledByUser => (
                    false,
                    tr(m::ApplicationSettingsWindow_StartupDisabledInSystemSettings).to_owned(),
                ),
                startup::StartupState::DisabledByPolicy => (
                    false,
                    tr(m::ApplicationSettingsForm_cbStartWithWindows_DisabledByPolicy_Text)
                        .to_owned(),
                ),
                startup::StartupState::EnabledByPolicy => (
                    false,
                    tr(m::ApplicationSettingsForm_cbStartWithWindows_EnabledByPolicy_Text)
                        .to_owned(),
                ),
                startup::StartupState::Enabled | startup::StartupState::Disabled => {
                    (true, default_label.to_owned())
                }
            };
            StartupUi {
                checked,
                enabled,
                label,
            }
        }
    }
}

fn native_messaging_targets(browser: Browser) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let Some(home) = dirs::home_dir() else {
        return (Vec::new(), Vec::new());
    };
    native_messaging_targets_in(&home, cfg!(target_os = "macos"), browser)
}

/// The manifests of `browser` under `home`: every place one can be (to clear them), and those of the browsers that
/// are installed (to write). Chrome on Linux always has the Google Chrome folder; macOS goes by the browser's folder.
fn native_messaging_targets_in(
    home: &Path,
    macos: bool,
    browser: Browser,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let file = format!("{}.json", browser.host_name());
    if macos {
        let support = home.join("Library/Application Support");
        match browser {
            Browser::Chrome => {
                let folders = [
                    "Google/Chrome",
                    "Chromium",
                    "BraveSoftware/Brave-Browser",
                    "Microsoft Edge",
                ];
                let all: Vec<PathBuf> = folders
                    .iter()
                    .map(|f| support.join(f).join("NativeMessagingHosts").join(&file))
                    .collect();
                let targets: Vec<PathBuf> = folders
                    .iter()
                    .map(|f| support.join(f))
                    .filter(|d| d.is_dir())
                    .map(|d| d.join("NativeMessagingHosts").join(&file))
                    .collect();
                (all, targets)
            }
            Browser::Firefox => {
                let m = support.join("Mozilla/NativeMessagingHosts").join(&file);
                let targets = if support.join("Firefox").is_dir() {
                    vec![m.clone()]
                } else {
                    Vec::new()
                };
                (vec![m], targets)
            }
        }
    } else {
        match browser {
            Browser::Chrome => {
                let cfg = home.join(".config");
                let folders = [
                    "google-chrome",
                    "chromium",
                    "BraveSoftware/Brave-Browser",
                    "microsoft-edge",
                ];
                let all: Vec<PathBuf> = folders
                    .iter()
                    .map(|f| cfg.join(f).join("NativeMessagingHosts").join(&file))
                    .collect();
                let targets: Vec<PathBuf> = folders
                    .iter()
                    .enumerate()
                    .filter(|(i, f)| *i == 0 || cfg.join(f).is_dir())
                    .map(|(_, f)| cfg.join(f).join("NativeMessagingHosts").join(&file))
                    .collect();
                (all, targets)
            }
            Browser::Firefox => {
                let m = home.join(".mozilla/native-messaging-hosts").join(&file);
                (vec![m.clone()], vec![m])
            }
        }
    }
}

fn current_nm_host() -> Result<PathBuf, String> {
    let (appimage, appdir) = startup::appimage_variables();
    let is_appimage = std::env::current_exe()
        .ok()
        .and_then(|exe| startup::own_appimage(appimage, appdir, &exe))
        .is_some();
    if is_appimage {
        return Err(
            "Browser extension support is not available when ShareX runs as an AppImage.".into(),
        );
    }
    if Path::new("/.flatpak-info").exists()
        || std::env::var_os("SNAP").is_some_and(|s| !s.is_empty())
    {
        return Err(
            "Browser extension support is not available in a Flatpak or Snap sandbox.".into(),
        );
    }
    let exe = sharex_core::paths::effective_executable_path()
        .ok_or("the path of the program is not known")?;
    let host = exe.with_file_name(format!(
        "sharex-native-messaging-host{}",
        std::env::consts::EXE_SUFFIX
    ));
    if !host.is_file() {
        return Err(format!("File not found: {}", host.display()));
    }
    Ok(host)
}

fn manifest_points_at(manifest: &Path, browser: Browser, host: &Path) -> bool {
    if !std::fs::symlink_metadata(manifest).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    value["name"] == browser.host_name()
        && value["path"].as_str().is_some_and(|p| Path::new(p) == host)
}

pub(crate) fn browser_enabled(browser: Browser) -> bool {
    if headless() {
        return false;
    }
    if cfg!(windows) {
        return windows_browser_enabled(browser);
    }
    let Ok(host) = current_nm_host() else {
        return false;
    };
    let (_, targets) = native_messaging_targets(browser);
    !targets.is_empty()
        && targets
            .iter()
            .all(|m| manifest_points_at(m, browser, &host))
}

pub(crate) fn set_browser(browser: Browser, on: bool) -> Result<(), String> {
    if headless() {
        return Ok(());
    }
    if cfg!(windows) {
        return windows_set_browser(browser, on);
    }
    let host = match current_nm_host() {
        Ok(h) => h,
        Err(_) if !on => PathBuf::new(),
        Err(e) => return Err(e),
    };
    let (all, targets) = native_messaging_targets(browser);
    write_browser_manifests(browser, on, &host, all, targets)
}

/// Clears the manifests of `browser` and, when `on`, writes `host` into those of the installed browsers (GPUI
/// `native_messaging::set`). No installed browser is "Chrome/Firefox not found".
fn write_browser_manifests(
    browser: Browser,
    on: bool,
    host: &Path,
    all: Vec<PathBuf>,
    targets: Vec<PathBuf>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    let mut not_removed = Vec::new();
    for m in all {
        if std::fs::symlink_metadata(&m).is_ok_and(|meta| meta.is_file())
            && let Err(e) = std::fs::remove_file(&m)
        {
            errors.push(format!("Removing {} failed: {e}", m.display()));
            not_removed.push(m);
        }
    }
    if on && targets.is_empty() {
        let msg = match browser {
            Browser::Chrome => tr(m::IntegrationHelpers_ChromeNotFound),
            Browser::Firefox => tr(m::IntegrationHelpers_FirefoxNotFound),
        };
        errors.insert(0, msg.to_owned());
    } else if on {
        let mut manifest: serde_json::Value =
            serde_json::from_str(browser.asset()).expect("manifest asset");
        manifest["path"] = serde_json::Value::String(host.to_string_lossy().into_owned());
        let mut contents = serde_json::to_string_pretty(&manifest).expect("manifest json");
        contents.push('\n');
        for m in targets.iter().filter(|m| !not_removed.contains(m)) {
            if let Some(parent) = m.parent()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                errors.push(format!("Writing {} failed: {e}", m.display()));
                continue;
            }
            if let Err(e) = std::fs::write(m, &contents) {
                errors.push(format!("Writing {} failed: {e}", m.display()));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(windows)]
fn browser_reg_key(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => r"HKCU\SOFTWARE\Google\Chrome\NativeMessagingHosts\com.getsharex.sharex",
        Browser::Firefox => r"HKCU\SOFTWARE\Mozilla\NativeMessagingHosts\ShareX",
    }
}

#[cfg(windows)]
fn browser_manifest_path(browser: Browser) -> Option<PathBuf> {
    let exe = sharex_core::paths::effective_executable_path()?;
    let name = match browser {
        Browser::Chrome => "host-manifest-chrome.json",
        Browser::Firefox => "host-manifest-firefox.json",
    };
    Some(exe.with_file_name(name))
}

#[cfg(not(windows))]
fn windows_browser_enabled(_: Browser) -> bool {
    false
}

#[cfg(windows)]
fn windows_browser_enabled(browser: Browser) -> bool {
    let Some(manifest) = browser_manifest_path(browser) else {
        return false;
    };
    let Ok(out) = sharex_core::sys::hidden_command("reg")
        .stdin(std::process::Stdio::null())
        .args(["query", browser_reg_key(browser), "/ve"])
        .output()
    else {
        return false;
    };
    out.status.success()
        && String::from_utf8_lossy(&out.stdout).contains(&*manifest.to_string_lossy())
        && manifest.is_file()
}

#[cfg(not(windows))]
fn windows_set_browser(_: Browser, _: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
fn windows_set_browser(browser: Browser, on: bool) -> Result<(), String> {
    let key = browser_reg_key(browser);
    let _ = sharex_core::sys::hidden_command("reg")
        .stdin(std::process::Stdio::null())
        .args(["delete", key, "/f"])
        .output();
    if on && let Some(manifest) = browser_manifest_path(browser) {
        let out = sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args([
                "add",
                key,
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                &manifest.to_string_lossy(),
                "/f",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fm_homes() -> Option<file_manager::Homes> {
    Some(file_manager::Homes {
        data: dirs::data_dir()?,
        config: dirs::config_dir()?,
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fm_labels() -> file_manager::Labels {
    file_manager::Labels {
        upload: tr(m::IntegrationHelpers_UploadWithShareX).to_owned(),
        edit_image: tr(m::IntegrationHelpers_EditWithShareX).to_owned(),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fm_exe() -> Result<PathBuf, String> {
    if Path::new("/.flatpak-info").exists() {
        return Err("File manager entries are not available in a Flatpak sandbox.".into());
    }
    let (appimage, appdir) = startup::appimage_variables();
    if let Ok(exe) = std::env::current_exe()
        && let Some(app) = startup::own_appimage(appimage, appdir, &exe)
    {
        return Ok(app);
    }
    if let Some(launcher) = sharex_core::paths::launcher_path() {
        return Ok(launcher);
    }
    std::env::current_exe().map_err(|e| e.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fm_enabled(action: file_manager::Action) -> bool {
    if headless() {
        return false;
    }
    let (Some(homes), Ok(exe)) = (fm_homes(), fm_exe()) else {
        return false;
    };
    file_manager::is_on(&homes, &exe, action)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn fm_set(action: file_manager::Action, on: bool) -> Result<(), String> {
    if headless() {
        return Ok(());
    }
    let homes = fm_homes().ok_or("No data or config folder found.")?;
    let exe = match fm_exe() {
        Ok(exe) => exe,
        Err(_) if !on => PathBuf::new(),
        Err(e) => return Err(e),
    };
    file_manager::set(
        &homes,
        &exe,
        &fm_labels(),
        action,
        on,
        &file_manager::Detect::system(),
    )
}

#[cfg(windows)]
fn windows_shell_keys(menu: usize) -> Vec<(&'static str, &'static str, String)> {
    let exe = sharex_core::paths::effective_executable_path()
        .map(|p| format!("\"{}\"", p.display()))
        .unwrap_or_default();
    match menu {
        0 => vec![
            (
                r"HKCU\Software\Classes\*\shell\ShareX",
                tr(m::IntegrationHelpers_UploadWithShareX),
                format!("{exe} \"%1\""),
            ),
            (
                r"HKCU\Software\Classes\Directory\shell\ShareX",
                tr(m::IntegrationHelpers_UploadWithShareX),
                format!("{exe} \"%1\""),
            ),
        ],
        1 => vec![(
            r"HKCU\Software\Classes\SystemFileAssociations\image\shell\ShareXImageEditor",
            tr(m::IntegrationHelpers_EditWithShareX),
            format!("{exe} -ImageEditor \"%1\""),
        )],
        _ => vec![(
            r"HKCU\Software\Classes\SystemFileAssociations\image\shell\ShareXPhotoEditor",
            tr(m::IntegrationHelpers_EditWithShareXPhotoEditor),
            format!("{exe} -PhotoEditor \"%1\""),
        )],
    }
}

#[cfg(windows)]
pub(crate) fn windows_shell_enabled(menu: usize) -> bool {
    if headless() {
        return false;
    }
    windows_shell_keys(menu).iter().all(|(key, _, cmd)| {
        let cmd_key = format!(r"{key}\command");
        sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args(["query", &cmd_key, "/ve"])
            .output()
            .is_ok_and(|o| {
                o.status.success() && String::from_utf8_lossy(&o.stdout).contains(cmd.as_str())
            })
    })
}

#[cfg(windows)]
pub(crate) fn windows_shell_set(menu: usize, on: bool) {
    if headless() {
        return;
    }
    for (key, desc, cmd) in windows_shell_keys(menu) {
        let _ = sharex_core::sys::hidden_command("reg")
            .stdin(std::process::Stdio::null())
            .args(["delete", key, "/f"])
            .output();
        if on {
            let _ = sharex_core::sys::hidden_command("reg")
                .stdin(std::process::Stdio::null())
                .args(["add", key, "/ve", "/t", "REG_SZ", "/d", desc, "/f"])
                .output();
            let cmd_key = format!(r"{key}\command");
            let _ = sharex_core::sys::hidden_command("reg")
                .stdin(std::process::Stdio::null())
                .args(["add", &cmd_key, "/ve", "/t", "REG_SZ", "/d", &cmd, "/f"])
                .output();
        }
    }
}

#[cfg(windows)]
fn windows_send_to_shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("SendTo")
            .join("ShareX.lnk"),
    )
}

#[cfg(windows)]
pub(crate) fn windows_send_to_enabled() -> bool {
    if headless() {
        return false;
    }
    let Some(lnk) = windows_send_to_shortcut_path() else {
        return false;
    };
    if !lnk.is_file() {
        return false;
    }
    let Some(exe) = sharex_core::paths::effective_executable_path() else {
        return false;
    };
    let escaped = lnk.to_string_lossy().replace('\'', "''");
    let script =
        format!("(New-Object -ComObject WScript.Shell).CreateShortcut('{escaped}').TargetPath");
    let Ok(out) = sharex_core::sys::hidden_command("powershell")
        .stdin(std::process::Stdio::null())
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let target = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    target.eq_ignore_ascii_case(&exe.to_string_lossy())
}

#[cfg(windows)]
pub(crate) fn windows_set_send_to(on: bool) -> Result<(), String> {
    if headless() {
        return Ok(());
    }
    let lnk = windows_send_to_shortcut_path().ok_or("SendTo folder not found")?;
    if !on {
        if lnk.is_file() {
            std::fs::remove_file(&lnk).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let exe = sharex_core::paths::effective_executable_path().ok_or("executable path not found")?;
    if let Some(parent) = lnk.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let lnk_esc = lnk.to_string_lossy().replace('\'', "''");
    let exe_esc = exe.to_string_lossy().replace('\'', "''");
    let work_esc = exe
        .parent()
        .map(|p| p.to_string_lossy().replace('\'', "''"))
        .unwrap_or_default();
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk_esc}');$s.TargetPath='{exe_esc}';$s.WorkingDirectory='{work_esc}';$s.Save()"
    );
    let out = sharex_core::sys::hidden_command("powershell")
        .stdin(std::process::Stdio::null())
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(())
}

/// The Integration settings page.
pub(crate) fn integration_page(t: ShareXTheme) -> View {
    let error = signal(String::new());
    let startup_ui = signal(read_startup_ui(false));
    let chrome_on = signal(browser_enabled(Browser::Chrome));
    let firefox_on = signal(browser_enabled(Browser::Firefox));

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut startup_card = card(t)
        .child(section_heading(t, startup_section_title()))
        .child(
            view()
                .opacity(move || {
                    if startup_ui.get().enabled || headless() {
                        1.0_f32
                    } else {
                        0.45_f32
                    }
                })
                .child(setting_toggle_row_live(
                    t,
                    move || startup_ui.get().label,
                    move || startup_ui.get().checked,
                    move |on| {
                        error.set(String::new());
                        let now = startup_ui.get_untracked();
                        if !now.enabled {
                            return;
                        }
                        if !headless()
                            && let Err(e) = startup::set(on)
                        {
                            error.set(e);
                        }
                        if headless() {
                            startup_ui.update(|u| u.checked = on);
                        } else {
                            startup_ui.set(read_startup_ui(now.checked));
                        }
                    },
                )),
        );

    #[cfg(windows)]
    {
        let win_upload = signal(windows_shell_enabled(0));
        let win_image = signal(windows_shell_enabled(1));
        let win_photo = signal(windows_shell_enabled(2));
        let win_send_to = signal(windows_send_to_enabled());
        startup_card = startup_card
            .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_ShowUploadWithShareXButtonInWindowsExplorerContextMenu), move || win_upload.get(), move |on| {
                win_upload.set(on);
                windows_shell_set(0, on);
            }))
            .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_ShowEditWithShareXButtonInWindowsExplorerContextMenu), move || win_image.get(), move |on| {
                win_image.set(on);
                windows_shell_set(1, on);
            }))
            .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_ShowEditWithShareXPhotoEditorButtonInWindowsExplorerContextMenu), move || win_photo.get(), move |on| {
                win_photo.set(on);
                windows_shell_set(2, on);
            }))
            .child(setting_toggle_row(t, tr(m::ApplicationSettingsWindow_ShowShareXInSendToMenu), move || win_send_to.get(), move |on| {
                error.set(String::new());
                win_send_to.set(on);
                if let Err(e) = windows_set_send_to(on) {
                    error.set(e);
                }
            }));
    }

    let browser_card = move |title: sharex_l10n::Key,
                             enable_key: sharex_l10n::Key,
                             install_key: sharex_l10n::Key,
                             state: Signal<bool>,
                             browser: Browser| {
        card(t)
            .child(section_heading(t, tr(title)))
            .child(setting_toggle_row(
                t,
                tr(enable_key),
                move || state.get(),
                move |on| {
                    error.set(String::new());
                    state.set(on);
                    if let Err(e) = set_browser(browser, on) {
                        error.set(e);
                        if on {
                            state.set(false);
                        }
                    }
                },
            ))
            .child(
                view()
                    .flex_row()
                    .child(action_button(
                        t,
                        tr(install_key),
                        ActionVariant::Secondary,
                        move || {
                            if state.get_untracked() && !headless() {
                                sharex_core::shell::open_url(browser.store_url());
                            }
                        },
                    ))
                    .opacity(move || if state.get() { 1.0_f32 } else { 0.45_f32 }),
            )
    };

    let mut page = view()
        .gap_4()
        .child(section_heading(
            t,
            tr(m::ApplicationSettingsWindow_Integration),
        ))
        .child(startup_card)
        .child(browser_card(
            m::ApplicationSettingsWindow_ChromeExtension,
            m::ApplicationSettingsWindow_EnableChromeExtensionSupport,
            m::ApplicationSettingsWindow_InstallShareXChromeExtension,
            chrome_on,
            Browser::Chrome,
        ))
        .child(browser_card(
            m::ApplicationSettingsWindow_FirefoxAddon,
            m::ApplicationSettingsWindow_EnableFirefoxAddonSupport,
            m::ApplicationSettingsWindow_InstallShareXFirefoxAddon,
            firefox_on,
            Browser::Firefox,
        ));

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let labels = fm_labels();
        let fm_upload = signal(fm_enabled(file_manager::Action::Upload));
        let fm_edit = signal(fm_enabled(file_manager::Action::EditImage));
        page = page.child(
            card(t)
                .child(section_heading(
                    t,
                    tr(m::ApplicationSettingsWindow_FileManagers),
                ))
                .child(setting_toggle_row(
                    t,
                    labels.upload,
                    move || fm_upload.get(),
                    move |on| {
                        error.set(String::new());
                        fm_upload.set(on);
                        if let Err(e) = fm_set(file_manager::Action::Upload, on) {
                            error.set(e);
                            if on {
                                fm_upload.set(false);
                            }
                        }
                    },
                ))
                .child(setting_toggle_row(
                    t,
                    labels.edit_image,
                    move || fm_edit.get(),
                    move |on| {
                        error.set(String::new());
                        fm_edit.set(on);
                        if let Err(e) = fm_set(file_manager::Action::EditImage, on) {
                            error.set(e);
                            if on {
                                fm_edit.set(false);
                            }
                        }
                    },
                )),
        );
    }

    page.child(when(
        move || !error.get().is_empty(),
        move || card(t).child(hint_text(t, move || error.get())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use startup::StartupState as S;

    /// A scratch folder that goes away with the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("sharex-nsh-int-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_run_at_login_row_follows_the_system_state() {
        let on = startup_ui_for(Ok(S::Enabled), false, false);
        assert!(on.checked && on.enabled);
        assert_eq!(on.label, tr(m::StartScreen_RunAtLogin));

        let off = startup_ui_for(Ok(S::Disabled), true, false);
        assert!(!off.checked && off.enabled);

        let held = startup_ui_for(Ok(S::DisabledByUser), false, false);
        assert!(!held.checked && !held.enabled);
        assert_eq!(
            held.label,
            tr(m::ApplicationSettingsWindow_StartupDisabledInSystemSettings)
        );

        let task_manager = startup_ui_for(Ok(S::DisabledByUser), false, true);
        assert!(!task_manager.enabled);
        assert_eq!(
            task_manager.label,
            tr(m::ApplicationSettingsForm_cbStartWithWindows_DisabledByUser_Text)
        );

        let policy_off = startup_ui_for(Ok(S::DisabledByPolicy), true, true);
        assert!(!policy_off.enabled);
        assert_eq!(
            policy_off.label,
            tr(m::ApplicationSettingsForm_cbStartWithWindows_DisabledByPolicy_Text)
        );

        let policy_on = startup_ui_for(Ok(S::EnabledByPolicy), false, true);
        assert!(policy_on.checked && !policy_on.enabled);
        assert_eq!(
            policy_on.label,
            tr(m::ApplicationSettingsForm_cbStartWithWindows_EnabledByPolicy_Text)
        );

        // An unreadable state keeps the check and cannot be changed.
        let unreadable = startup_ui_for(Err("no".into()), true, false);
        assert!(unreadable.checked && !unreadable.enabled);
        assert_eq!(unreadable.label, tr(m::StartScreen_RunAtLogin));
    }

    #[test]
    fn chrome_on_linux_always_has_the_google_chrome_folder_but_macos_goes_by_the_browser() {
        let scratch = Scratch::new("targets");
        let (all, targets) = native_messaging_targets_in(&scratch.0, false, Browser::Chrome);
        assert_eq!(all.len(), 4);
        assert_eq!(targets.len(), 1);
        assert!(targets[0].starts_with(scratch.0.join(".config/google-chrome")));

        let (_, none) = native_messaging_targets_in(&scratch.0, true, Browser::Chrome);
        assert!(none.is_empty());
        let (_, no_firefox) = native_messaging_targets_in(&scratch.0, true, Browser::Firefox);
        assert!(no_firefox.is_empty());

        std::fs::create_dir_all(scratch.0.join("Library/Application Support/Chromium")).unwrap();
        let (_, chromium) = native_messaging_targets_in(&scratch.0, true, Browser::Chrome);
        assert_eq!(chromium.len(), 1);
        assert!(chromium[0].starts_with(scratch.0.join("Library/Application Support/Chromium")));
    }

    #[test]
    fn a_missing_browser_is_reported_and_an_installed_one_gets_the_host() {
        let scratch = Scratch::new("write");
        let host = scratch.0.join("sharex-native-messaging-host");

        let (all, targets) = native_messaging_targets_in(&scratch.0, true, Browser::Chrome);
        let err = write_browser_manifests(Browser::Chrome, true, &host, all, targets).unwrap_err();
        assert!(
            err.contains(tr(m::IntegrationHelpers_ChromeNotFound)),
            "{err}"
        );
        let (all, targets) = native_messaging_targets_in(&scratch.0, true, Browser::Firefox);
        let err = write_browser_manifests(Browser::Firefox, true, &host, all, targets).unwrap_err();
        assert!(
            err.contains(tr(m::IntegrationHelpers_FirefoxNotFound)),
            "{err}"
        );

        std::fs::create_dir_all(scratch.0.join("Library/Application Support/Google/Chrome"))
            .unwrap();
        let (all, targets) = native_messaging_targets_in(&scratch.0, true, Browser::Chrome);
        write_browser_manifests(Browser::Chrome, true, &host, all.clone(), targets.clone())
            .unwrap();
        assert!(manifest_points_at(&targets[0], Browser::Chrome, &host));
        write_browser_manifests(Browser::Chrome, false, &host, all, targets.clone()).unwrap();
        assert!(!targets[0].exists());
    }

    struct FakeWindowsStartup {
        shortcut_path: PathBuf,
        shortcut_exists: std::cell::Cell<bool>,
        shortcut_target: std::cell::RefCell<Option<String>>,
        csharp_exes: Vec<String>,
        write_error: Option<String>,
        /// Optional override target written instead of `exe`, to simulate verification mismatch.
        write_result_target: Option<String>,
        startup_folder_disabled: std::cell::Cell<bool>,
        legacy_run: std::cell::RefCell<Option<String>>,
        run_disabled: std::cell::Cell<bool>,
        delete_run_error: Option<String>,
        write_calls: std::cell::Cell<usize>,
        delete_run_calls: std::cell::Cell<usize>,
    }

    impl FakeWindowsStartup {
        fn new() -> Self {
            Self {
                shortcut_path: PathBuf::from(
                    r"C:\Users\Test\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\ShareX.lnk",
                ),
                shortcut_exists: std::cell::Cell::new(false),
                shortcut_target: std::cell::RefCell::new(None),
                csharp_exes: Vec::new(),
                write_error: None,
                write_result_target: None,
                startup_folder_disabled: std::cell::Cell::new(false),
                legacy_run: std::cell::RefCell::new(None),
                run_disabled: std::cell::Cell::new(false),
                delete_run_error: None,
                write_calls: std::cell::Cell::new(0),
                delete_run_calls: std::cell::Cell::new(0),
            }
        }
    }

    impl startup_impl::WindowsStartupOps for FakeWindowsStartup {
        fn startup_shortcut_path(&self) -> Option<PathBuf> {
            Some(self.shortcut_path.clone())
        }

        fn file_exists(&self, path: &Path) -> bool {
            path == self.shortcut_path && self.shortcut_exists.get()
        }

        fn read_shortcut_target(&self, lnk: &Path) -> Option<String> {
            if lnk == self.shortcut_path {
                self.shortcut_target.borrow().clone()
            } else {
                None
            }
        }

        fn is_csharp_sharex(&self, exe: &str, _own: &Path) -> bool {
            self.csharp_exes.iter().any(|c| c.eq_ignore_ascii_case(exe))
        }

        fn write_shortcut(&self, lnk: &Path, exe: &Path) -> Result<(), String> {
            assert_eq!(lnk, self.shortcut_path);
            self.write_calls.set(self.write_calls.get() + 1);
            if let Some(err) = &self.write_error {
                return Err(err.clone());
            }
            self.shortcut_exists.set(true);
            let written = self
                .write_result_target
                .clone()
                .unwrap_or_else(|| exe.to_string_lossy().into_owned());
            *self.shortcut_target.borrow_mut() = Some(written);
            Ok(())
        }

        fn remove_shortcut(&self, lnk: &Path) -> Result<(), String> {
            assert_eq!(lnk, self.shortcut_path);
            self.shortcut_exists.set(false);
            *self.shortcut_target.borrow_mut() = None;
            Ok(())
        }

        fn startup_folder_disabled_by_user(&self) -> bool {
            self.startup_folder_disabled.get()
        }

        fn read_legacy_run_entry(&self) -> Option<String> {
            self.legacy_run.borrow().clone()
        }

        fn run_disabled_by_user(&self) -> bool {
            self.run_disabled.get()
        }

        fn delete_legacy_run_entry(&self) -> Result<(), String> {
            self.delete_run_calls.set(self.delete_run_calls.get() + 1);
            if let Some(err) = &self.delete_run_error {
                return Err(err.clone());
            }
            *self.legacy_run.borrow_mut() = None;
            Ok(())
        }
    }

    fn windows_test_target() -> StartupTarget {
        StartupTarget {
            path: PathBuf::from(r"C:\Apps\ShareX-Canary\ShareX.exe"),
            case_insensitive: true,
        }
    }

    #[test]
    fn windows_startup_set_refuses_unrelated_shortcut() {
        let target = windows_test_target();
        let ops = FakeWindowsStartup::new();
        ops.shortcut_exists.set(true);
        *ops.shortcut_target.borrow_mut() = Some(r"C:\OtherApp\Tool.exe".into());
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());

        let err = startup_impl::windows_startup_set_with(&target, true, &ops).unwrap_err();
        assert!(err.contains("unrelated"), "{err}");
        assert_eq!(ops.write_calls.get(), 0);
        assert_eq!(ops.delete_run_calls.get(), 0);
        assert_eq!(
            ops.shortcut_target.borrow().as_deref(),
            Some(r"C:\OtherApp\Tool.exe")
        );
        assert!(ops.legacy_run.borrow().is_some());
    }

    #[test]
    fn windows_startup_set_does_not_delete_legacy_run_when_shortcut_write_or_verify_fails() {
        let target = windows_test_target();

        // 1. Write failure preserves legacy Run\ShareX.
        let mut ops = FakeWindowsStartup::new();
        ops.write_error = Some("disk full".into());
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());
        let err = startup_impl::windows_startup_set_with(&target, true, &ops).unwrap_err();
        assert_eq!(err, "disk full");
        assert_eq!(ops.delete_run_calls.get(), 0);
        assert!(ops.legacy_run.borrow().is_some());

        // 2. Readback verification mismatch preserves legacy Run\ShareX.
        let mut ops = FakeWindowsStartup::new();
        ops.write_result_target = Some(r"C:\Program Files\ShareX\ShareX.exe".into());
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());
        let err = startup_impl::windows_startup_set_with(&target, true, &ops).unwrap_err();
        assert!(err.contains("verification"), "{err}");
        assert_eq!(ops.delete_run_calls.get(), 0);
        assert!(ops.legacy_run.borrow().is_some());

        // 3. StartupApproved disabled-by-user fails verification and preserves legacy Run\ShareX.
        let ops = FakeWindowsStartup::new();
        ops.startup_folder_disabled.set(true);
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());
        let err = startup_impl::windows_startup_set_with(&target, true, &ops).unwrap_err();
        assert!(err.contains("disabled"), "{err}");
        assert_eq!(ops.delete_run_calls.get(), 0);
        assert!(ops.legacy_run.borrow().is_some());
    }

    #[test]
    fn windows_startup_enable_preserves_an_unrelated_run_entry() {
        let target = windows_test_target();
        let ops = FakeWindowsStartup::new();
        let unrelated = r#""C:\Other App\ShareX.exe" -silent"#;
        *ops.legacy_run.borrow_mut() = Some(unrelated.into());

        startup_impl::windows_startup_set_with(&target, true, &ops).unwrap();

        assert_eq!(ops.write_calls.get(), 1);
        assert_eq!(ops.delete_run_calls.get(), 0);
        assert_eq!(ops.legacy_run.borrow().as_deref(), Some(unrelated));
    }

    #[test]
    fn windows_startup_set_propagates_legacy_run_delete_failure() {
        let target = windows_test_target();
        let mut ops = FakeWindowsStartup::new();
        ops.shortcut_exists.set(true);
        *ops.shortcut_target.borrow_mut() = Some(r"C:\Program Files\ShareX\ShareX.exe".into());
        ops.csharp_exes
            .push(r"C:\Program Files\ShareX\ShareX.exe".into());
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());
        ops.delete_run_error = Some("access denied".into());

        let err = startup_impl::windows_startup_set_with(&target, true, &ops).unwrap_err();
        assert_eq!(err, "access denied");
        assert_eq!(ops.write_calls.get(), 1);
        assert_eq!(ops.delete_run_calls.get(), 1);
        assert_eq!(
            ops.shortcut_target.borrow().as_deref(),
            Some(r"C:\Apps\ShareX-Canary\ShareX.exe")
        );
    }

    #[test]
    fn windows_startup_state_recognizes_legacy_run_only_install_and_disable_cleans_it() {
        let target = windows_test_target();
        let ops = FakeWindowsStartup::new();
        *ops.legacy_run.borrow_mut() = Some(r#""C:\Apps\ShareX-Canary\ShareX.exe" -silent"#.into());

        assert_eq!(
            startup_impl::windows_startup_state_with(&target, &ops),
            Ok(S::Enabled)
        );

        ops.run_disabled.set(true);
        assert_eq!(
            startup_impl::windows_startup_state_with(&target, &ops),
            Ok(S::DisabledByUser)
        );
        ops.run_disabled.set(false);

        // Disabling cleans up the legacy Run\ShareX entry cleanly.
        startup_impl::windows_startup_set_with(&target, false, &ops).unwrap();
        assert!(ops.legacy_run.borrow().is_none());
        assert_eq!(
            startup_impl::windows_startup_state_with(&target, &ops),
            Ok(S::Disabled)
        );
    }
}
