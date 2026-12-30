//! Full-parity OCR window (`ShareX.Tools/Tools/OCR/OCRWindow.axaml`), #2009.
//!
//! Displays the source image with recognized text region overlays, editable OCR result, formatting
//! options (single line, separate paragraphs, auto copy), Copy all, and configurable web services
//! with the inline service editor.

use std::sync::Arc;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_core::settings::task::OcrServiceLink;
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, choice_chip};
use sharex_ocr::OcrResult;
use sharex_theme::Rgba8;
use sharex_tools::ocr as ocr_tools;

use crate::{
    main_task_menu::open_url_safe,
    store::AppStore,
    tool_windows::{
        caption, copy_text_to_clipboard, fit_rect, panel_heading, pick_image_file, rgba_to_src,
        tool_btn, tool_checkbox, tool_input_fn, tool_window,
    },
};

const HIGHLIGHT: Rgba8 = Rgba8::rgb(0x1E90FF);

pub(crate) fn ocr_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let init_opts = store.default_task_settings().capture().ocr_options.clone();
    let image_data = signal(Option::<Arc<RgbaImage>>::None);
    let ocr_result = signal(Option::<Arc<OcrResult>>::None);
    let result_text = signal(String::new());
    let no_text_found = signal(false);
    let busy = signal(false);
    let error = signal(String::new());
    let status = signal(String::new());

    let single_line = signal(init_opts.single_line);
    let separate_paragraphs = signal(init_opts.separate_paragraphs);
    let auto_copy = signal(init_opts.auto_copy);
    let close_after_opening = signal(init_opts.close_window_after_opening_service_link);
    let services = signal(init_opts.service_links);
    let selected_service = signal(if init_opts.selected_service_link >= 0 {
        Some(init_opts.selected_service_link as usize)
    } else {
        Some(0)
    });
    let editing_services = signal(false);

    let persist_options = move || {
        let sl = single_line.get_untracked();
        let sp = separate_paragraphs.get_untracked();
        let ac = auto_copy.get_untracked();
        let cao = close_after_opening.get_untracked();
        let svcs = services.get_untracked();
        let sel = selected_service.get_untracked().unwrap_or(0) as i32;
        crate::store_settings::update_app_config(move |cfg| {
            let mut c = cfg.default_task_settings.capture();
            c.ocr_options.single_line = sl;
            c.ocr_options.separate_paragraphs = sp;
            c.ocr_options.auto_copy = ac;
            c.ocr_options.close_window_after_opening_service_link = cao;
            c.ocr_options.service_links = svcs;
            c.ocr_options.selected_service_link = sel;
            cfg.default_task_settings.capture_settings = Some(c);
        });
    };

    let reformat = move || {
        if let Some(res) = ocr_result.get_untracked() {
            let formatted = res.text(
                single_line.get_untracked(),
                separate_paragraphs.get_untracked(),
                "\n",
            );
            result_text.set(formatted);
        }
        persist_options();
    };

    let run_ocr = move |img: RgbaImage| {
        let arc = Arc::new(img);
        image_data.set(Some(arc.clone()));
        busy.set(true);
        error.set(String::new());
        no_text_found.set(false);
        match sharex_ocr::recognize(&arc) {
            Ok(res) => {
                no_text_found.set(res.regions.is_empty());
                let txt = res.text(
                    single_line.get_untracked(),
                    separate_paragraphs.get_untracked(),
                    "\n",
                );
                result_text.set(txt.clone());
                ocr_result.set(Some(Arc::new(res)));
                if auto_copy.get_untracked() && !txt.trim().is_empty() {
                    let _ = copy_text_to_clipboard(txt);
                    status.set(tr(tl::OCRWindow_Copied_to_clipboard).to_owned());
                } else {
                    status.set(String::new());
                }
            }
            Err(e) => {
                error.set(e.to_string());
                result_text.set(String::new());
                ocr_result.set(None);
            }
        }
        busy.set(false);
    };

    let preview_src = computed(move || {
        image_data
            .get()
            .map(|img| (rgba_to_src(&img), img.width(), img.height()))
    });

    tool_window(
        "ocr-window",
        tr(tl::OCRWindow_ShareX_Optical_character_recognition),
        1060.0,
        660.0,
        800.0,
        500.0,
        tools.ocr_open,
        || {},
        move || {
            let _ = tools.ocr_rev.get();
            if let Some(init_img) = tools.ocr_initial_image.get_untracked() {
                tools.ocr_initial_image.set(None);
                run_ocr((*init_img).clone());
            } else if let Some(init_path) = tools.ocr_initial_path.get_untracked() {
                tools.ocr_initial_path.set(None);
                if let Ok(img) = sharex_imaging::load_image(&init_path) {
                    run_ocr(img);
                }
            }

            let can_use = move || !busy.get() && !result_text.get().trim().is_empty();
            let idle = move || !busy.get();

            let svcs_now = services.get();
            let sel_idx = selected_service
                .get()
                .filter(|&idx| idx < svcs_now.len())
                .or_else(|| (!svcs_now.is_empty()).then_some(0));

            let mut service_chips = view().flex_row().flex_wrap().items_center().gap_1();
            if svcs_now.is_empty() {
                service_chips = service_chips.child(caption(t, tr(tl::OCRWindow_Select_a_service)));
            } else {
                for (idx, link) in svcs_now.iter().enumerate() {
                    let label = if link.name.trim().is_empty() {
                        tr(tl::OCRViewModel_New_service_name).to_owned()
                    } else {
                        link.name.clone()
                    };
                    service_chips = service_chips.child(choice_chip(
                        t,
                        label,
                        move || selected_service.get() == Some(idx),
                        move || {
                            selected_service.set(Some(idx));
                            persist_options();
                        },
                    ));
                }
            }

            let toolbar = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::SCAN_LINE),
                    tr(tl::OCRWindow_Select_region),
                    ActionVariant::Secondary,
                    idle,
                    move || {
                        store.open_region_capture();
                        status.set(tr(tl::OCRWindow_Select_region).to_owned());
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::FILE_SEARCH),
                    tr(tl::OCRWindow_Select_image),
                    ActionVariant::Secondary,
                    idle,
                    move || {
                        pick_image_file(
                            tr(tl::OCRWindow_Select_image_dialog).to_owned(),
                            move |path| match sharex_imaging::load_image(&path) {
                                Ok(img) => run_ocr(img),
                                Err(e) => error.set(e.to_string()),
                            },
                        );
                    },
                ))
                .child(service_chips)
                .child(tool_btn(
                    t,
                    Some(i::EXTERNAL_LINK),
                    tr(tl::OCRWindow_Open_service),
                    ActionVariant::Secondary,
                    move || can_use() && sel_idx.is_some(),
                    move || {
                        let list = services.get_untracked();
                        if let Some(link) = sel_idx.and_then(|idx| list.get(idx))
                            && let Some(url) =
                                ocr_tools::generate_link(&link.url, &result_text.get_untracked())
                        {
                            open_url_safe(&url);
                            if close_after_opening.get_untracked() {
                                tools.ocr_open.set(false);
                            }
                        }
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SETTINGS),
                    tr(tl::OCRWindow_Edit_services),
                    ActionVariant::Secondary,
                    || true,
                    move || editing_services.update(|v| *v = !*v),
                ));

            let preview_panel = card(t)
                .flex_1()
                .gap_2()
                .child(
                    view()
                        .flex_1()
                        .min_h(px(360.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .child(when(
                            move || preview_src.with(|p| p.is_some()),
                            move || {
                                canvas(move || {
                                    let mut p = Painter::new();
                                    if let Some((ref src, iw, ih)) = preview_src.get() {
                                        let (cw, ch) = (520.0f32, 420.0f32);
                                        let (ox, oy, dw, dh) =
                                            fit_rect(iw as f32, ih as f32, cw, ch);
                                        p = p.draw_image_src(
                                            src,
                                            bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                        );
                                        if let Some(ref res) = ocr_result.get() {
                                            let sx = dw / (iw.max(1) as f32);
                                            let sy = dh / (ih.max(1) as f32);
                                            for region in &res.regions {
                                                let r = region.bounds;
                                                p = p
                                                    .stroke_color(HIGHLIGHT.to_hsla())
                                                    .line_width(1.5)
                                                    .stroke_rect(bounds(
                                                        point(
                                                            px(ox + r.left * sx),
                                                            px(oy + r.top * sy),
                                                        ),
                                                        size(
                                                            px((r.width() * sx).max(2.0)),
                                                            px((r.height() * sy).max(2.0)),
                                                        ),
                                                    ));
                                            }
                                        }
                                    }
                                    p
                                })
                                .w(px(520.0))
                                .h(px(420.0))
                            },
                        ))
                        .child(when(
                            move || preview_src.with(|p| p.is_none()),
                            move || caption(t, tr(tl::OCRWindow_Select_image)),
                        )),
                )
                .child(when(
                    move || ocr_result.with(|r| r.as_ref().is_some_and(|o| !o.regions.is_empty())),
                    move || {
                        let regions = ocr_result
                            .get()
                            .map(|r| r.regions.clone())
                            .unwrap_or_default();
                        let mut pills = view().flex_row().flex_wrap().gap_1();
                        for region in regions.into_iter().take(24) {
                            let txt = region.text.clone();
                            let txt_copy = txt.clone();
                            pills = pills.child(
                                button()
                                    .on_press(move || {
                                        let _ = copy_text_to_clipboard(txt_copy.clone());
                                        status
                                            .set(tr(tl::OCRWindow_Copied_to_clipboard).to_owned());
                                    })
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .child(caption(t, txt)),
                            );
                        }
                        pills
                    },
                ));

            let result_panel = card(t)
                .w(px(380.0))
                .gap_3()
                .child(panel_heading(t, tr(tl::OCRWindow_Result)))
                .child(when(
                    move || no_text_found.get(),
                    move || caption(t, tr(tl::OCRWindow_No_text_found)),
                ))
                .child(
                    input()
                        .multiline(true)
                        .value(move || result_text.get())
                        .on_change(move |v: &str| {
                            result_text.set(v.to_owned());
                            error.set(String::new());
                        })
                        .placeholder(tr(tl::OCRWindow_Result))
                        .flex_1()
                        .min_h(px(220.0))
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
                .child(tool_checkbox(
                    t,
                    tr(tl::OCRWindow_Single_line),
                    move || single_line.get(),
                    move |v| {
                        single_line.set(v);
                        reformat();
                    },
                ))
                .child(tool_checkbox(
                    t,
                    tr(tl::OCRWindow_Separate_paragraphs),
                    move || separate_paragraphs.get(),
                    move |v| {
                        separate_paragraphs.set(v);
                        reformat();
                    },
                ))
                .child(tool_checkbox(
                    t,
                    tr(tl::OCRWindow_Copy_recognized_text_automatically),
                    move || auto_copy.get(),
                    move |v| {
                        auto_copy.set(v);
                        persist_options();
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::COPY),
                            tr(tl::OCRWindow_Copy_all),
                            ActionVariant::Primary,
                            can_use,
                            move || {
                                let _ = copy_text_to_clipboard(result_text.get_untracked());
                                status.set(tr(tl::OCRWindow_Copied_to_clipboard).to_owned());
                            },
                        ))
                        .child(caption(t, move || {
                            let e = error.get();
                            if !e.is_empty() { e } else { status.get() }
                        })),
                );

            let service_editor = when(
                move || editing_services.get(),
                move || {
                    let list = services.get();
                    let cur_idx = selected_service.get().filter(|&idx| idx < list.len());
                    let cur_name = cur_idx
                        .and_then(|idx| list.get(idx))
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    let cur_url = cur_idx
                        .and_then(|idx| list.get(idx))
                        .map(|s| s.url.clone())
                        .unwrap_or_default();

                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(panel_heading(t, tr(tl::OCRWindow_Edit_services)))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(tool_btn(
                                            t,
                                            Some(i::PLUS),
                                            tr(tl::OCRWindow_New),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                services.update(|v| {
                                                    v.push(OcrServiceLink {
                                                        name: tr(tl::OCRViewModel_New_service_name).to_owned(),
                                                        url: String::new(),
                                                    });
                                                });
                                                let last = services.with(|v| v.len().saturating_sub(1));
                                                selected_service.set(Some(last));
                                                persist_options();
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::TRASH),
                                            tr(tl::OCRWindow_Remove),
                                            ActionVariant::Secondary,
                                            move || cur_idx.is_some(),
                                            move || {
                                                if let Some(idx) = cur_idx {
                                                    services.update(|v| {
                                                        if idx < v.len() {
                                                            v.remove(idx);
                                                        }
                                                    });
                                                    let len = services.with(|v| v.len());
                                                    selected_service.set(if len == 0 { None } else { Some(idx.min(len - 1)) });
                                                    persist_options();
                                                }
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::UNDO),
                                            tr(tl::OCRWindow_Reset),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                let defaults = sharex_core::settings::task::OcrOptions::default().service_links;
                                                let has_any = !defaults.is_empty();
                                                services.set(defaults);
                                                selected_service.set(has_any.then_some(0));
                                                persist_options();
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            None,
                                            tr(tl::OCRWindow_Close),
                                            ActionVariant::Primary,
                                            || true,
                                            move || editing_services.set(false),
                                        )),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(view().w(px(64.0)).child(caption(t, tr(tl::OCRWindow_Name))))
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || cur_name.clone(),
                                    move |val| {
                                        if let Some(idx) = cur_idx {
                                            services.update(|v| {
                                                if let Some(item) = v.get_mut(idx) {
                                                    item.name = val.to_owned();
                                                }
                                            });
                                            persist_options();
                                        }
                                    },
                                    tr(tl::OCRWindow_Name),
                                    move || cur_idx.is_none(),
                                )))
                                .child(view().w(px(50.0)).child(caption(t, tr(tl::OCRWindow_URL))))
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || cur_url.clone(),
                                    move |val| {
                                        if let Some(idx) = cur_idx {
                                            services.update(|v| {
                                                if let Some(item) = v.get_mut(idx) {
                                                    item.url = val.to_owned();
                                                }
                                            });
                                            persist_options();
                                        }
                                    },
                                    tr(tl::OCRWindow_Use_0_where_the_recognized_text_belongs).replace("{0}", "{0}"),
                                    move || cur_idx.is_none(),
                                ))),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(caption(
                                    t,
                                    tr(tl::OCRWindow_Use_0_where_the_recognized_text_belongs).replace("{0}", "{0}"),
                                ))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::OCRWindow_Close_after_opening),
                                    move || close_after_opening.get(),
                                    move |v| {
                                        close_after_opening.set(v);
                                        persist_options();
                                    },
                                )),
                        )
                },
            );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(toolbar)
                .child(service_editor)
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap_4()
                        .child(preview_panel)
                        .child(result_panel),
                )
                .into_element()
        },
    )
}
