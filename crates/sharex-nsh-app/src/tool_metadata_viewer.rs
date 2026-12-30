//! Full-parity Metadata Viewer & Image Viewer windows (#2009):
//! - Metadata Viewer (`metadata_window.rs`) backed by `sharex_tools::metadata`
//! - Image Viewer (`image_viewer.rs`) with Open, zoom, fit, 1:1, and info bar

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card};
use sharex_tools::metadata::{self as meta, MetadataValue};

use crate::{
    store::AppStore,
    tool_windows::{
        body_text, caption, copy_text_to_clipboard, fit_rect, panel_heading, pick_any_file,
        pick_image_file, rgba_to_src, tool_btn, tool_input, tool_window,
    },
};

// =============================================================================
// 1. Metadata Viewer window
// =============================================================================

pub(crate) fn metadata_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let file_path = signal(Option::<PathBuf>::None);
    let entries = signal(Vec::<MetadataValue>::new());
    let search = signal(String::new());
    let loading = signal(false);
    let error = signal(String::new());
    let strip_confirm_open = signal(false);
    let status = signal(String::new());

    let load_file = move |path: PathBuf| {
        if !path.is_file() {
            error.set(tr(tl::MetadataService_Selected_file_not_found).to_owned());
            return;
        }
        loading.set(true);
        error.set(String::new());
        file_path.set(Some(path.clone()));
        match meta::read(&path) {
            Ok(list) => {
                entries.set(list);
                status.set(String::new());
            }
            Err(e) => {
                entries.set(Vec::new());
                error.set(tr(tl::MetadataViewModel_Unable_read).replace("{0}", &e.to_string()));
            }
        }
        loading.set(false);
    };

    let dynamic_title = move || match file_path.get() {
        Some(p) => {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            tr(tl::MetadataViewModel_Window_title_file).replace("{0}", name)
        }
        None => tr(tl::MetadataViewModel_Window_title).to_owned(),
    };

    tool_window(
        "metadata-window",
        dynamic_title,
        900.0,
        620.0,
        680.0,
        460.0,
        tools.metadata_open,
        || {},
        move || {
            let _ = tools.metadata_rev.get();
            if let Some(p) = tools.metadata_initial_file.get_untracked() {
                tools.metadata_initial_file.set(None);
                load_file(p);
            }

            let all_entries = entries.get();
            let q = search.get();
            let filtered = meta::filter(&all_entries, &q);
            let grouped = meta::group(filtered.iter().copied());
            let tag_count = if filtered.len() == 1 {
                tr(tl::MetadataViewModel_One_tag).to_owned()
            } else {
                tr(tl::MetadataViewModel_Tag_count).replace("{0:N0}", &filtered.len().to_string())
            };

            let can_strip_now =
                move || file_path.with(|p| p.as_ref().is_some_and(|path| meta::can_strip(path)));

            let toolbar = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::FOLDER_OPEN),
                    tr(tl::MetadataWindow_Open),
                    ActionVariant::Primary,
                    move || !loading.get(),
                    move || {
                        pick_any_file(
                            tr(tl::MetadataWindow_Open_file_dialog).to_owned(),
                            load_file,
                        );
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::COPY),
                    tr(tl::MetadataWindow_Copy_all),
                    ActionVariant::Secondary,
                    move || !entries.with(|v| v.is_empty()),
                    move || {
                        let txt = meta::build_text(&entries.get_untracked());
                        let _ = copy_text_to_clipboard(txt);
                        status.set("Copied metadata.".to_owned());
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::TRASH),
                    tr(tl::MetadataWindow_Strip_metadata),
                    ActionVariant::Secondary,
                    can_strip_now,
                    move || strip_confirm_open.set(true),
                ))
                .child(view().flex_1().child(tool_input(
                    t,
                    search,
                    tr(tl::MetadataWindow_Search_metadata),
                )))
                .child(caption(t, tag_count));

            let strip_confirm = when(
                move || strip_confirm_open.get(),
                move || {
                    card(t)
                        .gap_2()
                        .child(panel_heading(t, tr(tl::MetadataWindow_Strip_all_metadata)))
                        .child(body_text(
                            t,
                            tr(tl::MetadataWindow_This_permanently_removes_all_non_essential_metadata_from_the_selected_file_This_action_cannot_be_undone),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::TRASH),
                                    tr(tl::MetadataWindow_Strip_metadata_2),
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        strip_confirm_open.set(false);
                                        if let Some(p) = file_path.get_untracked() {
                                            match meta::strip(&p) {
                                                Ok(()) => load_file(p),
                                                Err(e) => error.set(
                                                    tr(tl::MetadataViewModel_Unable_strip)
                                                        .replace("{0}", &e.to_string()),
                                                ),
                                            }
                                        }
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::MetadataWindow_Cancel),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || strip_confirm_open.set(false),
                                )),
                        )
                },
            );

            let mut list_body = view().gap_3();
            if loading.get() {
                list_body = list_body.child(caption(t, tr(tl::MetadataViewModel_Reading_metadata)));
            } else if !error.get().is_empty() {
                list_body = list_body.child(body_text(t, error.get()));
            } else if file_path.with(|p| p.is_none()) {
                list_body = list_body
                    .child(body_text(t, tr(tl::MetadataViewModel_Open_or_drop)))
                    .child(caption(t, tr(tl::MetadataViewModel_Open_or_drop_supported)));
            } else if all_entries.is_empty() {
                list_body = list_body.child(caption(t, tr(tl::MetadataViewModel_No_metadata)));
            } else if grouped.is_empty() {
                list_body =
                    list_body.child(caption(t, tr(tl::MetadataViewModel_No_search_matches)));
            } else {
                for (group_name, items) in grouped {
                    let mut group_card = card(t).gap_1().child(panel_heading(t, group_name));
                    for item in items {
                        group_card = group_card.child(
                            view()
                                .flex_row()
                                .gap_3()
                                .child(view().w(px(210.0)).child(caption(t, item.tag.clone())))
                                .child(view().flex_1().child(body_text(t, item.value.clone()))),
                        );
                    }
                    list_body = list_body.child(group_card);
                }
            }

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(panel_heading(t, tr(tl::MetadataWindow_Metadata)))
                        .child(caption(t, move || {
                            file_path
                                .get()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    tr(tl::MetadataViewModel_No_file_selected).to_owned()
                                })
                        })),
                )
                .child(toolbar)
                .child(strip_confirm)
                .child(scroll().flex_1().child(list_body))
                .child(caption(t, move || status.get()))
                .into_element()
        },
    )
}

// =============================================================================
// 2. Image Viewer window
// =============================================================================

pub(crate) fn image_viewer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let image_path = signal(Option::<PathBuf>::None);
    let image_data = signal(Option::<Arc<RgbaImage>>::None);
    let zoom = signal(1.0f32);
    let fit_mode = signal(true);
    let status = signal(String::new());

    let load_image = move |path: PathBuf| match sharex_imaging::load_image(&path) {
        Ok(img) => {
            status.set(format!(
                "{} × {} px — {}",
                img.width(),
                img.height(),
                path.display()
            ));
            image_path.set(Some(path));
            image_data.set(Some(Arc::new(img)));
            zoom.set(1.0);
            fit_mode.set(true);
        }
        Err(e) => status.set(e.to_string()),
    };

    tool_window(
        "image-viewer-window",
        tr(h::ImageViewerWindow_Title),
        960.0,
        680.0,
        640.0,
        460.0,
        tools.image_viewer_open,
        || {},
        move || {
            let _ = tools.image_viewer_rev.get();
            if let Some(p) = tools.image_viewer_initial_file.get_untracked() {
                tools.image_viewer_initial_file.set(None);
                load_image(p);
            }

            let toolbar = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::FOLDER_OPEN),
                    tr(h::ImageViewerWindow_Open_image),
                    ActionVariant::Primary,
                    || true,
                    move || {
                        pick_image_file(tr(h::ImageViewerWindow_Open_image).to_owned(), load_image);
                    },
                ))
                .child(tool_btn(
                    t,
                    None,
                    "-",
                    ActionVariant::Secondary,
                    move || image_data.with(|i| i.is_some()),
                    move || {
                        fit_mode.set(false);
                        zoom.update(|z| *z = (*z / 1.25).clamp(0.1, 8.0));
                    },
                ))
                .child(tool_btn(
                    t,
                    None,
                    "100%",
                    ActionVariant::Secondary,
                    move || image_data.with(|i| i.is_some()),
                    move || {
                        fit_mode.set(false);
                        zoom.set(1.0);
                    },
                ))
                .child(tool_btn(
                    t,
                    None,
                    "+",
                    ActionVariant::Secondary,
                    move || image_data.with(|i| i.is_some()),
                    move || {
                        fit_mode.set(false);
                        zoom.update(|z| *z = (*z * 1.25).clamp(0.1, 8.0));
                    },
                ))
                .child(tool_btn(
                    t,
                    None,
                    "Fit",
                    ActionVariant::Secondary,
                    move || image_data.with(|i| i.is_some()),
                    move || fit_mode.set(true),
                ))
                .child(caption(t, move || {
                    if fit_mode.get() {
                        status.get()
                    } else {
                        format!("{:.0}% · {}", zoom.get() * 100.0, status.get())
                    }
                }));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(toolbar)
                .child(
                    card(t)
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(when(
                            move || image_data.with(|i| i.is_some()),
                            move || {
                                canvas(move || {
                                    let mut p = Painter::new();
                                    if let Some(ref img) = image_data.get() {
                                        let src = rgba_to_src(img);
                                        let (cw, ch) = (860.0f32, 540.0f32);
                                        let (ox, oy, dw, dh) = if fit_mode.get() {
                                            fit_rect(
                                                img.width() as f32,
                                                img.height() as f32,
                                                cw,
                                                ch,
                                            )
                                        } else {
                                            let z = zoom.get();
                                            let w = (img.width() as f32 * z).min(cw);
                                            let h = (img.height() as f32 * z).min(ch);
                                            ((cw - w) * 0.5, (ch - h) * 0.5, w, h)
                                        };
                                        p = p.draw_image_src(
                                            &src,
                                            bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                        );
                                    }
                                    p
                                })
                                .w(px(860.0))
                                .h(px(540.0))
                            },
                        ))
                        .child(when(
                            move || image_data.with(|i| i.is_none()),
                            move || caption(t, tr(h::ImageViewerWindow_Open_image)),
                        )),
                )
                .into_element()
        },
    )
}
