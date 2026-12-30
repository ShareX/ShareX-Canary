//! Start screen (`StartScreenDialogView`): create a new image, open file, load from clipboard,
//! load from URL, new from screenshot, exit, and recent files list.

use nsh_base::{button, input};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, icon, section_heading};
use std::path::PathBuf;
use std::sync::Arc;

const URL_PLACEHOLDER: &str = "https://example.com/image.png";

/// Downloads bytes from a URL for "Load image from URL".
pub type FetchUrl = Arc<dyn Fn(&str) -> anyhow::Result<Vec<u8>> + Send + Sync>;

/// Interactive state for the Start Screen dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartScreenState {
    pub open: bool,
    pub url_open: bool,
    pub url: String,
    pub loading: bool,
    pub status: Option<String>,
}

/// Checks whether `text` is a valid HTTP(S) URL (`StartScreenDialogViewModel.SubmitUrl`).
pub fn is_web_url(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    (t.starts_with("http://") || t.starts_with("https://")) && t.len() > "https://".len()
}

/// Truncates a long path from the start (`...` + tail) when rendering narrow recent file rows.
pub fn leading_ellipsis(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars || max_chars < 4 {
        return path.to_owned();
    }
    let skip = count - (max_chars - 3);
    format!("...{}", path.chars().skip(skip).collect::<String>())
}

/// Modal overlay for `StartScreenDialogView`.
#[allow(clippy::too_many_arguments)]
pub fn start_screen_modal(
    t: ShareXTheme,
    state: Signal<StartScreenState>,
    recent_files: impl Fn() -> Vec<String> + Copy + 'static,
    has_capture_region: bool,
    has_capture_fullscreen: bool,
    on_new_image: impl Fn() + Copy + 'static,
    on_open_file: impl Fn() + Copy + 'static,
    on_from_clipboard: impl Fn() + Copy + 'static,
    on_submit_url: impl Fn(String) + Copy + 'static,
    on_capture_region: impl Fn() + Copy + 'static,
    on_capture_fullscreen: impl Fn() + Copy + 'static,
    on_open_recent: impl Fn(PathBuf) + Copy + 'static,
    on_remove_recent: impl Fn(String) + Copy + 'static,
    on_exit: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || state.with(|st| st.open),
        move || {
            let action_row =
                |icon_key: &'static str, label_key: sharex_l10n::Key, on_press: Box<dyn Fn()>| {
                    let cb = std::rc::Rc::new(on_press);
                    button()
                        .on_press(move || cb())
                        .w_full()
                        .h(px(40.0))
                        .px_3()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .text_color(move || t.text())
                                .child(icon(icon_key, 16.0)),
                        )
                        .child(
                            text(tr(label_key))
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        )
                };

            let mut left = view()
                .w(px(330.0))
                .p_4()
                .gap_2()
                .child(when(
                    move || state.with(|st| st.status.is_some()),
                    move || {
                        view()
                            .p_3()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.border())
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                view()
                                    .text_color(move || t.text())
                                    .child(icon(sharex_icons::app::CIRCLE_X, 16.0)),
                            )
                            .child(
                                text(move || {
                                    state.with(|st| st.status.clone().unwrap_or_default())
                                })
                                .text_size(px(12.0))
                                .text_color(move || t.text()),
                            )
                    },
                ))
                .child(action_row(
                    sharex_icons::app::IMAGE_ADD,
                    s::StartScreenDialogView_CreateNewImage,
                    Box::new(move || {
                        state.update(|st| st.open = false);
                        on_new_image();
                    }),
                ))
                .child(action_row(
                    sharex_icons::app::FOLDER_OPEN,
                    s::StartScreenDialogView_OpenImageFile,
                    Box::new(move || {
                        state.update(|st| st.open = false);
                        on_open_file();
                    }),
                ))
                .child(action_row(
                    sharex_icons::app::CLIPBOARD_PASTE,
                    s::StartScreenDialogView_LoadImageFromClipboard,
                    Box::new(on_from_clipboard),
                ))
                .child(action_row(
                    sharex_icons::app::LINK,
                    s::StartScreenDialogView_LoadImageFromURL,
                    Box::new(move || {
                        let clip_url = if crate::is_headless() {
                            String::new()
                        } else {
                            arboard::Clipboard::new()
                                .and_then(|mut c| c.get_text())
                                .ok()
                                .filter(|u| is_web_url(u))
                                .map(|u| u.trim().to_owned())
                                .unwrap_or_default()
                        };
                        state.update(|st| {
                            st.url_open = true;
                            if st.url.is_empty() {
                                st.url = clip_url;
                            }
                            st.status = None;
                        });
                    }),
                ))
                .child(when(
                    move || state.with(|st| st.url_open),
                    move || {
                        view()
                            .p_2()
                            .gap_2()
                            .rounded(px(4.0))
                            .bg(move || t.bg_popup())
                            .border_1()
                            .border_color(move || t.border())
                            .child(
                                input()
                                    .value(move || state.with(|st| st.url.clone()))
                                    .on_change(move |v: &str| {
                                        state.update(|st| st.url = v.to_owned());
                                    })
                                    .on_submit(move |v: &str| {
                                        on_submit_url(v.to_owned());
                                    })
                                    .placeholder(URL_PLACEHOLDER)
                                    .w_full()
                                    .h(px(32.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_size(px(12.0))
                                    .text_color(move || t.text()),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .justify_end()
                                    .gap_2()
                                    .child(action_button(
                                        t,
                                        tr(s::StartScreenDialogView_Load),
                                        ActionVariant::Primary,
                                        move || {
                                            let url = state.with(|st| st.url.clone());
                                            on_submit_url(url);
                                        },
                                    ))
                                    .child(action_button(
                                        t,
                                        tr(s::StartScreenDialogView_Cancel),
                                        ActionVariant::Secondary,
                                        move || {
                                            state.update(|st| {
                                                st.url_open = false;
                                                st.loading = false;
                                            });
                                        },
                                    )),
                            )
                    },
                ));

            if has_capture_region {
                left = left.child(action_row(
                    sharex_icons::app::REGION,
                    s::EditorView_NewFromScreenshotRegionEllipsis,
                    Box::new(move || {
                        state.update(|st| st.open = false);
                        on_capture_region();
                    }),
                ));
            }
            if has_capture_fullscreen {
                left = left.child(action_row(
                    sharex_icons::app::FULLSCREEN,
                    s::EditorView_NewFromScreenshotFullScreen,
                    Box::new(move || {
                        state.update(|st| st.open = false);
                        on_capture_fullscreen();
                    }),
                ));
            }
            left = left.child(action_row(
                sharex_icons::app::EXIT,
                s::StartScreenDialogView_Exit,
                Box::new(move || {
                    state.update(|st| st.open = false);
                    on_exit();
                }),
            ));

            let right = view()
                .flex_1()
                .p_4()
                .gap_2()
                .border_l_1()
                .border_color(move || t.border())
                .child(section_heading(t, tr(s::StartScreenDialogView_RecentFiles)))
                .child(
                    scroll()
                        .max_h(px(360.0))
                        .child(view().gap_1().child(dynamic(move || {
                            let recent = recent_files();
                            if recent.is_empty() {
                                return vec![
                                    view()
                                        .p_3()
                                        .rounded(px(4.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(
                                            text(tr(s::StartScreenDialogView_NoRecentImageFiles))
                                                .text_size(px(12.0))
                                                .text_color(move || t.text_secondary()),
                                        )
                                        .into_element(),
                                ];
                            }
                            recent
                                .into_iter()
                                .map(|path_str| {
                                    let shown = leading_ellipsis(&path_str, 46);
                                    let open_path = PathBuf::from(&path_str);
                                    let remove_path = path_str.clone();
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            button()
                                                .on_press(move || {
                                                    state.update(|st| st.open = false);
                                                    on_open_recent(open_path.clone());
                                                })
                                                .flex_1()
                                                .h(px(34.0))
                                                .px_3()
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .border_1()
                                                .border_color(move || t.control_border())
                                                .items_start()
                                                .justify_center()
                                                .tooltip(sharex_nsh_ui::styled_tooltip(
                                                    t,
                                                    path_str.clone(),
                                                ))
                                                .child(
                                                    text(shown)
                                                        .text_size(px(12.0))
                                                        .text_color(move || t.text()),
                                                ),
                                        )
                                        .child(
                                            button()
                                                .on_press(move || {
                                                    on_remove_recent(remove_path.clone())
                                                })
                                                .size(px(30.0))
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .items_center()
                                                .justify_center()
                                                .tooltip(sharex_nsh_ui::styled_tooltip(
                                                    t,
                                                    tr(s::EditorView_Delete),
                                                ))
                                                .child(
                                                    view()
                                                        .text_color(move || t.text_secondary())
                                                        .child(icon(
                                                            sharex_icons::app::CLOSE,
                                                            12.0,
                                                        )),
                                                ),
                                        )
                                        .into_element()
                                })
                                .collect()
                        }))),
                );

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
                .on_key_down(move |e: &KeyEvent| {
                    if e.key == "Escape" {
                        state.update(|st| st.open = false);
                    } else if e.key == "Enter" && state.with(|st| st.url_open) {
                        let url = state.with(|st| st.url.clone());
                        on_submit_url(url);
                    }
                })
                .child(
                    card(t)
                        .w(px(740.0))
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
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(section_heading(t, tr(s::StartScreenDialogView_Title)))
                                .child(
                                    button()
                                        .test_id("image-editor-start-screen-close")
                                        .on_press(move || state.update(|st| st.open = false))
                                        .size(px(28.0))
                                        .rounded(px(4.0))
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            view()
                                                .text_color(move || t.text())
                                                .child(icon(sharex_icons::app::CLOSE, 14.0)),
                                        ),
                                ),
                        )
                        .child(view().flex_row().child(left).child(right)),
                )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::is_web_url;

    #[test]
    fn recognizes_http_and_https_urls() {
        assert!(is_web_url("https://example.com/a.png"));
        assert!(is_web_url("  HTTP://localhost/img.png  "));
        assert!(!is_web_url("https://"));
        assert!(!is_web_url("ftp://example.com/a.png"));
    }
}
