//! Full-parity batch image tool windows (#2009):
//! - Image Resizer (`image_resizer_window.rs`)
//! - Image Converter (`image_converter_window.rs`)
//! - Image Thumbnailer (`image_thumbnailer_window.rs`)
//! - Image Watermark (`image_watermark_window.rs`)

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::{Path, PathBuf};

use image::Rgba;
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, card, choice_chip, setting_slider};
use sharex_tools::{
    image_converter::{
        self as conv, BmpBitDepth, ConvertOptions, ImageConverterOutputFormat, JpegSubsampling,
        PngBitDepth, PngFilter,
    },
    image_resizer::{self as resizer, ImageResizeMode, ImageResizeOutputFormat},
    image_thumbnailer as thumb,
    image_watermark::{
        self as wm, ImageWatermarkOptions, ImageWatermarkOutputFormat, ImageWatermarkPosition,
        ImageWatermarkType,
    },
};

use crate::{
    store::AppStore,
    tool_windows::{
        caption, fit_rect, image_filter, panel_heading, pick_folder, pick_image_file, rgba_to_src,
        tool_btn, tool_checkbox, tool_input_fn, tool_window,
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

fn parse_hex_rgba(s: &str, fallback: Rgba<u8>) -> Rgba<u8> {
    sharex_imaging::color_convert::from_hex(
        s.trim(),
        sharex_imaging::color_convert::ColorFormat::Rgb,
    )
    .map(Rgba)
    .unwrap_or(fallback)
}

fn format_hex_rgb(c: Rgba<u8>) -> String {
    format!(
        "#{}",
        sharex_imaging::color_convert::to_hex(c.0, sharex_imaging::color_convert::ColorFormat::Rgb)
    )
}

fn image_count_label(n: usize) -> String {
    if n == 1 {
        tr(tl::ImageThumbnailerViewModel_One_image).replace("{0}", "1")
    } else {
        tr(tl::ImageThumbnailerViewModel_Image_count).replace("{0}", &n.to_string())
    }
}

fn batch_file_list(
    t: ShareXTheme,
    files: Signal<Vec<PathBuf>>,
    add_dialog_title: sharex_l10n::Key,
    on_first_added: impl Fn(&Path) + Copy + 'static,
) -> impl IntoElement {
    let list = files.get();
    let mut items = view().gap_1();
    if list.is_empty() {
        items = items.child(caption(
            t,
            tr(tl::ImageThumbnailerWindow_Drop_images_here_or_use_the_Add_button),
        ));
    } else {
        for (idx, p) in list.iter().enumerate() {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned();
            items = items.child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .child(caption(t, name))
                    .child(tool_btn(
                        t,
                        Some(i::TRASH),
                        tr(m::AccessibleName_Remove),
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

    card(t)
        .w(px(280.0))
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(caption(t, image_count_label(list.len())))
                .child(tool_btn(
                    t,
                    Some(i::PLUS),
                    tr(tl::ImageThumbnailerWindow_Add),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        pick_multiple_images(tr(add_dialog_title).to_owned(), move |paths| {
                            let was_empty = files.with_untracked(|v| v.is_empty());
                            if was_empty && let Some(first) = paths.first() {
                                on_first_added(first);
                            }
                            files.update(|v| {
                                for p in paths {
                                    if !v.contains(&p) {
                                        v.push(p);
                                    }
                                }
                            });
                        });
                    },
                )),
        )
        .child(scroll().flex_1().min_h(px(220.0)).child(items))
}

// =============================================================================
// 1. Image Resizer window
// =============================================================================

pub(crate) fn image_resizer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let files = signal(Vec::<PathBuf>::new());
    let width = signal(resizer::DEFAULT_WIDTH);
    let height = signal(resizer::DEFAULT_HEIGHT);
    let mode = signal(ImageResizeMode::Fit);
    let format = signal(ImageResizeOutputFormat::Png);
    let jpeg_quality = signal(resizer::DEFAULT_JPEG_QUALITY);
    let bg_color = signal(format_hex_rgb(resizer::DEFAULT_BACKGROUND_COLOR));
    let output_folder = signal(String::new());
    let template = signal(resizer::DEFAULT_OUTPUT_FILE_NAME.to_owned());
    let status = signal(String::new());

    tool_window(
        "image-resizer-window",
        tr(tl::ImageResizerWindow_Image_resizer),
        960.0,
        640.0,
        740.0,
        500.0,
        tools.image_resizer_open,
        || {},
        move || {
            let _ = tools.image_resizer_rev.get();
            if let Some(p) = tools.image_resizer_initial_file.get_untracked() {
                tools.image_resizer_initial_file.set(None);
                output_folder.set(resizer::default_output_folder(&p).display().to_string());
                files.set(vec![p]);
            }

            let file_panel = batch_file_list(
                t,
                files,
                tl::ImageThumbnailerWindow_Add_images_dialog,
                move |first| {
                    if output_folder.get_untracked().trim().is_empty() {
                        output_folder
                            .set(resizer::default_output_folder(first).display().to_string());
                    }
                },
            );

            let mode_label = |m: ImageResizeMode| match m {
                ImageResizeMode::Fill => tr(tl::ImageResizerWindow_Fill),
                ImageResizeMode::Fit => tr(tl::ImageResizerWindow_Fit),
                ImageResizeMode::Stretch => tr(tl::ImageResizerWindow_Stretch),
            };

            let options_card = card(t)
                .flex_1()
                .gap_3()
                .child(panel_heading(t, tr(tl::ImageResizerWindow_Image_resizer)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_Width)))
                        .child(view().w(px(90.0)).child(tool_input_fn(
                            t,
                            move || width.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u32>() {
                                    width.set(n.clamp(1, resizer::MAX_DIMENSION));
                                }
                            },
                            "1920",
                            || false,
                        )))
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_Height)))
                        .child(view().w(px(90.0)).child(tool_input_fn(
                            t,
                            move || height.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u32>() {
                                    height.set(n.clamp(1, resizer::MAX_DIMENSION));
                                }
                            },
                            "1080",
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageResizerWindow_Resize_mode)))
                        .child(choice_chip(
                            t,
                            mode_label(ImageResizeMode::Fill),
                            move || mode.get() == ImageResizeMode::Fill,
                            move || mode.set(ImageResizeMode::Fill),
                        ))
                        .child(choice_chip(
                            t,
                            mode_label(ImageResizeMode::Fit),
                            move || mode.get() == ImageResizeMode::Fit,
                            move || mode.set(ImageResizeMode::Fit),
                        ))
                        .child(choice_chip(
                            t,
                            mode_label(ImageResizeMode::Stretch),
                            move || mode.get() == ImageResizeMode::Stretch,
                            move || mode.set(ImageResizeMode::Stretch),
                        )),
                )
                .child(panel_heading(t, tr(tl::ImageThumbnailerWindow_Output)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::DirectoryIndexerWindow_Output_format)))
                        .child(choice_chip(
                            t,
                            "PNG",
                            move || format.get() == ImageResizeOutputFormat::Png,
                            move || format.set(ImageResizeOutputFormat::Png),
                        ))
                        .child(choice_chip(
                            t,
                            "JPEG",
                            move || format.get() == ImageResizeOutputFormat::Jpeg,
                            move || format.set(ImageResizeOutputFormat::Jpeg),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_JPEG_quality)))
                        .child(view().w(px(180.0)).child(setting_slider(
                            t,
                            tr(tl::ImageThumbnailerWindow_JPEG_quality),
                            1.0,
                            100.0,
                            1.0,
                            move || jpeg_quality.get() as f64,
                            move |v| jpeg_quality.set(v.round().clamp(1.0, 100.0) as u8),
                        )))
                        .child(caption(t, move || format!("{}%", jpeg_quality.get()))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            t,
                            tr(tl::PinToScreenOptionsWindow_Background_color),
                        ))
                        .child(view().w(px(110.0)).child(tool_input_fn(
                            t,
                            move || bg_color.get(),
                            move |v| bg_color.set(v.to_owned()),
                            "#FFFFFF",
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            t,
                            tr(tl::ImageThumbnailerWindow_File_name_template),
                        ))
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || template.get(),
                            move |v| template.set(v.to_owned()),
                            resizer::DEFAULT_OUTPUT_FILE_NAME,
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || output_folder.get(),
                            move |v| output_folder.set(v.to_owned()),
                            tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog),
                            || false,
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageThumbnailerWindow_Browse),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                pick_folder(
                                    tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog)
                                        .to_owned(),
                                    move |p| output_folder.set(p.display().to_string()),
                                );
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
                            Some(i::RESIZE),
                            tr(tl::ImageResizerWindow_Resize_image),
                            ActionVariant::Primary,
                            move || {
                                resizer::can_resize(
                                    !files.with(|v| v.is_empty()),
                                    width.get(),
                                    height.get(),
                                    Path::new(output_folder.get().trim()),
                                    &template.get(),
                                )
                            },
                            move || {
                                let list = files.get_untracked();
                                let out_dir = PathBuf::from(output_folder.get_untracked().trim());
                                let bg = parse_hex_rgba(
                                    &bg_color.get_untracked(),
                                    resizer::DEFAULT_BACKGROUND_COLOR,
                                );
                                match resizer::resize_images(
                                    &list,
                                    width.get_untracked(),
                                    height.get_untracked(),
                                    mode.get_untracked(),
                                    format.get_untracked(),
                                    jpeg_quality.get_untracked(),
                                    bg,
                                    &out_dir,
                                    &template.get_untracked(),
                                ) {
                                    Ok(out) => {
                                        status.set(format!("Saved {} resized image(s).", out.len()))
                                    }
                                    Err(e) => status.set(e.to_string()),
                                }
                            },
                        ))
                        .child(caption(t, move || status.get())),
                );

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .p_4()
                        .gap_4()
                        .child(file_panel)
                        .child(options_card),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 2. Image Converter window
// =============================================================================

pub(crate) fn image_converter_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let files = signal(Vec::<PathBuf>::new());
    let format = signal(ImageConverterOutputFormat::Png);
    let png_bit_depth = signal(PngBitDepth::Automatic);
    let png_compression = signal(conv::DEFAULT_PNG_COMPRESSION_LEVEL);
    let png_filter = signal(PngFilter::AllFilters);
    let bmp_bit_depth = signal(BmpBitDepth::Automatic);
    let quality = signal(conv::DEFAULT_QUALITY);
    let jpeg_subsampling = signal(JpegSubsampling::Downsample420);
    let webp_lossless = signal(false);
    let webp_effort = signal(conv::DEFAULT_WEBP_COMPRESSION_EFFORT);
    let bg_color = signal(format_hex_rgb(conv::DEFAULT_BACKGROUND_COLOR));
    let output_folder = signal(String::new());
    let template = signal(conv::DEFAULT_OUTPUT_FILE_NAME.to_owned());
    let status = signal(String::new());

    tool_window(
        "image-converter-window",
        tr(tl::ImageConverterWindow_Image_converter),
        1020.0,
        700.0,
        780.0,
        540.0,
        tools.image_converter_open,
        || {},
        move || {
            let _ = tools.image_converter_rev.get();
            let file_panel = batch_file_list(
                t,
                files,
                tl::ImageThumbnailerWindow_Add_images_dialog,
                move |first| {
                    if output_folder.get_untracked().trim().is_empty()
                        && let Some(parent) = first.parent()
                    {
                        output_folder.set(parent.display().to_string());
                    }
                },
            );

            let fmt_chips = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_1()
                .child(caption(t, tr(tl::ImageConverterWindow_OutputFormat)))
                .child(choice_chip(
                    t,
                    "PNG",
                    move || format.get() == ImageConverterOutputFormat::Png,
                    move || format.set(ImageConverterOutputFormat::Png),
                ))
                .child(choice_chip(
                    t,
                    "JPEG",
                    move || format.get() == ImageConverterOutputFormat::Jpeg,
                    move || format.set(ImageConverterOutputFormat::Jpeg),
                ))
                .child(choice_chip(
                    t,
                    "WebP",
                    move || format.get() == ImageConverterOutputFormat::Webp,
                    move || format.set(ImageConverterOutputFormat::Webp),
                ))
                .child(choice_chip(
                    t,
                    "GIF",
                    move || format.get() == ImageConverterOutputFormat::Gif,
                    move || format.set(ImageConverterOutputFormat::Gif),
                ))
                .child(choice_chip(
                    t,
                    "BMP",
                    move || format.get() == ImageConverterOutputFormat::Bmp,
                    move || format.set(ImageConverterOutputFormat::Bmp),
                ));

            let png_section = card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(caption(t, tr(tl::ImageConverterWindow_PNGBitDepth)))
                        .child(choice_chip(
                            t,
                            "Auto",
                            move || png_bit_depth.get() == PngBitDepth::Automatic,
                            move || png_bit_depth.set(PngBitDepth::Automatic),
                        ))
                        .child(choice_chip(
                            t,
                            "32-bit",
                            move || png_bit_depth.get() == PngBitDepth::Bit32,
                            move || png_bit_depth.set(PngBitDepth::Bit32),
                        ))
                        .child(choice_chip(
                            t,
                            "24-bit",
                            move || png_bit_depth.get() == PngBitDepth::Bit24,
                            move || png_bit_depth.set(PngBitDepth::Bit24),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageConverterWindow_PNGCompressionLevel)))
                        .child(view().w(px(160.0)).child(setting_slider(
                            t,
                            tr(tl::ImageConverterWindow_PNGCompressionLevel),
                            0.0,
                            9.0,
                            1.0,
                            move || png_compression.get() as f64,
                            move |v| png_compression.set(v.round().clamp(0.0, 9.0) as u8),
                        )))
                        .child(caption(t, move || png_compression.get().to_string())),
                )
                .child(caption(t, tr(tl::ImageConverterWindow_PNGCompressionHint)))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(caption(t, tr(tl::ImageConverterWindow_PNGFilter)))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterAutomatic),
                            move || png_filter.get() == PngFilter::AllFilters,
                            move || png_filter.set(PngFilter::AllFilters),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterNone),
                            move || png_filter.get() == PngFilter::None,
                            move || png_filter.set(PngFilter::None),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterSub),
                            move || png_filter.get() == PngFilter::Sub,
                            move || png_filter.set(PngFilter::Sub),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterUp),
                            move || png_filter.get() == PngFilter::Up,
                            move || png_filter.set(PngFilter::Up),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterAverage),
                            move || png_filter.get() == PngFilter::Avg,
                            move || png_filter.set(PngFilter::Avg),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_PNGFilterPaeth),
                            move || png_filter.get() == PngFilter::Paeth,
                            move || png_filter.set(PngFilter::Paeth),
                        )),
                );

            let quality_section = card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageConverterWindow_Quality)))
                        .child(view().w(px(180.0)).child(setting_slider(
                            t,
                            tr(tl::ImageConverterWindow_Quality),
                            1.0,
                            100.0,
                            1.0,
                            move || quality.get() as f64,
                            move |v| quality.set(v.round().clamp(1.0, 100.0) as u8),
                        )))
                        .child(caption(t, move || format!("{}%", quality.get()))),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_1()
                        .child(caption(t, tr(tl::ImageConverterWindow_JPEGSubsampling)))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_JPEGSubsampling420),
                            move || jpeg_subsampling.get() == JpegSubsampling::Downsample420,
                            move || jpeg_subsampling.set(JpegSubsampling::Downsample420),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_JPEGSubsampling422),
                            move || jpeg_subsampling.get() == JpegSubsampling::Downsample422,
                            move || jpeg_subsampling.set(JpegSubsampling::Downsample422),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::ImageConverterWindow_JPEGSubsampling444),
                            move || jpeg_subsampling.get() == JpegSubsampling::Downsample444,
                            move || jpeg_subsampling.set(JpegSubsampling::Downsample444),
                        )),
                )
                .child(caption(t, tr(tl::ImageConverterWindow_JPEGSubsamplingHint)))
                .child(tool_checkbox(
                    t,
                    tr(tl::ImageConverterWindow_WebPLossless),
                    move || webp_lossless.get(),
                    move |v| webp_lossless.set(v),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            t,
                            tr(tl::ImageConverterWindow_WebPCompressionEffort),
                        ))
                        .child(view().w(px(160.0)).child(setting_slider(
                            t,
                            tr(tl::ImageConverterWindow_WebPCompressionEffort),
                            0.0,
                            100.0,
                            1.0,
                            move || webp_effort.get() as f64,
                            move |v| webp_effort.set(v.round().clamp(0.0, 100.0) as u8),
                        )))
                        .child(caption(t, move || webp_effort.get().to_string())),
                )
                .child(caption(
                    t,
                    tr(tl::ImageConverterWindow_WebPCompressionEffortHint),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(caption(t, tr(tl::ImageConverterWindow_BMPBitDepth)))
                        .child(choice_chip(
                            t,
                            "Auto",
                            move || bmp_bit_depth.get() == BmpBitDepth::Automatic,
                            move || bmp_bit_depth.set(BmpBitDepth::Automatic),
                        ))
                        .child(choice_chip(
                            t,
                            "32-bit",
                            move || bmp_bit_depth.get() == BmpBitDepth::Bit32,
                            move || bmp_bit_depth.set(BmpBitDepth::Bit32),
                        ))
                        .child(choice_chip(
                            t,
                            "24-bit",
                            move || bmp_bit_depth.get() == BmpBitDepth::Bit24,
                            move || bmp_bit_depth.set(BmpBitDepth::Bit24),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageConverterWindow_BackgroundColor)))
                        .child(view().w(px(110.0)).child(tool_input_fn(
                            t,
                            move || bg_color.get(),
                            move |v| bg_color.set(v.to_owned()),
                            "#FFFFFF",
                            || false,
                        ))),
                );

            let output_card = card(t)
                .gap_2()
                .child(panel_heading(t, tr(tl::ImageThumbnailerWindow_Output)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageConverterWindow_FileNameTemplate)))
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || template.get(),
                            move |v| template.set(v.to_owned()),
                            conv::DEFAULT_OUTPUT_FILE_NAME,
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || output_folder.get(),
                            move |v| output_folder.set(v.to_owned()),
                            tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog),
                            || false,
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageThumbnailerWindow_Browse),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                pick_folder(
                                    tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog)
                                        .to_owned(),
                                    move |p| output_folder.set(p.display().to_string()),
                                );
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
                            Some(i::IMAGE_CONVERTER),
                            tr(tl::ImageConverterWindow_Convert_images),
                            ActionVariant::Primary,
                            move || {
                                conv::can_convert(
                                    !files.with(|v| v.is_empty()),
                                    Path::new(output_folder.get().trim()),
                                    &template.get(),
                                )
                            },
                            move || {
                                let opts = ConvertOptions {
                                    format: format.get_untracked(),
                                    quality: quality.get_untracked(),
                                    webp_lossless: webp_lossless.get_untracked(),
                                    webp_compression_effort: webp_effort.get_untracked(),
                                    png_filter: png_filter.get_untracked(),
                                    png_compression_level: png_compression.get_untracked(),
                                    png_bit_depth: png_bit_depth.get_untracked(),
                                    bmp_bit_depth: bmp_bit_depth.get_untracked(),
                                    jpeg_subsampling: jpeg_subsampling.get_untracked(),
                                    background_color: parse_hex_rgba(
                                        &bg_color.get_untracked(),
                                        conv::DEFAULT_BACKGROUND_COLOR,
                                    ),
                                    ..Default::default()
                                };
                                let list = files.get_untracked();
                                let out_dir = PathBuf::from(output_folder.get_untracked().trim());
                                match conv::convert_images(
                                    &list,
                                    &opts,
                                    &out_dir,
                                    &template.get_untracked(),
                                ) {
                                    Ok(out) => {
                                        status.set(format!("Converted {} image(s).", out.len()))
                                    }
                                    Err(e) => status.set(e.to_string()),
                                }
                            },
                        ))
                        .child(caption(t, move || status.get())),
                );

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .p_4()
                        .gap_4()
                        .child(file_panel)
                        .child(
                            view()
                                .flex_1()
                                .gap_3()
                                .child(fmt_chips)
                                .child(png_section)
                                .child(quality_section)
                                .child(output_card),
                        ),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 3. Image Thumbnailer window
// =============================================================================

pub(crate) fn image_thumbnailer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let files = signal(Vec::<PathBuf>::new());
    let width = signal(thumb::DEFAULT_WIDTH);
    let height = signal(thumb::DEFAULT_HEIGHT);
    let jpeg_quality = signal(thumb::DEFAULT_JPEG_QUALITY);
    let output_folder = signal(String::new());
    let template = signal(tr(tl::ImageThumbnailerWindow_filename_th).to_owned());
    let working = signal(false);
    let status = signal(String::new());

    tool_window(
        "image-thumbnailer-window",
        tr(tl::ImageThumbnailerWindow_ShareX_Image_Thumbnailer),
        900.0,
        580.0,
        700.0,
        460.0,
        tools.image_thumbnailer_open,
        || {},
        move || {
            let _ = tools.image_thumbnailer_rev.get();
            let file_panel = batch_file_list(
                t,
                files,
                tl::ImageThumbnailerWindow_Add_images_dialog,
                move |first| {
                    if output_folder.get_untracked().trim().is_empty()
                        && let Some(parent) = first.parent()
                    {
                        output_folder.set(parent.display().to_string());
                    }
                },
            );

            let options_card = card(t)
                .flex_1()
                .gap_3()
                .child(panel_heading(
                    t,
                    tr(tl::ImageThumbnailerWindow_Thumbnail_size),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_Width)))
                        .child(view().w(px(90.0)).child(tool_input_fn(
                            t,
                            move || width.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u32>() {
                                    width.set(n.clamp(1, 10_000));
                                }
                            },
                            "150",
                            || false,
                        )))
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_Height)))
                        .child(view().w(px(90.0)).child(tool_input_fn(
                            t,
                            move || height.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u32>() {
                                    height.set(n.clamp(1, 10_000));
                                }
                            },
                            "150",
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_JPEG_quality)))
                        .child(view().w(px(180.0)).child(setting_slider(
                            t,
                            tr(tl::ImageThumbnailerWindow_JPEG_quality),
                            1.0,
                            100.0,
                            1.0,
                            move || jpeg_quality.get() as f64,
                            move |v| jpeg_quality.set(v.round().clamp(1.0, 100.0) as u8),
                        )))
                        .child(caption(t, move || format!("{}%", jpeg_quality.get()))),
                )
                .child(panel_heading(t, tr(tl::ImageThumbnailerWindow_Output)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            t,
                            tr(tl::ImageThumbnailerWindow_File_name_template),
                        ))
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || template.get(),
                            move |v| template.set(v.to_owned()),
                            tr(tl::ImageThumbnailerWindow_filename_th),
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || output_folder.get(),
                            move |v| output_folder.set(v.to_owned()),
                            tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog),
                            || false,
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageThumbnailerWindow_Browse),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                pick_folder(
                                    tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog)
                                        .to_owned(),
                                    move |p| output_folder.set(p.display().to_string()),
                                );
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
                            Some(i::IMAGE_THUMBNAILER),
                            tr(tl::ImageThumbnailerWindow_Generate_thumbnails),
                            ActionVariant::Primary,
                            move || {
                                !working.get()
                                    && thumb::can_generate(
                                        !files.with(|v| v.is_empty()),
                                        width.get(),
                                        height.get(),
                                        Path::new(output_folder.get().trim()),
                                        &template.get(),
                                    )
                            },
                            move || {
                                working.set(true);
                                status.set(tr(tl::ImageThumbnailerViewModel_Generating).to_owned());
                                let list = files.get_untracked();
                                let out_dir = PathBuf::from(output_folder.get_untracked().trim());
                                match thumb::generate_thumbnails(
                                    &list,
                                    width.get_untracked(),
                                    height.get_untracked(),
                                    jpeg_quality.get_untracked(),
                                    &out_dir,
                                    &template.get_untracked(),
                                ) {
                                    Ok(out) => {
                                        let n = out.len();
                                        let msg = if n == 1 {
                                            tr(tl::ImageThumbnailerViewModel_Generated_one)
                                                .replace("{0}", "1")
                                        } else {
                                            tr(tl::ImageThumbnailerViewModel_Generated_many)
                                                .replace("{0}", &n.to_string())
                                        };
                                        status.set(msg);
                                    }
                                    Err(e) => {
                                        status.set(
                                            tr(tl::ImageThumbnailerViewModel_Generation_failed)
                                                .replace("{0}", &e.to_string()),
                                        );
                                    }
                                }
                                working.set(false);
                            },
                        ))
                        .child(caption(t, move || status.get())),
                );

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .p_4()
                        .gap_4()
                        .child(file_panel)
                        .child(options_card),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 4. Image Watermark window
// =============================================================================

fn watermark_position_label(pos: ImageWatermarkPosition) -> &'static str {
    match pos {
        ImageWatermarkPosition::TopLeft => tr(tl::PinToScreenOptionsViewModel_Top_left),
        ImageWatermarkPosition::TopCenter => tr(tl::PinToScreenOptionsViewModel_Top_center),
        ImageWatermarkPosition::TopRight => tr(tl::PinToScreenOptionsViewModel_Top_right),
        ImageWatermarkPosition::MiddleLeft => tr(tl::PinToScreenOptionsViewModel_Middle_left),
        ImageWatermarkPosition::Center => tr(tl::PinToScreenOptionsViewModel_Center),
        ImageWatermarkPosition::MiddleRight => tr(tl::PinToScreenOptionsViewModel_Middle_right),
        ImageWatermarkPosition::BottomLeft => tr(tl::PinToScreenOptionsViewModel_Bottom_left),
        ImageWatermarkPosition::BottomCenter => tr(tl::PinToScreenOptionsViewModel_Bottom_center),
        ImageWatermarkPosition::BottomRight => tr(tl::PinToScreenOptionsViewModel_Bottom_right),
    }
}

pub(crate) fn image_watermark_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let files = signal(Vec::<PathBuf>::new());
    let wm_type = signal(ImageWatermarkType::Text);
    let wm_text = signal(String::from("ShareX"));
    let wm_image_path = signal(String::new());
    let position = signal(ImageWatermarkPosition::BottomRight);
    let font_size = signal(wm::DEFAULT_TEXT_SIZE as i32);
    let color_hex = signal(format_hex_rgb(wm::DEFAULT_TEXT_COLOR));
    let scale = signal(wm::DEFAULT_IMAGE_SCALE);
    let margin = signal(wm::DEFAULT_MARGIN);
    let opacity = signal(wm::DEFAULT_OPACITY);
    let rotation = signal(0i32);
    let format = signal(ImageWatermarkOutputFormat::Png);
    let jpeg_quality = signal(wm::DEFAULT_JPEG_QUALITY);
    let bg_color = signal(format_hex_rgb(wm::DEFAULT_BACKGROUND_COLOR));
    let output_folder = signal(String::new());
    let template = signal(wm::DEFAULT_OUTPUT_FILE_NAME.to_owned());
    let status = signal(String::new());

    let preview_src = computed(move || {
        let first = files.with(|v| v.first().cloned())?;
        let src = sharex_imaging::load_image(&first).ok()?;
        let opts = ImageWatermarkOptions {
            watermark_type: wm_type.get(),
            text: wm_text.get(),
            position: position.get(),
            margin: margin.get(),
            opacity: opacity.get(),
            text_size: font_size.get().max(8) as f32,
            text_color: parse_hex_rgba(&color_hex.get(), wm::DEFAULT_TEXT_COLOR),
            image_scale: scale.get().clamp(1, 200),
            rotation: rotation.get() as f32,
        };
        let wm_img = if opts.watermark_type == ImageWatermarkType::Image {
            sharex_imaging::load_image(Path::new(wm_image_path.get().trim())).ok()
        } else {
            None
        };
        let out = wm::apply(&src, wm_img.as_ref(), &opts);
        Some((rgba_to_src(&out), out.width(), out.height()))
    });

    tool_window(
        "image-watermark-window",
        tr(tl::ImageWatermarkWindow_Image_watermark),
        1080.0,
        720.0,
        820.0,
        560.0,
        tools.image_watermark_open,
        || {},
        move || {
            let _ = tools.image_watermark_rev.get();
            let file_panel = batch_file_list(
                t,
                files,
                tl::ImageThumbnailerWindow_Add_images_dialog,
                move |first| {
                    if output_folder.get_untracked().trim().is_empty() {
                        output_folder.set(wm::default_output_folder(first).display().to_string());
                    }
                },
            );

            let mut pos_chips = view().flex_row().flex_wrap().gap_1();
            for p in ImageWatermarkPosition::ALL {
                pos_chips = pos_chips.child(choice_chip(
                    t,
                    watermark_position_label(p),
                    move || position.get() == p,
                    move || position.set(p),
                ));
            }

            let options_card = card(t)
                .flex_1()
                .gap_2()
                .child(panel_heading(t, tr(tl::ImageWatermarkWindow_Watermark)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageWatermarkWindow_Watermark_type)))
                        .child(choice_chip(
                            t,
                            tr(tl::DirectoryIndexerViewModel_Text),
                            move || wm_type.get() == ImageWatermarkType::Text,
                            move || wm_type.set(ImageWatermarkType::Text),
                        ))
                        .child(choice_chip(
                            t,
                            tr(tl::AnalyzeImageWindow_Image),
                            move || wm_type.get() == ImageWatermarkType::Image,
                            move || wm_type.set(ImageWatermarkType::Image),
                        )),
                )
                .child(when(
                    move || wm_type.get() == ImageWatermarkType::Text,
                    move || {
                        view()
                            .gap_2()
                            .child(tool_input_fn(
                                t,
                                move || wm_text.get(),
                                move |v| wm_text.set(v.to_owned()),
                                tr(tl::ImageWatermarkWindow_Watermark),
                                || false,
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(caption(t, tr(tl::ImageWatermarkWindow_Font_size)))
                                    .child(view().w(px(74.0)).child(tool_input_fn(
                                        t,
                                        move || font_size.get().to_string(),
                                        move |v| {
                                            if let Ok(n) = v.trim().parse::<i32>() {
                                                font_size.set(n.clamp(6, 512));
                                            }
                                        },
                                        "48",
                                        || false,
                                    )))
                                    .child(caption(t, tr(tl::MonitorTestWindow_Color)))
                                    .child(view().w(px(100.0)).child(tool_input_fn(
                                        t,
                                        move || color_hex.get(),
                                        move |v| color_hex.set(v.to_owned()),
                                        "#FFFFFF",
                                        || false,
                                    ))),
                            )
                    },
                ))
                .child(when(
                    move || wm_type.get() == ImageWatermarkType::Image,
                    move || {
                        view()
                            .gap_2()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(view().flex_1().child(tool_input_fn(
                                        t,
                                        move || wm_image_path.get(),
                                        move |v| wm_image_path.set(v.to_owned()),
                                        tr(tl::IconConverterViewModel_Select_image_dialog),
                                        || false,
                                    )))
                                    .child(tool_btn(
                                        t,
                                        None,
                                        tr(tl::ImageThumbnailerWindow_Browse),
                                        ActionVariant::Secondary,
                                        || true,
                                        move || {
                                            pick_image_file(
                                                tr(tl::IconConverterViewModel_Select_image_dialog)
                                                    .to_owned(),
                                                move |p| wm_image_path.set(p.display().to_string()),
                                            );
                                        },
                                    )),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(caption(t, tr(tl::ImageWatermarkWindow_Scale)))
                                    .child(view().w(px(150.0)).child(setting_slider(
                                        t,
                                        tr(tl::ImageWatermarkWindow_Scale),
                                        5.0,
                                        100.0,
                                        1.0,
                                        move || scale.get() as f64,
                                        move |v| scale.set(v.round() as i32),
                                    )))
                                    .child(caption(t, move || format!("{}%", scale.get()))),
                            )
                    },
                ))
                .child(caption(t, tr(tl::ImageWatermarkWindow_Position)))
                .child(pos_chips)
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::ImageWatermarkWindow_Margin)))
                        .child(view().w(px(64.0)).child(tool_input_fn(
                            t,
                            move || margin.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<i32>() {
                                    margin.set(n.clamp(0, 500));
                                }
                            },
                            "24",
                            || false,
                        )))
                        .child(caption(t, tr(tl::InspectWindowWindow_Opacity)))
                        .child(view().w(px(64.0)).child(tool_input_fn(
                            t,
                            move || opacity.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<i32>() {
                                    opacity.set(n.clamp(0, 100));
                                }
                            },
                            "70",
                            || false,
                        )))
                        .child(caption(t, tr(tl::ImageWatermarkWindow_Rotation)))
                        .child(view().w(px(64.0)).child(tool_input_fn(
                            t,
                            move || rotation.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<i32>() {
                                    rotation.set(n.clamp(-360, 360));
                                }
                            },
                            "0",
                            || false,
                        ))),
                )
                .child(panel_heading(t, tr(tl::ImageThumbnailerWindow_Output)))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(caption(t, tr(tl::DirectoryIndexerWindow_Output_format)))
                        .child(choice_chip(
                            t,
                            "PNG",
                            move || format.get() == ImageWatermarkOutputFormat::Png,
                            move || format.set(ImageWatermarkOutputFormat::Png),
                        ))
                        .child(choice_chip(
                            t,
                            "JPEG",
                            move || format.get() == ImageWatermarkOutputFormat::Jpeg,
                            move || format.set(ImageWatermarkOutputFormat::Jpeg),
                        ))
                        .child(caption(t, tr(tl::ImageThumbnailerWindow_JPEG_quality)))
                        .child(view().w(px(64.0)).child(tool_input_fn(
                            t,
                            move || jpeg_quality.get().to_string(),
                            move |v| {
                                if let Ok(n) = v.trim().parse::<u8>() {
                                    jpeg_quality.set(n.clamp(1, 100));
                                }
                            },
                            "90",
                            || false,
                        )))
                        .child(caption(
                            t,
                            tr(tl::PinToScreenOptionsWindow_Background_color),
                        ))
                        .child(view().w(px(90.0)).child(tool_input_fn(
                            t,
                            move || bg_color.get(),
                            move |v| bg_color.set(v.to_owned()),
                            "#FFFFFF",
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            t,
                            tr(tl::ImageThumbnailerWindow_File_name_template),
                        ))
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || template.get(),
                            move |v| template.set(v.to_owned()),
                            wm::DEFAULT_OUTPUT_FILE_NAME,
                            || false,
                        ))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || output_folder.get(),
                            move |v| output_folder.set(v.to_owned()),
                            tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog),
                            || false,
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::ImageThumbnailerWindow_Browse),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                pick_folder(
                                    tr(tl::ImageThumbnailerWindow_Choose_output_folder_dialog)
                                        .to_owned(),
                                    move |p| output_folder.set(p.display().to_string()),
                                );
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
                            Some(i::STAMP),
                            tr(tl::ImageWatermarkWindow_Apply_watermark),
                            ActionVariant::Primary,
                            move || {
                                let opts = ImageWatermarkOptions {
                                    watermark_type: wm_type.get(),
                                    text: wm_text.get(),
                                    position: position.get(),
                                    margin: margin.get(),
                                    opacity: opacity.get(),
                                    text_size: font_size.get().max(8) as f32,
                                    text_color: parse_hex_rgba(
                                        &color_hex.get(),
                                        wm::DEFAULT_TEXT_COLOR,
                                    ),
                                    image_scale: scale.get().clamp(1, 200),
                                    rotation: rotation.get() as f32,
                                };
                                wm::can_apply(
                                    !files.with(|v| v.is_empty()),
                                    &opts,
                                    Path::new(wm_image_path.get().trim()),
                                    Path::new(output_folder.get().trim()),
                                    &template.get(),
                                )
                            },
                            move || {
                                let opts = ImageWatermarkOptions {
                                    watermark_type: wm_type.get_untracked(),
                                    text: wm_text.get_untracked(),
                                    position: position.get_untracked(),
                                    margin: margin.get_untracked(),
                                    opacity: opacity.get_untracked(),
                                    text_size: font_size.get_untracked().max(8) as f32,
                                    text_color: parse_hex_rgba(
                                        &color_hex.get_untracked(),
                                        wm::DEFAULT_TEXT_COLOR,
                                    ),
                                    image_scale: scale.get_untracked().clamp(1, 200),
                                    rotation: rotation.get_untracked() as f32,
                                };
                                let list = files.get_untracked();
                                let out_dir = PathBuf::from(output_folder.get_untracked().trim());
                                let bg = parse_hex_rgba(
                                    &bg_color.get_untracked(),
                                    wm::DEFAULT_BACKGROUND_COLOR,
                                );
                                match wm::watermark_images(
                                    &list,
                                    Path::new(wm_image_path.get_untracked().trim()),
                                    &opts,
                                    format.get_untracked(),
                                    jpeg_quality.get_untracked(),
                                    bg,
                                    &out_dir,
                                    &template.get_untracked(),
                                ) {
                                    Ok(out) => {
                                        status.set(format!("Watermarked {} image(s).", out.len()))
                                    }
                                    Err(e) => status.set(e.to_string()),
                                }
                            },
                        ))
                        .child(caption(t, move || status.get())),
                );

            let preview_card = card(t).w(px(280.0)).gap_2().child(
                view()
                    .flex_1()
                    .min_h(px(260.0))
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
                                    let (ox, oy, dw, dh) =
                                        fit_rect(iw as f32, ih as f32, 240.0, 240.0);
                                    p = p.draw_image_src(
                                        src,
                                        bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                    );
                                }
                                p
                            })
                            .size(px(240.0))
                        },
                    )),
            );

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .p_4()
                        .gap_3()
                        .child(file_panel)
                        .child(options_card)
                        .child(preview_card),
                )
                .into_element()
        },
    )
}
