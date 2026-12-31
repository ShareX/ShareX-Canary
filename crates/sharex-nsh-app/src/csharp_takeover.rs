//! Moving the C# app's registrations to this app (#1764, D269).
//!
//! Someone who moves from the C# ShareX still has its startup shortcut, Send To shortcut,
//! Explorer context menus, and browser extension host pointing at the C# app. On first start
//! on Windows, this module checks for those registrations and asks once whether to move them
//! to this app. The answer is saved in `CSharpIntegrationTakeover.json` in the personal folder
//! so it is never asked again.

use std::path::{Path, PathBuf};

use nsh_core::{
    desktop::WindowKind,
    element::desktop::window as app_window,
    geometry::{px, size},
    prelude::*,
};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, action_button, card};

use crate::{
    settings_integration::{self, Browser},
    store::AppStore,
    store_settings::headless,
};

/// Explorer context menu entries that can be registered for ShareX on Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellMenu {
    Upload,
    ImageEditor,
    PhotoEditor,
}

impl ShellMenu {
    /// Registry command keys checked for each Explorer context menu entry.
    pub fn check_keys(self) -> &'static [&'static str] {
        match self {
            ShellMenu::Upload => &[
                r"Software\Classes\*\shell\ShareX\command",
                r"Software\Classes\Directory\shell\ShareX\command",
            ],
            ShellMenu::ImageEditor => {
                &[r"Software\Classes\SystemFileAssociations\image\shell\ShareXImageEditor\command"]
            }
            ShellMenu::PhotoEditor => {
                &[r"Software\Classes\SystemFileAssociations\image\shell\ShareXPhotoEditor\command"]
            }
        }
    }

    #[cfg(windows)]
    fn menu_index(self) -> usize {
        match self {
            ShellMenu::Upload => 0,
            ShellMenu::ImageEditor => 1,
            ShellMenu::PhotoEditor => 2,
        }
    }
}

/// One option of the Integration page whose registration can start the C# app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    /// "Run ShareX when Windows starts": `ShareX.lnk` in the Startup folder.
    Startup,
    /// An Explorer context menu entry.
    ShellMenu(ShellMenu),
    /// "Show ShareX in Send to menu": `ShareX.lnk` in the Send To folder.
    SendTo,
    /// The browser extension's native messaging host.
    Browser(Browser),
}

/// Every registration, in the Integration page's order.
pub const ALL: [Registration; 7] = [
    Registration::Startup,
    Registration::ShellMenu(ShellMenu::Upload),
    Registration::ShellMenu(ShellMenu::ImageEditor),
    Registration::ShellMenu(ShellMenu::PhotoEditor),
    Registration::SendTo,
    Registration::Browser(Browser::Chrome),
    Registration::Browser(Browser::Firefox),
];

/// What detection reads from the system: the current user's registry, shortcuts and files.
pub trait SystemReads {
    /// A `REG_SZ` value under `HKEY_CURRENT_USER` (`None` for the default value).
    fn registry_string(&self, path: &str, name: Option<&str>) -> Option<String>;
    /// The path a shortcut starts, or `None` when there is no shortcut or it can't be read.
    fn shortcut_target(&self, file: &Path) -> Option<String>;
    fn is_file(&self, path: &Path) -> bool;
    fn read_text(&self, path: &Path) -> Option<String>;
    /// `Environment.SpecialFolder.Startup`.
    fn startup_folder(&self) -> Option<PathBuf>;
    /// `Environment.SpecialFolder.SendTo`.
    fn send_to_folder(&self) -> Option<PathBuf>;
    /// Task Manager turned the Startup folder's `ShareX.lnk` off (`StartupApproved`).
    fn startup_disabled_by_user(&self) -> bool;
}

const SHORTCUT: &str = "ShareX.lnk";
const CSHARP_EXE: &str = "ShareX.exe";
const CSHARP_LIBRARY: &str = "ShareX.HelpersLib.dll";

/// The file in the personal folder that records the answer (Rust only, D269).
pub const ANSWER_FILE: &str = "CSharpIntegrationTakeover.json";

/// The answer kept in [`ANSWER_FILE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// The first start found nothing to move.
    NothingFound,
}

/// Active modal state for the first-run takeover prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TakeoverModal {
    #[default]
    Closed,
    Ask(Vec<Registration>),
    Failed(Vec<Registration>),
}

fn eq_ordinal_ignore_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn folder_of(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or("", |i| &path[..=i])
}

fn file_name_of(path: &str) -> &str {
    path.rfind(['\\', '/']).map_or(path, |i| &path[i + 1..])
}

fn browser_registry_key(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => r"SOFTWARE\Google\Chrome\NativeMessagingHosts\com.getsharex.sharex",
        Browser::Firefox => r"SOFTWARE\Mozilla\NativeMessagingHosts\ShareX",
    }
}

fn browser_manifest_file_name(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => "host-manifest-chrome.json",
        Browser::Firefox => "host-manifest-firefox.json",
    }
}

/// Whether `exe` is a C# ShareX other than `own`.
pub fn is_csharp_sharex(reads: &dyn SystemReads, exe: &str, own: &Path) -> bool {
    let exe = exe.trim();
    !exe.is_empty()
        && eq_ordinal_ignore_case(file_name_of(exe), CSHARP_EXE)
        && !eq_ordinal_ignore_case(exe, &own.to_string_lossy())
        && reads.is_file(Path::new(exe))
        && reads.is_file(Path::new(&format!("{}{CSHARP_LIBRARY}", folder_of(exe))))
}

/// The program a registered command line starts: its first quoted part, else up to the first space.
pub fn command_program(command: &str) -> Option<&str> {
    let command = command.trim_start();
    let program = match command.strip_prefix('"') {
        Some(rest) => &rest[..rest.find('"')?],
        None => command.split(' ').next()?,
    };
    (!program.is_empty()).then_some(program)
}

fn shortcut_starts_csharp(reads: &dyn SystemReads, file: &Path, own: &Path) -> bool {
    reads
        .shortcut_target(file)
        .is_some_and(|target| is_csharp_sharex(reads, &target, own))
}

fn browser_host_is_csharp(reads: &dyn SystemReads, browser: Browser, own: &Path) -> bool {
    let Some(manifest) = reads.registry_string(browser_registry_key(browser), None) else {
        return false;
    };
    let Some(text) = reads.read_text(Path::new(&manifest)) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(sharex_core::settings::strip_bom(&text))
    else {
        return false;
    };
    let Some(host) = json
        .get("path")
        .and_then(|p| p.as_str())
        .filter(|p| !p.is_empty())
    else {
        return false;
    };
    let absolute = host.starts_with(['\\', '/']) || host.as_bytes().get(1) == Some(&b':');
    let host = if absolute {
        host.to_string()
    } else {
        format!("{}{host}", folder_of(&manifest))
    };
    reads.is_file(Path::new(&host))
        && is_csharp_sharex(reads, &format!("{}{CSHARP_EXE}", folder_of(&host)), own)
}

/// Whether the registration is on and starts a C# ShareX.
pub fn starts_csharp(reads: &dyn SystemReads, registration: Registration, own: &Path) -> bool {
    match registration {
        Registration::Startup => {
            reads
                .startup_folder()
                .is_some_and(|folder| shortcut_starts_csharp(reads, &folder.join(SHORTCUT), own))
                && !reads.startup_disabled_by_user()
        }
        Registration::SendTo => reads
            .send_to_folder()
            .is_some_and(|folder| shortcut_starts_csharp(reads, &folder.join(SHORTCUT), own)),
        Registration::ShellMenu(menu) => menu.check_keys().iter().all(|key| {
            reads
                .registry_string(key, None)
                .as_deref()
                .and_then(command_program)
                .is_some_and(|program| is_csharp_sharex(reads, program, own))
        }),
        Registration::Browser(browser) => browser_host_is_csharp(reads, browser, own),
    }
}

/// The registrations that start a C# ShareX, in the Integration page's order.
pub fn detect(reads: &dyn SystemReads, own: &Path) -> Vec<Registration> {
    ALL.into_iter()
        .filter(|&r| starts_csharp(reads, r, own))
        .collect()
}

/// The option's name on the Integration page, in the current language.
pub fn label(registration: Registration) -> String {
    match registration {
        Registration::Startup => {
            if cfg!(windows) {
                tr(m::ApplicationSettingsForm_cbStartWithWindows_Text).to_string()
            } else {
                tr(m::StartScreen_RunAtLogin).to_string()
            }
        }
        Registration::ShellMenu(menu) => tr(match menu {
            ShellMenu::Upload => {
                m::ApplicationSettingsWindow_ShowUploadWithShareXButtonInWindowsExplorerContextMenu
            }
            ShellMenu::ImageEditor => {
                m::ApplicationSettingsWindow_ShowEditWithShareXButtonInWindowsExplorerContextMenu
            }
            ShellMenu::PhotoEditor => {
                m::ApplicationSettingsWindow_ShowEditWithShareXPhotoEditorButtonInWindowsExplorerContextMenu
            }
        })
        .to_string(),
        Registration::SendTo => tr(m::ApplicationSettingsWindow_ShowShareXInSendToMenu).to_string(),
        Registration::Browser(Browser::Chrome) => {
            tr(m::ApplicationSettingsWindow_EnableChromeExtensionSupport).to_string()
        }
        Registration::Browser(Browser::Firefox) => {
            tr(m::ApplicationSettingsWindow_EnableFirefoxAddonSupport).to_string()
        }
    }
}

fn format_list(registrations: &[Registration]) -> String {
    registrations
        .iter()
        .map(|&r| format!("• {}", label(r)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Localized takeover confirmation prompt text.
pub fn question_text(found: &[Registration]) -> String {
    tr(m::IntegrationTakeover_Message).replace("{0}", &format_list(found))
}

/// Localized failure message listing registrations that could not be moved.
pub fn failed_text(failed: &[Registration]) -> String {
    tr(m::IntegrationTakeover_Failed).replace("{0}", &format_list(failed))
}

/// Whether the first start should look: not yet answered in `personal_folder`, and never in sandbox mode.
pub fn should_look(personal_folder: &Path, sandbox: bool) -> bool {
    !sandbox && !personal_folder.join(ANSWER_FILE).exists()
}

/// Keeps the answer in `personal_folder`, so it is never asked again.
pub fn record(personal_folder: &Path, answer: Answer) -> std::io::Result<()> {
    std::fs::create_dir_all(personal_folder)?;
    std::fs::write(
        personal_folder.join(ANSWER_FILE),
        format!("{{\"Answer\":\"{answer:?}\"}}\n"),
    )
}

#[cfg(windows)]
mod sys {
    use super::*;

    struct WindowsReads;

    impl SystemReads for WindowsReads {
        fn registry_string(&self, path: &str, name: Option<&str>) -> Option<String> {
            let key = format!(r"HKCU\{path}");
            let mut cmd = sharex_core::sys::hidden_command("reg");
            cmd.stdin(std::process::Stdio::null());
            cmd.arg("query").arg(&key);
            match name {
                Some(v) => {
                    cmd.arg("/v").arg(v);
                }
                None => {
                    cmd.arg("/ve");
                }
            }
            let out = cmd.output().ok()?;
            if !out.status.success() {
                return None;
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .lines()
                .find_map(|line| line.split("REG_SZ").nth(1))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        }

        fn shortcut_target(&self, file: &Path) -> Option<String> {
            if !file.is_file() {
                return None;
            }
            let escaped = file.to_string_lossy().replace('\'', "''");
            let script = format!(
                "(New-Object -ComObject WScript.Shell).CreateShortcut('{escaped}').TargetPath"
            );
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

        fn is_file(&self, path: &Path) -> bool {
            path.is_file()
        }

        fn read_text(&self, path: &Path) -> Option<String> {
            std::fs::read_to_string(path).ok()
        }

        fn startup_folder(&self) -> Option<PathBuf> {
            let appdata = std::env::var_os("APPDATA")?;
            Some(
                PathBuf::from(appdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Start Menu")
                    .join("Programs")
                    .join("Startup"),
            )
        }

        fn send_to_folder(&self) -> Option<PathBuf> {
            let appdata = std::env::var_os("APPDATA")?;
            Some(
                PathBuf::from(appdata)
                    .join("Microsoft")
                    .join("Windows")
                    .join("SendTo"),
            )
        }

        fn startup_disabled_by_user(&self) -> bool {
            let out = sharex_core::sys::hidden_command("reg")
                .stdin(std::process::Stdio::null())
                .args([
                    "query",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder",
                    "/v",
                    SHORTCUT,
                ])
                .output();
            let Ok(out) = out else { return false };
            if !out.status.success() {
                return false;
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            // REG_BINARY value where first byte != 0x02 / 0x06 indicates user-disabled in Task Manager.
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
    }

    pub fn reads() -> Option<Box<dyn SystemReads>> {
        Some(Box::new(WindowsReads))
    }
}

#[cfg(not(windows))]
mod sys {
    use super::SystemReads;

    pub fn reads() -> Option<Box<dyn SystemReads>> {
        None
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn sys_reads() -> Option<Box<dyn SystemReads>> {
    sys::reads()
}

/// Replaces a confirmed C# `Startup/ShareX.lnk` with `own` and verifies the resulting target.
/// Unrelated shortcuts (not pointing to C# ShareX or `own`) are left untouched and return `false`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn move_startup_with(
    reads: &dyn SystemReads,
    own: &Path,
    mut replace_shortcut: impl FnMut(&Path, &Path) -> Result<(), String>,
    read_target_after: impl FnOnce(&Path) -> Option<String>,
) -> bool {
    let Some(folder) = reads.startup_folder() else {
        return false;
    };
    let lnk = folder.join(SHORTCUT);
    let Some(existing) = reads.shortcut_target(&lnk) else {
        return false;
    };
    let is_own = eq_ordinal_ignore_case(&existing, &own.to_string_lossy());
    if !is_own && !is_csharp_sharex(reads, &existing, own) {
        return false;
    }
    if replace_shortcut(&lnk, own).is_err() {
        return false;
    }
    read_target_after(&lnk)
        .is_some_and(|after| eq_ordinal_ignore_case(&after, &own.to_string_lossy()))
}

fn move_one(registration: Registration, own: Option<&Path>) -> bool {
    if headless() {
        return false;
    }
    match registration {
        Registration::Startup => {
            #[cfg(windows)]
            {
                let Some(own_exe) = own else { return false };
                let Some(reads) = sys::reads() else { return false };
                move_startup_with(
                    &*reads,
                    own_exe,
                    |_lnk, _own| settings_integration::startup::set(true),
                    |lnk| settings_integration::startup::windows_shortcut_target(lnk),
                ) && settings_integration::startup::state()
                    == Ok(settings_integration::StartupState::Enabled)
            }
            #[cfg(not(windows))]
            {
                let _ = own;
                false
            }
        }
        Registration::ShellMenu(menu) => {
            #[cfg(windows)]
            {
                let idx = menu.menu_index();
                settings_integration::windows_shell_set(idx, true);
                settings_integration::windows_shell_enabled(idx)
            }
            #[cfg(not(windows))]
            {
                let _ = menu;
                false
            }
        }
        Registration::SendTo => {
            #[cfg(windows)]
            {
                settings_integration::windows_set_send_to(true).is_ok()
                    && settings_integration::windows_send_to_enabled()
            }
            #[cfg(not(windows))]
            {
                false
            }
        }
        Registration::Browser(browser) => {
            let Some(own_exe) = own else { return false };
            let manifest = own_exe.with_file_name(browser_manifest_file_name(browser));
            if !manifest.is_file() {
                return false;
            }
            settings_integration::set_browser(browser, true).is_ok()
                && settings_integration::browser_enabled(browser)
        }
    }
}

fn personal_folder() -> PathBuf {
    sharex_core::paths::AppPaths::detect(&[]).personal_folder
}

fn finish(answer: Answer) {
    if headless() {
        return;
    }
    let folder = personal_folder();
    let _ = record(&folder, answer);
}

/// At startup, and after the welcome screen or the icon-pack prompt closes: checks once on Windows whether C# ShareX
/// owns any system registrations and opens the takeover confirmation dialog if any are found.
pub fn offer_once(store: AppStore) {
    if headless() {
        return;
    }
    offer_when_free(store, look_for_registrations);
}

/// Opens the offer for what `look` finds, unless a first-run window is open: that window calls again as it closes.
fn offer_when_free(store: AppStore, look: impl FnOnce() -> Option<Vec<Registration>>) {
    if store.start_screen_open.get_untracked() || store.quick.icon_pack_open.get_untracked() {
        return;
    }
    if let Some(found) = look() {
        store
            .csharp_takeover_modal
            .set(TakeoverModal::Ask(found));
    }
}

/// The registrations C# ShareX owns on this PC; `None` when there is nothing to ask.
fn look_for_registrations() -> Option<Vec<Registration>> {
    let paths = sharex_core::paths::AppPaths::detect(&[]);
    if !should_look(&paths.personal_folder, paths.sandbox) {
        return None;
    }
    let reads = sys::reads()?;
    let own = std::env::current_exe().ok()?;
    let found = detect(&*reads, &own);
    if found.is_empty() {
        finish(Answer::NothingFound);
        return None;
    }
    Some(found)
}

/// Asks whether to move C# ShareX's registrations to ShareX Canary. A window of its own: a view in the app root is
/// never shown on a desktop. Closing it is the same as Escape: nothing moves and nothing is recorded.
pub(crate) fn takeover_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let close = move || store.csharp_takeover_modal.set(TakeoverModal::Closed);
    app_window()
        .id("csharp-takeover")
        .kind(WindowKind::Dialog)
        .default_size(size(px(540.0), px(420.0)))
        .title("ShareX")
        .open(move || !matches!(store.csharp_takeover_modal.get(), TakeoverModal::Closed))
        .on_open_change(move |change| {
            if !change.open {
                close();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .items_center()
                .p(px(12.0))
                .bg(move || t.bg_main())
                .on_key_down(move |e: &KeyEvent| {
                    if e.key == "Escape" {
                        close();
                    }
                })
                .child(when(
                    move || matches!(store.csharp_takeover_modal.get(), TakeoverModal::Ask(_)),
                    move || {
                        let found = match store.csharp_takeover_modal.get_untracked() {
                            TakeoverModal::Ask(found) => found,
                            _ => Vec::new(),
                        };
                        let body = question_text(&found);
                        let found_yes = found.clone();
                        card(t)
                            .w(px(500.0))
                            .flex_1()
                            .min_h(px(0.0))
                            .gap(px(12.0))
                            .child(
                                text("ShareX")
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            )
                            // The list grows with the registrations and the language: it scrolls, the buttons stay.
                            .child(
                                scroll().flex_1().min_h(px(0.0)).child(
                                    text(body)
                                        .text_size(px(13.0))
                                        .text_color(move || t.text_secondary()),
                                ),
                            )
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(action_button(
                                        t,
                                        tr(m::TaskSettingsWindow_No),
                                        ActionVariant::Secondary,
                                        move || {
                                            finish(Answer::No);
                                            store
                                                .csharp_takeover_modal
                                                .set(TakeoverModal::Closed);
                                        },
                                    ))
                                    .child(action_button(
                                        t,
                                        tr(m::TaskSettingsWindow_Yes),
                                        ActionVariant::Primary,
                                        move || {
                                            finish(Answer::Yes);
                                            let own = std::env::current_exe().ok();
                                            let failed: Vec<Registration> = found_yes
                                                .iter()
                                                .copied()
                                                .filter(|&r| !move_one(r, own.as_deref()))
                                                .collect();
                                            if failed.is_empty() {
                                                store
                                                    .csharp_takeover_modal
                                                    .set(TakeoverModal::Closed);
                                            } else {
                                                store
                                                    .csharp_takeover_modal
                                                    .set(TakeoverModal::Failed(failed));
                                            }
                                        },
                                    )),
                            )
                    },
                ))
                .child(when(
                    move || matches!(store.csharp_takeover_modal.get(), TakeoverModal::Failed(_)),
                    move || {
                        let failed = match store.csharp_takeover_modal.get_untracked() {
                            TakeoverModal::Failed(failed) => failed,
                            _ => Vec::new(),
                        };
                        let body = failed_text(&failed);
                        card(t)
                            .w(px(500.0))
                            .flex_1()
                            .min_h(px(0.0))
                            .gap(px(12.0))
                            .child(
                                text("ShareX")
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            )
                            // The list grows with the registrations and the language: it scrolls, the buttons stay.
                            .child(
                                scroll().flex_1().min_h(px(0.0)).child(
                                    text(body)
                                        .text_size(px(13.0))
                                        .text_color(move || t.text_secondary()),
                                ),
                            )
                            .child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .justify_end()
                                    .child(action_button(
                                        t,
                                        tr(sharex_l10n::helpers::ErrorWindow_OK),
                                        ActionVariant::Primary,
                                        move || {
                                            store
                                                .csharp_takeover_modal
                                                .set(TakeoverModal::Closed);
                                        },
                                    )),
                            )
                    },
                ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Memory {
        registry: BTreeMap<(String, Option<String>), String>,
        files: BTreeMap<String, String>,
        shortcuts: BTreeMap<String, String>,
        startup_disabled: bool,
    }

    const STARTUP: &str = r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup";
    const SEND_TO: &str = r"C:\Users\me\AppData\Roaming\Microsoft\Windows\SendTo";
    const CSHARP: &str = r"C:\Program Files\ShareX\ShareX.exe";
    const OWN: &str = r"C:\Users\me\ShareX Rust\sharex.exe";

    fn key(path: &Path) -> String {
        path.to_string_lossy().to_lowercase()
    }

    impl Memory {
        fn set_reg(&mut self, path: &str, name: Option<&str>, val: &str) {
            self.registry.insert(
                (path.to_lowercase(), name.map(|n| n.to_lowercase())),
                val.to_owned(),
            );
        }

        fn file(&mut self, path: &str, text: &str) {
            self.files.insert(key(Path::new(path)), text.to_owned());
        }

        fn csharp_app(&mut self, exe: &str) {
            self.file(exe, "");
            self.file(&format!("{}{CSHARP_LIBRARY}", folder_of(exe)), "");
        }

        fn shortcut(&mut self, folder: &str, target: &str) {
            self.shortcuts
                .insert(key(&Path::new(folder).join(SHORTCUT)), target.to_owned());
        }
    }

    impl SystemReads for Memory {
        fn registry_string(&self, path: &str, name: Option<&str>) -> Option<String> {
            self.registry
                .get(&(path.to_lowercase(), name.map(|n| n.to_lowercase())))
                .cloned()
        }
        fn shortcut_target(&self, file: &Path) -> Option<String> {
            self.shortcuts.get(&key(file)).cloned()
        }
        fn is_file(&self, path: &Path) -> bool {
            self.files.contains_key(&key(path))
        }
        fn read_text(&self, path: &Path) -> Option<String> {
            self.files.get(&key(path)).cloned()
        }
        fn startup_folder(&self) -> Option<PathBuf> {
            Some(STARTUP.into())
        }
        fn send_to_folder(&self) -> Option<PathBuf> {
            Some(SEND_TO.into())
        }
        fn startup_disabled_by_user(&self) -> bool {
            self.startup_disabled
        }
    }

    fn own() -> &'static Path {
        Path::new(OWN)
    }

    fn csharp_registered_everything(exe: &str) -> Memory {
        let mut sys = Memory::default();
        sys.csharp_app(exe);
        sys.shortcut(STARTUP, exe);
        sys.shortcut(SEND_TO, exe);
        for menu in [ShellMenu::Upload, ShellMenu::ImageEditor, ShellMenu::PhotoEditor] {
            for k in menu.check_keys() {
                sys.set_reg(k, None, &format!("\"{exe}\" \"%1\""));
            }
        }
        let folder = folder_of(exe).to_string();
        sys.file(&format!("{folder}ShareX_NativeMessagingHost.exe"), "");
        for (browser, manifest) in [
            (
                Browser::Chrome,
                r#"{"name":"com.getsharex.sharex","path":"ShareX_NativeMessagingHost.exe","type":"stdio"}"#,
            ),
            (
                Browser::Firefox,
                "\u{feff}{\"name\":\"ShareX\",\"path\":\"ShareX_NativeMessagingHost.exe\",\"type\":\"stdio\"}",
            ),
        ] {
            let path = format!("{folder}{}", browser_manifest_file_name(browser));
            sys.file(&path, manifest);
            sys.set_reg(browser_registry_key(browser), None, &path);
        }
        sys
    }

    #[test]
    fn everything_the_csharp_app_registered_is_found_in_the_pages_order() {
        let sys = csharp_registered_everything(CSHARP);
        assert_eq!(detect(&sys, own()), ALL.to_vec());
    }

    #[test]
    fn nothing_registered_finds_nothing() {
        let mut sys = Memory::default();
        sys.csharp_app(CSHARP);
        assert!(detect(&sys, own()).is_empty());
    }

    #[test]
    fn this_apps_own_entries_and_another_copy_of_it_are_not_offered() {
        let mut sys = Memory::default();
        sys.file(OWN, "");
        sys.shortcut(STARTUP, &OWN.to_uppercase());
        for k in ShellMenu::Upload.check_keys() {
            sys.set_reg(k, None, &format!("\"{OWN}\" \"%1\""));
        }
        assert!(detect(&sys, own()).is_empty());

        let other = r"D:\Portable ShareX\sharex.exe";
        let mut sys = Memory::default();
        sys.file(other, "");
        sys.shortcut(SEND_TO, other);
        sys.file(r"D:\Portable ShareX\sharex-native-messaging-host.exe", "");
        sys.file(
            r"D:\Portable ShareX\host-manifest-chrome.json",
            r#"{"path":"sharex-native-messaging-host.exe"}"#,
        );
        sys.set_reg(
            browser_registry_key(Browser::Chrome),
            None,
            r"D:\Portable ShareX\host-manifest-chrome.json",
        );
        assert!(detect(&sys, own()).is_empty());
    }

    #[test]
    fn entries_for_a_csharp_app_that_is_gone_are_not_offered() {
        let mut sys = csharp_registered_everything(CSHARP);
        sys.files.clear();
        assert!(detect(&sys, own()).is_empty());
        sys.file(CSHARP, "");
        assert!(detect(&sys, own()).is_empty());
    }

    #[test]
    fn a_startup_shortcut_task_manager_turned_off_is_not_offered() {
        let mut sys = csharp_registered_everything(CSHARP);
        sys.startup_disabled = true;
        assert!(!detect(&sys, own()).contains(&Registration::Startup));
        assert_eq!(detect(&sys, own()).len(), ALL.len() - 1);
    }

    #[test]
    fn upload_is_offered_only_when_both_its_file_and_folder_entries_start_the_csharp_app() {
        let mut sys = csharp_registered_everything(CSHARP);
        sys.set_reg(
            r"Software\Classes\Directory\shell\ShareX\command",
            None,
            &format!("\"{OWN}\" \"%1\""),
        );
        let found = detect(&sys, own());
        assert!(!found.contains(&Registration::ShellMenu(ShellMenu::Upload)));
        assert!(found.contains(&Registration::ShellMenu(ShellMenu::ImageEditor)));
    }

    #[test]
    fn the_browser_host_follows_the_manifest_to_its_program() {
        let mut sys = Memory::default();
        sys.csharp_app(CSHARP);
        sys.file(r"C:\Program Files\ShareX\ShareX_NativeMessagingHost.exe", "");
        sys.file(
            r"C:\Manifests\chrome.json",
            r#"{"path":"C:\\Program Files\\ShareX\\ShareX_NativeMessagingHost.exe"}"#,
        );
        sys.set_reg(
            browser_registry_key(Browser::Chrome),
            None,
            r"C:\Manifests\chrome.json",
        );
        assert_eq!(detect(&sys, own()), vec![Registration::Browser(Browser::Chrome)]);

        for text in [
            "not json",
            r#"{"name":"ShareX"}"#,
            r#"{"path":"C:\\Gone\\host.exe"}"#,
        ] {
            sys.file(r"C:\Manifests\chrome.json", text);
            assert!(detect(&sys, own()).is_empty(), "{text}");
        }
    }

    #[test]
    fn should_look_and_record_persist_answer_file() {
        let dir = std::env::temp_dir().join(format!("sharex-nsh-takeover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!should_look(&dir, true));
        assert!(should_look(&dir, false));
        record(&dir, Answer::Yes).unwrap();
        assert!(!should_look(&dir, false));
        let text = std::fs::read_to_string(dir.join(ANSWER_FILE)).unwrap();
        assert_eq!(text, "{\"Answer\":\"Yes\"}\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn question_and_failed_text_format_localized_messages() {
        let found = vec![Registration::Startup, Registration::SendTo];
        let q = question_text(&found);
        assert!(!q.contains("{0}"), "{q}");
        assert!(q.contains("• "), "{q}");
        let f = failed_text(&found);
        assert!(!f.contains("{0}"), "{f}");
        assert!(f.contains("• "), "{f}");
    }

    #[test]
    fn move_startup_replaces_confirmed_csharp_shortcut_and_verifies_target() {
        let sys = csharp_registered_everything(CSHARP);
        let mut replaced_path: Option<PathBuf> = None;
        let mut replaced_target: Option<PathBuf> = None;
        let ok = move_startup_with(
            &sys,
            own(),
            |lnk, target| {
                replaced_path = Some(lnk.to_path_buf());
                replaced_target = Some(target.to_path_buf());
                Ok(())
            },
            |_| Some(OWN.to_owned()),
        );
        assert!(ok);
        assert_eq!(
            replaced_path.as_deref(),
            Some(Path::new(STARTUP).join(SHORTCUT).as_path())
        );
        assert_eq!(replaced_target.as_deref(), Some(own()));
    }

    #[test]
    fn move_startup_leaves_unrelated_shortcut_untouched() {
        let mut sys = Memory::default();
        let unrelated = r"C:\Tools\OtherApp.exe";
        sys.file(unrelated, "");
        sys.shortcut(STARTUP, unrelated);
        let mut called = false;
        let ok = move_startup_with(
            &sys,
            own(),
            |_, _| {
                called = true;
                Ok(())
            },
            |_| Some(OWN.to_owned()),
        );
        assert!(!ok);
        assert!(!called, "unrelated Startup/ShareX.lnk must never be overwritten");
    }

    #[test]
    fn move_startup_fails_when_verification_target_still_points_to_csharp() {
        let sys = csharp_registered_everything(CSHARP);
        let ok = move_startup_with(
            &sys,
            own(),
            |_, _| Ok(()),
            |_| Some(CSHARP.to_owned()),
        );
        assert!(!ok);
    }

    #[test]
    fn takeover_dialog_transitions_from_ask_to_failed_without_leaving_yes_visible() {
        #[component]
        fn TakeoverProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store
                .csharp_takeover_modal
                .set(TakeoverModal::Ask(vec![Registration::Startup]));
            view()
                .w(px(800.0))
                .h(px(600.0))
                .child(takeover_dialog(store))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<TakeoverProbe>(),
        ))
        .unwrap();
        app.set_viewport(size(px(1280.0), px(800.0))).unwrap();
        let yes_label = tr(m::TaskSettingsWindow_Yes);
        let ok_label = tr(sharex_l10n::helpers::ErrorWindow_OK);
        let failed_body = failed_text(&[Registration::Startup]);

        app.wait_for(yes_label).unwrap();
        assert!(!app.shows(&failed_body));

        app.press(&format!("role:button[{yes_label}]")).unwrap();
        app.wait_for(&failed_body).unwrap();
        app.wait_for(ok_label).unwrap();
        assert!(
            !app.shows(yes_label),
            "Ask Yes button must unmount when transitioning Ask -> Failed"
        );
        assert!(
            !move_one(Registration::Startup, Some(Path::new(OWN))),
            "headless move_one must fail immediately without touching OS startup settings"
        );
    }

    /// A view in the app root never shows on a desktop, so the question has to open a window.
    #[test]
    fn takeover_dialog_opens_its_own_window_and_closing_it_changes_nothing() {
        #[component]
        fn TakeoverWindowProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let ask = move || store.csharp_takeover_modal.set(TakeoverModal::Ask(vec![Registration::Startup]));
            ask();
            // Views outside a window never show on a desktop, the probe's included.
            view()
                .child(app_window().id("probe").content(move || {
                    view().child(action_button(store.theme, "ask again", ActionVariant::Secondary, ask))
                }))
                .child(takeover_dialog(store))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<TakeoverWindowProbe>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(tr(m::TaskSettingsWindow_Yes)).unwrap();
        assert_eq!(app.window_ids().unwrap(), ["probe", "csharp-takeover"]);

        // A registration that was moved would fail headless and turn the window into the failure message.
        app.press_window_close("csharp-takeover").unwrap();
        assert_eq!(app.window_ids().unwrap(), ["probe"]);
        assert!(!app.shows(&failed_text(&[Registration::Startup])));

        app.press("role:button[ask again]").unwrap();
        app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_Yes))).unwrap();
        app.wait_for(&failed_text(&[Registration::Startup])).unwrap();
        app.press_key("escape").unwrap();
        assert_eq!(app.window_ids().unwrap(), ["probe"]);
    }
    #[test]
    fn the_offer_waits_for_the_first_run_windows_to_close() {
        use nsh_core::prelude::*;

        #[component]
        fn Probe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let offered = move |welcome: bool, icons: bool| {
                store.csharp_takeover_modal.set(TakeoverModal::Closed);
                store.start_screen_open.set(welcome);
                store.quick.icon_pack_open.set(icons);
                let mut looked = false;
                offer_when_free(store, || {
                    looked = true;
                    Some(vec![Registration::SendTo])
                });
                let asked = store.csharp_takeover_modal.get_untracked() != TakeoverModal::Closed;
                assert_eq!(looked, asked, "nothing is looked up, or recorded, while waiting");
                asked
            };
            let line = format!(
                "welcome {} icons {} neither {}",
                offered(true, false),
                offered(false, true),
                offered(false, false)
            );
            text(line)
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<Probe>(),
        ))
        .unwrap();
        app.wait_for("welcome false icons false neither true").unwrap();
    }

}
