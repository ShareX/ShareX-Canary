//! Native Shell desktop integration: GPUI-parity system tray menu and config-driven global shortcuts.

use nsh_core::{
    desktop::Shortcut,
    element::{
        ImageSrc, Owner,
        desktop::{
            MenuItem, TrayClickKind, register_global_shortcut_result, set_tray, tray,
            unregister_all_global_shortcuts,
        },
    },
    prelude::*,
};
use sharex_core::{
    AfterCaptureTasks, AfterUploadTasks, HotkeyInfo, HotkeyType,
    settings::HotkeySettings,
    text::{after_capture_task_description, after_upload_task_description},
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sharex_l10n::{main as m, tr};

use crate::destinations_menu::{menu_sections, pick_menu_destination};
use crate::shell::tool_categories;
use crate::store::{AppStore, MainView};

/// Decodes and caches the embedded ShareX Rust × NSH app icon as an [`ImageSrc`].
pub(crate) fn app_icon_src() -> Option<ImageSrc> {
    static ICON: std::sync::OnceLock<Option<ImageSrc>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let decoded = image::load_from_memory_with_format(
            crate::debug_menu::LOGO_PNG,
            image::ImageFormat::Png,
        )
        .ok()?
        .to_rgba8();
        let (w, h) = decoded.dimensions();
        Some(ImageSrc::rgba(w, h, decoded.into_raw()))
    })
    .clone()
}

/// The white variant (`UseWhiteShareXIcon`, `ShareX_White.ico` in C#), decoded and cached like
/// [`app_icon_src`].
pub(crate) fn white_icon_src() -> Option<ImageSrc> {
    static ICON: std::sync::OnceLock<Option<ImageSrc>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        let decoded = image::load_from_memory_with_format(
            include_bytes!("../assets/ShareX_White.ico"),
            image::ImageFormat::Ico,
        )
        .ok()?
        .to_rgba8();
        let (w, h) = decoded.dimensions();
        Some(ImageSrc::rgba(w, h, decoded.into_raw()))
    })
    .clone()
}

/// Sets `list` whenever the windows behind the Capture > Window menu change. The tray can't tell that its menu is being
/// opened, so they are polled, only where asking is cheap ([`sharex_capture::window_list_summary`]).
fn watch_window_list(list: Signal<Vec<(u64, String)>>) {
    spawn(async move {
        let mut listed = false;
        loop {
            match blocking(sharex_capture::window_list_summary).await {
                Ok(Some(now)) => {
                    listed = true;
                    if list.with_untracked(|old| *old != now) {
                        list.set(now);
                    }
                }
                // There is no such list here. One that answered before is only busy, or KWin is restarting.
                _ if !listed => break,
                _ => {}
            }
            timer(Duration::from_secs(2)).await;
        }
    });
}

/// What a tray click leads to.
#[derive(Debug, PartialEq)]
enum TrayStep {
    Run(HotkeyType),
    /// Run the left click action after the double click time, if [`TrayClicks::take`] still has this click.
    Wait(u64),
    Ignore,
}

/// Separates single from double clicks on the tray icon. Windows reports a double click as a click, the double
/// click, then a second click, so with a double click action set the left click waits the double click time out.
#[derive(Default)]
struct TrayClicks {
    last_id: u64,
    /// Left clicks still waiting, oldest first. Each runs on its own: only a double click cancels its first half.
    waiting: Vec<u64>,
    double_at: Option<Instant>,
}

impl TrayClicks {
    /// `double_click_time` is `None` where the platform does not report double clicks.
    fn click(
        &mut self,
        kind: TrayClickKind,
        config: &sharex_core::settings::ApplicationConfig,
        double_click_time: Option<Duration>,
        now: Instant,
    ) -> TrayStep {
        let double = config.tray_left_double_click_action;
        let separate = double_click_time.filter(|_| double != HotkeyType::None);
        match kind {
            TrayClickKind::Primary => {
                let Some(time) = separate else {
                    return TrayStep::Run(config.tray_left_click_action);
                };
                if self.double_at.take().is_some_and(|at| now.duration_since(at) < time) {
                    return TrayStep::Ignore;
                }
                self.last_id += 1;
                self.waiting.push(self.last_id);
                TrayStep::Wait(self.last_id)
            }
            TrayClickKind::Double if separate.is_some() => {
                self.waiting.pop();
                self.double_at = Some(now);
                TrayStep::Run(double)
            }
            TrayClickKind::Keyboard => TrayStep::Run(config.tray_left_click_action),
            TrayClickKind::Middle => TrayStep::Run(config.tray_middle_click_action),
            _ => TrayStep::Ignore,
        }
    }

    /// Whether the waiting click `id` is still due.
    fn take(&mut self, id: u64) -> bool {
        let found = self.waiting.iter().position(|w| *w == id);
        found.map(|at| self.waiting.remove(at)).is_some()
    }
}

#[cfg(windows)]
fn double_click_time() -> Option<Duration> {
    // SAFETY: no arguments, no preconditions.
    let ms = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
    Some(Duration::from_millis(u64::from(ms)))
}

#[cfg(not(windows))]
fn double_click_time() -> Option<Duration> {
    None
}

/// Runs the configured `TrayLeftClickAction`, `TrayLeftDoubleClickAction` or `TrayMiddleClickAction`. `owner`
/// outlives the tray effect, so a menu rebuild does not drop a left click that is still waiting.
fn run_tray_click(store: AppStore, clicks: &Rc<RefCell<TrayClicks>>, owner: Owner, kind: TrayClickKind) {
    let config = crate::store_settings::load_app_config();
    let time = double_click_time();
    let step = clicks.borrow_mut().click(kind, &config, time, Instant::now());
    match step {
        TrayStep::Run(job) => store.run_hotkey_job_with_settings(job, None),
        TrayStep::Wait(id) => {
            let clicks = Rc::clone(clicks);
            let job = config.tray_left_click_action;
            owner.run(move || {
                spawn(async move {
                    timer(time.unwrap_or_default()).await;
                    let due = clicks.borrow_mut().take(id);
                    if due {
                        store.run_hotkey_job_with_settings(job, None);
                    }
                });
            });
        }
        TrayStep::Ignore => {}
    }
}

/// Registers the reactive ShareX Canary system tray menu, global shortcuts, watch folders,
/// and one-time C# takeover offer after the first frame commits so they never delay cold
/// window or overlay opening.
pub(crate) fn install(store: AppStore) {
    let icon_job = blocking(|| (app_icon_src(), white_icon_src()));
    spawn(async move {
        let (tray_icon, white_tray_icon) = icon_job.await.unwrap_or_default();
        let setup = move || {
            crate::watch_folders_service::install(store);
            if store.main_window_open.get_untracked() {
                crate::csharp_takeover::offer_once(store);
            }
            let window_list = signal(Vec::new());
            if !crate::store_settings::headless() {
                watch_window_list(window_list);
            }
            let clicks = Rc::new(RefCell::new(TrayClicks::default()));
            let owner = Owner::current();
            effect(move || {
                // `ShowTray` off means no tray icon at all, as in C# `SetTrayVisible`.
                if !store.show_tray.get() {
                    set_tray(None);
                    return;
                }
                // The menu holds the window list from when it was built: rebuild it when the list changes.
                window_list.with(|_| ());
                let menu = build_tray_menu(store);
                let mut t = tray()
                    .tooltip("ShareX Canary")
                    .menu(menu)
                    .on_click({
                        let clicks = Rc::clone(&clicks);
                        move |e| run_tray_click(store, &clicks, owner, e.kind)
                    })
                    .on_other_click({
                        let clicks = Rc::clone(&clicks);
                        move |e| run_tray_click(store, &clicks, owner, e.kind)
                    });
                // `UseWhiteShareXIcon` swaps the colored logo for the white variant.
                let icon = if store.use_white_share_x_icon.get() {
                    white_tray_icon.clone().or_else(|| tray_icon.clone())
                } else {
                    tray_icon.clone()
                };
                if let Some(icon) = icon {
                    t = t.icon(icon);
                }
                set_tray(Some(t));
            });

            effect(move || {
                let generation = REGISTRATION_GEN.fetch_add(1, Ordering::Relaxed) + 1;
                unregister_all_global_shortcuts();
                store.registered_hotkeys.set(Vec::new());
                store.failed_hotkeys.set(Vec::new());
                store.failed_hotkey_reasons.set(BTreeMap::new());
                if store.hotkeys_suspended.get() && store.main_window_open.get() {
                    return;
                }
                let hotkeys = store.hotkeys.get();
                let disabled = store.disable_hotkeys.get();
                let mut pending = Vec::new();
                for (index, keystroke, hk) in collect_global_shortcuts(&hotkeys, disabled) {
                    let task = hk.task_settings.clone();
                    let job = hk.task_settings.job;
                    let answer = register_global_shortcut_result(&keystroke, move || {
                        // `DisableHotkeysOnFullscreen`: a global hotkey does nothing while a full
                        // screen application is in front. Tray, menu and CLI jobs are not hotkeys
                        // and keep running.
                        let config = crate::store_settings::load_app_config();
                        if hotkey_blocked_on_fullscreen(
                            config.disable_hotkeys_on_fullscreen,
                            !crate::store_settings::headless()
                                && sharex_tools::inspect_window::is_active_window_fullscreen(),
                        ) {
                            return;
                        }
                        // `HotkeyRepeatLimit`: holding a hotkey down repeats it at the
                        // system key-repeat rate; only trigger once per interval.
                        if !hotkey_repeat_allowed(index, config.hotkey_repeat_limit) {
                            return;
                        }
                        store.run_hotkey_job_with_settings(job, Some(task.clone()));
                    });
                    pending.push((index, keystroke, answer));
                }
                let all = hotkeys.clone();
                spawn(async move {
                    let mut failed = Vec::new();
                    let mut reasons = BTreeMap::new();
                    for (index, keystroke, answer) in pending {
                        let outcome = answer.await;
                        if REGISTRATION_GEN.load(Ordering::Relaxed) != generation {
                            return;
                        }
                        match outcome {
                            Ok(()) => {
                                store.registered_hotkeys.update(|v| {
                                    if !v.contains(&index) {
                                        v.push(index);
                                    }
                                });
                            }
                            Err(err) => {
                                let reason = format_failure_reason(&classify_registration_error(&err));
                                log::warn!(
                                    "global shortcut #{} failed to register ({keystroke}): {reason}",
                                    index + 1
                                );
                                store.failed_hotkeys.update(|v| {
                                    if !v.contains(&index) {
                                        v.push(index);
                                    }
                                });
                                store.failed_hotkey_reasons.update(|m| {
                                    m.insert(index, reason.clone());
                                });
                                reasons.insert(index, reason);
                                failed.push(index);
                            }
                        }
                    }
                    // Once after the first registration and after a backup restore, not after every edit. In
                    // the status bar: another application holding a key is no reason for a window at start-up.
                    if WARN_ON_NEXT_REGISTRATION.swap(false, Ordering::Relaxed) && !failed.is_empty() {
                        let lines = failed_hotkey_lines(&all, &failed, &reasons);
                        let message = failed_hotkeys_text(&lines);
                        log::warn!("{}", message.replace('\n', " "));
                        store.status_line.set(message);
                    }
                });
            });
        };
        if let Some(owner) = store.app_owner {
            owner.run(setup);
        } else {
            setup();
        }
    });
}

/// Whether the next registration reports the hotkeys the system refused. True at start-up.
static WARN_ON_NEXT_REGISTRATION: AtomicBool = AtomicBool::new(true);

/// Monotonic generation counter so cancelled registrations from an earlier effect run cannot
/// overwrite newer registration status or emit spurious failure warnings.
static REGISTRATION_GEN: AtomicU64 = AtomicU64::new(0);

/// Why a global hotkey failed to register with the operating system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HotkeyFailureReason {
    /// Already registered by another application or by an earlier configured hotkey.
    AlreadyInUse,
    /// Key code cannot be mapped or is unsupported for global registration on this platform.
    UnsupportedKey,
    /// System permission is required to listen for or bind global shortcuts.
    PermissionRequired,
    /// Any other error detail returned by the platform registration API.
    SystemError(String),
}

/// Classifies an error string returned by NSH's `register_global_shortcut_result`.
pub(crate) fn classify_registration_error(error: &str) -> HotkeyFailureReason {
    let trimmed = error.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("already registered")
        || lower.contains("already in use")
        || lower.contains("0x80070581")
        || lower.contains("error_hotkey_already_registered")
        || lower.contains("1409")
    {
        HotkeyFailureReason::AlreadyInUse
    } else if lower.contains("no key for")
        || lower.contains("not supported")
        || lower.contains("unsupported")
        || lower.contains("unknown key")
        || lower.contains("cannot map")
    {
        HotkeyFailureReason::UnsupportedKey
    } else if lower.contains("permission")
        || lower.contains("accessibility")
        || lower.contains("access denied")
    {
        HotkeyFailureReason::PermissionRequired
    } else if lower == "global shortcut registration failed" {
        HotkeyFailureReason::SystemError(String::new())
    } else {
        HotkeyFailureReason::SystemError(trimmed.to_owned())
    }
}

/// Formats a [`HotkeyFailureReason`] as a localized human-readable message.
pub(crate) fn format_failure_reason(reason: &HotkeyFailureReason) -> String {
    match reason {
        HotkeyFailureReason::AlreadyInUse => {
            tr(m::HotkeySettingsWindow_FailureReason_AlreadyInUse).to_owned()
        }
        HotkeyFailureReason::UnsupportedKey => {
            tr(m::HotkeySettingsWindow_FailureReason_UnsupportedKey).to_owned()
        }
        HotkeyFailureReason::PermissionRequired => {
            tr(m::HotkeySettingsWindow_FailureReason_PermissionRequired).to_owned()
        }
        HotkeyFailureReason::SystemError(detail) => {
            let detail = detail.trim();
            if detail.is_empty() {
                tr(m::HotkeySettingsWindow_FailureReason_SystemError).to_owned()
            } else {
                detail.to_owned()
            }
        }
    }
}

/// Formats a row's failed registration status text, appending `reason` when available.
pub(crate) fn format_failed_status(reason: Option<&str>) -> String {
    match reason.map(str::trim).filter(|s| !s.is_empty()) {
        Some(reason) => {
            tr(m::HotkeySettingsWindow_RegistrationFailedWithReason).replace("{0}", reason)
        }
        None => tr(m::HotkeySettingsWindow_RegistrationFailed).to_owned(),
    }
}

/// Asks for the failed-hotkeys warning after the next registration (a restored backup, GPUI
/// `app_settings/backup.rs`).
pub(crate) fn warn_on_next_registration() {
    WARN_ON_NEXT_REGISTRATION.store(true, Ordering::Relaxed);
}

/// One `[keys] task` line per failed hotkey, appending the localized failure reason when known.
pub(crate) fn failed_hotkey_lines(
    hotkeys: &[HotkeySettings],
    failed: &[usize],
    reasons: &BTreeMap<usize, String>,
) -> Vec<String> {
    failed
        .iter()
        .filter_map(|&i| {
            let h = hotkeys.get(i)?;
            let base = format!("[{}] {}", h.hotkey_info.display(), h.task_settings.display_name());
            match reasons.get(&i).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                Some(reason) => Some(format!("{base}: {reason}")),
                None => Some(base),
            }
        })
        .collect()
}

/// "Unable to register hotkey(s):" and the failed hotkeys' `lines` (GPUI `failed_hotkeys_text`).
pub(crate) fn failed_hotkeys_text(lines: &[String]) -> String {
    let word = if lines.len() > 1 {
        tr(m::HotkeyManager_ShowFailedHotkeys_hotkeys)
    } else {
        tr(m::HotkeyManager_ShowFailedHotkeys_hotkey)
    };
    tr(m::HotkeyManager_ShowFailedHotkeys_Unable_to_register_hotkey)
        .replace("{0}", word)
        .replace("{1}", &lines.join("\n"))
}

fn open_main_view(store: AppStore, view: MainView) {
    store.show_main_window();
    store.open_view(view);
}

/// Converts a ShareX [`HotkeyInfo`] into an NSH global shortcut string (`"ctrl+shift+printscreen"`),
/// returning `None` when the key is unset, modifier-only, or unrepresentable by `Shortcut::parse`.
pub(crate) fn hotkey_info_to_nsh_keystroke(info: &HotkeyInfo) -> Option<String> {
    if !info.is_valid() {
        return None;
    }
    let code = info.hotkey.key_code();
    let key = match code {
        8 => "backspace".to_owned(),
        9 => "tab".to_owned(),
        13 => "enter".to_owned(),
        19 => "pause".to_owned(),
        27 => "escape".to_owned(),
        32 => "space".to_owned(),
        33 => "pageup".to_owned(),
        34 => "pagedown".to_owned(),
        35 => "end".to_owned(),
        36 => "home".to_owned(),
        37 => "left".to_owned(),
        38 => "up".to_owned(),
        39 => "right".to_owned(),
        40 => "down".to_owned(),
        44 => "printscreen".to_owned(),
        45 => "insert".to_owned(),
        46 => "delete".to_owned(),
        48..=57 => ((b'0' + (code - 48) as u8) as char).to_string(),
        65..=90 => ((b'a' + (code - 65) as u8) as char).to_string(),
        112..=135 => format!("f{}", code - 111),
        145 => "scrolllock".to_owned(),
        186 => ";".to_owned(),
        187 => "plus".to_owned(),
        188 => ",".to_owned(),
        189 => "minus".to_owned(),
        190 => ".".to_owned(),
        191 => "/".to_owned(),
        192 => "`".to_owned(),
        219 => "[".to_owned(),
        220 => "\\".to_owned(),
        221 => "]".to_owned(),
        222 => "'".to_owned(),
        _ => return None,
    };

    let mut parts = Vec::with_capacity(5);
    if info.hotkey.control() {
        parts.push("ctrl");
    }
    if info.hotkey.alt() {
        parts.push("alt");
    }
    if info.hotkey.shift() {
        parts.push("shift");
    }
    if info.win {
        parts.push("super");
    }
    parts.push(&key);
    let candidate = parts.join("+");
    Shortcut::parse(&candidate, cfg!(target_os = "macos"))
        .ok()
        .map(|_| candidate)
}

/// `DisableHotkeysOnFullscreen`: global hotkeys are ignored while a full screen application is
/// in front, and only then.
fn hotkey_blocked_on_fullscreen(
    disable_on_fullscreen: bool,
    active_window_fullscreen: bool,
) -> bool {
    disable_on_fullscreen && active_window_fullscreen
}

/// Last time each hotkey (by its index in the hotkey list) actually ran, for
/// `HotkeyRepeatLimit`. Kept across re-registrations so editing settings while
/// a key is held does not reset the interval.
static LAST_HOTKEY_RUN: Mutex<BTreeMap<usize, Instant>> = Mutex::new(BTreeMap::new());

/// `HotkeyRepeatLimit`: whether hotkey `index` may run now, recording the run
/// when it may. A non-positive limit disables throttling.
fn hotkey_repeat_allowed(index: usize, limit_ms: i32) -> bool {
    hotkey_repeat_allowed_at(index, limit_ms, Instant::now())
}

fn hotkey_repeat_allowed_at(index: usize, limit_ms: i32, now: Instant) -> bool {
    if limit_ms <= 0 {
        return true;
    }
    let mut last = LAST_HOTKEY_RUN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(previous) = last.get(&index)
        && now.duration_since(*previous) < Duration::from_millis(limit_ms as u64)
    {
        return false;
    }
    last.insert(index, now);
    true
}

/// Collects global shortcuts to register from `hotkeys`. When `disable_hotkeys` is true, only
/// `HotkeyType::DisableHotkeys` stays registered so the user can re-enable hotkeys.
pub(crate) fn collect_global_shortcuts(
    hotkeys: &[HotkeySettings],
    disable_hotkeys: bool,
) -> Vec<(usize, String, HotkeySettings)> {
    hotkeys
        .iter()
        .enumerate()
        .filter(|(_, hk)| {
            hk.task_settings.job != HotkeyType::None
                && (!disable_hotkeys || hk.task_settings.job == HotkeyType::DisableHotkeys)
        })
        .filter_map(|(index, hk)| {
            hotkey_info_to_nsh_keystroke(&hk.hotkey_info)
                .map(|keystroke| (index, keystroke, hk.clone()))
        })
        .collect()
}

/// Builds the tray menu matching the GPUI `menus.rs::tray_menu` structure, prepending a
/// Chrome-style update item whenever a background update is staged or available.
pub(crate) fn build_tray_menu(store: AppStore) -> Vec<MenuItem> {
    let uploads = !store.disable_upload.get();
    let hotkeys_disabled = store.disable_hotkeys.get();
    let mut items = Vec::new();

    match store.update_ui_state.get() {
        crate::store::UpdateUiState::ReadyToRestart { is_installer, .. } => {
            let label = if is_installer {
                tr(m::UpdateMessageWindow_InstallUpdate)
            } else {
                tr(m::AboutWindow_RestartToUpdate)
            };
            items.push(MenuItem::new(label).on_select(move || {
                store.show_main_window();
                store.install_and_restart_update();
            }));
            items.push(MenuItem::separator());
        }
        crate::store::UpdateUiState::AvailableNotifyOnly { .. } => {
            items.push(
                MenuItem::new(tr(m::AboutWindow_NewVersionAvailable)).on_select(move || {
                    store.show_main_window();
                    store.update_dialog_open.set(true);
                }),
            );
            items.push(MenuItem::separator());
        }
        _ => {}
    }

    // `TrayAutoExpandCaptureMenu`: C# opens the Capture submenu as soon as the tray menu
    // shows; the native tray menu has no auto-open, so the capture items are listed expanded
    // at the top instead.
    if store.tray_auto_expand_capture_menu.get() {
        items.extend(tray_capture_menu(store));
        items.push(MenuItem::separator());
    } else {
        items.push(MenuItem::submenu(
            tr(m::MainMenuBuilder_Capture),
            tray_capture_menu(store),
        ));
    }
    if uploads {
        items.push(MenuItem::submenu(
            tr(m::MainMenuBuilder_Upload),
            tray_upload_menu(store),
        ));
    }
    items.push(MenuItem::submenu(
        tr(m::MainMenuBuilder_Workflows),
        tray_workflows_menu(store),
    ));
    items.push(MenuItem::submenu(
        tr(m::MainMenuBuilder_Tools),
        tray_tools_menu(store),
    ));
    items.push(MenuItem::separator());
    items.push(MenuItem::submenu(
        tr(m::MainMenuBuilder_AfterCaptureTasks),
        tray_after_capture_menu(store, uploads),
    ));
    if uploads {
        items.push(MenuItem::submenu(
            tr(m::MainMenuBuilder_AfterUploadTasks),
            tray_after_upload_menu(store),
        ));
        items.push(MenuItem::submenu(
            tr(m::MainMenuBuilder_Destinations),
            tray_destinations_menu(store),
        ));
    }
    items.push(MenuItem::separator());
    items.push(MenuItem::new(tr(m::MainMenuBuilder_ApplicationSettings)).on_select(move || {
        open_main_view(store, MainView::ApplicationSettings);
    }));
    items.push(MenuItem::new(tr(m::MainMenuBuilder_TaskSettings)).on_select(move || {
        open_main_view(store, MainView::TaskSettings);
    }));
    items.push(MenuItem::new(tr(m::MainMenuBuilder_HotkeySettings)).on_select(move || {
        open_main_view(store, MainView::HotkeySettings);
    }));
    items.push(
        MenuItem::new(if hotkeys_disabled {
            tr(m::MainMenuBuilder_EnableHotkeys)
        } else {
            tr(m::MainMenuBuilder_DisableHotkeys)
        })
        .on_select(move || store.toggle_disable_hotkeys()),
    );
    items.push(MenuItem::new(tr(m::MainMenuBuilder_DestinationSettings)).on_select(move || {
        open_main_view(store, MainView::DestinationSettings);
    }));
    items.push(MenuItem::new(tr(m::MainMenuBuilder_CustomUploaderSettings)).on_select(move || {
        open_main_view(store, MainView::CustomUploaderSettings);
    }));
    items.push(MenuItem::separator());
    items.push(
        MenuItem::new(tr(m::MainMenuBuilder_ScreenshotsFolder)).on_select(move || {
            store.open_screenshots_folder();
        }),
    );
    items.push(
        MenuItem::new(tr(m::MainMenuBuilder_History)).on_select(move || {
            store.show_history_workspace(false);
        }),
    );
    let recent = crate::main_recent_tasks::for_tray_menu(store.recent_tasks.get(), store.tray_recent.get());
    if !recent.is_empty() {
        let mut recent_items = Vec::with_capacity(recent.len());
        for rt in recent {
            let copy_rt = rt.clone();
            let open_rt = rt.clone();
            let label = rt.tray_menu_text();
            recent_items.push(MenuItem::submenu(
                label,
                vec![
                    MenuItem::new(tr(m::MainMenuBuilder_Copy)).on_select(move || {
                        if !crate::store_settings::headless() {
                            let _ = sharex_core::clipboard::copy_text(copy_rt.text());
                        }
                    }),
                    MenuItem::new(tr(m::MainMenuBuilder_Open)).on_select(move || {
                        if open_rt.shortened_url.is_empty() && open_rt.url.is_empty() && !open_rt.file_path.is_empty() {
                            crate::flow_diagnostics::open_existing_file(store, std::path::Path::new(&open_rt.file_path));
                        } else if !crate::store_settings::headless() {
                            open_rt.open();
                        }
                    }),
                ],
            ));
        }
        items.push(MenuItem::submenu(
            tr(m::MainMenuBuilder_RecentItems),
            recent_items,
        ));
    }
    items.push(MenuItem::separator());
    if cfg!(target_os = "windows") {
        items.push(MenuItem::new(tr(m::MainMenuBuilder_RestartAsAdministrator)).disabled(true));
    }
    items.push(MenuItem::new(tr(m::MainMenuBuilder_ActionsToolbar)).on_select(move || {
        crate::flow_quick_actions::toggle_actions_toolbar(store);
    }));
    items.push(MenuItem::new(tr(m::MainMenuBuilder_ShowShareX)).on_select(move || {
        store.show_main_window();
    }));
    items.push(MenuItem::new(tr(m::MainMenuBuilder_Exit)).on_select(move || {
        store.request_quit();
    }));
    items
}

fn tray_capture_menu(store: AppStore) -> Vec<MenuItem> {
    let show_cursor = store.show_cursor.get();
    let delay = store.screenshot_delay.get();
    let just_once = store.screenshot_delay_just_once.get();
    let delay_label = tr(m::ScreenshotDelay0S).replace(
        "{0}",
        &sharex_core::locale::decimal_up_to(delay, 1),
    );

    let windows: Vec<MenuItem> = if crate::store_settings::headless() {
        vec![MenuItem::new(tr(m::MainMenuBuilder_NoWindowsFound)).disabled(true)]
    } else {
        let list = sharex_capture::visible_windows();
        if list.is_empty() {
            vec![MenuItem::new(tr(m::MainMenuBuilder_NoWindowsFound)).disabled(true)]
        } else {
            list.into_iter()
                .map(|w| {
                    let title = if w.title.chars().count() > 50 {
                        format!("{}...", w.title.chars().take(50).collect::<String>())
                    } else {
                        w.title
                    };
                    let handle = w.handle;
                    MenuItem::new(title).on_select(move || store.capture_window(handle))
                })
                .collect()
        }
    };

    let monitors: Vec<MenuItem> = if crate::store_settings::headless() {
        vec![MenuItem::new(format!("1. {}", tr(m::MainMenuBuilder_Monitor))).on_select(move || {
            store.capture_monitor(0);
        })]
    } else {
        let list = sharex_capture::monitors().unwrap_or_default();
        if list.is_empty() {
            vec![MenuItem::new(format!("1. {}", tr(m::MainMenuBuilder_Monitor)))
                .on_select(move || store.capture_monitor(0))]
        } else {
            list.iter()
                .enumerate()
                .map(|(index, mon)| {
                    MenuItem::new(format!(
                        "{}. {}x{}",
                        index + 1,
                        mon.bounds.width,
                        mon.bounds.height
                    ))
                    .on_select(move || store.capture_monitor(index))
                })
                .collect()
        }
    };

    let mut delay_items: Vec<MenuItem> = (0..6)
        .map(|d| {
            MenuItem::new(tr(m::ScreenshotDelay0S).replace("{0}", &d.to_string()))
                .checked((delay - d as f64).abs() < 0.01)
                .on_select(move || store.set_screenshot_delay(d as f64))
        })
        .collect();
    delay_items.push(MenuItem::separator());
    delay_items.push(
        MenuItem::new(tr(m::MainMenuBuilder_ScreenshotDelayJustOnce))
            .checked(just_once)
            .on_select(move || store.toggle_screenshot_delay_just_once()),
    );

    vec![
        MenuItem::new(tr(m::MainMenuBuilder_Fullscreen))
            .on_select(move || store.trigger_fullscreen_capture()),
        MenuItem::submenu(tr(m::MainMenuBuilder_Window), windows),
        MenuItem::submenu(tr(m::MainMenuBuilder_Monitor), monitors),
        MenuItem::new(tr(m::MainMenuBuilder_Region))
            .on_select(move || store.open_region_capture()),
        MenuItem::new(tr(m::MainMenuBuilder_RegionTransparent)).on_select(move || {
            store.open_transparent_region_capture_with_task(store.default_task_settings());
        }),
        MenuItem::new(tr(m::MainMenuBuilder_LastRegion))
            .on_select(move || store.capture_last_region()),
        MenuItem::new(tr(m::MainMenuBuilder_ScreenRecording))
            .on_select(move || crate::screen_recording::start_screen_recording_flow(store, false)),
        MenuItem::new(tr(m::MainMenuBuilder_ScreenRecordingGif))
            .on_select(move || crate::screen_recording::start_screen_recording_flow(store, true)),
        MenuItem::new(tr(m::MainMenuBuilder_ScrollingCapture))
            .on_select(move || store.open_tool(crate::tools_views::ActiveTool::ScrollingCapture)),
        MenuItem::new(tr(m::MainMenuBuilder_AutoCapture))
            .on_select(move || store.open_tool(crate::tools_views::ActiveTool::AutoCapture)),
        MenuItem::separator(),
        MenuItem::new(tr(m::MainMenuBuilder_ShowCursor))
            .checked(show_cursor)
            .on_select(move || store.toggle_show_cursor()),
        MenuItem::submenu(delay_label, delay_items),
    ]
}

fn tray_upload_menu(store: AppStore) -> Vec<MenuItem> {
    vec![
        MenuItem::new(tr(m::MainMenuBuilder_UploadFile))
            .on_select(move || store.upload_file_dialog()),
        MenuItem::new(tr(m::MainMenuBuilder_UploadFolder)).on_select(move || {
            crate::flow_upload_dialogs::open_upload_folder_dialog(
                store,
                store.default_task_settings(),
            );
        }),
        MenuItem::new(tr(m::MainMenuBuilder_UploadClipboard)).on_select(move || {
            crate::flow_upload_dialogs::open_clipboard_upload_dialog(
                store,
                store.default_task_settings(),
            );
        }),
        MenuItem::new(tr(m::MainMenuBuilder_UploadText)).on_select(move || {
            crate::flow_upload_dialogs::open_text_upload_dialog(
                store,
                store.default_task_settings(),
                None,
            );
        }),
        MenuItem::new(tr(m::MainMenuBuilder_UploadUrl)).on_select(move || {
            crate::flow_upload_dialogs::open_url_upload_dialog(
                store,
                store.default_task_settings(),
            );
        }),
        MenuItem::new(tr(m::MainMenuBuilder_DragAndDropUpload))
            .on_select(move || crate::flow_upload_dialogs::open_drag_drop_upload(store, None)),
        MenuItem::new(tr(m::MainMenuBuilder_ShortenUrl)).on_select(move || {
            crate::flow_upload_dialogs::open_shorten_url_dialog(
                store,
                store.default_task_settings(),
            );
        }),
    ]
}

fn tray_workflows_menu(store: AppStore) -> Vec<MenuItem> {
    let only_edited = store.workflows_only_edited.get();
    store
        .hotkeys
        .get()
        .into_iter()
        .enumerate()
        .filter_map(|(index, hotkey)| {
            let task = &hotkey.task_settings;
            if task.job == HotkeyType::None || (only_edited && task.is_using_default_settings()) {
                return None;
            }
            let mut title = task.display_name();
            if !task.is_using_default_settings() {
                title.push('*');
            }
            if hotkey.hotkey_info.is_valid() {
                title.push_str(&format!("    {}", hotkey.hotkey_info.display()));
            }
            Some(MenuItem::new(title).on_select(move || store.run_workflow(index)))
        })
        .collect()
}

fn tray_tools_menu(store: AppStore) -> Vec<MenuItem> {
    let hidden = store.hidden_tools.get();
    tool_categories()
        .into_iter()
        .filter_map(|(header, entries)| {
            let visible: Vec<MenuItem> = entries
                .into_iter()
                .filter(|entry| !hidden.iter().any(|h| h == entry.id))
                .map(|entry| {
                    let action = entry.action;
                    let mut item = MenuItem::new(entry.label).disabled(!entry.enabled);
                    if entry.enabled {
                        item = item.on_select(move || {
                            store.show_main_window();
                            action(store);
                        });
                    }
                    item
                })
                .collect();
            (!visible.is_empty()).then(|| MenuItem::submenu(header, visible))
        })
        .collect()
}

fn tray_after_capture_menu(store: AppStore, uploads: bool) -> Vec<MenuItem> {
    let current = store.after_capture.get();
    let presets = store.image_effect_presets.get();
    let selected_preset = store.selected_image_effect_preset.get();
    let mut items = Vec::new();
    for &(flag, _) in AfterCaptureTasks::ALL {
        if !uploads
            && (flag == AfterCaptureTasks::ShowBeforeUploadWindow
                || flag == AfterCaptureTasks::UploadImageToHost)
        {
            continue;
        }
        items.push(
            MenuItem::new(after_capture_task_description(flag))
                .checked(current.contains(flag))
                .on_select(move || store.toggle_after_capture(flag)),
        );
        if flag == AfterCaptureTasks::AddImageEffects {
            let preset_items: Vec<MenuItem> = if presets.is_empty() {
                vec![MenuItem::new(tr(m::MainMenuBuilder_NoImageEffectPresets)).disabled(true)]
            } else {
                presets
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        MenuItem::new(name.clone())
                            .checked(selected_preset == index as i32)
                            .on_select(move || store.select_image_effect_preset(index as i32))
                    })
                    .collect()
            };
            items.push(MenuItem::submenu(
                tr(m::MainMenuBuilder_ImageEffects),
                preset_items,
            ));
        }
    }
    items
}

fn tray_after_upload_menu(store: AppStore) -> Vec<MenuItem> {
    let current = store.after_upload.get();
    AfterUploadTasks::ALL
        .iter()
        .map(|&(flag, _)| {
            MenuItem::new(after_upload_task_description(flag))
                .checked(current.contains(flag))
                .on_select(move || store.toggle_after_upload(flag))
        })
        .collect()
}

fn tray_destinations_menu(store: AppStore) -> Vec<MenuItem> {
    let mut items: Vec<MenuItem> = menu_sections(store)
        .into_iter()
        .map(|section| {
            let kind = section.kind;
            let mut entries: Vec<_> = section
                .items
                .into_iter()
                .map(|item| {
                    MenuItem::new(item.label)
                        .checked(item.selected)
                        .on_select(move || pick_menu_destination(store, kind, &item.value))
                })
                .collect();
            if entries.is_empty() {
                entries.push(tray_destination_settings(store));
            }
            MenuItem::submenu(section.header, entries)
        })
        .collect();
    items.push(MenuItem::separator());
    items.push(tray_destination_settings(store));
    items
}

fn tray_destination_settings(store: AppStore) -> MenuItem {
    MenuItem::new(tr(m::MainMenuBuilder_DestinationSettings)).on_select(move || {
        open_main_view(store, MainView::DestinationSettings);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_core::{InputKey, settings::hotkeys::default_hotkeys};

    #[test]
    fn converts_hotkey_info_to_valid_nsh_keystrokes() {
        let print = HotkeyInfo::new(InputKey::new(InputKey::PRINT_SCREEN, false, false, false));
        assert_eq!(hotkey_info_to_nsh_keystroke(&print).as_deref(), Some("printscreen"));

        let shift_print =
            HotkeyInfo::new(InputKey::new(InputKey::PRINT_SCREEN, false, true, false));
        assert_eq!(
            hotkey_info_to_nsh_keystroke(&shift_print).as_deref(),
            Some("shift+printscreen")
        );

        let combo = HotkeyInfo {
            hotkey: InputKey::new(116, true, true, true),
            win: true,
        };
        assert_eq!(
            hotkey_info_to_nsh_keystroke(&combo).as_deref(),
            Some("ctrl+alt+shift+super+f5")
        );

        let invalid = HotkeyInfo::new(InputKey::NONE);
        assert_eq!(hotkey_info_to_nsh_keystroke(&invalid), None);

        let mod_only = HotkeyInfo {
            hotkey: InputKey::NONE,
            win: true,
        };
        assert_eq!(hotkey_info_to_nsh_keystroke(&mod_only), None);
    }

    #[test]
    fn tray_clicks_run_their_configured_actions() {
        use sharex_core::settings::ApplicationConfig;
        use TrayClickKind::{Double, Keyboard, Middle, Primary};

        let config = ApplicationConfig::default();
        let time = Some(Duration::from_millis(500));
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let run = TrayStep::Run;

        // A lone left click waits out the double click time.
        let mut clicks = TrayClicks::default();
        assert_eq!(clicks.click(Primary, &config, time, start), TrayStep::Wait(1));
        assert!(clicks.take(1));
        assert!(!clicks.take(1));
        assert_eq!(clicks.click(Middle, &config, time, start), run(config.tray_middle_click_action));

        // A double click cancels the waiting left click and swallows the second one.
        assert_eq!(clicks.click(Primary, &config, time, after(1000)), TrayStep::Wait(2));
        assert_eq!(clicks.click(Double, &config, time, after(1100)), run(HotkeyType::OpenMainWindow));
        assert!(!clicks.take(2));
        assert_eq!(clicks.click(Primary, &config, time, after(1200)), TrayStep::Ignore);
        assert_eq!(clicks.click(Primary, &config, time, after(1300)), TrayStep::Wait(3));

        // Two clicks the system did not pair both run; a later double click takes only the newer one.
        assert_eq!(clicks.click(Primary, &config, time, after(1400)), TrayStep::Wait(4));
        assert_eq!(clicks.click(Double, &config, time, after(1500)), run(HotkeyType::OpenMainWindow));
        assert!(clicks.take(3));
        assert!(!clicks.take(4));

        // Enter or Space is never delayed or swallowed, even right after a double click.
        assert_eq!(clicks.click(Keyboard, &config, time, after(1550)), run(HotkeyType::RectangleRegion));

        // No delay where double clicks are not reported, or with no double click action.
        assert_eq!(clicks.click(Primary, &config, None, start), run(HotkeyType::RectangleRegion));
        let off = ApplicationConfig {
            tray_left_double_click_action: HotkeyType::None,
            ..ApplicationConfig::default()
        };
        assert_eq!(clicks.click(Primary, &off, time, start), run(HotkeyType::RectangleRegion));
        assert_eq!(clicks.click(Double, &off, time, start), TrayStep::Ignore);
    }

    #[test]
    fn issue_2108_bindings_map_to_nsh_keystrokes() {
        let cases = [
            (InputKey::new(145, false, false, false), "scrolllock", "Scroll Lock"),
            (InputKey::new(19, false, false, false), "pause", "Pause"),
            (InputKey::new(InputKey::PRINT_SCREEN, false, false, false), "printscreen", "Print Screen"),
            (InputKey::new(InputKey::PRINT_SCREEN, false, false, true), "alt+printscreen", "Alt + Print Screen"),
            (InputKey::new(InputKey::PRINT_SCREEN, true, false, false), "ctrl+printscreen", "Ctrl + Print Screen"),
            (
                InputKey::new(InputKey::PRINT_SCREEN, true, false, true),
                "ctrl+alt+printscreen",
                "Ctrl + Alt + Print Screen",
            ),
            (InputKey::new(19, true, false, false), "ctrl+pause", "Ctrl + Pause"),
        ];
        for (input, expected, label) in cases {
            let info = HotkeyInfo::new(input);
            assert!(info.is_valid(), "{label} should be valid");
            assert_eq!(hotkey_info_to_nsh_keystroke(&info).as_deref(), Some(expected), "{label}");
        }
    }

    #[test]
    fn csharp_19_0_2_hotkeys_config_entries_migrate_to_nsh_keystrokes() {
        let json = r#"{
            "Hotkeys": [
                { "HotkeyInfo": { "Hotkey": "Scroll", "Win": false }, "TaskSettings": { "Job": "RectangleRegion" } },
                { "HotkeyInfo": { "Hotkey": "Pause", "Win": false }, "TaskSettings": { "Job": "ActiveWindow" } },
                { "HotkeyInfo": { "Hotkey": "PrintScreen", "Win": false }, "TaskSettings": { "Job": "PrintScreen" } },
                { "HotkeyInfo": { "Hotkey": "PrintScreen, Alt", "Win": false }, "TaskSettings": { "Job": "ActiveWindow" } },
                { "HotkeyInfo": { "Hotkey": "PrintScreen, Control", "Win": false }, "TaskSettings": { "Job": "RectangleRegion" } },
                { "HotkeyInfo": { "Hotkey": "PrintScreen, Control, Alt", "Win": false }, "TaskSettings": { "Job": "ScreenRecorder" } }
            ]
        }"#;
        let config: sharex_core::settings::HotkeysConfig =
            serde_json::from_str(json).expect("deserialize HotkeysConfig");
        let expected = [
            (145, "scrolllock"),
            (19, "pause"),
            (44, "printscreen"),
            (44, "alt+printscreen"),
            (44, "ctrl+printscreen"),
            (44, "ctrl+alt+printscreen"),
        ];
        assert_eq!(config.hotkeys.len(), expected.len());
        for (entry, (key_code, expected_stroke)) in config.hotkeys.iter().zip(expected) {
            assert_eq!(entry.hotkey_info.hotkey.key_code(), key_code);
            assert!(entry.hotkey_info.is_valid());
            assert_eq!(
                hotkey_info_to_nsh_keystroke(&entry.hotkey_info).as_deref(),
                Some(expected_stroke)
            );
        }
    }

    #[test]
    fn collects_configured_hotkeys_and_respects_disable_hotkeys() {
        let mut list = default_hotkeys();
        list.push(HotkeySettings::new(
            HotkeyType::DisableHotkeys,
            InputKey::new(120, true, false, false), // Ctrl+F9
        ));
        list.push(HotkeySettings::new(HotkeyType::None, InputKey::new(65, true, false, false)));

        let enabled = collect_global_shortcuts(&list, false);
        assert!(enabled.iter().any(|(_, k, _)| k == "ctrl+printscreen"));
        assert!(enabled.iter().any(|(_, k, _)| k == "alt+printscreen"));
        assert!(enabled.iter().any(|(_, k, _)| k == "ctrl+f9"));
        assert!(!enabled.iter().any(|(_, k, _)| k == "ctrl+a"));

        let disabled = collect_global_shortcuts(&list, true);
        assert_eq!(disabled.len(), 1);
        assert_eq!(disabled[0].1, "ctrl+f9");
        assert_eq!(disabled[0].2.task_settings.job, HotkeyType::DisableHotkeys);
    }

    #[test]
    fn hotkeys_are_blocked_on_fullscreen_only_when_the_setting_is_on() {
        assert!(hotkey_blocked_on_fullscreen(true, true));
        assert!(!hotkey_blocked_on_fullscreen(true, false));
        assert!(!hotkey_blocked_on_fullscreen(false, true));
        assert!(!hotkey_blocked_on_fullscreen(false, false));
    }

    #[test]
    fn hotkey_repeats_are_throttled_to_the_configured_interval() {
        let index = 999_001;
        let start = Instant::now();
        assert!(hotkey_repeat_allowed_at(index, 500, start));
        assert!(!hotkey_repeat_allowed_at(
            index,
            500,
            start + Duration::from_millis(499)
        ));
        // A blocked repeat does not restart the interval.
        assert!(hotkey_repeat_allowed_at(
            index,
            500,
            start + Duration::from_millis(500)
        ));
        // Another hotkey is not throttled by this one, and a non-positive
        // limit disables throttling.
        assert!(hotkey_repeat_allowed_at(index + 1, 500, start));
        assert!(hotkey_repeat_allowed_at(index, 0, start));
        assert!(hotkey_repeat_allowed_at(index, -1, start));
    }

    #[test]
    fn the_failed_hotkeys_warning_names_one_or_many() {
        let one = failed_hotkeys_text(&["[Print Screen] Capture entire screen".into()]);
        assert!(one.starts_with("Unable to register hotkey:"), "{one}");
        assert!(one.contains("[Print Screen] Capture entire screen"));
        let many = failed_hotkeys_text(&["[A] a".into(), "[B] b".into()]);
        assert!(many.starts_with("Unable to register hotkeys:"), "{many}");
        assert!(many.contains("[A] a\n[B] b"));
    }

    #[test]
    fn failed_hotkey_lines_show_keys_task_and_reason_and_skip_unknown_indexes() {
        let list = default_hotkeys();
        let mut reasons = BTreeMap::new();
        reasons.insert(
            0,
            format_failure_reason(&HotkeyFailureReason::AlreadyInUse),
        );
        let lines = failed_hotkey_lines(&list, &[0, 9999], &reasons);
        assert_eq!(lines.len(), 1, "{lines:?}");
        let first = &list[0];
        assert_eq!(
            lines[0],
            format!(
                "[{}] {}: {}",
                first.hotkey_info.display(),
                first.task_settings.display_name(),
                "Already in use by another application or hotkey"
            )
        );
        let plain = failed_hotkey_lines(&list, &[0], &BTreeMap::new());
        assert_eq!(
            plain[0],
            format!("[{}] {}", first.hotkey_info.display(), first.task_settings.display_name())
        );
    }

    #[test]
    fn registration_errors_classify_and_format_cleanly() {
        assert_eq!(
            classify_registration_error("hotkey is already registered by another application"),
            HotkeyFailureReason::AlreadyInUse
        );
        assert_eq!(
            classify_registration_error("Windows error 0x80070581"),
            HotkeyFailureReason::AlreadyInUse
        );
        assert_eq!(
            classify_registration_error("Windows has no key for Pause"),
            HotkeyFailureReason::UnsupportedKey
        );
        assert_eq!(
            classify_registration_error("global shortcuts are not supported on this platform"),
            HotkeyFailureReason::UnsupportedKey
        );
        assert_eq!(
            classify_registration_error("system permission denied"),
            HotkeyFailureReason::PermissionRequired
        );
        assert_eq!(
            classify_registration_error("portal refused request"),
            HotkeyFailureReason::SystemError("portal refused request".into())
        );
        assert_eq!(
            classify_registration_error("global shortcut registration failed"),
            HotkeyFailureReason::SystemError(String::new())
        );

        assert_eq!(
            format_failure_reason(&HotkeyFailureReason::AlreadyInUse),
            "Already in use by another application or hotkey"
        );
        assert_eq!(
            format_failure_reason(&HotkeyFailureReason::UnsupportedKey),
            "Key is not supported on this platform"
        );
        assert_eq!(
            format_failure_reason(&HotkeyFailureReason::PermissionRequired),
            "System permission required"
        );
        assert_eq!(
            format_failure_reason(&HotkeyFailureReason::SystemError("   ".into())),
            "System error"
        );
        assert_eq!(
            format_failure_reason(&HotkeyFailureReason::SystemError("portal closed".into())),
            "portal closed"
        );

        assert_eq!(format_failed_status(None), "Registration failed");
        assert_eq!(format_failed_status(Some("  ")), "Registration failed");
        assert_eq!(
            format_failed_status(Some("Already in use by another application or hotkey")),
            "Registration failed: Already in use by another application or hotkey"
        );
    }

    #[test]
    fn tray_destinations_reacts_to_routes_and_configured_shorteners() {
        use sharex_core::destinations_menu::DestinationSectionKind;
        use sharex_uploaders::{DestinationInstance, PremadeFileType};

        #[component]
        fn TrayDestinationsProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            view()
                .child(nsh_base::button().child(text("Configure destinations")).on_press(move || {
                    store.route_store.with(|routes| routes.update(|table| {
                        table.instances.push(DestinationInstance {
                            id: "archive".into(),
                            name: "Team archive".into(),
                            uploader: "AmazonS3".into(),
                            settings: Default::default(),
                            accepts: vec![PremadeFileType::Images, PremadeFileType::OtherFiles],
                            secret_ref: None,
                        });
                        Ok(())
                    })).unwrap();
                    store.pick_route_destination(DestinationSectionKind::File, "archive");
                    let mut config = store.destination_uploaders();
                    config.yourls_api_url = "https://example.com/yourls-api.php".into();
                    store.save_destination_uploaders(config);
                    store.pick_destination(DestinationSectionKind::UrlShortener, "YOURLS", false);
                }))
                .child(text(move || {
                    let menu = format!("{:?}", tray_destinations_menu(store));
                    let settings = tr(m::MainMenuBuilder_DestinationSettings);
                    let header = tr(m::TaskSettingsForm_UpdateUploaderMenuNames_Image_uploader___0_)
                        .replace("{0}", "Team archive");
                    if menu.contains("Imgur") || menu.contains("bit.ly") {
                        "unexpected legacy entries"
                    } else if menu.matches(settings).count() == 5 {
                        "four empty sections link to settings"
                    } else if menu.contains(&header) && menu.contains("yourls.org")
                        && menu.matches(settings).count() == 2
                    {
                        "tray destinations updated"
                    } else {
                        "unexpected menu structure"
                    }
                }))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<TrayDestinationsProbe>(),
        )).unwrap();
        app.wait_for("four empty sections link to settings").unwrap();
        app.press("role:button[Configure destinations]").unwrap();
        app.wait_for("tray destinations updated").unwrap();
    }

    #[test]
    fn custom_shortener_add_remove_and_import_update_menu_and_tray_without_restart() {
        use sharex_core::destinations::URL_SHORTENERS;
        use sharex_core::destinations_menu::DestinationSectionKind;
        use sharex_uploaders::{CustomUploaderDestinationType, CustomUploaderItem};

        #[component]
        fn CustomShortenerProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let show_editor = signal(true);
            view()
                .flex_1()
                .child(nsh_base::button().child(text("Import custom shortener")).on_press(move || {
                    show_editor.set(false);
                    let mut item = CustomUploaderItem::new();
                    item.name = "My Shortener".into();
                    item.destination_type = CustomUploaderDestinationType::URLShortener;
                    store.sxcu_import_pending.set(Some(crate::store::SxcuImportPending {
                        path: std::path::PathBuf::from("short.sxcu"),
                        item,
                        label: "My Shortener".into(),
                        destinations: Some("URL shortener".into()),
                    }));
                    store.confirm_import_custom_uploader(true);
                }))
                .child(text(move || {
                    let sections = menu_sections(store);
                    let shortener = sections
                        .iter()
                        .find(|s| s.kind == DestinationSectionKind::UrlShortener)
                        .expect("URL shortener section");
                    let tray = format!("{:?}", tray_destinations_menu(store));
                    let custom_label = URL_SHORTENERS.describe("CustomURLShortener");
                    let has_in_menu = shortener.items.iter().any(|item| item.value == "CustomURLShortener");
                    let selected_in_menu = shortener
                        .items
                        .iter()
                        .any(|item| item.value == "CustomURLShortener" && item.selected);
                    let has_in_tray = tray.contains(custom_label);
                    let active_header = tr(m::TaskSettingsForm_UpdateUploaderMenuNames_URL_shortener___0_)
                        .replace("{0}", custom_label);
                    let active_in_tray = tray.contains(&active_header);
                    let dest = store.shortener_dest.get();
                    if has_in_menu && selected_in_menu && active_in_tray && dest == "CustomURLShortener" {
                        "custom shortener active in menu and tray"
                    } else if has_in_menu && has_in_tray {
                        "custom shortener listed in menu and tray"
                    } else if !has_in_menu && !has_in_tray {
                        "no custom shortener in menu or tray"
                    } else {
                        "custom shortener menu/tray mismatch"
                    }
                }))
                .child(when(
                    move || show_editor.get(),
                    move || crate::custom_uploader_settings::custom_uploader_settings_view(store),
                ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<CustomShortenerProbe>());
        config.viewport = nsh_core::geometry::Size::new(
            nsh_core::geometry::Points(1200.0),
            nsh_core::geometry::Points(800.0),
        );
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("no custom shortener in menu or tray").unwrap();

        // Adding a custom shortener in Custom uploader settings updates menu and tray without restarting.
        app.press(&format!("role:button[{}]", tr(m::CustomUploaderSettingsWindow_New))).unwrap();
        app.press(&format!("role:switch[{}]", tr(m::CustomUploaderSettingsWindow_URLShortener))).unwrap();
        app.wait_for("custom shortener listed in menu and tray").unwrap();

        // Removing the last custom shortener clears it from menu and tray without restarting.
        app.press(&format!("role:button[{}]", tr(m::CustomUploaderSettingsWindow_Remove))).unwrap();
        app.wait_for("no custom shortener in menu or tray").unwrap();

        // Importing a custom shortener with activation updates shortener_dest, menu, and tray immediately.
        app.press("role:button[Import custom shortener]").unwrap();
        app.wait_for("custom shortener active in menu and tray").unwrap();
    }

    #[test]
    fn tray_menu_matches_gpui_structure() {
        use std::sync::Mutex;

        static DUMP: Mutex<(String, String, String)> =
            Mutex::new((String::new(), String::new(), String::new()));

        #[component]
        fn TrayProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let full_dump = format!("{:?}", build_tray_menu(store));
            store.disable_upload.set(true);
            store.disable_hotkeys.set(true);
            let restricted_dump = format!("{:?}", build_tray_menu(store));
            store.tray_auto_expand_capture_menu.set(true);
            let expanded_dump = format!("{:?}", build_tray_menu(store));
            *DUMP.lock().unwrap() = (full_dump, restricted_dump, expanded_dump);
            text("tray-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<TrayProbe>(),
        ))
        .unwrap();
        app.wait_for("tray-probe-ready").unwrap();
        drop(app);

        let (debug_dump, restricted_dump, expanded_dump) = DUMP.lock().unwrap().clone();

        for expected in [
            tr(m::MainMenuBuilder_Capture),
            tr(m::MainMenuBuilder_Upload),
            tr(m::MainMenuBuilder_Workflows),
            tr(m::MainMenuBuilder_Tools),
            tr(m::MainMenuBuilder_AfterCaptureTasks),
            tr(m::MainMenuBuilder_AfterUploadTasks),
            tr(m::MainMenuBuilder_Destinations),
            tr(m::MainMenuBuilder_ApplicationSettings),
            tr(m::MainMenuBuilder_TaskSettings),
            tr(m::MainMenuBuilder_HotkeySettings),
            tr(m::MainMenuBuilder_DisableHotkeys),
            tr(m::MainMenuBuilder_DestinationSettings),
            tr(m::MainMenuBuilder_CustomUploaderSettings),
            tr(m::MainMenuBuilder_ScreenshotsFolder),
            tr(m::MainMenuBuilder_History),
            tr(m::MainMenuBuilder_ActionsToolbar),
            tr(m::MainMenuBuilder_ShowShareX),
            tr(m::MainMenuBuilder_Exit),
        ] {
            assert!(
                debug_dump.contains(expected),
                "tray menu missing {expected:?}"
            );
        }
        assert!(
            !debug_dump.contains(tr(m::MainMenuBuilder_ImageHistory)),
            "tray menu should not duplicate unified History with Image history"
        );
        // All 23 after-capture flags and 6 after-upload flags are included.
        for &(flag, _) in AfterCaptureTasks::ALL {
            let desc = format!("{:?}", after_capture_task_description(flag));
            assert!(
                debug_dump.contains(&desc),
                "tray menu missing after-capture flag {:?}",
                flag
            );
        }
        for &(flag, _) in AfterUploadTasks::ALL {
            let desc = format!("{:?}", after_upload_task_description(flag));
            assert!(
                debug_dump.contains(&desc),
                "tray menu missing after-upload flag {:?}",
                flag
            );
        }

        // When upload is disabled and hotkeys are disabled: Upload/AfterUpload/Destinations hide,
        // and "Disable hotkeys" switches to "Enable hotkeys".
        assert!(!restricted_dump.contains(&format!("Submenu {{ label: {:?}", tr(m::MainMenuBuilder_Upload))));
        assert!(!restricted_dump.contains(&format!("Submenu {{ label: {:?}", tr(m::MainMenuBuilder_AfterUploadTasks))));
        assert!(!restricted_dump.contains(&format!("Submenu {{ label: {:?}", tr(m::MainMenuBuilder_Destinations))));
        assert!(restricted_dump.contains(tr(m::MainMenuBuilder_EnableHotkeys)));

        // With `TrayAutoExpandCaptureMenu` on, the capture items are expanded at the top of
        // the tray menu instead of sitting under a Capture submenu.
        assert!(
            !expanded_dump.contains(&format!(
                "Submenu {{ label: {:?}",
                tr(m::MainMenuBuilder_Capture)
            )),
            "expanded tray menu should not nest the capture items under Capture"
        );
        assert!(
            expanded_dump.contains(tr(m::MainMenuBuilder_Fullscreen)),
            "expanded tray menu should still list the capture items"
        );
    }

    #[test]
    fn app_icon_decodes_for_tray() {
        let icon = app_icon_src().expect("embedded ShareX logo PNG should decode");
        assert!(!icon.is_empty());
        assert_eq!(icon, app_icon_src().unwrap());
    }

    #[test]
    fn white_icon_decodes_for_tray() {
        let icon = white_icon_src().expect("embedded white ShareX ICO should decode");
        assert!(!icon.is_empty());
        assert_ne!(icon, app_icon_src().unwrap());
    }

    #[test]
    fn tray_menu_shows_update_action_when_staged_or_notify_only() {
        use std::sync::Mutex;

        static DUMPS: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());

        #[component]
        fn TrayUpdateProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let idle = format!("{:?}", build_tray_menu(store));
            store.update_ui_state.set(crate::store::UpdateUiState::ReadyToRestart {
                version: "v0.5.2".into(),
                is_installer: false,
            });
            let ready = format!("{:?}", build_tray_menu(store));
            store.update_ui_state.set(crate::store::UpdateUiState::ReadyToRestart {
                version: "v0.5.2".into(),
                is_installer: true,
            });
            let installer = format!("{:?}", build_tray_menu(store));
            store
                .update_ui_state
                .set(crate::store::UpdateUiState::AvailableNotifyOnly {
                    version: "v0.5.2".into(),
                    staging_error: None,
                });
            let notify = format!("{:?}", build_tray_menu(store));
            *DUMPS.lock().unwrap() = vec![
                ("idle", idle),
                ("ready", ready),
                ("installer", installer),
                ("notify", notify),
            ];
            text("tray-update-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<TrayUpdateProbe>(),
        ))
        .unwrap();
        app.wait_for("tray-update-probe-ready").unwrap();
        drop(app);

        let dumps = DUMPS.lock().unwrap().clone();
        let get = |k: &str| dumps.iter().find(|(name, _)| *name == k).unwrap().1.as_str();
        let restart = tr(m::AboutWindow_RestartToUpdate);
        let install = tr(m::UpdateMessageWindow_InstallUpdate);
        let available = tr(m::AboutWindow_NewVersionAvailable);

        assert!(!get("idle").contains(restart));
        assert!(!get("idle").contains(install));
        assert!(!get("idle").contains(available));

        assert!(get("ready").contains(restart));
        assert!(get("installer").contains(install));
        assert!(get("notify").contains(available));
    }
}
