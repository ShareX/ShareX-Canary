//! Full-parity Clipboard Viewer window (`ShareX.Tools/Tools/ClipboardViewer/ClipboardViewerWindow.axaml`), #2009.
//!
//! Lists every available clipboard format (`FileDrop`, `UnicodeText`, `HTML Format`, `Bitmap`),
//! displays format counts and character/pixel details, previews text or image content, and offers
//! Refresh and Clear.

use std::sync::Arc;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card, icon};

use crate::{
    store::AppStore,
    store_settings::headless,
    tool_windows::{
        body_text, caption, fit_rect, panel_heading, rgba_to_src, tool_btn, tool_window,
    },
};

const FORMAT_TEXT: &str = "UnicodeText";
const FORMAT_FILES: &str = "FileDrop";
const FORMAT_IMAGE: &str = "Bitmap";
const FORMAT_HTML: &str = "HTML Format";

#[derive(Clone, Default, PartialEq, Eq)]
struct ClipboardSnap {
    text: Option<String>,
    html: Option<String>,
    image: Option<Arc<RgbaImage>>,
    files: Vec<String>,
    error: Option<String>,
}

impl ClipboardSnap {
    fn capture() -> Self {
        if headless() {
            return Self::default();
        }
        let mut cb = match arboard::Clipboard::new() {
            Ok(cb) => cb,
            Err(e) => {
                return Self {
                    error: Some(e.to_string()),
                    ..Default::default()
                };
            }
        };
        let text = cb.get_text().ok().filter(|s| !s.is_empty());
        let html = cb.get().html().ok().filter(|s| !s.is_empty());
        let files = cb
            .get()
            .file_list()
            .ok()
            .map(|list| {
                list.into_iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let image = cb.get_image().ok().and_then(|img| {
            RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
                .map(Arc::new)
        });
        Self {
            text,
            html,
            image,
            files,
            error: None,
        }
    }

    fn formats(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if !self.files.is_empty() {
            out.push(FORMAT_FILES);
        }
        if self.text.is_some() {
            out.push(FORMAT_TEXT);
        }
        if self.html.is_some() {
            out.push(FORMAT_HTML);
        }
        if self.image.is_some() {
            out.push(FORMAT_IMAGE);
        }
        out
    }
}

fn format_icon(fmt: &str) -> &'static str {
    match fmt {
        FORMAT_IMAGE => i::IMAGE,
        FORMAT_FILES => i::FOLDER_OPEN,
        _ => i::FILE_TEXT,
    }
}

pub(crate) fn clipboard_viewer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let snap = signal(ClipboardSnap::default());
    let selected_format = signal(Option::<String>::None);

    let refresh = move || {
        let next = ClipboardSnap::capture();
        let first = next.formats().first().map(|s| (*s).to_owned());
        snap.set(next);
        selected_format.set(first);
    };

    tool_window(
        "clipboard-viewer-window",
        tr(tl::ClipboardViewerWindow_ShareX_Clipboard_Viewer),
        860.0,
        560.0,
        660.0,
        420.0,
        tools.clipboard_viewer_open,
        || {},
        move || {
            let _ = tools.clipboard_viewer_rev.get();
            refresh();

            let s = snap.get();
            let formats = s.formats();
            let count_text = if formats.len() == 1 {
                tr(tl::ClipboardViewerViewModel_One_format).to_owned()
            } else {
                tr(tl::ClipboardViewerViewModel_Format_count)
                    .replace("{0}", &formats.len().to_string())
            };
            let sel = selected_format.get();

            let toolbar = view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(panel_heading(
                            t,
                            tr(tl::ClipboardViewerWindow_ShareX_Clipboard_Viewer),
                        ))
                        .child(caption(t, count_text)),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::REFRESH),
                            tr(tl::ClipboardViewerWindow_Refresh),
                            ActionVariant::Secondary,
                            || true,
                            refresh,
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::TRASH),
                            tr(tl::ClipboardViewerWindow_Clear),
                            ActionVariant::Secondary,
                            move || !snap.with(|sn| sn.formats().is_empty()),
                            move || {
                                if !headless() {
                                    let _ = sharex_core::clipboard::clear();
                                }
                                snap.set(ClipboardSnap::default());
                                selected_format.set(None);
                            },
                        )),
                );

            let mut format_list = card(t)
                .w(px(230.0))
                .gap_2()
                .child(panel_heading(t, tr(tl::ClipboardViewerWindow_Formats)));
            if formats.is_empty() {
                format_list =
                    format_list.child(caption(t, tr(tl::ClipboardViewerWindow_No_formats)));
            } else {
                for fmt in formats.iter().copied() {
                    let is_sel = sel.as_deref() == Some(fmt);
                    format_list =
                        format_list.child(
                            button()
                                .on_press(move || selected_format.set(Some(fmt.to_owned())))
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded(px(4.0))
                                .bg(move || if is_sel { t.accent() } else { t.control_bg() })
                                .child(
                                    view()
                                        .text_color(
                                            move || if is_sel { t.accent_fg() } else { t.text() },
                                        )
                                        .child(icon(format_icon(fmt), 14.0)),
                                )
                                .child(text(fmt).text_size(px(13.0)).text_color(move || {
                                    if is_sel { t.accent_fg() } else { t.text() }
                                })),
                        );
                }
            }

            let detail_header: String = match sel.as_deref() {
                Some(FORMAT_IMAGE) => {
                    if let Some(ref img) = s.image {
                        tr(tl::ClipboardViewerViewModel_Image_details)
                            .replace("{0}", &img.width().to_string())
                            .replace("{1}", &img.height().to_string())
                    } else {
                        String::new()
                    }
                }
                Some(FORMAT_TEXT) => {
                    let len = s.text.as_deref().map(|v| v.chars().count()).unwrap_or(0);
                    tr(tl::ClipboardViewerViewModel_Text_details)
                        .replace("{0:N0}", &len.to_string())
                }
                Some(FORMAT_HTML) => {
                    let len = s.html.as_deref().map(|v| v.chars().count()).unwrap_or(0);
                    tr(tl::ClipboardViewerViewModel_Text_details)
                        .replace("{0:N0}", &len.to_string())
                }
                Some(FORMAT_FILES) => {
                    let joined = s.files.join("\n");
                    tr(tl::ClipboardViewerViewModel_Text_details)
                        .replace("{0:N0}", &joined.chars().count().to_string())
                }
                _ => String::new(),
            };

            let mut content_card = card(t).flex_1().gap_2().child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(panel_heading(
                        t,
                        tr(tl::ClipboardViewerViewModel_Clipboard_content),
                    ))
                    .child(caption(t, detail_header)),
            );

            if let Some(ref err) = s.error {
                content_card = content_card.child(body_text(
                    t,
                    tr(tl::ClipboardViewerViewModel_Unable_read_clipboard).replace("{0}", err),
                ));
            } else if formats.is_empty() {
                content_card = content_card
                    .child(caption(t, tr(tl::ClipboardViewerViewModel_Clipboard_empty)));
            } else {
                match sel.as_deref() {
                    None => {
                        content_card = content_card
                            .child(caption(t, tr(tl::ClipboardViewerViewModel_Select_format)));
                    }
                    Some(FORMAT_IMAGE) => {
                        if let Some(ref img) = s.image {
                            let src = rgba_to_src(img);
                            let (iw, ih) = (img.width() as f32, img.height() as f32);
                            content_card = content_card.child(
                                view()
                                    .flex_1()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.0))
                                    .bg(move || t.bg_panel())
                                    .child(
                                        canvas(move || {
                                            let (ox, oy, dw, dh) = fit_rect(iw, ih, 520.0, 380.0);
                                            Painter::new().draw_image_src(
                                                &src,
                                                bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                            )
                                        })
                                        .w(px(520.0))
                                        .h(px(380.0)),
                                    ),
                            );
                        } else {
                            content_card = content_card.child(caption(
                                t,
                                tr(tl::ClipboardViewerViewModel_No_previewable_content),
                            ));
                        }
                    }
                    Some(fmt) => {
                        let preview_txt = match fmt {
                            FORMAT_TEXT => s.text.clone().unwrap_or_default(),
                            FORMAT_HTML => s.html.clone().unwrap_or_default(),
                            FORMAT_FILES => s.files.join("\n"),
                            _ => String::new(),
                        };
                        if preview_txt.is_empty() {
                            content_card = content_card.child(caption(
                                t,
                                tr(tl::ClipboardViewerViewModel_No_previewable_content),
                            ));
                        } else {
                            content_card = content_card.child(
                                input()
                                    .multiline(true)
                                    .value(move || preview_txt.clone())
                                    .on_change(|_: &str| {})
                                    .flex_1()
                                    .min_h(px(340.0))
                                    .p_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_color(move || t.text()),
                            );
                        }
                    }
                }
            }

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(toolbar)
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap_4()
                        .child(format_list)
                        .child(content_card),
                )
                .into_element()
        },
    )
}
