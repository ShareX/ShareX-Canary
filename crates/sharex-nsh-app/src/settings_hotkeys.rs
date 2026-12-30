//! Hotkey settings page: the hotkey list editor ported from the GPUI app's `hotkey_settings.rs` (#2009).
//!
//! Page state (selection, key capture, the open task picker) lives in signals made when the page opens;
//! the list itself is `AppStore::hotkeys`, saved to `HotkeysConfig.json` after every edit.

#[allow(dead_code)]
#[path = "sys/hotkeys_protocol.rs"]
mod hotkeys_protocol;

use std::collections::{BTreeMap, HashSet};

use nsh_base::{button, input};
use nsh_core::{
    element::{Position, batch, cleanup, desktop::window as app_window},
    geometry::{px, size},
    keymap::Modifiers,
    prelude::*,
};
use sharex_core::{
    HotkeyCategory, HotkeyInfo, HotkeyType, InputKey, settings::HotkeySettings,
    text::hotkey_type_description,
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, action_button, card, check_item, choice_chip, icon, section_heading,
};
use sharex_session::{Compositor, SessionProfile, SessionType};

use crate::{
    desktop_integration::{
        HotkeyFailureReason, format_failed_status, format_failure_reason,
        hotkey_info_to_nsh_keystroke,
    },
    settings_task::{Target, task_page},
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
};

/// Width of the hotkey column; the task column takes the rest.
const KEY_COL: f32 = 200.0;
const STATUS_COL: f32 = 220.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HotkeyStatus {
    Registered,
    Failed,
    NotConfigured,
}

/// Computes registration status for row `index`: mirrors `desktop_integration::collect_global_shortcuts`,
/// marking unrepresentable keystrokes, duplicates, and OS registration failures as `Failed`.
fn row_status(
    hotkeys: &[HotkeySettings],
    index: usize,
    disable_hotkeys: bool,
    failed_hotkeys: &[usize],
) -> HotkeyStatus {
    let Some(hk) = hotkeys.get(index) else {
        return HotkeyStatus::NotConfigured;
    };
    if hk.task_settings.job == HotkeyType::None || !hk.hotkey_info.is_valid() {
        return HotkeyStatus::NotConfigured;
    }
    if disable_hotkeys && hk.task_settings.job != HotkeyType::DisableHotkeys {
        return HotkeyStatus::NotConfigured;
    }
    if failed_hotkeys.contains(&index) {
        return HotkeyStatus::Failed;
    }
    let Some(keystroke) = hotkey_info_to_nsh_keystroke(&hk.hotkey_info) else {
        return HotkeyStatus::Failed;
    };
    let mut seen = HashSet::new();
    for (idx, item) in hotkeys.iter().enumerate() {
        if item.task_settings.job == HotkeyType::None || !item.hotkey_info.is_valid() {
            continue;
        }
        if disable_hotkeys && item.task_settings.job != HotkeyType::DisableHotkeys {
            continue;
        }
        if let Some(k) = hotkey_info_to_nsh_keystroke(&item.hotkey_info) {
            if idx == index {
                return if seen.contains(&keystroke) {
                    HotkeyStatus::Failed
                } else {
                    HotkeyStatus::Registered
                };
            }
            seen.insert(k);
        }
    }
    HotkeyStatus::Registered
}

/// Returns the localized registration failure reason for row `index`, if it is in the failed state.
fn row_failure_reason(
    hotkeys: &[HotkeySettings],
    index: usize,
    disable_hotkeys: bool,
    failed_hotkeys: &[usize],
    failed_reasons: &BTreeMap<usize, String>,
) -> Option<String> {
    if row_status(hotkeys, index, disable_hotkeys, failed_hotkeys) != HotkeyStatus::Failed {
        return None;
    }
    let hk = hotkeys.get(index)?;
    let Some(keystroke) = hotkey_info_to_nsh_keystroke(&hk.hotkey_info) else {
        return Some(format_failure_reason(&HotkeyFailureReason::UnsupportedKey));
    };
    let mut seen = HashSet::new();
    for (idx, item) in hotkeys.iter().enumerate() {
        if item.task_settings.job == HotkeyType::None || !item.hotkey_info.is_valid() {
            continue;
        }
        if disable_hotkeys && item.task_settings.job != HotkeyType::DisableHotkeys {
            continue;
        }
        if let Some(k) = hotkey_info_to_nsh_keystroke(&item.hotkey_info) {
            if idx == index {
                if seen.contains(&keystroke) {
                    return Some(format_failure_reason(&HotkeyFailureReason::AlreadyInUse));
                }
                break;
            }
            seen.insert(k);
        }
    }
    failed_reasons
        .get(&index)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn compositor_label(compositor: &Compositor) -> &str {
    match compositor {
        Compositor::Unknown => "Wayland",
        other => other.name(),
    }
}

fn is_compositor_safe_workflow_name(desc: &str) -> bool {
    !desc.trim().is_empty()
        && !desc
            .chars()
            .any(|c| c.is_control() || matches!(c, ';' | ',' | '#' | '$' | '`' | '"' | '\\'))
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn trigger_command(hk: &HotkeySettings) -> String {
    let desc = &hk.task_settings.description;
    if is_compositor_safe_workflow_name(desc) {
        format!("sharex-trigger -workflow {}", shell_quote(desc))
    } else {
        format!("sharex-trigger -{}", hk.task_settings.job.name())
    }
}

fn display_label(hk: &HotkeySettings) -> String {
    let desc = &hk.task_settings.description;
    if !desc.trim().is_empty() && !desc.chars().any(char::is_control) {
        desc.clone()
    } else {
        hotkey_type_description(hk.task_settings.job).to_string()
    }
}

fn sway_combo(info: &HotkeyInfo) -> Option<String> {
    if !info.is_valid() {
        return None;
    }
    let key = hotkeys_protocol::xkb_keysym(info.hotkey.key_code())?;
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if info.hotkey.control() {
        parts.push("Ctrl");
    }
    if info.hotkey.shift() {
        parts.push("Shift");
    }
    if info.hotkey.alt() {
        parts.push("Mod1");
    }
    if info.win {
        parts.push("Mod4");
    }
    parts.push(key);
    Some(parts.join("+"))
}

fn build_compositor_snippet(hotkeys: &[HotkeySettings], compositor: &Compositor) -> String {
    let entries: Vec<&HotkeySettings> = hotkeys
        .iter()
        .filter(|hk| {
            hk.task_settings.job != HotkeyType::None
                && hk.hotkey_info.is_valid()
                && hotkeys_protocol::xkb_keysym(hk.hotkey_info.hotkey.key_code()).is_some()
        })
        .collect();
    let mut lines = Vec::new();
    match compositor {
        Compositor::Sway => {
            lines.push("# Add to ~/.config/sway/config and run: swaymsg reload".into());
            if entries.is_empty() {
                lines
                    .push("# bindsym Ctrl+Shift+Print exec sharex-trigger -RectangleRegion".into());
            } else {
                for hk in entries {
                    if let Some(combo) = sway_combo(&hk.hotkey_info) {
                        lines.push(format!("bindsym {combo} exec {}", trigger_command(hk)));
                    }
                }
            }
        }
        Compositor::Hyprland => {
            lines.push("# Add to ~/.config/hypr/hyprland.conf".into());
            if entries.is_empty() {
                lines.push(
                    "# bind = CTRL SHIFT, Print, exec, sharex-trigger -RectangleRegion".into(),
                );
            } else {
                for hk in entries {
                    if let Some(key) =
                        hotkeys_protocol::xkb_keysym(hk.hotkey_info.hotkey.key_code())
                    {
                        let mods = hotkeys_protocol::hypr_mods_string(&hk.hotkey_info);
                        lines.push(format!(
                            "bind = {mods}, {key}, exec, {}",
                            trigger_command(hk)
                        ));
                    }
                }
            }
        }
        Compositor::Gnome | Compositor::Kde => {
            lines.push(format!(
                "# {} Custom Shortcuts",
                compositor_label(compositor)
            ));
            for hk in entries {
                lines.push(String::new());
                lines.push(format!("Name:     {}", display_label(hk)));
                lines.push(format!("Command:  {}", trigger_command(hk)));
                lines.push(format!("Shortcut: {}", hk.hotkey_info.display()));
            }
        }
        other => {
            lines.push(format!(
                "# Compositor keybindings for {}",
                compositor_label(other)
            ));
            for hk in entries {
                lines.push(format!(
                    "{}  ->  {}",
                    hk.hotkey_info.display(),
                    trigger_command(hk)
                ));
            }
        }
    }
    lines.join("\n")
}

/// `HotkeyType` category names, in the order the task menu lists them.
const CATEGORIES: [HotkeyCategory; 5] = [
    HotkeyCategory::Upload,
    HotkeyCategory::ScreenCapture,
    HotkeyCategory::ScreenRecord,
    HotkeyCategory::Tools,
    HotkeyCategory::Other,
];

fn category_name(c: HotkeyCategory) -> &'static str {
    match c {
        HotkeyCategory::Upload => tr(h::HotkeyType_Category_Upload),
        HotkeyCategory::ScreenCapture => tr(h::HotkeyType_Category_ScreenCapture),
        HotkeyCategory::ScreenRecord => tr(h::HotkeyType_Category_ScreenRecord),
        HotkeyCategory::Tools => tr(h::HotkeyType_Category_Tools),
        HotkeyCategory::Other => tr(h::HotkeyType_Category_Other),
        HotkeyCategory::None => "",
    }
}

/// Whether this platform can run a job (`menus::job_offered` in the GPUI app).
pub(crate) fn job_offered(job: HotkeyType) -> bool {
    match job {
        HotkeyType::BorderlessWindow | HotkeyType::ActiveWindowBorderless => {
            sharex_tools::borderless_window::available()
        }
        HotkeyType::MouseHighlighter => sharex_tools::mouse_highlighter::AVAILABLE,
        HotkeyType::PixelEditor => false,
        _ => true,
    }
}

/// The jobs of a category the task menu offers, plus the hotkey's current job even when not offered.
fn jobs_in(category: HotkeyCategory, current: Option<HotkeyType>) -> Vec<HotkeyType> {
    HotkeyType::ALL
        .iter()
        .copied()
        .filter(|j| j.category() == category && (job_offered(*j) || current == Some(*j)))
        .collect()
}

/// The Windows virtual-key code of a key event, 0 for a modifier or a key without one.
/// `code` is the physical key (DOM `code`); `key` is the fallback when a backend reports no code.
pub(crate) fn virtual_key(code: &str, key: &str) -> i32 {
    if let Some(vk) = by_code(code) {
        return vk;
    }
    by_key(key)
}

fn function_key(name: &str) -> Option<i32> {
    let n: i32 = name.strip_prefix('F')?.parse().ok()?;
    (1..=24).contains(&n).then_some(111 + n)
}

fn named_key(name: &str) -> Option<i32> {
    Some(match name {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" | "NumpadEnter" => 13,
        "Pause" | "Cancel" => 19,
        "CapsLock" => 20,
        "Escape" => 27,
        "Space" | " " => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "PrintScreen" => 44,
        "Insert" => 45,
        "Delete" => 46,
        "ContextMenu" => 93,
        "NumLock" => 144,
        "ScrollLock" => 145,
        "NumpadMultiply" => 106,
        "NumpadAdd" => 107,
        "NumpadSubtract" => 109,
        "NumpadDecimal" => 110,
        "NumpadDivide" => 111,
        "Semicolon" => 186,
        "Equal" => 187,
        "Comma" => 188,
        "Minus" => 189,
        "Period" => 190,
        "Slash" => 191,
        "Backquote" => 192,
        "BracketLeft" => 219,
        "Backslash" => 220,
        "BracketRight" => 221,
        "Quote" => 222,
        _ => return None,
    })
}

fn by_code(code: &str) -> Option<i32> {
    if let Some(letter) = code.strip_prefix("Key") {
        let c = letter.chars().next().filter(|c| c.is_ascii_uppercase())?;
        return (letter.len() == 1).then_some(c as i32);
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        let c = digit.chars().next().filter(char::is_ascii_digit)?;
        return Some(c as i32);
    }
    if let Some(digit) = code.strip_prefix("Numpad") {
        if let Some(c) = digit.chars().next().filter(char::is_ascii_digit) {
            return (digit.len() == 1).then_some(96 + (c as i32 - '0' as i32));
        }
    }
    function_key(code).or_else(|| named_key(code))
}

fn by_key(key: &str) -> i32 {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return c.to_ascii_uppercase() as i32;
        }
    }
    function_key(key).or_else(|| named_key(key)).unwrap_or(0)
}

/// Whether a key release should finish hotkey capture on backends that may omit key-down
/// (for example Windows `VK_SNAPSHOT` / Print Screen, `Pause`, and `Scroll Lock`).
fn captures_on_key_up(vk: i32) -> bool {
    matches!(vk, 19 | 44 | 145)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CaptureAction {
    Ignore,
    Cancel,
    Update(HotkeyInfo),
    Commit(HotkeyInfo),
}

/// The hotkey a key event makes while a hotkey is captured: modifiers held, plus the key if it has a code.
fn hotkey_of_parts(code: &str, key: &str, modifiers: Modifiers) -> HotkeyInfo {
    let vk = virtual_key(code, key);
    HotkeyInfo {
        hotkey: InputKey::new(vk, modifiers.ctrl, modifiers.shift, modifiers.alt),
        win: modifiers.cmd,
    }
}

/// Decides how a key-down or key-up event affects active hotkey recording without double-capturing
/// keys already committed on key-down.
fn capture_key_event(
    is_down: bool,
    repeat: bool,
    code: &str,
    key: &str,
    modifiers: Modifiers,
) -> CaptureAction {
    if repeat {
        return CaptureAction::Ignore;
    }
    if is_down {
        if key == "Escape" || code == "Escape" {
            return CaptureAction::Cancel;
        }
        let info = hotkey_of_parts(code, key, modifiers);
        if info.is_valid() {
            CaptureAction::Commit(info)
        } else {
            CaptureAction::Update(info)
        }
    } else {
        let vk = virtual_key(code, key);
        if captures_on_key_up(vk) {
            let info = hotkey_of_parts(code, key, modifiers);
            if info.is_valid() {
                return CaptureAction::Commit(info);
            }
        }
        CaptureAction::Ignore
    }
}

/// Hotkey Settings page backed by `sharex_core::settings::HotkeysConfig`.
pub(crate) fn hotkey_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let selected = signal(None::<usize>);
    let capturing = signal(None::<usize>);
    let stop_capture = move || {
        batch(|| {
            capturing.set(None);
            store.hotkeys_suspended.set(false);
        });
    };
    let start_capture = move |row: usize| {
        batch(|| {
            store.set_hotkey_key(row, None);
            capturing.set(Some(row));
            store.hotkeys_suspended.set(true);
        });
    };
    cleanup(move || store.hotkeys_suspended.set(false));
    let job_menu = signal(None::<usize>);
    let category = signal(HotkeyCategory::Upload);
    let confirm_reset = signal(false);
    let show_snippet = signal(false);
    let snippet_copied = signal(false);
    let disabled = signal(load_app_config().disable_hotkeys);
    // The hotkey whose own task settings are open under the list ("Edit task").
    let editing = signal(None::<usize>);
    let profile = SessionProfile::detect();
    let is_wayland = profile.session_type == SessionType::Wayland;
    let compositor = profile.compositor;

    let count = move || store.hotkeys.with(Vec::len);
    let has_selection = move || {
        selected
            .get_untracked()
            .is_some_and(|s| s < store.hotkeys.with_untracked(Vec::len))
    };

    let toolbar = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_Add),
            ActionVariant::Primary,
            move || {
                stop_capture();
                selected.set(Some(store.add_hotkey()));
            },
        ))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_Remove),
            ActionVariant::Secondary,
            move || {
                stop_capture();
                job_menu.set(None);
                if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                    selected.set(store.remove_hotkey(s));
                }
            },
        ))
        .child(
            view()
                .tooltip(sharex_nsh_ui::styled_tooltip(
                    t,
                    tr(m::HotkeySettingsWindow_EditTaskSettings),
                ))
                .child(action_button(
                    t,
                    tr(m::HotkeySettingsWindow_EditTask),
                    ActionVariant::Secondary,
                    move || {
                        stop_capture();
                        if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                            editing.set(Some(s));
                        }
                    },
                )),
        )
        .child(action_button(
            t,
            tr(m::MainWindow_RunAction),
            ActionVariant::Secondary,
            move || {
                stop_capture();
                if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                    store.run_workflow(s);
                }
            },
        ))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_Duplicate),
            ActionVariant::Secondary,
            move || {
                stop_capture();
                if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                    if let Some(next) = store.duplicate_hotkey(s) {
                        selected.set(Some(next));
                    }
                }
            },
        ))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_MoveUp),
            ActionVariant::Secondary,
            move || {
                stop_capture();
                if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                    if let Some(next) = store.move_hotkey(s, -1) {
                        selected.set(Some(next));
                    }
                }
            },
        ))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_MoveDown),
            ActionVariant::Secondary,
            move || {
                stop_capture();
                if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                    if let Some(next) = store.move_hotkey(s, 1) {
                        selected.set(Some(next));
                    }
                }
            },
        ))
        .child(view().flex_1())
        .child(when(
            move || is_wayland,
            move || {
                action_button(
                    t,
                    tr(m::HotkeySettingsWindow_Snippet),
                    ActionVariant::Secondary,
                    move || {
                        stop_capture();
                        snippet_copied.set(false);
                        show_snippet.set(!show_snippet.get_untracked());
                    },
                )
            },
        ))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_ResetWithEllipsis),
            ActionVariant::Ghost,
            move || {
                stop_capture();
                confirm_reset.set(true);
            },
        ));

    let banner = move || {
        card(t)
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text(tr(
                    m::HotkeySettingsWindow_GlobalHotkeysAreCurrentlyDisabled,
                ))
                .text_size(px(13.0))
                .text_color(move || t.text()),
            )
            .child(action_button(
                t,
                tr(m::HotkeySettingsWindow_EnableHotkeys),
                ActionVariant::Primary,
                move || {
                    stop_capture();
                    update_app_config(|cfg| cfg.disable_hotkeys = false);
                    disabled.set(false);
                },
            ))
    };

    let wayland_compositor = compositor.clone();
    let wayland_banner = move || {
        card(t)
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                text(
                    tr(m::HotkeySettingsWindow_GlobalShortcutsUseCompositorBindings)
                        .replace("{0}", wayland_compositor.name()),
                )
                .text_size(px(13.0))
                .text_color(move || t.text()),
            )
            .child(
                view()
                    .tooltip(sharex_nsh_ui::styled_tooltip(
                        t,
                        tr(m::HotkeySettingsWindow_CompositorHotkeySnippet),
                    ))
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_CompositorSnippet),
                        ActionVariant::Secondary,
                        move || {
                            stop_capture();
                            snippet_copied.set(false);
                            show_snippet.set(true);
                        },
                    )),
            )
    };

    let snippet_compositor = compositor.clone();
    let snippet_card = move || {
        let snippet_text = store
            .hotkeys
            .with(|list| build_compositor_snippet(list, &snippet_compositor));
        let snippet_for_copy = snippet_text.clone();
        let title = tr(m::HotkeySettingsWindow_CompositorHotkeySnippetFor)
            .replace("{0}", compositor_label(&snippet_compositor));
        card(t)
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_heading(t, title))
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_Close),
                        ActionVariant::Ghost,
                        move || show_snippet.set(false),
                    )),
            )
            .child(
                text(tr(m::HotkeySettingsWindow_CopyTheseBindings))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(
                input()
                    .value(snippet_text)
                    .multiline(true)
                    .w_full()
                    .h(px(160.0))
                    .px_3()
                    .py_2()
                    .rounded(px(4.0))
                    .bg(move || t.bg_main())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_size(px(12.0))
                    .text_color(move || t.text()),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(when(
                        move || snippet_copied.get(),
                        move || {
                            text(tr(m::HotkeySettingsWindow_Copied))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary())
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_Copy),
                        ActionVariant::Primary,
                        move || {
                            if !crate::store_settings::headless() {
                                let _ = sharex_core::clipboard::copy_text(&snippet_for_copy);
                            }
                            snippet_copied.set(true);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_Close),
                        ActionVariant::Secondary,
                        move || {
                            show_snippet.set(false);
                        },
                    )),
            )
    };

    let reset_card = move || {
        card(t)
            .child(section_heading(
                t,
                tr(m::HotkeySettingsWindow_ResetHotkeysQuestion),
            ))
            .child(
                text(tr(m::HotkeySettingsWindow_ResetHotkeysDescription))
                    .text_size(px(13.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_Cancel),
                        ActionVariant::Secondary,
                        move || {
                            confirm_reset.set(false);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(m::HotkeySettingsWindow_Reset),
                        ActionVariant::Primary,
                        move || {
                            stop_capture();
                            store.reset_hotkeys();
                            selected.set(None);
                            job_menu.set(None);
                            confirm_reset.set(false);
                        },
                    )),
            )
    };

    let rows = list(count, move |at: Position| {
        let i = at.index();
        let key_button = element_ref();
        let hk = computed(move || store.hotkeys.with(|v| v.get(i).cloned()));
        let task_name = move || {
            hk.get()
                .map(|h| h.task_settings.display_name())
                .unwrap_or_default()
        };
        let customized = move || {
            hk.get()
                .is_some_and(|h| !h.task_settings.is_using_default_settings())
        };
        let status = computed(move || {
            store.hotkeys.with(|v| {
                store
                    .failed_hotkeys
                    .with(|failed| row_status(v, i, disabled.get(), failed))
            })
        });
        let failure_text = computed(move || {
            store.hotkeys.with(|v| {
                store.failed_hotkeys.with(|failed| {
                    store.failed_hotkey_reasons.with(|reasons| {
                        let reason = row_failure_reason(v, i, disabled.get(), failed, reasons);
                        format_failed_status(reason.as_deref())
                    })
                })
            })
        });
        let key_name = move || {
            if capturing.get() == Some(i) {
                return tr(m::HotkeySettingsWindow_PressAHotkey).to_owned();
            }
            match hk.get() {
                Some(h) if h.hotkey_info.hotkey != InputKey::NONE => h.hotkey_info.display(),
                _ => tr(m::HotkeySettingsWindow_NotConfigured).to_owned(),
            }
        };
        view()
            .flex_row()
            .w_full()
            .items_center()
            .gap_2()
            .py_1()
            .px_3()
            .border_b_1()
            .border_color(move || t.separator())
            .bg(move || {
                if selected.get() == Some(i) {
                    t.control_bg_hover()
                } else {
                    Hsla::transparent_black()
                }
            })
            .child(
                button()
                    .on_press(move || {
                        stop_capture();
                        selected.set(Some(i));
                        job_menu.set(if job_menu.get_untracked() == Some(i) {
                            None
                        } else {
                            Some(i)
                        });
                    })
                    .flex_1()
                    .h(px(34.0))
                    .px_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        text(task_name)
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(when(customized, move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .text_color(move || t.palette().accent_icon.to_hsla())
                            .child(icon(i::EDIT, 13.0))
                            .child(
                                text(tr(m::HotkeySettingsWindow_ThisTaskHasCustomSettings))
                                    .text_size(px(11.0))
                                    .text_color(move || t.text_secondary()),
                            )
                    })),
            )
            .child(
                button()
                    .on_press(move || {
                        stop_capture();
                        selected.set(Some(i));
                        store.run_workflow(i);
                    })
                    .h(px(34.0))
                    .px_2()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .items_center()
                    .justify_center()
                    .text_color(move || t.text())
                    .child(icon(i::PLAY, 14.0)),
            )
            .child(
                button()
                    .on_press(move || {
                        stop_capture();
                        selected.set(Some(i));
                        editing.set(Some(i));
                    })
                    .h(px(34.0))
                    .px_2()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .items_center()
                    .justify_center()
                    .text_color(move || t.text())
                    .child(icon(i::EDIT, 14.0)),
            )
            .child(
                // The wrapper hears the keys: a button takes the focus, its ancestor takes the capture rule.
                view()
                    .capture_keys(move || {
                        if capturing.get() == Some(i) {
                            KeyCapture::All
                        } else {
                            KeyCapture::None
                        }
                    })
                    .on_key_down(move |e: &KeyEvent| {
                        if capturing.get_untracked() != Some(i) {
                            return;
                        }
                        match capture_key_event(true, e.repeat, &e.code, &e.key, e.modifiers) {
                            CaptureAction::Ignore => {}
                            CaptureAction::Cancel => {
                                batch(|| {
                                    store.set_hotkey_key(i, None);
                                    capturing.set(None);
                                    store.hotkeys_suspended.set(false);
                                });
                            }
                            CaptureAction::Update(info) => {
                                store.set_hotkey_key(i, Some(info));
                            }
                            CaptureAction::Commit(info) => {
                                batch(|| {
                                    store.set_hotkey_key(i, Some(info));
                                    capturing.set(None);
                                    store.hotkeys_suspended.set(false);
                                });
                            }
                        }
                    })
                    .on_key_up(move |e: &KeyEvent| {
                        if capturing.get_untracked() != Some(i) {
                            return;
                        }
                        if let CaptureAction::Commit(info) =
                            capture_key_event(false, e.repeat, &e.code, &e.key, e.modifiers)
                        {
                            batch(|| {
                                store.set_hotkey_key(i, Some(info));
                                capturing.set(None);
                                store.hotkeys_suspended.set(false);
                            });
                        }
                    })
                    .w(px(KEY_COL))
                    .child(
                        button()
                            .on_press(move || {
                                selected.set(Some(i));
                                job_menu.set(None);
                                start_capture(i);
                                key_button.focus();
                            })
                            .element_ref(&key_button)
                            .w_full()
                            .h(px(34.0))
                            .px_3()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || {
                                if capturing.get() == Some(i) {
                                    t.accent_border()
                                } else {
                                    t.control_border()
                                }
                            })
                            .justify_center()
                            .child(
                                text(key_name)
                                    .text_size(px(13.0))
                                    .text_color(move || t.text()),
                            ),
                    ),
            )
            .child(
                view()
                    .w(px(STATUS_COL))
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(when(
                        move || status.get() == HotkeyStatus::Registered,
                        move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .text_color(move || t.palette().task_continue_border.to_hsla())
                                .child(icon(i::CIRCLE_CHECK, 15.0))
                                .child(
                                    text(tr(m::HotkeySettingsWindow_Registered))
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                )
                        },
                    ))
                    .child(when(
                        move || status.get() == HotkeyStatus::Failed,
                        move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .accessible(true)
                                .label(move || SharedString::from(failure_text.get()))
                                .tooltip(sharex_nsh_ui::styled_tooltip(t, move || {
                                    SharedString::from(failure_text.get())
                                }))
                                .text_color(move || t.palette().task_cancel_border.to_hsla())
                                .child(icon(i::CIRCLE_X, 15.0))
                                .child(
                                    text(move || failure_text.get())
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                )
                        },
                    ))
                    .child(when(
                        move || status.get() == HotkeyStatus::NotConfigured,
                        move || {
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .text_color(move || t.text_secondary())
                                .child(icon(i::CIRCLE_DASHED, 15.0))
                                .child(
                                    text(tr(m::HotkeySettingsWindow_NotConfigured))
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                )
                        },
                    )),
            )
    })
    .keys(move || (0..store.hotkeys.with(Vec::len) as u64).collect::<Vec<u64>>())
    .estimated_item_size(px(46.0))
    .w_full()
    .flex_1();

    let picker = move || {
        let current = move || {
            job_menu.get().and_then(|i| {
                store
                    .hotkeys
                    .with(|v| v.get(i).map(|h| h.task_settings.job))
            })
        };
        let jobs = computed(move || jobs_in(category.get(), current()));
        let mut chips = view().flex_row().flex_wrap().gap_1();
        chips = chips.child(choice_chip(
            t,
            hotkey_type_description(HotkeyType::None),
            move || current() == Some(HotkeyType::None),
            move || {
                if let Some(i) = job_menu.get_untracked() {
                    store.set_hotkey_job(i, HotkeyType::None);
                }
            },
        ));
        for c in CATEGORIES {
            chips = chips.child(choice_chip(
                t,
                category_name(c),
                move || category.get() == c,
                move || category.set(c),
            ));
        }
        card(t)
            .h(px(300.0))
            .child(section_heading(t, tr(m::HotkeySettingsWindow_Task)))
            .child(chips)
            .child(
                list(
                    move || jobs.get().len(),
                    move |at: Position| {
                        let at = at.index();
                        let job = move || jobs.get().get(at).copied().unwrap_or(HotkeyType::None);
                        check_item(
                            t,
                            move || hotkey_type_description(job()),
                            move || current() == Some(job()),
                            move || {
                                if let Some(i) = job_menu.get_untracked() {
                                    store.set_hotkey_job(i, job());
                                }
                            },
                        )
                    },
                )
                .keys(move || (0..jobs.get().len() as u64).collect::<Vec<u64>>())
                .estimated_item_size(px(30.0))
                .flex_1(),
            )
    };

    view()
        .flex_1()
        .w_full()
        .gap_3()
        .child(section_heading(
            t,
            tr(m::MainMenuBuilder_HotkeySettings)
                .trim_end_matches("...")
                .trim_end_matches('…')
                .to_owned(),
        ))
        .child(toolbar)
        .child(when(move || disabled.get(), banner))
        .child(when(move || is_wayland, wayland_banner))
        .child(when(move || show_snippet.get(), snippet_card))
        .child(when(move || confirm_reset.get(), reset_card))
        .child(
            card(t)
                .flex_1()
                .w_full()
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .px_3()
                        .child(
                            view().flex_1().child(
                                text(tr(m::HotkeySettingsWindow_Task))
                                    .text_size(px(11.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                        )
                        .child(
                            view().w(px(KEY_COL)).flex_shrink_0().child(
                                text(tr(m::HotkeySettingsWindow_Hotkey))
                                    .text_size(px(11.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                        )
                        .child(view().w(px(STATUS_COL)).flex_shrink_0()),
                )
                .child(rows)
                .child(when(
                    move || count() == 0,
                    move || {
                        text(tr(m::HotkeySettingsWindow_AddAHotkeyToCreateAWorkflow))
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary())
                    },
                )),
        )
        .child(when(move || job_menu.get().is_some(), picker))
        .child(hotkey_task_window(store, editing))
}

/// One hotkey's own task settings window (`task_settings::open(Target::Hotkey)`), as a real window.
fn hotkey_task_window(store: AppStore, editing: Signal<Option<usize>>) -> impl IntoElement {
    let t = store.theme;
    let title = move || {
        let name = editing
            .get()
            .and_then(|i| {
                store
                    .hotkeys
                    .with(|v| v.get(i).map(|h| h.task_settings.display_name()))
            })
            .unwrap_or_default();
        tr(m::TaskSettingsWindow_ShareXTaskSettingsFor0).replace("{0}", &name)
    };
    app_window()
        .id("hotkey-task-settings")
        .default_size(size(px(940.0), px(700.0)))
        .title(title)
        .open(move || editing.get().is_some())
        .on_open_change(move |c| {
            if !c.open {
                editing.set(None);
            }
        })
        .content(move || {
            let Some(i) = editing.get() else {
                return view();
            };
            let name = store
                .hotkeys
                .with_untracked(|v| v.get(i).map(|h| h.task_settings.display_name()))
                .unwrap_or_default();
            let heading = tr(m::TaskSettingsWindow_ShareXTaskSettingsFor0).replace("{0}", &name);
            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(section_heading(t, heading))
                        .child(action_button(
                            t,
                            tr(m::HotkeySettingsWindow_Close),
                            ActionVariant::Secondary,
                            move || editing.set(None),
                        )),
                )
                .child(scroll().flex_1().child(task_page(store, Target::Hotkey(i))))
        })
}

#[cfg(test)]
mod tests {
    use super::virtual_key;

    #[test]
    fn keys_map_to_windows_virtual_key_codes() {
        // By physical code, as a real keyboard reports it.
        assert_eq!(virtual_key("KeyA", "a"), 65);
        assert_eq!(virtual_key("Digit1", "!"), 49);
        assert_eq!(virtual_key("F5", "F5"), 116);
        assert_eq!(virtual_key("PrintScreen", "PrintScreen"), 44);
        assert_eq!(virtual_key("Numpad3", "3"), 99);
        assert_eq!(virtual_key("Minus", "-"), 189);
        // By logical key, when the backend reports no code.
        assert_eq!(virtual_key("", "Escape"), 27);
        assert_eq!(virtual_key("", "ArrowLeft"), 37);
        assert_eq!(virtual_key("", "z"), 90);
        assert_eq!(virtual_key("", "F12"), 123);
        // Modifiers alone make no key.
        assert_eq!(virtual_key("ShiftLeft", "Shift"), 0);
        assert_eq!(virtual_key("ControlRight", "Control"), 0);
        assert_eq!(virtual_key("", "Unidentified"), 0);
    }

    #[test]
    fn registration_status_tracks_configured_disabled_and_duplicates() {
        use super::{HotkeyStatus, build_compositor_snippet, row_status};
        use sharex_core::{HotkeyInfo, HotkeyType, InputKey, settings::HotkeySettings};
        use sharex_session::Compositor;

        let mut first = HotkeySettings::default();
        first.task_settings.job = HotkeyType::RectangleRegion;
        first.hotkey_info = HotkeyInfo::new(InputKey::new(44, false, false, false));

        let mut dup = first.clone();
        dup.task_settings.job = HotkeyType::PrintScreen;

        let mut empty = HotkeySettings::default();
        empty.task_settings.job = HotkeyType::RectangleRegion;

        let list = vec![first, dup, empty];
        assert_eq!(row_status(&list, 0, false, &[]), HotkeyStatus::Registered);
        assert_eq!(row_status(&list, 0, false, &[0]), HotkeyStatus::Failed);
        assert_eq!(row_status(&list, 1, false, &[]), HotkeyStatus::Failed);
        assert_eq!(
            row_status(&list, 2, false, &[]),
            HotkeyStatus::NotConfigured
        );
        assert_eq!(row_status(&list, 0, true, &[]), HotkeyStatus::NotConfigured);

        let hypr = build_compositor_snippet(&list[..1], &Compositor::Hyprland);
        assert!(hypr.contains("bind = , Print, exec, sharex-trigger -RectangleRegion"));
        let sway = build_compositor_snippet(&list[..1], &Compositor::Sway);
        assert!(sway.contains("bindsym Print exec sharex-trigger -RectangleRegion"));
    }

    #[test]
    fn captures_print_screen_pause_and_scroll_lock_on_key_up_with_modifiers() {
        use super::{CaptureAction, capture_key_event};
        use nsh_core::keymap::Modifiers;
        use sharex_core::{HotkeyInfo, InputKey};

        let none = Modifiers::default();
        let alt = Modifiers { alt: true, ..none };
        let ctrl = Modifiers { ctrl: true, ..none };
        let ctrl_alt = Modifiers {
            ctrl: true,
            alt: true,
            ..none
        };
        let all = Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            cmd: true,
            ..none
        };

        assert_eq!(
            capture_key_event(false, false, "PrintScreen", "PrintScreen", none),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(44, false, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "PrintScreen", "PrintScreen", alt),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(44, false, false, true)))
        );
        assert_eq!(
            capture_key_event(false, false, "PrintScreen", "PrintScreen", ctrl),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(44, true, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "PrintScreen", "PrintScreen", ctrl_alt),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(44, true, false, true)))
        );
        assert_eq!(
            capture_key_event(false, false, "PrintScreen", "PrintScreen", all),
            CaptureAction::Commit(HotkeyInfo {
                hotkey: InputKey::new(44, true, true, true),
                win: true,
            })
        );
        assert_eq!(
            capture_key_event(false, false, "Pause", "Pause", none),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(19, false, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "Pause", "Pause", ctrl),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(19, true, false, false)))
        );
        // On Windows, Ctrl+Pause arrives as VK_CANCEL (code "", key "Cancel").
        assert_eq!(
            capture_key_event(true, false, "", "Cancel", ctrl),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(19, true, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "", "Cancel", ctrl),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(19, true, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "ScrollLock", "ScrollLock", none),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(145, false, false, false)))
        );
        // Key fallback when code is omitted.
        assert_eq!(
            capture_key_event(false, false, "", "PrintScreen", alt),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(44, false, false, true)))
        );
        // Regular keys commit on key-down and are ignored on key-up.
        assert_eq!(
            capture_key_event(true, false, "KeyA", "a", ctrl),
            CaptureAction::Commit(HotkeyInfo::new(InputKey::new(65, true, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "KeyA", "a", ctrl),
            CaptureAction::Ignore
        );
        // Modifiers alone update on key-down and are ignored on key-up.
        assert_eq!(
            capture_key_event(true, false, "ControlLeft", "Control", ctrl),
            CaptureAction::Update(HotkeyInfo::new(InputKey::new(0, true, false, false)))
        );
        assert_eq!(
            capture_key_event(false, false, "ControlLeft", "Control", none),
            CaptureAction::Ignore
        );
        // Escape cancels on key-down only.
        assert_eq!(
            capture_key_event(true, false, "Escape", "Escape", none),
            CaptureAction::Cancel
        );
        assert_eq!(
            capture_key_event(false, false, "Escape", "Escape", none),
            CaptureAction::Ignore
        );
        // Repeats are ignored.
        assert_eq!(
            capture_key_event(true, true, "KeyA", "a", none),
            CaptureAction::Ignore
        );
        assert_eq!(
            capture_key_event(false, true, "PrintScreen", "PrintScreen", none),
            CaptureAction::Ignore
        );
    }

    #[test]
    fn row_failure_reason_reports_unsupported_duplicate_and_os_errors() {
        use super::row_failure_reason;
        use sharex_core::{HotkeyInfo, HotkeyType, InputKey, settings::HotkeySettings};
        use std::collections::BTreeMap;

        let mut first = HotkeySettings::default();
        first.task_settings.job = HotkeyType::RectangleRegion;
        first.hotkey_info = HotkeyInfo::new(InputKey::new(44, false, false, false));

        let mut dup = first.clone();
        dup.task_settings.job = HotkeyType::PrintScreen;

        let mut unsupported = HotkeySettings::default();
        unsupported.task_settings.job = HotkeyType::ActiveWindow;
        unsupported.hotkey_info = HotkeyInfo::new(InputKey::new(250, false, false, false));

        let list = vec![first, dup, unsupported];
        let mut reasons = BTreeMap::new();
        reasons.insert(
            0,
            "Already in use by another application or hotkey".to_owned(),
        );

        assert_eq!(
            row_failure_reason(&list, 0, false, &[0], &reasons).as_deref(),
            Some("Already in use by another application or hotkey")
        );
        assert_eq!(
            row_failure_reason(&list, 1, false, &[], &BTreeMap::new()).as_deref(),
            Some("Already in use by another application or hotkey")
        );
        assert_eq!(
            row_failure_reason(&list, 2, false, &[], &BTreeMap::new()).as_deref(),
            Some("Key is not supported on this platform")
        );
        assert_eq!(
            row_failure_reason(&list, 0, false, &[], &BTreeMap::new()),
            None
        );
    }
}
