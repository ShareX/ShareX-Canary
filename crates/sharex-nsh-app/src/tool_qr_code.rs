//! Full-parity QR Code window (`ShareX.Tools/Tools/QRCode/QRCodeWindow.axaml`), #2009.
//!
//! Encodes text/URLs with configurable size (0 = auto, step 64 up to 2048), scans from screen,
//! region, or image file, and supports Copy image, Save (PNG/JPEG/BMP/SVG), and Upload.

use std::path::Path;
use std::sync::Arc;

use image::RgbaImage;
use nsh_base::input;
use nsh_core::{
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card};
use sharex_tools::qr_code as qr;

use crate::{
    store::AppStore,
    tool_windows::{
        caption, copy_image_to_clipboard, fit_rect, panel_heading, pick_image_file, pick_save_file,
        rgba_to_src, tool_btn, tool_input_fn, tool_window,
    },
};

fn suggested_file_name(text: &str) -> String {
    let invalid = |c: char| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    };
    let name: String = text
        .chars()
        .take(80)
        .map(|c| if invalid(c) { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string();
    if name.is_empty() {
        "qr-code.png".into()
    } else {
        format!("{name}.png")
    }
}

fn qr_to_svg(image: &RgbaImage) -> String {
    let (w, h) = image.dimensions();
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"#FFFFFF\"/>"
    );
    for y in 0..h {
        let mut x = 0;
        while x < w {
            if image.get_pixel(x, y).0[0] == 0 {
                let start = x;
                while x < w && image.get_pixel(x, y).0[0] == 0 {
                    x += 1;
                }
                out.push_str(&format!(
                    "<rect x=\"{start}\" y=\"{y}\" width=\"{}\" height=\"1\" fill=\"#000000\"/>",
                    x - start
                ));
            } else {
                x += 1;
            }
        }
    }
    out.push_str("</svg>");
    out
}

fn save_qr_image(text: &str, qr_size: u32, path: &Path) -> Result<(), String> {
    let img = qr::generate(text, qr_size)
        .ok_or_else(|| "Text cannot be encoded as QR code".to_owned())?;
    let is_svg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        std::fs::write(path, qr_to_svg(&img)).map_err(|e| e.to_string())
    } else {
        sharex_imaging::save_image(&img, path).map_err(|e| e.to_string())
    }
}

/// Captures the full desktop and scans it for QR codes, opening the QR Code window with results.
pub(crate) fn scan_qr_screen(store: AppStore) {
    let found = if crate::store_settings::headless() {
        Vec::new()
    } else {
        sharex_capture::capture_all()
            .ok()
            .map(|s| qr::scan(&s.image))
            .unwrap_or_default()
    };
    store.tools.qr_initial_text.set(Some(found.join("\n\n")));
    store.open_tool(crate::tools_views::ActiveTool::QrCode);
    store.status_line.set(format!("{} QR code(s)", found.len()));
}

/// Lets the user pick a screen region, scans it for QR codes, and opens the QR Code window with results.
pub(crate) fn scan_qr_region(store: AppStore) {
    store.start_select_region(move |rect| {
        let found = if crate::store_settings::headless() {
            Vec::new()
        } else {
            sharex_capture::capture_all()
                .ok()
                .and_then(|s| s.crop(rect))
                .map(|img| qr::scan(&img))
                .unwrap_or_default()
        };
        store.tools.qr_initial_text.set(Some(found.join("\n\n")));
        store.open_tool(crate::tools_views::ActiveTool::QrCode);
        store.status_line.set(format!("{} QR code(s)", found.len()));
    });
    store
        .status_line
        .set(tr(tl::QRCodeWindow_Scan_region).to_owned());
}

pub(crate) fn qr_code_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let content = signal(String::new());
    let qr_size = signal(0u32);
    let scanning = signal(false);
    let status = signal(String::new());

    let effective_size = move || {
        let s = qr_size.get();
        if s > 0 { s.clamp(64, 2048) } else { 360 }
    };

    let generated = computed(move || {
        let txt = content.get();
        if !qr::check_content(&txt) {
            return None;
        }
        let img = qr::generate(&txt, effective_size())?;
        let src = rgba_to_src(&img);
        Some((src, Arc::new(img)))
    });

    tool_window(
        "qr-code-window",
        tr(tl::QRCodeWindow_ShareX_QR_Code),
        920.0,
        600.0,
        720.0,
        480.0,
        tools.qr_code_open,
        || {},
        move || {
            let _ = tools.qr_code_rev.get();
            if let Some(init_txt) = tools.qr_initial_text.get_untracked() {
                tools.qr_initial_text.set(None);
                content.set(init_txt);
            }
            if let Some(init_file) = tools.qr_initial_file.get_untracked() {
                tools.qr_initial_file.set(None);
                if let Ok(img) = sharex_imaging::load_image(&init_file) {
                    let found = qr::scan(&img);
                    content.set(found.join("\n\n"));
                }
            }

            let idle = move || !scanning.get();
            let has_code = move || generated.with(|g| g.is_some());

            let scan_bar = view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::QR_SCAN),
                    tr(tl::QRCodeWindow_Scan_screen),
                    ActionVariant::Secondary,
                    idle,
                    move || {
                        scanning.set(true);
                        let res = sharex_capture::capture_all()
                            .ok()
                            .map(|s| qr::scan(&s.image))
                            .unwrap_or_default();
                        content.set(res.join("\n\n"));
                        scanning.set(false);
                        status.set(format!("{} QR code(s)", res.len()));
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SCAN_LINE),
                    tr(tl::QRCodeWindow_Scan_region),
                    ActionVariant::Secondary,
                    idle,
                    move || {
                        scanning.set(true);
                        status.set(tr(tl::QRCodeWindow_Scan_region).to_owned());
                        store.start_select_region(move |rect| {
                            let found = if crate::store_settings::headless() {
                                Vec::new()
                            } else {
                                sharex_capture::capture_all()
                                    .ok()
                                    .and_then(|s| s.crop(rect))
                                    .map(|img| qr::scan(&img))
                                    .unwrap_or_default()
                            };
                            content.set(found.join("\n\n"));
                            status.set(format!("{} QR code(s)", found.len()));
                            scanning.set(false);
                        });
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::FILE_SEARCH),
                    tr(tl::QRCodeWindow_Scan_image),
                    ActionVariant::Secondary,
                    idle,
                    move || {
                        pick_image_file(
                            tr(tl::QRCodeWindow_Select_image_dialog).to_owned(),
                            move |path| {
                                scanning.set(true);
                                match sharex_imaging::load_image(&path) {
                                    Ok(img) => {
                                        let found = qr::scan(&img);
                                        content.set(found.join("\n\n"));
                                        status.set(format!("{} QR code(s)", found.len()));
                                    }
                                    Err(e) => status.set(e.to_string()),
                                }
                                scanning.set(false);
                            },
                        );
                    },
                ));

            let left_col = card(t)
                .flex_1()
                .gap_3()
                .child(scan_bar)
                .child(panel_heading(t, tr(tl::QRCodeWindow_Content)))
                .child(
                    input()
                        .multiline(true)
                        .value(move || content.get())
                        .on_change(move |v: &str| content.set(v.to_owned()))
                        .placeholder(tr(tl::QRCodeWindow_Enter_text_or_a_URL_to_encode))
                        .flex_1()
                        .min_h(px(220.0))
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::QRCodeWindow_QR_code_size)))
                        .child(view().w(px(100.0)).child(tool_input_fn(
                            t,
                            move || qr_size.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u32>() {
                                    qr_size.set(n.min(2048));
                                }
                            },
                            "0",
                            || false,
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            "-",
                            ActionVariant::Secondary,
                            move || qr_size.get() > 0,
                            move || qr_size.update(|s| *s = s.saturating_sub(64)),
                        ))
                        .child(tool_btn(
                            t,
                            None,
                            "+",
                            ActionVariant::Secondary,
                            move || qr_size.get() < 2048,
                            move || qr_size.update(|s| *s = (*s + 64).min(2048)),
                        ))
                        .child(caption(t, tr(tl::QRCodeWindow_px))),
                );

            let right_col = card(t)
                .w(px(360.0))
                .gap_3()
                .child(panel_heading(t, tr(tl::QRCodeWindow_Image_viewer_title)))
                .child(
                    view()
                        .flex_1()
                        .min_h(px(300.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .child(when(has_code, move || {
                            canvas(move || {
                                let mut p = Painter::new();
                                if let Some((ref src, ref img)) = generated.get() {
                                    let (ox, oy, dw, dh) = fit_rect(
                                        img.width() as f32,
                                        img.height() as f32,
                                        320.0,
                                        320.0,
                                    );
                                    p = p.draw_image_src(
                                        src,
                                        bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                    );
                                }
                                p
                            })
                            .size(px(320.0))
                        }))
                        .child(when(
                            move || !has_code(),
                            move || {
                                caption(t, tr(tl::QRCodeWindow_Enter_content_to_generate_a_QR_code))
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::COPY),
                            tr(tl::QRCodeWindow_Copy_image),
                            ActionVariant::Secondary,
                            has_code,
                            move || {
                                if let Some((_, img)) = generated.get_untracked() {
                                    status.set(match copy_image_to_clipboard(&img) {
                                        Ok(()) => tr(tl::OCRWindow_Copied_to_clipboard).to_owned(),
                                        Err(e) => e,
                                    });
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::SAVE),
                            tr(tl::QRCodeWindow_Save),
                            ActionVariant::Primary,
                            has_code,
                            move || {
                                let txt = content.get_untracked();
                                let sz = effective_size();
                                let filters = vec![
                                    FileFilter::new(tr(tl::QRCodeWindow_PNG_image), ["png"]),
                                    FileFilter::new(
                                        tr(tl::QRCodeWindow_JPEG_image),
                                        ["jpg", "jpeg"],
                                    ),
                                    FileFilter::new(tr(tl::QRCodeWindow_Bitmap_image), ["bmp"]),
                                    FileFilter::new(tr(tl::QRCodeWindow_SVG_image), ["svg"]),
                                ];
                                pick_save_file(suggested_file_name(&txt), filters, move |path| {
                                    status.set(match save_qr_image(&txt, sz, &path) {
                                        Ok(()) => path.display().to_string(),
                                        Err(e) => e,
                                    });
                                });
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::UPLOAD),
                            tr(tl::QRCodeWindow_Upload),
                            ActionVariant::Secondary,
                            has_code,
                            move || {
                                if let Some((_, img)) = generated.get_untracked() {
                                    let task = store.default_task_settings();
                                    store.record_captured_image_with_task(
                                        (*img).clone(),
                                        tr(tl::QRCodeWindow_Image_viewer_title),
                                        task,
                                        true,
                                    );
                                    status.set("Uploaded QR code.".to_owned());
                                }
                            },
                        )),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap_4()
                        .child(left_col)
                        .child(right_col),
                )
                .child(caption(t, move || status.get()))
                .into_element()
        },
    )
}
