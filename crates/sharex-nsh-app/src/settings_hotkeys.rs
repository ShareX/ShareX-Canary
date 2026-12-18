//! Hotkey settings page: the hotkey list editor ported from the GPUI app's `hotkey_settings.rs` (#2009).
//!
//! Page state (selection, key capture, the open task picker) lives in signals made when the page opens;
//! the list itself is `AppStore::hotkeys`, saved to `HotkeysConfig.json` after every edit.

use nsh_base::button;
use nsh_core::{element::Position, geometry::px, prelude::*};
use sharex_core::{HotkeyCategory, HotkeyInfo, HotkeyType, InputKey, text::hotkey_type_description};
use sharex_l10n::{helpers as h, main as m, tr};
use sharex_nsh_ui::{ActionVariant, action_button, card, check_item, choice_chip, section_heading};

use crate::{
    settings_task::{Target, task_page},
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
};

/// Width of the hotkey column; the task column takes the rest.
const KEY_COL: f32 = 200.0;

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
        "Pause" => 19,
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

/// The hotkey a key event makes while a hotkey is captured: modifiers held, plus the key if it has a code.
fn hotkey_of(e: &KeyEvent) -> HotkeyInfo {
    let vk = virtual_key(&e.code, &e.key);
    HotkeyInfo {
        hotkey: InputKey::new(vk, e.modifiers.ctrl, e.modifiers.shift, e.modifiers.alt),
        win: e.modifiers.cmd,
    }
}

/// Hotkey Settings page backed by `sharex_core::settings::HotkeysConfig`.
pub(crate) fn hotkey_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let selected = signal(None::<usize>);
    let capturing = signal(None::<usize>);
    let job_menu = signal(None::<usize>);
    let category = signal(HotkeyCategory::Upload);
    let confirm_reset = signal(false);
    let disabled = signal(load_app_config().disable_hotkeys);
    // The hotkey whose own task settings are open under the list ("Edit task").
    let editing = signal(None::<usize>);

    let count = move || store.hotkeys.with(Vec::len);
    let has_selection = move || selected.get_untracked().is_some_and(|s| s < store.hotkeys.with_untracked(Vec::len));

    let toolbar = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(action_button(t, tr(m::HotkeySettingsWindow_Add), ActionVariant::Primary, move || {
            capturing.set(None);
            selected.set(Some(store.add_hotkey()));
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_Remove), ActionVariant::Secondary, move || {
            capturing.set(None);
            job_menu.set(None);
            if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                selected.set(store.remove_hotkey(s));
            }
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_EditTask), ActionVariant::Secondary, move || {
            capturing.set(None);
            if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                editing.set(Some(s));
            }
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_Duplicate), ActionVariant::Secondary, move || {
            capturing.set(None);
            if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                if let Some(next) = store.duplicate_hotkey(s) {
                    selected.set(Some(next));
                }
            }
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_MoveUp), ActionVariant::Secondary, move || {
            capturing.set(None);
            if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                if let Some(next) = store.move_hotkey(s, -1) {
                    selected.set(Some(next));
                }
            }
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_MoveDown), ActionVariant::Secondary, move || {
            capturing.set(None);
            if let Some(s) = selected.get_untracked().filter(|_| has_selection()) {
                if let Some(next) = store.move_hotkey(s, 1) {
                    selected.set(Some(next));
                }
            }
        }))
        .child(action_button(t, tr(m::HotkeySettingsWindow_ResetWithEllipsis), ActionVariant::Ghost, move || {
            capturing.set(None);
            confirm_reset.set(true);
        }));

    let banner = move || {
        card(t)
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            text(tr(m::HotkeySettingsWindow_GlobalHotkeysAreCurrentlyDisabled))
                .text_size(px(13.0))
                .text_color(move || t.text()),
        )
        .child(action_button(t, tr(m::HotkeySettingsWindow_EnableHotkeys), ActionVariant::Primary, move || {
            update_app_config(|cfg| cfg.disable_hotkeys = false);
            disabled.set(false);
        }))
    };

    let reset_card = move || {
        card(t)
        .child(section_heading(t, tr(m::HotkeySettingsWindow_ResetHotkeysQuestion)))
        .child(
            text(tr(m::HotkeySettingsWindow_ResetHotkeysDescription))
                .text_size(px(13.0))
                .text_color(move || t.text_secondary()),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(t, tr(m::HotkeySettingsWindow_Cancel), ActionVariant::Secondary, move || {
                    confirm_reset.set(false);
                }))
                .child(action_button(t, tr(m::HotkeySettingsWindow_Reset), ActionVariant::Primary, move || {
                    store.reset_hotkeys();
                    selected.set(None);
                    job_menu.set(None);
                    confirm_reset.set(false);
                })),
        )
    };

    let rows = list(count, move |at: Position| {
        let i = at.index();
        let key_button = element_ref();
        let hk = computed(move || store.hotkeys.with(|v| v.get(i).cloned()));
        let task_name = move || hk.get().map(|h| h.task_settings.display_name()).unwrap_or_default();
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
                        capturing.set(None);
                        selected.set(Some(i));
                        job_menu.set(if job_menu.get_untracked() == Some(i) { None } else { Some(i) });
                    })
                    .flex_1()
                    .h(px(34.0))
                    .px_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .justify_center()
                    .child(text(task_name).text_size(px(13.0)).text_color(move || t.text())),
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
                        if capturing.get_untracked() != Some(i) || e.repeat {
                            return;
                        }
                        if e.key == "Escape" {
                            store.set_hotkey_key(i, None);
                            capturing.set(None);
                            return;
                        }
                        let info = hotkey_of(e);
                        store.set_hotkey_key(i, Some(info));
                        if info.is_valid() {
                            capturing.set(None);
                        }
                    })
                    .w(px(KEY_COL))
                    .child(
                        button()
                            .on_press(move || {
                                selected.set(Some(i));
                                job_menu.set(None);
                                store.set_hotkey_key(i, None);
                                capturing.set(Some(i));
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
                            .child(text(key_name).text_size(px(13.0)).text_color(move || t.text())),
                    ),
            )
    })
    .keys(move || (0..store.hotkeys.with(Vec::len) as u64).collect::<Vec<u64>>())
    .estimated_item_size(px(46.0))
    .w_full()
    .flex_1();

    let picker = move || {
        let current = move || {
            job_menu
                .get()
                .and_then(|i| store.hotkeys.with(|v| v.get(i).map(|h| h.task_settings.job)))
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
            chips = chips.child(choice_chip(t, category_name(c), move || category.get() == c, move || category.set(c)));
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
        .child(section_heading(t, tr(m::MainMenuBuilder_HotkeySettings)))
        .child(toolbar)
        .child(when(move || disabled.get(), banner))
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
                        ),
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
        .child(each(move || editing.get().into_iter().collect::<Vec<usize>>(), |i| *i, move |item, _| hotkey_task_settings(store, item.get_untracked(), editing)))
}

/// One hotkey's own task settings window (`task_settings::open(Target::Hotkey)`), shown under the list.
fn hotkey_task_settings(store: AppStore, i: usize, editing: Signal<Option<usize>>) -> View {
    let t = store.theme;
    let name = store.hotkeys.with_untracked(|v| v.get(i).map(|h| h.task_settings.display_name())).unwrap_or_default();
    let title = tr(m::TaskSettingsWindow_ShareXTaskSettingsFor0).replace("{0}", &name);
    card(t)
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, title))
                .child(action_button(t, tr(m::HotkeySettingsWindow_Close), ActionVariant::Secondary, move || editing.set(None))),
        )
        .child(task_page(store, Target::Hotkey(i)))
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
}
