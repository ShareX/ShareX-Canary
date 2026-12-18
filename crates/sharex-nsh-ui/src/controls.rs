//! Styled controls built on `nsh-base` and semantic `theme()` tokens.

use nsh_base::{button, switch, theme};
use nsh_core::prelude::*;

/// Visual emphasis for [`action_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionVariant {
    Primary,
    Secondary,
    Ghost,
}

/// Standard styled action button wrapping `nsh_base::button`.
pub fn action_button(
    label: impl IntoReactive<SharedString> + 'static,
    variant: ActionVariant,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let bg = move || match variant {
        ActionVariant::Primary => theme().primary,
        ActionVariant::Secondary => theme().secondary,
        ActionVariant::Ghost => Hsla::transparent_black().into(),
    };
    let fg = move || match variant {
        ActionVariant::Primary => theme().primary_foreground,
        ActionVariant::Secondary => theme().secondary_foreground,
        ActionVariant::Ghost => theme().foreground,
    };

    button()
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .px_4()
        .py_2()
        .rounded(move || theme().radius)
        .bg(bg)
        .border_1()
        .border_color(move || match variant {
            ActionVariant::Secondary => theme().border,
            _ => Hsla::transparent_black().into(),
        })
        .active(|s| s.opacity(0.75))
        .disabled_style(|s| s.opacity(0.45))
        .child(text(label).text_color(fg))
}

/// Sidebar navigation button with active indicator.
pub fn nav_item(
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .w_full()
        .flex_row()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(move || theme().radius)
        .bg(move || {
            if selected() {
                theme().accent
            } else {
                Hsla::transparent_black().into()
            }
        })
        .active(|s| s.opacity(0.8))
        .child(
            view()
                .text_color(move || {
                    if selected() {
                        theme().accent_foreground
                    } else {
                        theme().muted_foreground
                    }
                })
                .child(crate::icon(icon_key, 16.0)),
        )
        .child(text(label).text_color(move || {
            if selected() {
                theme().accent_foreground
            } else {
                theme().foreground
            }
        }))
}

/// Surface card container for grouped controls and status summaries.
pub fn card() -> View {
    view()
        .p_4()
        .gap_3()
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
}

/// Section heading inside a page or settings panel.
pub fn section_heading(title: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    text(title)
        .text_size(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || theme().foreground)
}

/// Compact pill badge for channel/status indicators.
pub fn status_badge(label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    view()
        .px_2()
        .py_1()
        .rounded(move || theme().radius)
        .bg(move || theme().muted)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// Labeled toggle row backed by `nsh_base::switch`.
pub fn setting_switch_row(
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
                .child(text(title).text_color(move || theme().foreground))
                .child(
                    text(subtitle)
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground),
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
                        theme().primary
                    } else {
                        theme().input
                    }
                })
                .child(
                    view()
                        .size(px(18.0))
                        .rounded(px(9.0))
                        .bg(move || theme().background),
                ),
        )
}
