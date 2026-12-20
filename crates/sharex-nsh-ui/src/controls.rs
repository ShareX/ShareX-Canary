//! Styled ShareX controls built on `nsh-base` and exact `ShareXTheme` (`sharex-theme::Palette`).

use nsh_base::{
    ColorChannel, ColorPickerEvent, ColorSpace, SelectEntry, SelectItem, SelectValue, SliderValue,
    button, color_area, color_picker, color_slider, color_swatch, input, select, slider, switch,
    tooltip,
};
use nsh_core::{color::hsla, prelude::*};
use std::rc::Rc;

use crate::{Rgba8Ext, ShareXTheme};

/// Shared themed tooltip bubble used across ShareX app and editors.
///
/// Renders an opaque elevated surface with a 1px border, 6px radius, comfortable
/// padding, and high-contrast primary text in both light and dark themes.
pub fn styled_tooltip(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
) -> impl nsh_core::element::IntoTooltip {
    styled_tooltip_at(t, label, Placement::Top)
}

/// The shared tooltip placed below its trigger when there is room.
pub fn styled_tooltip_bottom(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
) -> impl nsh_core::element::IntoTooltip {
    styled_tooltip_at(t, label, Placement::Bottom)
}

fn styled_tooltip_at(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    placement: Placement,
) -> impl nsh_core::element::IntoTooltip {
    tooltip()
        .placement(placement)
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .bg(move || t.bg_popup())
        .border_1()
        .border_color(move || t.border())
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
}

/// Visual emphasis for [`action_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionVariant {
    Primary,
    Secondary,
    Ghost,
}

/// Standard ShareX action button wrapping `nsh_base::button`.
pub fn action_button(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    variant: ActionVariant,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || match variant {
            ActionVariant::Primary => t.accent(),
            ActionVariant::Secondary => t.control_bg(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .border_1()
        .border_color(move || match variant {
            ActionVariant::Primary => t.accent_border(),
            ActionVariant::Secondary => t.control_border(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            text(label)
                .text_size(px(13.0))
                .text_color(move || match variant {
                    ActionVariant::Primary => t.accent_fg(),
                    _ => t.text(),
                }),
        )
}

/// Compact icon+label button for the 38px ShareX title/header bar.
pub fn header_button(
    t: ShareXTheme,
    icon_key: &'static str,
    label: impl IntoReactive<SharedString> + 'static,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(28.0))
        .px_2()
        .rounded(px(4.0))
        .bg(move || {
            if active() {
                t.control_bg_hover()
            } else {
                Hsla::transparent_black()
            }
        })
        .border_1()
        .border_color(move || {
            if active() {
                t.control_border()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.75))
        .child(view().text_color(move || t.text()).child(crate::icon(icon_key, 14.0)))
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
}

/// ShareX Main Window left navigation item (matches `MainWindow.axaml` nav rows).
pub fn nav_item(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    has_submenu: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .w_full()
        .h(px(32.0))
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .rounded(px(4.0))
        .bg(move || {
            if selected() {
                t.control_bg_hover()
            } else {
                Hsla::transparent_black()
            }
        })
        .border_1()
        .border_color(move || {
            if selected() {
                t.control_border()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.8))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    view()
                        .text_color(move || if selected() { t.accent() } else { t.text_secondary() })
                        .child(crate::icon(icon_key, 15.0)),
                )
                .child(
                    text(label)
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                ),
        )
        .child(when(
            move || has_submenu,
            move || {
                view()
                    .text_color(move || t.text_secondary())
                    .child(crate::icon(sharex_icons::app::CHEVRON_RIGHT, 12.0))
            },
        ))
}

/// Thin horizontal separator matching ShareX's navigation groups.
pub fn nav_separator(t: ShareXTheme) -> impl IntoElement {
    view()
        .w_full()
        .h(px(1.0))
        .my_1()
        .bg(move || t.separator())
}

/// Clickable flyout/submenu item row with icon and optional keyboard shortcut hint.
pub fn flyout_item(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    shortcut: Option<&'static str>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .w_full()
        .h(px(30.0))
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .rounded(px(4.0))
        .bg(Hsla::transparent_black())
        .active(|s| s.opacity(0.78))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().text_color(move || t.text_secondary()).child(crate::icon(icon_key, 14.0)))
                .child(text(label).text_size(px(13.0)).text_color(move || t.text())),
        )
        .child(when(
            move || shortcut.is_some(),
            move || {
                text(shortcut.unwrap_or_default())
                    .text_size(px(11.0))
                    .text_color(move || t.text_secondary())
            },
        ))
}

/// Checkable task flag row (used in After capture tasks & After upload tasks flyouts).
pub fn check_item(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_toggle)
        .w_full()
        .h(px(30.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .rounded(px(4.0))
        .bg(move || {
            if checked() {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.8))
        .child(
            view()
                .size(px(15.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(move || if checked() { t.accent() } else { t.control_border() })
                .bg(move || if checked() { t.accent() } else { Hsla::transparent_black() })
                .items_center()
                .justify_center()
                .child(when(checked, move || {
                    view()
                        .text_color(move || t.accent_fg())
                        .child(crate::icon(sharex_icons::app::CHECK, 10.0))
                })),
        )
        .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
}

/// Surface card container styled with ShareX panel/border tokens.
pub fn card(t: ShareXTheme) -> View {
    view()
        .p_4()
        .gap_3()
        .rounded(px(6.0))
        .bg(move || t.bg_panel())
        .border_1()
        .border_color(move || t.border())
}

/// Section heading inside a page or panel.
pub fn section_heading(t: ShareXTheme, title: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    text(title)
        .text_size(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || t.text())
}

/// Compact pill badge for channel/status indicators.
pub fn status_badge(t: ShareXTheme, label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    view()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .child(
            text(label)
                .text_size(px(11.0))
                .text_color(move || t.text_secondary()),
        )
}

fn switch_track_bg(t: ShareXTheme, checked: bool) -> Hsla {
    if checked {
        t.accent()
    } else if t.dark.get() {
        hsla(0.0, 0.0, 0.25, 1.0)
    } else {
        t.control_border()
    }
}

fn switch_track_border(t: ShareXTheme, checked: bool) -> Hsla {
    if checked {
        t.accent_border()
    } else if t.dark.get() {
        hsla(0.0, 0.0, 0.44, 1.0)
    } else {
        t.control_border()
    }
}

fn switch_thumb_bg(dark: bool, checked: bool) -> Hsla {
    if !checked && dark {
        hsla(0.0, 0.0, 0.90, 1.0)
    } else {
        hsla(0.0, 0.0, 1.0, 1.0)
    }
}

/// Labeled toggle row backed by `nsh_base::switch`.
pub fn setting_switch_row(
    t: ShareXTheme,
    title: impl IntoReactive<SharedString> + 'static,
    subtitle: impl IntoReactive<SharedString> + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_2()
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(text(title).text_size(px(13.0)).text_color(move || t.text()))
                .child(
                    text(subtitle)
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                ),
        )
        .child(
            switch()
                .checked(checked)
                .on_change(move |&value: &bool| on_change(value))
                .flex_row()
                .items_center()
                .w(px(40.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .p(px(2.0))
                .border_1()
                .border_color(move || switch_track_border(t, checked()))
                .bg(move || switch_track_bg(t, checked()))
                .child(
                    view()
                        .size(px(16.0))
                        .rounded(px(8.0))
                        .ml(move || if checked() { px(18.0) } else { px(0.0) })
                        .bg(move || switch_thumb_bg(t.dark.get(), checked())),
                ),
        )
}

/// A [`setting_switch_row`] with a title only, for the long lists of check boxes in the settings pages.
pub fn setting_toggle_row(
    t: ShareXTheme,
    title: impl Into<SharedString>,
    checked: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let title: SharedString = title.into();
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1()
        .child(
            view()
                .flex_1()
                .child(text(title.clone()).text_size(px(13.0)).text_color(move || t.text())),
        )
        .child(
            switch()
                .accessibility_label(title)
                .checked(checked)
                .on_change(move |&value: &bool| on_change(value))
                .flex_row()
                .items_center()
                .w(px(40.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .p(px(2.0))
                .border_1()
                .border_color(move || switch_track_border(t, checked()))
                .bg(move || switch_track_bg(t, checked()))
                .child(
                    view()
                        .size(px(16.0))
                        .rounded(px(8.0))
                        .ml(move || if checked() { px(18.0) } else { px(0.0) })
                        .bg(move || switch_thumb_bg(t.dark.get(), checked())),
                ),
        )
}

/// [`setting_toggle_row`] whose title follows `title()`, for a row whose text changes with its state
/// (the run-at-login row reads "disabled in system settings" when the system holds it off).
pub fn setting_toggle_row_live(
    t: ShareXTheme,
    title: impl Fn() -> String + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1()
        .child(view().flex_1().child(text(title).text_size(px(13.0)).text_color(move || t.text())))
        .child(
            switch()
                .accessibility_label(move || Some(SharedString::from(title())))
                .checked(checked)
                .on_change(move |&value: &bool| on_change(value))
                .flex_row()
                .items_center()
                .w(px(40.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .p(px(2.0))
                .border_1()
                .border_color(move || switch_track_border(t, checked()))
                .bg(move || switch_track_bg(t, checked()))
                .child(
                    view()
                        .size(px(16.0))
                        .rounded(px(8.0))
                        .ml(move || if checked() { px(18.0) } else { px(0.0) })
                        .bg(move || switch_thumb_bg(t.dark.get(), checked())),
                ),
        )
}

/// Selectable chip used as a tab, a category or a choice: tinted with the accent while `selected()`.
pub fn choice_chip(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .h(px(30.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || if selected() { t.accent() } else { t.control_bg() })
        .border_1()
        .border_color(move || if selected() { t.accent_border() } else { t.control_border() })
        .active(|s| s.opacity(0.78))
        .child(text(label).text_size(px(13.0)).text_color(move || {
            if selected() { t.accent_fg() } else { t.text() }
        }))
}

/// A titled row with a text box on the right: `value` is read live and `on_change` gets each edit.
pub fn setting_input_row(
    t: ShareXTheme,
    title: impl IntoReactive<SharedString> + 'static,
    value: impl Fn() -> String + Copy + 'static,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1()
        .child(text(title).text_size(px(13.0)).text_color(move || t.text()))
        .child(
            input()
                .value(value)
                .on_change(move |v: &str| on_change(v.to_owned()))
                .w(px(280.0))
                .h(px(32.0))
                .px_3()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
}

/// A titled row with a group of [`choice_chip`]s on the right, for a setting with a few named values.
pub fn setting_choice_row<const N: usize>(
    t: ShareXTheme,
    title: impl IntoReactive<SharedString> + 'static,
    choices: [(SharedString, usize); N],
    current: impl Fn() -> usize + Copy + 'static,
    on_pick: impl Fn(usize) + Copy + 'static,
) -> impl IntoElement {
    let mut group = view().flex_1().min_w_0().flex_row().flex_wrap().gap_1().justify_end();
    for (label, id) in choices {
        group = group.child(choice_chip(t, label, move || current() == id, move || on_pick(id)));
    }
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .min_w_0()
        .py_1()
        .child(view().flex_shrink_0().child(text(title).text_size(px(13.0)).text_color(move || t.text())))
        .child(group)
}

/// Styled horizontal slider wrapping `nsh_base::slider`.
pub fn setting_slider(
    t: ShareXTheme,
    label: impl Into<SharedString>,
    min: f64,
    max: f64,
    step: f64,
    value: impl Fn() -> f64 + Copy + 'static,
    on_change: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    slider()
        .accessibility_label(label)
        .min(min)
        .max(max)
        .step(step)
        .value(move || Some(SliderValue::Single(value())))
        .on_change(move |v: &SliderValue| on_change(v.end()))
        .track_class("h-6 justify-center")
        .indicator_class("h-1.5 rounded-full")
        .indicator_style(move |s| s.bg(t.control_border()))
        .range_class("rounded-full")
        .range_style(move |s| s.bg(t.accent()))
        .thumb_class("size-4 rounded-full border-2")
        .thumb_style(move |s| s.bg(t.bg_main()).border_color(t.accent()))
}

/// Compact color picker panel (HSB saturation/brightness area, hue slider, and preset swatches).
pub fn color_picker_panel(
    t: ShareXTheme,
    current: impl Fn() -> sharex_theme::Rgba8 + Copy + 'static,
    presets: &'static [sharex_theme::Rgba8],
    on_pick: impl Fn(sharex_theme::Rgba8) + 'static,
) -> impl IntoElement {
    let mut swatches = view().flex_row().flex_wrap().gap_1();
    for &preset in presets {
        swatches = swatches.child(
            color_swatch()
                .color(Some(preset.to_hsla()))
                .w(px(22.0))
                .h(px(22.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(move || t.control_border()),
        );
    }
    color_picker()
        .value(move || Some(current().to_hsla()))
        .on_change(move |e: &ColorPickerEvent| {
            if let ColorPickerEvent::Change(hsla, _) = e {
                let rgb = hsla.to_rgb();
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                on_pick(sharex_theme::Rgba8 { r: byte(rgb.r), g: byte(rgb.g), b: byte(rgb.b), a: 0xFF });
            }
        })
        .child(
            view()
                .gap_2()
                .p_3()
                .rounded(px(6.0))
                .bg(move || t.bg_popup())
                .border_1()
                .border_color(move || t.border())
                .child(
                    color_area()
                        .w(px(220.0))
                        .h(px(140.0))
                        .panel_class("rounded-md")
                        .thumb_class("size-4 rounded-full border-2 border-white"),
                )
                .child(
                    color_slider()
                        .color_space(ColorSpace::Hsb)
                        .channel(ColorChannel::Hue)
                        .w(px(220.0))
                        .h(px(24.0))
                        .track_class("h-3 rounded-full")
                        .thumb_class("size-4 rounded-full border-2 border-white"),
                )
                .child(swatches),
        )
}

/// Formats a shortcut label for the host OS (`Cmd+` on macOS, `Ctrl+` elsewhere).
pub fn shortcut_text(text: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_os = "macos") && text.contains("Ctrl") {
        std::borrow::Cow::Owned(text.replace("Ctrl+", "Cmd+").replace("Ctrl + ", "Cmd + "))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Localized labels for standard edit menu actions (`sharex-ui/src/edit_menu.rs`).
pub fn edit_menu_labels() -> (&'static str, [&'static str; 6]) {
    use sharex_l10n::{main as m, photo_editor as pe, tr};
    (
        tr(m::MainMenuBuilder_EditTools),
        [
            tr(pe::EditorCommands_Undo),
            tr(pe::EditorCommands_Redo),
            tr(pe::EditorCommands_Cut),
            tr(pe::EditorCommands_Copy),
            tr(pe::EditorCommands_Paste),
            tr(pe::EditorCommands_SelectAll),
        ],
    )
}

/// Localized labels for standard message box buttons and missing-file message (`sharex-ui/src/message_box.rs`).
pub fn message_box_labels() -> [&'static str; 10] {
    use sharex_l10n::{helpers as h, tr, ui as mb};
    [
        tr(mb::MessageBox_OK),
        tr(mb::MessageBox_Cancel),
        tr(mb::MessageBox_Abort),
        tr(mb::MessageBox_Retry),
        tr(mb::MessageBox_Ignore),
        tr(mb::MessageBox_Yes),
        tr(mb::MessageBox_No),
        tr(mb::MessageBox_Try_again),
        tr(mb::MessageBox_Continue),
        tr(h::Helpers_OpenFile_File_not_exist_),
    ]
}

/// Localized titles for open/save file & folder dialogs (`sharex-ui/src/sys/linux_open.rs`, `linux_save.rs`).
pub fn file_dialog_titles() -> (&'static str, &'static str, &'static str) {
    use sharex_l10n::{tr, ui};
    (
        tr(ui::FileDialog_Open_file),
        tr(ui::FileDialog_Open_folder),
        tr(ui::FileDialog_Save_file),
    )
}

/// Localized filter name for image file dialogs (`sharex-ui/src/open_dialog.rs`).
pub fn image_file_filter_label() -> &'static str {
    sharex_l10n::tr(sharex_l10n::helpers::ImageHelpers_Image_files)
}

/// Localized placeholder for settings search (`sharex-ui/src/settings.rs`).
pub fn settings_search_placeholder() -> &'static str {
    sharex_l10n::tr(sharex_l10n::ui::SettingsNavigation_Search_settings)
}

/// Localized Accept/Dismiss accessible labels for date/calendar pickers (`sharex-ui/src/date_picker.rs`).
pub fn date_picker_labels() -> (&'static str, &'static str) {
    use sharex_l10n::{main as m, tr};
    (tr(m::AccessibleName_Accept), tr(m::AccessibleName_Dismiss))
}

/// Color picker panel with hex `#RRGGBB` input, presets, and optional "Pick color from screen" action.
pub fn color_picker_panel_with_screen(
    t: ShareXTheme,
    current: impl Fn() -> sharex_theme::Rgba8 + Copy + 'static,
    presets: &'static [sharex_theme::Rgba8],
    on_pick: impl Fn(sharex_theme::Rgba8) + Copy + 'static,
    on_screen_pick: Option<impl Fn() + 'static>,
) -> impl IntoElement {
    let mut swatches = view().flex_row().flex_wrap().gap_1();
    for &preset in presets {
        swatches = swatches.child(
            button()
                .on_press(move || on_pick(preset))
                .accessibility_label(format!("#{:02X}{:02X}{:02X}", preset.r, preset.g, preset.b))
                .w(px(22.0))
                .h(px(22.0))
                .rounded(px(4.0))
                .bg(preset.to_hsla())
                .border_1()
                .border_color(move || t.control_border()),
        );
    }
    let hex_row = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            input()
                .value(move || {
                    let c = current();
                    if c.a == 0xFF {
                        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
                    } else {
                        format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a)
                    }
                })
                .on_change(move |raw: &str| {
                    if let Some(parsed) = parse_hex_rgba(raw) {
                        on_pick(parsed);
                    }
                })
                .w(px(110.0))
                .h(px(28.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
        .children(on_screen_pick.map(|cb| {
            button()
                .on_press(cb)
                .accessibility_label(sharex_l10n::tr(
                    sharex_l10n::image_editor::ColorPickerPanel_Pickcolorfromscreen,
                ))
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(28.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .tooltip(text(sharex_l10n::tr(
                    sharex_l10n::image_editor::ColorPickerPanel_Pickcolorfromscreen,
                )))
                .child(view().text_color(move || t.text()).child(crate::icon(sharex_icons::app::SCREEN_COLOR_PICKER, 14.0)))
        }));

    color_picker()
        .value(move || Some(current().to_hsla()))
        .on_change(move |e: &ColorPickerEvent| {
            if let ColorPickerEvent::Change(hsla, _) = e {
                let rgb = hsla.to_rgb();
                let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                on_pick(sharex_theme::Rgba8 {
                    r: byte(rgb.r),
                    g: byte(rgb.g),
                    b: byte(rgb.b),
                    a: (hsla.a.clamp(0.0, 1.0) * 255.0).round() as u8,
                });
            }
        })
        .child(
            view()
                .gap_2()
                .p_3()
                .rounded(px(6.0))
                .bg(move || t.bg_popup())
                .border_1()
                .border_color(move || t.border())
                .child(
                    color_area()
                        .w(px(220.0))
                        .h(px(140.0))
                        .panel_class("rounded-md")
                        .thumb_class("size-4 rounded-full border-2 border-white"),
                )
                .child(
                    color_slider()
                        .color_space(ColorSpace::Hsb)
                        .channel(ColorChannel::Hue)
                        .w(px(220.0))
                        .h(px(24.0))
                        .track_class("h-3 rounded-full")
                        .thumb_class("size-4 rounded-full border-2 border-white"),
                )
                .child(hex_row)
                .child(swatches),
        )
}

fn parse_hex_rgba(raw: &str) -> Option<sharex_theme::Rgba8> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(sharex_theme::Rgba8 { r, g, b, a: 0xFF })
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some(sharex_theme::Rgba8 { r, g, b, a })
        }
        _ => None,
    }
}

/// Themed ShareX dropdown combo box wrapping `nsh_base::select`.
///
/// Each choice is `(value_id, display_label)`. The trigger shows the currently selected item's
/// label (or fallback) and a downward chevron, opening a themed scrollable popover menu.
pub fn dropdown(
    t: ShareXTheme,
    label: impl Into<SharedString>,
    items: Vec<(String, String)>,
    current: impl Fn() -> String + 'static,
    on_select: impl Fn(&str) + 'static,
) -> impl IntoElement {
    let label_shared: SharedString = label.into();
    let current = Rc::new(current);
    let current_trig = current.clone();
    let current_val = current.clone();
    let items_trig = items.clone();
    let select_items: Vec<SelectItem> = items
        .into_iter()
        .map(|(value, title)| SelectItem::new(value, title))
        .collect();
    let on_select = Rc::new(on_select);

    select()
        .accessibility_label(label_shared)
        .items(select_items)
        .value(move || SelectValue::from(current_val()))
        .popup_style(move |s| {
            s.bg(t.bg_popup())
                .border_1()
                .border_color(t.border())
                .rounded(px(6.0))
                .p_1()
                .max_h(px(280.0))
        })
        .trigger(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .h(px(32.0))
                .min_w(px(190.0))
                .max_w(px(320.0))
                .px_3()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .child(
                    text(move || {
                        let cur = current_trig();
                        items_trig
                            .iter()
                            .find(|(v, _)| *v == cur)
                            .map(|(_, l)| l.clone())
                            .unwrap_or(cur)
                    })
                    .text_size(px(13.0))
                    .text_color(move || t.text())
                    .flex_1(),
                )
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(crate::icon(sharex_icons::app::CHEVRON_DOWN, 14.0)),
                ),
        )
        .render_item(move |e: &SelectEntry| {
            let val_bg = e.value.clone();
            let val_fg = e.value.clone();
            let cur_bg = current.clone();
            let cur_fg = current.clone();
            view()
                .w_full()
                .px_2()
                .py_1()
                .rounded(px(4.0))
                .bg(move || {
                    if cur_bg() == val_bg.as_ref() {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .child(
                    text(e.title.clone())
                        .text_size(px(13.0))
                        .text_color(move || {
                            if cur_fg() == val_fg.as_ref() {
                                t.accent_fg()
                            } else {
                                t.text()
                            }
                        }),
                )
        })
        .on_change(move |v: &Option<SharedString>| {
            if let Some(val) = v.as_deref() {
                on_select(val);
            }
        })
}

/// Settings row with a title on the left and a [`dropdown`] combo box on the right.
pub fn setting_select_row(
    t: ShareXTheme,
    title: impl IntoReactive<SharedString> + 'static,
    accessibility_label: impl Into<SharedString>,
    items: Vec<(String, String)>,
    current: impl Fn() -> String + 'static,
    on_select: impl Fn(&str) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .min_h(px(34.0))
        .child(
            text(title)
                .text_size(px(13.0))
                .text_color(move || t.text())
                .flex_1(),
        )
        .child(dropdown(t, accessibility_label, items, current, on_select))
}

#[cfg(test)]
mod dropdown_tests {
    use sharex_icons::IconPack;

    #[test]
    fn legacy_uninverted_icon_source_differs_from_modern() {
        let modern = sharex_icons::svg_source(sharex_icons::app::CAMERA, IconPack::Modern, false);
        let legacy = sharex_icons::svg_source(sharex_icons::app::CAMERA, IconPack::Legacy, false);
        assert!(modern.is_some());
        assert!(legacy.is_some());
        assert_ne!(modern, legacy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_switch_has_an_opaque_white_thumb_in_both_themes() {
        for dark in [false, true] {
            assert_eq!(switch_thumb_bg(dark, true), hsla(0.0, 0.0, 1.0, 1.0));
        }
    }
}
