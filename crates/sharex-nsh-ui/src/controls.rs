//! Styled ShareX controls built on `nsh-base` and exact `ShareXTheme` (`sharex-theme::Palette`).

use nsh_base::{
    ColorChannel, ColorPickerEvent, ColorSpace, SliderValue, button, color_area, color_picker,
    color_slider, color_swatch, input, slider, switch,
};
use nsh_core::prelude::*;

use crate::{Rgba8Ext, ShareXTheme};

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
                .w(px(40.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .p(px(2.0))
                .bg(move || {
                    if checked() {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .child(
                    view()
                        .size(px(18.0))
                        .rounded(px(9.0))
                        .bg(move || t.bg_main()),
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
                .w(px(40.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .p(px(2.0))
                .bg(move || {
                    if checked() {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .child(
                    view()
                        .size(px(18.0))
                        .rounded(px(9.0))
                        .bg(move || t.bg_main()),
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
    let mut group = view().flex_row().flex_wrap().gap_1().justify_end();
    for (label, id) in choices {
        group = group.child(choice_chip(t, label, move || current() == id, move || on_pick(id)));
    }
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1()
        .child(text(title).text_size(px(13.0)).text_color(move || t.text()))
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
