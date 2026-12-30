//! File menu items, New Image dialog (`NewImageDialogView`), recent file list management,
//! and host action helpers (`PinToScreen`, `Print`, `Upload`).

use image::RgbaImage;
use nsh_base::button;
use nsh_base::input;
use nsh_core::element::desktop::MenuItem;
use nsh_core::prelude::*;
use sharex_annotate::{EditorOptions, Rgba8};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, color_picker_panel_with_screen,
    section_heading, shortcut_text,
};
use std::path::PathBuf;

/// Task actions the editor hands back to its host (`PinToScreen`, `Print`, `Upload`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostAction {
    Pin,
    Print,
    Upload,
}

/// Interactive state for `NewImageDialogView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewImageState {
    pub open: bool,
    pub width: String,
    pub height: String,
    pub transparent: bool,
    pub color: Rgba8,
    pub picker_open: bool,
}

impl Default for NewImageState {
    fn default() -> Self {
        Self {
            open: false,
            width: "800".to_owned(),
            height: "600".to_owned(),
            transparent: true,
            color: Rgba8::WHITE,
            picker_open: false,
        }
    }
}

/// Puts `path` first in recent image files without duplicates, capped by `max_recent_files()`.
pub fn add_recent_file(options: &mut EditorOptions, path: &str) {
    if path.is_empty() {
        return;
    }
    options.recent_image_files.retain(|p| p != path);
    options.recent_image_files.insert(0, path.to_string());
    let max = options.max_recent_files();
    options.recent_image_files.truncate(max);
}

/// Whole pixels between 1 and 10000 (`NumericUpDown Minimum="1" Maximum="10000"`).
pub fn parse_size(text: &str) -> Option<u32> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.round().clamp(1.0, 10000.0) as u32)
}

/// Builds a blank image from the current New Image dialog settings.
pub fn create_image_from_state(st: &NewImageState) -> RgbaImage {
    let w = parse_size(&st.width).unwrap_or(800);
    let h = parse_size(&st.height).unwrap_or(600);
    let fill = if st.transparent {
        Rgba8::TRANSPARENT
    } else {
        st.color
    };
    RgbaImage::from_pixel(w, h, image::Rgba(fill.to_array()))
}

/// Builds the File menu entries (`AnnotationToolbar` File flyout).
#[allow(clippy::too_many_arguments)]
pub fn build_file_menu_items(
    recent_files: &[String],
    can_capture_region: bool,
    can_capture_fullscreen: bool,
    on_new: impl Fn() + Copy + 'static,
    on_open: impl Fn() + Copy + 'static,
    on_open_recent: impl Fn(PathBuf) + Copy + 'static,
    on_capture_region: impl Fn() + Copy + 'static,
    on_capture_fullscreen: impl Fn() + Copy + 'static,
    on_save: impl Fn() + Copy + 'static,
    on_save_as: impl Fn() + Copy + 'static,
    on_exit: impl Fn() + Copy + 'static,
) -> Vec<MenuItem> {
    let mut entries = vec![
        MenuItem::new(tr(s::AnnotationToolbar_NewEllipsis))
            .shortcut(shortcut_text("Ctrl+N").as_ref())
            .on_select(on_new),
        MenuItem::new(tr(s::AnnotationToolbar_OpenEllipsis))
            .shortcut(shortcut_text("Ctrl+O").as_ref())
            .on_select(on_open),
    ];

    if !recent_files.is_empty() {
        let recent_items: Vec<MenuItem> = recent_files
            .iter()
            .map(|p| {
                let path = PathBuf::from(p);
                MenuItem::new(p.clone()).on_select(move || on_open_recent(path.clone()))
            })
            .collect();
        entries.push(MenuItem::submenu(
            tr(s::AnnotationToolbar_Openrecent),
            recent_items,
        ));
    }

    if can_capture_region {
        entries.push(
            MenuItem::new(tr(s::EditorView_NewFromScreenshotRegionEllipsis))
                .on_select(on_capture_region),
        );
    }
    if can_capture_fullscreen {
        entries.push(
            MenuItem::new(tr(s::EditorView_NewFromScreenshotFullScreen))
                .on_select(on_capture_fullscreen),
        );
    }

    entries.push(MenuItem::separator());
    entries.push(
        MenuItem::new(tr(s::AnnotationToolbar_Save))
            .shortcut(shortcut_text("Ctrl+S").as_ref())
            .on_select(on_save),
    );
    entries.push(
        MenuItem::new(tr(s::AnnotationToolbar_SaveasEllipsis))
            .shortcut(shortcut_text("Ctrl+Shift+S").as_ref())
            .on_select(on_save_as),
    );
    entries.push(MenuItem::separator());
    entries.push(
        MenuItem::new(tr(s::AnnotationToolbar_Exit))
            .shortcut("Escape")
            .on_select(on_exit),
    );
    entries
}

/// Modal dialog for `NewImageDialogView` (340px wide, width/height inputs, Transparent vs Solid color).
pub fn new_image_dialog_modal(
    t: ShareXTheme,
    state: Signal<NewImageState>,
    on_create: impl Fn(RgbaImage) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    const PRESETS: &[Rgba8] = &[
        Rgba8::WHITE,
        Rgba8::BLACK,
        Rgba8::rgb(0x1E293B),
        Rgba8::rgb(0x09AAFF),
        Rgba8::rgb(0xE81123),
        Rgba8::rgb(0x16C60C),
    ];

    when(
        move || state.with(|s| s.open),
        move || {
            let size_row = |label: sharex_l10n::Key, is_width: bool| -> AnyElement {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view().w(px(64.0)).child(
                            text(tr(label))
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        ),
                    )
                    .child(
                        input()
                            .value(move || {
                                state.with(|st| {
                                    if is_width {
                                        st.width.clone()
                                    } else {
                                        st.height.clone()
                                    }
                                })
                            })
                            .on_change(move |v: &str| {
                                state.update(|st| {
                                    if is_width {
                                        st.width = v.to_owned();
                                    } else {
                                        st.height = v.to_owned();
                                    }
                                });
                            })
                            .on_submit(move |_: &str| {
                                let img = create_image_from_state(&state.get_untracked());
                                state.update(|st| {
                                    st.open = false;
                                    st.picker_open = false;
                                });
                                on_create(img);
                            })
                            .flex_1()
                            .h(px(32.0))
                            .px_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(
                        text(tr(s::NewImageDialogView_Pixels))
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    )
                    .into_element()
            };

            let radio = |label: sharex_l10n::Key, is_transparent_opt: bool| {
                button()
                    .on_press(move || {
                        state.update(|st| st.transparent = is_transparent_opt);
                    })
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        view()
                            .size(px(18.0))
                            .rounded_full()
                            .border_1()
                            .border_color(move || {
                                if state.with(|st| st.transparent == is_transparent_opt) {
                                    t.accent()
                                } else {
                                    t.text_secondary()
                                }
                            })
                            .items_center()
                            .justify_center()
                            .child(when(
                                move || state.with(|st| st.transparent == is_transparent_opt),
                                move || view().size(px(10.0)).rounded_full().bg(move || t.accent()),
                            )),
                    )
                    .child(
                        text(tr(label))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
            };

            view()
                .absolute()
                .inset_0()
                .bg(Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.45,
                })
                .items_center()
                .justify_center()
                .on_key_down(move |e: &KeyEvent| match e.key.as_str() {
                    "Escape" => {
                        state.update(|st| {
                            st.open = false;
                            st.picker_open = false;
                        });
                        on_cancel();
                    }
                    "Enter" => {
                        let img = create_image_from_state(&state.get_untracked());
                        state.update(|st| {
                            st.open = false;
                            st.picker_open = false;
                        });
                        on_create(img);
                    }
                    _ => {}
                })
                .child(
                    card(t)
                        .w(px(360.0))
                        .p_0()
                        .gap_0()
                        .bg(move || t.bg_panel())
                        .child(
                            view()
                                .px_4()
                                .py_2()
                                .bg(move || t.bg_toolbar())
                                .border_b_1()
                                .border_color(move || t.border())
                                .child(section_heading(t, tr(s::NewImageDialogView_Title))),
                        )
                        .child(
                            view()
                                .p_5()
                                .gap_3()
                                .child(size_row(s::NewImageDialogView_Width, true))
                                .child(size_row(s::NewImageDialogView_Height, false))
                                .child(
                                    view()
                                        .gap_2()
                                        .child(
                                            text(tr(s::NewImageDialogView_Background))
                                                .text_size(px(13.0))
                                                .text_color(move || t.text()),
                                        )
                                        .child(
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .gap_4()
                                                .child(radio(
                                                    s::NewImageDialogView_Transparent,
                                                    true,
                                                ))
                                                .child(radio(
                                                    s::NewImageDialogView_SolidColor,
                                                    false,
                                                ))
                                                .child(
                                                    button()
                                                        .on_press(move || {
                                                            state.update(|st| {
                                                                st.transparent = false;
                                                                st.picker_open = !st.picker_open;
                                                            });
                                                        })
                                                        .h(px(30.0))
                                                        .px_2()
                                                        .rounded(px(4.0))
                                                        .bg(move || t.control_bg())
                                                        .border_1()
                                                        .border_color(move || t.control_border())
                                                        .items_center()
                                                        .justify_center()
                                                        .child(
                                                            view()
                                                                .size(px(18.0))
                                                                .rounded(px(3.0))
                                                                .bg(move || {
                                                                    state.with(|st| {
                                                                        st.color.to_hsla()
                                                                    })
                                                                }),
                                                        ),
                                                ),
                                        )
                                        .child(when(
                                            move || state.with(|st| st.picker_open),
                                            move || {
                                                color_picker_panel_with_screen(
                                                    t,
                                                    move || state.with(|st| st.color),
                                                    PRESETS,
                                                    move |c| {
                                                        state.update(|st| {
                                                            st.color = c;
                                                            st.transparent = false;
                                                        });
                                                    },
                                                    crate::screen_pick::pick_screen(move |c| {
                                                        state.update(|st| {
                                                            st.color = c;
                                                            st.transparent = false;
                                                        });
                                                    }),
                                                )
                                            },
                                        )),
                                ),
                        )
                        .child(
                            view()
                                .px_3()
                                .py_2()
                                .bg(move || t.bg_toolbar())
                                .border_t_1()
                                .border_color(move || t.border())
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    tr(s::NewImageDialogView_OK),
                                    ActionVariant::Primary,
                                    move || {
                                        let img = create_image_from_state(&state.get_untracked());
                                        state.update(|st| {
                                            st.open = false;
                                            st.picker_open = false;
                                        });
                                        on_create(img);
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::NewImageDialogView_Cancel),
                                    ActionVariant::Secondary,
                                    move || {
                                        state.update(|st| {
                                            st.open = false;
                                            st.picker_open = false;
                                        });
                                        on_cancel();
                                    },
                                )),
                        ),
                )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_deduplicate_and_respect_max() {
        let mut o = EditorOptions {
            max_recent_image_files: 3,
            ..Default::default()
        };
        for p in ["a", "b", "c", "b", "d"] {
            add_recent_file(&mut o, p);
        }
        assert_eq!(o.recent_image_files, vec!["d", "b", "c"]);
        add_recent_file(&mut o, "");
        assert_eq!(o.recent_image_files.len(), 3);
        o.max_recent_image_files = -1;
        add_recent_file(&mut o, "e");
        assert!(o.recent_image_files.is_empty());
    }

    #[test]
    fn parse_size_clamps_to_valid_range() {
        assert_eq!(parse_size(" 1920 "), Some(1920));
        assert_eq!(parse_size("0"), Some(1));
        assert_eq!(parse_size("99999"), Some(10000));
        assert_eq!(parse_size("12.6"), Some(13));
        assert_eq!(parse_size("abc"), None);
    }
}
