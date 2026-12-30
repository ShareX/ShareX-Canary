//! Small History/Stats controls shared by the pages: icon buttons that can be
//! disabled, and the centred icon + text empty state used by GPUI.

use nsh_base::button;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_nsh_ui::{ShareXTheme, icon};

/// Icon + label button (Stats Refresh and Share) with a disabled state.
pub(crate) fn icon_button(
    theme: ShareXTheme,
    icon_key: &'static str,
    label: impl IntoReactive<SharedString> + 'static,
    primary: bool,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .disabled(move || !enabled())
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(40.0))
        .px_4()
        .rounded(px(4.0))
        .bg(move || {
            if primary {
                theme.accent()
            } else {
                theme.control_bg()
            }
        })
        .border_1()
        .border_color(move || {
            if primary {
                theme.accent_border()
            } else {
                theme.control_border()
            }
        })
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            view()
                .text_color(move || {
                    if primary {
                        theme.accent_fg()
                    } else {
                        theme.text()
                    }
                })
                .child(icon(icon_key, 16.0)),
        )
        .child(text(label).text_size(px(13.0)).text_color(move || {
            if primary {
                theme.accent_fg()
            } else {
                theme.text()
            }
        }))
}

/// Centred icon above a message, like GPUI `empty_state`.
pub(crate) fn empty_state(
    theme: ShareXTheme,
    icon_key: &'static str,
    size: f32,
    accent: bool,
    msg: impl IntoReactive<SharedString> + 'static,
) -> View {
    view()
        .flex_1()
        .py_8()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            view()
                .text_color(move || {
                    if accent {
                        theme.accent()
                    } else {
                        theme.text_secondary()
                    }
                })
                .child(icon(icon_key, size)),
        )
        .child(
            text(msg)
                .text_size(px(13.0))
                .text_color(move || theme.text_secondary()),
        )
}
