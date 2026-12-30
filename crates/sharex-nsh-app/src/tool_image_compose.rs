//! Full-parity image composition & conversion tool windows (#2009):
//! - Image Combiner (`image_combiner_window.rs`)
//! - Image Splitter (`image_splitter_window.rs`)
//! - Image Comparer (`image_comparer_window.rs`)
//! - Icon Converter (`icon_converter_window.rs`)

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;
use nsh_core::{
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card, choice_chip};
use sharex_tools::{
    icon_converter::{self as ico, IconBitDepth},
    image_combiner::{self as combiner, Alignment, CombineOptions, Orientation},
    image_comparer as comparer, image_splitter as splitter,
};

use crate::{
    store::AppStore,
    tool_windows::{
        body_text, caption, comparison_slider_view, fit_rect, image_filter, panel_heading,
        pick_folder, pick_image_file, pick_save_file, rgba_to_src, tool_btn, tool_checkbox,
        tool_input_fn, tool_window,
    },
};

fn pick_multiple_images(title: String, then: impl FnOnce(Vec<PathBuf>) + 'static) {
    let picked = pick_paths(
        OpenDialog::files()
            .multiple(true)
            .filter(image_filter())
            .title(title),
    );
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && !paths.is_empty()
        {
            then(paths);
        }
    });
}

// =============================================================================
// 1. Image Combiner window
// =============================================================================

pub(crate) fn image_combiner_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let files = signal(Vec::<PathBuf>::new());
    let orientation = signal(Orientation::Vertical);
    let alignment = signal(Alignment::LeftOrTop);
    let spacing = signal(0u32);
    let wrap_after = signal(0u32);
    let auto_fill = signal(true);
    let status = signal(String::new());

    let combined_preview = computed(move || {
        let list = files.get();
        if list.len() < 2 {
            return None;
        }
        let opts = CombineOptions {
            orientation: orientation.get(),
            alignment: alignment.get(),
            space: spacing.get(),
            wrap_after: wrap_after.get(),
            auto_fill_background: auto_fill.get(),
        };
        let img = combiner::combine_files(&list, &opts)?;
        Some((rgba_to_src(&img), Arc::new(img)))
    });

    tool_window(
        "image-combiner-window",
        tr(tl::ImageCombinerWindow_ShareX_Image_Combiner),
        980.0,
        660.0,
        740.0,
        500.0,
        tools.image_combiner_open,
        || {},
        move || {
            let _ = tools.image_combiner_rev.get();
            let list = files.get();
            let count_lbl = if list.len() == 1 {
                tr(tl::ImageCombinerViewModel_One_image).replace("{0}", "1")
            } else {
                tr(tl::ImageCombinerViewModel_Image_count).replace("{0}", &list.len().to_string())
            };

            let mut list_rows = view().gap_1();
            if list.is_empty() {
                list_rows = list_rows.child(caption(
                    t,
                    tr(tl::ImageCombinerWindow_Drop_images_here_or_use_the_Add_button),
                ));
            } else {
                for (idx, p) in list.iter().enumerate() {
                    let name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_owned();
                    list_rows = list_rows.child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .child(caption(t, name))
                            .child(tool_btn(
                                t,
                                Some(i::TRASH),
                                "×",
                                ActionVariant::Ghost,
                                || true,
                                move || {
                                    files.update(|v| {
                                        if idx < v.len() {
                                            v.remove(idx);
                                        }
                                    });
                                },
                            )),
                    );
                }
            }

            let is_horiz = orientation.get() == Orientation::Horizontal;
            let align_labels = if is_horiz {
                [
                    (Alignment::LeftOrTop, tr(tl::ImageCombinerViewModel_Top)),
                    (Alignment::Center, tr(tl::ImageCombinerViewModel_Center)),
                    (
                        Alignment::RightOrBottom,
                        tr(tl::ImageCombinerViewModel_Bottom),
                    ),
                ]
            } else {
                [
                    (Alignment::LeftOrTop, tr(tl::ImageCombinerViewModel_Left)),
                    (Alignment::Center, tr(tl::ImageCombinerViewModel_Center)),
                    (
                        Alignment::RightOrBottom,
                        tr(tl::ImageCombinerViewModel_Right),
                    ),
                ]
            };

            let mut align_chips = view().flex_row().gap_1();
            for (a, lbl) in align_labels {
                align_chips = align_chips.child(choice_chip(
                    t,
                    lbl,
                    move || alignment.get() == a,
                    move || alignment.set(a),
                ));
            }

            let left_col = view()
                .w(px(340.0))
                .gap_3()
                .child(
                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(caption(t, count_lbl))
                                .child(tool_btn(
                                    t,
                                    Some(i::PLUS),
                                    tr(tl::ImageCombinerWindow_Add),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        pick_multiple_images(
                                            tr(tl::ImageCombinerWindow_Add_images_dialog)
                                                .to_owned(),
                                            move |paths| {
                                                files.update(|v| v.extend(paths));
                                            },
                                        );
                                    },
                                )),
                        )
                        .child(scroll().min_h(px(160.0)).max_h(px(220.0)).child(list_rows)),
                )
                .child(
                    card(t)
                        .gap_2()
                        .child(panel_heading(t, tr(tl::ImageCombinerWindow_Layout)))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::ImageCombinerWindow_Orientation)))
                                .child(choice_chip(
                                    t,
                                    tr(tl::ImageCombinerWindow_Horizontal),
                                    move || orientation.get() == Orientation::Horizontal,
                                    move || orientation.set(Orientation::Horizontal),
                                ))
                                .child(choice_chip(
                                    t,
                                    tr(tl::ImageCombinerWindow_Vertical),
                                    move || orientation.get() == Orientation::Vertical,
                                    move || orientation.set(Orientation::Vertical),
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::ImageCombinerWindow_Alignment)))
                                .child(align_chips),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::ImageCombinerWindow_Spacing)))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || spacing.get().to_string(),
                                    move |v| {
                                        if let Ok(n) = v.trim().parse::<u32>() {
                                            spacing.set(n.min(combiner::MAX_SPACE));
                                        }
                                    },
                                    "0",
                                    || false,
                                )))
                                .child(caption(t, tr(tl::ImageCombinerWindow_Wrap_after)))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || wrap_after.get().to_string(),
                                    move |v| {
                                        if let Ok(n) = v.trim().parse::<u32>() {
                                            wrap_after.set(n);
                                        }
                                    },
                                    "0",
                                    || false,
                                ))),
                        )
                        .child(tool_checkbox(
                            t,
                            tr(tl::ImageCombinerWindow_Auto_fill_background),
                            move || auto_fill.get(),
                            move |v| auto_fill.set(v),
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::COMBINE),
                            tr(tl::ImageCombinerWindow_Combine_images),
                            ActionVariant::Primary,
                            move || combiner::can_combine(files.with(|v| v.len()), false),
                            move || {
                                if let Some((_, img)) = combined_preview.get_untracked() {
                                    pick_save_file(
                                        "combined.png".to_owned(),
                                        vec![
                                            FileFilter::new("PNG", ["png"]),
                                            FileFilter::new("JPEG", ["jpg", "jpeg"]),
                                        ],
                                        move |path| {
                                            status.set(
                                                match sharex_imaging::save_image(&img, &path) {
                                                    Ok(()) => path.display().to_string(),
                                                    Err(e) => e.to_string(),
                                                },
                                            );
                                        },
                                    );
                                }
                            },
                        ))
                        .child(caption(t, move || status.get())),
                );

            let preview_col = card(t)
                .flex_1()
                .items_center()
                .justify_center()
                .child(when(
                    move || combined_preview.with(|p| p.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some((ref src, ref img)) = combined_preview.get() {
                                let (ox, oy, dw, dh) =
                                    fit_rect(img.width() as f32, img.height() as f32, 520.0, 520.0);
                                p = p.draw_image_src(
                                    src,
                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                );
                            }
                            p
                        })
                        .size(px(520.0))
                    },
                ))
                .child(when(
                    move || combined_preview.with(|p| p.is_none()),
                    move || {
                        caption(
                            t,
                            tr(tl::ImageCombinerWindow_Add_at_least_two_images_to_preview),
                        )
                    },
                ));

            view()
                .flex_1()
                .flex_row()
                .bg(move || t.bg_main())
                .p_4()
                .gap_4()
                .child(left_col)
                .child(preview_col)
                .into_element()
        },
    )
}

// =============================================================================
// 2. Image Splitter window
// =============================================================================

pub(crate) fn image_splitter_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let image_path = signal(String::new());
    let output_folder = signal(String::new());
    let rows = signal(2u32);
    let cols = signal(2u32);
    let status = signal(String::new());

    tool_window(
        "image-splitter-window",
        tr(tl::ImageSplitterWindow_ShareX_Image_Splitter),
        760.0,
        460.0,
        620.0,
        380.0,
        tools.image_splitter_open,
        || {},
        move || {
            let _ = tools.image_splitter_rev.get();
            let grid_badge = move || {
                tr(tl::ImageSplitterViewModel_Grid_size)
                    .replace("{0}", &cols.get().to_string())
                    .replace("{1}", &rows.get().to_string())
            };

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_3()
                        .child(panel_heading(
                            t,
                            tr(tl::ImageSplitterWindow_ShareX_Image_Splitter),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    view()
                                        .w(px(110.0))
                                        .child(caption(t, tr(tl::ImageSplitterWindow_Image))),
                                )
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || image_path.get(),
                                    move |v| image_path.set(v.to_owned()),
                                    tr(tl::ImageSplitterWindow_Choose_image_dialog),
                                    || false,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::ImageSplitterWindow_Browse),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        pick_image_file(
                                            tr(tl::ImageSplitterWindow_Choose_image_dialog)
                                                .to_owned(),
                                            move |p| {
                                                if output_folder.get_untracked().trim().is_empty()
                                                    && let Some(parent) = p.parent()
                                                {
                                                    output_folder.set(parent.display().to_string());
                                                }
                                                image_path.set(p.display().to_string());
                                            },
                                        );
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    view().w(px(110.0)).child(caption(
                                        t,
                                        tr(tl::ImageSplitterWindow_Output_folder),
                                    )),
                                )
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || output_folder.get(),
                                    move |v| output_folder.set(v.to_owned()),
                                    tr(tl::ImageSplitterWindow_Choose_output_folder_dialog),
                                    || false,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::ImageSplitterWindow_Browse),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        pick_folder(
                                            tr(tl::ImageSplitterWindow_Choose_output_folder_dialog)
                                                .to_owned(),
                                            move |p| output_folder.set(p.display().to_string()),
                                        );
                                    },
                                )),
                        )
                        .child(panel_heading(t, tr(tl::ImageSplitterWindow_Split_layout)))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(caption(t, tr(tl::ImageSplitterWindow_Columns)))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || cols.get().to_string(),
                                    move |v| {
                                        if let Ok(n) = v.trim().parse::<u32>() {
                                            cols.set(n.clamp(
                                                splitter::MIN_GRID_COUNT,
                                                splitter::MAX_GRID_COUNT,
                                            ));
                                        }
                                    },
                                    "2",
                                    || false,
                                )))
                                .child(caption(t, tr(tl::ImageSplitterWindow_Rows)))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || rows.get().to_string(),
                                    move |v| {
                                        if let Ok(n) = v.trim().parse::<u32>() {
                                            rows.set(n.clamp(
                                                splitter::MIN_GRID_COUNT,
                                                splitter::MAX_GRID_COUNT,
                                            ));
                                        }
                                    },
                                    "2",
                                    || false,
                                )))
                                .child(caption(t, grid_badge)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::SPLIT),
                                    tr(tl::ImageSplitterWindow_Split_image),
                                    ActionVariant::Primary,
                                    move || {
                                        Path::new(image_path.get().trim()).is_file()
                                            && !output_folder.get().trim().is_empty()
                                            && splitter::can_split_grid(rows.get(), cols.get())
                                    },
                                    move || {
                                        let src_p =
                                            PathBuf::from(image_path.get_untracked().trim());
                                        let out_dir =
                                            PathBuf::from(output_folder.get_untracked().trim());
                                        match sharex_imaging::load_image(&src_p).and_then(|img| {
                                            splitter::split_image_to_files(
                                                &img,
                                                &src_p,
                                                rows.get_untracked(),
                                                cols.get_untracked(),
                                                &out_dir,
                                            )
                                        }) {
                                            Ok(paths) => status.set(format!(
                                                "Split into {} piece(s).",
                                                paths.len()
                                            )),
                                            Err(e) => status.set(e.to_string()),
                                        }
                                    },
                                ))
                                .child(caption(t, move || status.get())),
                        ),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 3. Image Comparer window
// =============================================================================

pub(crate) fn image_comparer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let path1 = signal(Option::<PathBuf>::None);
    let path2 = signal(Option::<PathBuf>::None);
    let img1 = signal(Option::<Arc<RgbaImage>>::None);
    let img2 = signal(Option::<Arc<RgbaImage>>::None);
    let split = signal(0.5f64);
    let diff_mode = signal(false);
    let error = signal(String::new());

    let comparison = computed(move || {
        let a = img1.get()?;
        let b = img2.get()?;
        let cmp = comparer::compare(&a, &b, comparer::MAX_PREVIEW_DIMENSION);
        let sim = cmp.similarity();
        let diff_src = rgba_to_src(&cmp.diff);
        let (dw, dh) = (cmp.diff.width(), cmp.diff.height());
        Some((sim, diff_src, dw, dh))
    });

    tool_window(
        "image-comparer-window",
        tr(tl::ImageComparerWindow_ShareX_Image_Comparer),
        960.0,
        660.0,
        740.0,
        500.0,
        tools.image_comparer_open,
        || {},
        move || {
            let _ = tools.image_comparer_rev.get();
            let pick_slot = move |slot: usize| {
                let title = tr(tl::ImageComparerViewModel_Select_image_dialog)
                    .replace("{0}", &slot.to_string());
                pick_image_file(title, move |p| match sharex_imaging::load_image(&p) {
                    Ok(img) => {
                        error.set(String::new());
                        if slot == 1 {
                            path1.set(Some(p));
                            img1.set(Some(Arc::new(img)));
                        } else {
                            path2.set(Some(p));
                            img2.set(Some(Arc::new(img)));
                        }
                    }
                    Err(_) => {
                        error.set(tr(tl::ImageComparerViewModel_Image_load_failed).to_owned());
                    }
                });
            };

            let sim_text = move || match comparison.get() {
                Some((sim, _, _, _)) => tr(tl::ImageComparerViewModel_Similarity_value)
                    .replace("{0:0.##}", &format!("{sim:.2}")),
                None => tr(tl::ImageComparerViewModel_Similarity_empty).to_owned(),
            };

            let top_card = card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(72.0))
                                .child(caption(t, tr(tl::ImageComparerWindow_Image_1))),
                        )
                        .child(view().flex_1().child(caption(t, move || {
                            path1
                                .get()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    tr(tl::ImageComparerWindow_No_image_selected).to_owned()
                                })
                        })))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageComparerWindow_Choose),
                            ActionVariant::Secondary,
                            || true,
                            move || pick_slot(1),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(72.0))
                                .child(caption(t, tr(tl::ImageComparerWindow_Image_2))),
                        )
                        .child(view().flex_1().child(caption(t, move || {
                            path2
                                .get()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    tr(tl::ImageComparerWindow_No_image_selected).to_owned()
                                })
                        })))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageComparerWindow_Choose),
                            ActionVariant::Secondary,
                            || true,
                            move || pick_slot(2),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(choice_chip(
                                    t,
                                    tr(tl::ImageComparerWindow_Slider),
                                    move || !diff_mode.get(),
                                    move || diff_mode.set(false),
                                ))
                                .child(choice_chip(
                                    t,
                                    tr(tl::ImageComparerWindow_Diff_View),
                                    move || diff_mode.get(),
                                    move || diff_mode.set(true),
                                )),
                        )
                        .child(body_text(t, sim_text)),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(top_card)
                .child(caption(t, move || error.get()))
                .child(when(
                    move || !diff_mode.get(),
                    move || {
                        comparison_slider_view(
                            t,
                            img1,
                            img2,
                            split,
                            760.0,
                            380.0,
                            tr(tl::ImageComparerWindow_Select_Image_1_and_Image_2_to_show_the_comparison_preview),
                        )
                    },
                ))
                .child(when(
                    move || diff_mode.get(),
                    move || {
                        card(t)
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .child(when(
                                move || comparison.with(|c| c.is_some()),
                                move || {
                                    canvas(move || {
                                        let mut p = Painter::new();
                                        if let Some((_, ref src, dw, dh)) = comparison.get() {
                                            let (ox, oy, w, h) =
                                                fit_rect(dw as f32, dh as f32, 740.0, 380.0);
                                            p = p.draw_image_src(
                                                src,
                                                bounds(point(px(ox), px(oy)), size(px(w), px(h))),
                                            );
                                        }
                                        p
                                    })
                                    .w(px(740.0))
                                    .h(px(380.0))
                                },
                            ))
                            .child(when(
                                move || comparison.with(|c| c.is_none()),
                                move || {
                                    caption(
                                        t,
                                        tr(tl::ImageComparerWindow_Select_Image_1_and_Image_2_to_show_the_comparison_preview),
                                    )
                                },
                            ))
                    },
                ))
                .into_element()
        },
    )
}

// =============================================================================
// 4. Icon Converter window
// =============================================================================

fn ico_size_label(sz: u32) -> &'static str {
    match sz {
        16 => tr(tl::IconConverterWindow_16_pixels),
        32 => tr(tl::IconConverterWindow_32_pixels),
        48 => tr(tl::IconConverterWindow_48_pixels),
        64 => tr(tl::IconConverterWindow_64_pixels),
        128 => tr(tl::IconConverterWindow_128_pixels),
        _ => tr(tl::IconConverterWindow_256_pixels),
    }
}

pub(crate) fn icon_converter_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let source_path = signal(Option::<PathBuf>::None);
    let source_img = signal(Option::<Arc<RgbaImage>>::None);
    let selected_sizes = signal(ico::DEFAULT_SIZES.to_vec());
    let bit_depth = signal(ico::DEFAULT_BIT_DEPTH);
    let status = signal(tr(tl::IconConverterViewModel_Drop_or_choose).to_owned());

    tool_window(
        "icon-converter-window",
        tr(tl::IconConverterWindow_ShareX_Icon_Converter),
        760.0,
        560.0,
        620.0,
        460.0,
        tools.icon_converter_open,
        || {},
        move || {
            let _ = tools.icon_converter_rev.get();
            let mut size_checks = view().flex_row().flex_wrap().gap_2();
            for &sz in ico::SUPPORTED_SIZES {
                size_checks = size_checks.child(tool_checkbox(
                    t,
                    ico_size_label(sz),
                    move || selected_sizes.with(|v| v.contains(&sz)),
                    move |on| {
                        selected_sizes.update(|v| {
                            if on {
                                if !v.contains(&sz) {
                                    v.push(sz);
                                    v.sort_unstable();
                                }
                            } else {
                                v.retain(|&x| x != sz);
                            }
                        });
                    },
                ));
            }

            let dims_text = move || match source_img.get() {
                Some(img) => tr(tl::IconConverterViewModel_Image_dimensions)
                    .replace("{0}", &img.width().to_string())
                    .replace("{1}", &img.height().to_string()),
                None => tr(tl::ImageComparerWindow_No_image_selected).to_owned(),
            };

            let convert_enabled =
                move || ico::can_convert(source_img.with(|i| i.is_some()), &selected_sizes.get());

            // Keep dialog-unavailable messages wired for fallback paths as in GPUI.
            let _picker_unavail = tr(tl::IconConverterViewModel_Image_picker_unavailable);
            let _save_unavail = tr(tl::IconConverterViewModel_Save_dialog_unavailable);

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .p_4()
                        .gap_3()
                        .child(
                            card(t)
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(view().w(px(72.0)).child(caption(t, tr(tl::IconConverterWindow_Image))))
                                        .child(view().flex_1().child(caption(t, move || {
                                            source_path
                                                .get()
                                                .map(|p| p.display().to_string())
                                                .unwrap_or_else(|| tr(tl::ImageComparerWindow_No_image_selected).to_owned())
                                        })))
                                        .child(tool_btn(
                                            t,
                                            Some(i::FILE_SEARCH),
                                            tr(tl::IconConverterWindow_Browse),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                pick_image_file(
                                                    tr(tl::IconConverterViewModel_Select_image_dialog).to_owned(),
                                                    move |p| match ico::load_image(&p) {
                                                        Some(img) => {
                                                            source_path.set(Some(p));
                                                            source_img.set(Some(Arc::new(img)));
                                                            status.set(String::new());
                                                        }
                                                        None => status.set(
                                                            tr(tl::IconConverterViewModel_Image_load_failed).to_owned(),
                                                        ),
                                                    },
                                                );
                                            },
                                        )),
                                )
                                .child(caption(t, dims_text)),
                        )
                        .child(
                            card(t)
                                .gap_2()
                                .child(panel_heading(t, tr(tl::IconConverterWindow_Sizes)))
                                .child(size_checks)
                                .child(panel_heading(t, tr(tl::IconConverterWindow_Bit_depth)))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(choice_chip(
                                            t,
                                            tr(tl::IconConverterWindow_8_bits_256_colors),
                                            move || bit_depth.get() == IconBitDepth::Palette8,
                                            move || bit_depth.set(IconBitDepth::Palette8),
                                        ))
                                        .child(choice_chip(
                                            t,
                                            tr(tl::IconConverterWindow_32_bits_16_7M_colors),
                                            move || bit_depth.get() == IconBitDepth::TrueColor32,
                                            move || bit_depth.set(IconBitDepth::TrueColor32),
                                        )),
                                ),
                        )
                        .child(
                            card(t)
                                .min_h(px(150.0))
                                .items_center()
                                .justify_center()
                                .child(when(
                                    move || source_img.with(|i| i.is_some()),
                                    move || {
                                        canvas(move || {
                                            let mut p = Painter::new();
                                            if let Some(ref img) = source_img.get() {
                                                let src = rgba_to_src(img);
                                                let (ox, oy, dw, dh) = fit_rect(
                                                    img.width() as f32,
                                                    img.height() as f32,
                                                    140.0,
                                                    140.0,
                                                );
                                                p = p.draw_image_src(
                                                    &src,
                                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                                );
                                            }
                                            p
                                        })
                                        .size(px(140.0))
                                    },
                                ))
                                .child(when(
                                    move || source_img.with(|i| i.is_none()),
                                    move || {
                                        view()
                                            .items_center()
                                            .gap_1()
                                            .child(body_text(t, tr(tl::IconConverterWindow_Drop_an_image_here)))
                                            .child(caption(
                                                t,
                                                tr(tl::IconConverterWindow_or_use_Browse_to_choose_a_file),
                                            ))
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::ICON_CONVERTER),
                                    tr(tl::IconConverterWindow_Convert),
                                    ActionVariant::Primary,
                                    convert_enabled,
                                    move || {
                                        let Some(img) = source_img.get_untracked() else { return };
                                        let sizes = selected_sizes.get_untracked();
                                        let depth = bit_depth.get_untracked();
                                        let suggested = ico::suggested_file_name(source_path.get_untracked().as_deref());
                                        status.set(tr(tl::IconConverterViewModel_Creating_icon).to_owned());
                                        match ico::convert(&img, &sizes, depth) {
                                            Ok(bytes) => {
                                                pick_save_file(
                                                    suggested,
                                                    vec![FileFilter::new(
                                                        tr(tl::IconConverterWindow_Icon_file),
                                                        ["ico"],
                                                    )],
                                                    move |out_path| match ico::save_icon(&bytes, &out_path) {
                                                        Ok(()) => status.set(
                                                            tr(tl::IconConverterViewModel_Icon_saved)
                                                                .replace("{0}", &out_path.display().to_string()),
                                                        ),
                                                        Err(e) => status.set(
                                                            tr(tl::IconConverterViewModel_Failed_create_icon)
                                                                .replace("{0}", &e.to_string()),
                                                        ),
                                                    },
                                                );
                                            }
                                            Err(e) => status.set(
                                                tr(tl::IconConverterViewModel_Failed_create_icon)
                                                    .replace("{0}", &e.to_string()),
                                            ),
                                        }
                                    },
                                ))
                                .child(caption(t, move || status.get())),
                        ),
                )
                .into_element()
        },
    )
}
