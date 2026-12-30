//! Flyout menu controls for NSH (`shell.rs`), supporting disabled items, icon checkboxes,
//! radio items, expandable submenu toggles, and the 3-column Tools grid.

use nsh_base::button;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_nsh_ui::{ShareXTheme, icon};

/// Clickable or disabled flyout item row with icon and optional shortcut hint.
pub fn flyout_action(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    shortcut: Option<&'static str>,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .disabled(!enabled)
        .on_press(move || {
            if enabled {
                on_press();
            }
        })
        .w_full()
        .min_h(px(30.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(4.0))
        .bg(Hsla::transparent_black())
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.42))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(icon(icon_key, 14.0)),
                )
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

/// Expandable submenu row in a flyout drawer, showing a chevron indicating open/closed state.
pub fn flyout_submenu_row(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    expanded: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .on_press(on_press)
        .w_full()
        .min_h(px(30.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if expanded() {
                t.control_bg_hover()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.78))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(icon(icon_key, 14.0)),
                )
                .child(text(label).text_size(px(13.0)).text_color(move || t.text())),
        )
        .child(when(expanded, move || {
            view()
                .text_color(move || t.text_secondary())
                .child(icon(i::CHEVRON_DOWN, 12.0))
        }))
        .child(when(
            move || !expanded(),
            move || {
                view()
                    .text_color(move || t.text_secondary())
                    .child(icon(i::CHEVRON_RIGHT, 12.0))
            },
        ))
}

/// Checkable flyout row with an icon (After capture tasks, After upload tasks, Show cursor, Just once).
pub fn flyout_check_item(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    checked: impl Fn() -> bool + Copy + 'static,
    enabled: bool,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .disabled(!enabled)
        .on_press(move || {
            if enabled {
                on_toggle();
            }
        })
        .w_full()
        .min_h(px(30.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if checked() {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.8))
        .disabled_style(|s| s.opacity(0.42))
        .child(
            view()
                .size(px(15.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(move || {
                    if checked() {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .bg(move || {
                    if checked() {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .items_center()
                .justify_center()
                .child(when(checked, move || {
                    view()
                        .text_color(move || t.accent_fg())
                        .child(icon(i::CHECK, 10.0))
                })),
        )
        .child(
            view()
                .text_color(move || t.text_secondary())
                .child(icon(icon_key, 14.0)),
        )
        .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
}

/// Radio flyout row (Screenshot delay seconds, Image effect preset selection).
pub fn flyout_radio_item(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: Option<&'static str>,
    selected: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn() + 'static,
) -> impl IntoElement {
    let mut row = button()
        .on_press(on_select)
        .w_full()
        .min_h(px(28.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(4.0))
        .bg(move || {
            if selected() {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.8))
        .child(
            view()
                .size(px(14.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(move || {
                    if selected() {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .items_center()
                .justify_center()
                .child(when(selected, move || {
                    view().size(px(8.0)).rounded(px(4.0)).bg(move || t.accent())
                })),
        );
    if let Some(key) = icon_key {
        row = row.child(
            view()
                .text_color(move || t.text_secondary())
                .child(icon(key, 13.0)),
        );
    }
    row.child(text(label).text_size(px(12.5)).text_color(move || t.text()))
}

/// Single tool cell inside the 3-column Tools grid, supporting disabled state, NEW badge, and Edit mode.
#[allow(clippy::too_many_arguments)]
pub fn tool_grid_cell(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    icon_key: &'static str,
    badge: Option<SharedString>,
    enabled: bool,
    editing: impl Fn() -> bool + Copy + 'static,
    visible: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut cell = button()
        .disabled(move || !enabled && !editing())
        .on_press(move || {
            if enabled || editing() {
                on_press();
            }
        })
        .w(px(172.0))
        .min_h(px(34.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(5.0))
        .bg(Hsla::transparent_black())
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.4))
        .child(when(editing, move || {
            view()
                .size(px(14.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(move || {
                    if visible() {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .bg(move || {
                    if visible() {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .items_center()
                .justify_center()
                .child(when(visible, move || {
                    view()
                        .text_color(move || t.accent_fg())
                        .child(icon(i::CHECK, 9.0))
                }))
        }))
        .child(
            view()
                .text_color(move || t.accent())
                .child(icon(icon_key, 15.0)),
        )
        .child(
            view()
                .flex_1()
                .child(text(label).text_size(px(12.5)).text_color(move || t.text())),
        );
    if let Some(badge) = badge {
        cell = cell.child(
            view().px_1().rounded(px(3.0)).bg(move || t.accent()).child(
                text(badge)
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || t.accent_fg()),
            ),
        );
    }
    cell
}
