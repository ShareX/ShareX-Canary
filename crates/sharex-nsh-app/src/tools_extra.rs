//! Extended ShareX Tools Suite on NSH backed directly by `sharex-tools` and `sharex-capture`.
//!
//! Covers Image Resizer, Image Converter, Image Combiner, Image Splitter, Image Thumbnailer,
//! Image Watermark, Image Comparer, Icon Converter, Directory Indexer, Metadata Viewer,
//! Inspect Window, Monitor Test, Network Monitor, Display Diagnostics, and Video / GIF Tools.

use nsh_base::input;
use nsh_core::{
    element::ImageSrc,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, section_heading};
use sharex_tools::{
    directory_indexer::{self, IndexerOutput, IndexerSettings},
    icon_converter::{self, IconBitDepth},
    image_combiner::{self, CombineOptions, Orientation},
    image_comparer,
    image_converter::{self, ConvertOptions, ImageConverterOutputFormat},
    image_resizer::{self, ImageResizeMode},
    image_splitter, image_thumbnailer,
    image_watermark::{self, ImageWatermarkOptions},
    inspect_window, metadata,
    monitor_test::{self, Pattern},
    network_monitor,
    video_converter::{self, Codec as VideoCodec, Settings as VideoSettings},
};
use std::path::{Path, PathBuf};

use crate::capture_service;
use crate::tools_views::tool_name;
use sharex_l10n::main as m;

fn latest_capture_or_sample() -> (image::RgbaImage, Option<PathBuf>) {
    if !crate::store_settings::headless() {
        let dir = capture_service::screenshots_dir();
        if let Ok(read) = std::fs::read_dir(&dir) {
            let mut files: Vec<PathBuf> = read
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| {
                            matches!(
                                e.to_ascii_lowercase().as_str(),
                                "png" | "jpg" | "jpeg" | "webp"
                            )
                        })
                        .unwrap_or(false)
                })
                .collect();
            files.sort();
            if let Some(last) = files.pop()
                && let Ok(dyn_img) = image::open(&last)
            {
                return (dyn_img.to_rgba8(), Some(last));
            }
        }
    }
    let mut img = image::RgbaImage::new(320, 200);
    for (x, y, px_val) in img.enumerate_pixels_mut() {
        *px_val = image::Rgba([((x * 255) / 320) as u8, ((y * 255) / 200) as u8, 210, 255]);
    }
    (img, None)
}

fn preview_canvas(t: ShareXTheme, img: Signal<Option<(ImageSrc, u32, u32)>>) -> impl IntoElement {
    view()
        .h(px(220.0))
        .rounded(px(6.0))
        .bg(move || t.bg_main())
        .border_1()
        .border_color(move || t.border())
        .items_center()
        .justify_center()
        .child(
            canvas(move || {
                let mut p = Painter::new();
                if let Some((ref src, iw, ih)) = img.get() {
                    let scale = (360.0 / iw.max(1) as f32)
                        .min(200.0 / ih.max(1) as f32)
                        .min(1.0);
                    let dw = iw as f32 * scale;
                    let dh = ih as f32 * scale;
                    let ox = (360.0 - dw) * 0.5;
                    let oy = (200.0 - dh) * 0.5;
                    p = p.draw_image_src(src, bounds(point(px(ox), px(oy)), size(px(dw), px(dh))));
                }
                p
            })
            .w(px(360.0))
            .h(px(200.0)),
        )
}

/// Image Resizer backed by `sharex_tools::image_resizer`.
pub(crate) fn image_resizer_tool(t: ShareXTheme) -> impl IntoElement {
    let width_txt = signal("640".to_owned());
    let height_txt = signal("360".to_owned());
    let status = signal(
        "Resize the latest capture (or sample) using Mitchell-Netravali filtering.".to_owned(),
    );
    let preview: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_ImageResizer),
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(
                    input()
                        .value(move || width_txt.get())
                        .on_change(move |v: &str| width_txt.set(v.to_owned()))
                        .w(px(100.0))
                        .h(px(34.0))
                        .px_2()
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
                .child(
                    input()
                        .value(move || height_txt.get())
                        .on_change(move |v: &str| height_txt.set(v.to_owned()))
                        .w(px(100.0))
                        .h(px(34.0))
                        .px_2()
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                )
                .child(action_button(
                    t,
                    "Resize (Fit)",
                    ActionVariant::Primary,
                    move || {
                        let w = width_txt
                            .get_untracked()
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(640)
                            .max(1);
                        let h = height_txt
                            .get_untracked()
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(360)
                            .max(1);
                        let (src, path) = latest_capture_or_sample();
                        match image_resizer::resize(&src, w, h, ImageResizeMode::Fit) {
                            Ok(out) => {
                                let (ow, oh) = out.dimensions();
                                preview.set(Some((ImageSrc::rgba(ow, oh, out.into_raw()), ow, oh)));
                                let src_label = path
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("sample");
                                status.set(format!("Resized {src_label} -> {ow}x{oh} (Fit)"));
                            }
                            Err(e) => status.set(format!("Resize failed: {e}")),
                        }
                    },
                )),
        )
        .child(preview_canvas(t, preview))
        .child(
            text(move || status.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// Image Converter backed by `sharex_tools::image_converter`.
pub(crate) fn image_converter_tool(t: ShareXTheme) -> impl IntoElement {
    let status = signal("Convert the latest capture to PNG, JPEG, WebP, or BMP.".to_owned());
    let run = move |fmt: ImageConverterOutputFormat, ext: &'static str| {
        let (img, _) = latest_capture_or_sample();
        let mut opts = ConvertOptions::default();
        opts.format = fmt;
        let out_path = capture_service::screenshots_dir().join(format!("converted.{ext}"));
        if crate::store_settings::headless() {
            match image_converter::encode_to_vec(&img, &opts) {
                Ok(bytes) => status.set(format!("Encoded {} bytes as {ext}", bytes.len())),
                Err(e) => status.set(format!("Convert failed: {e}")),
            }
            return;
        }
        let _ = std::fs::create_dir_all(capture_service::screenshots_dir());
        match image_converter::save(&img, &out_path, &opts) {
            Ok(()) => status.set(format!("Saved {}", out_path.display())),
            Err(e) => status.set(format!("Convert failed: {e}")),
        }
    };

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_ImageConverter),
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    "Convert to PNG",
                    ActionVariant::Secondary,
                    move || {
                        run(ImageConverterOutputFormat::Png, "png");
                    },
                ))
                .child(action_button(
                    t,
                    "Convert to JPEG",
                    ActionVariant::Secondary,
                    move || {
                        run(ImageConverterOutputFormat::Jpeg, "jpg");
                    },
                ))
                .child(action_button(
                    t,
                    "Convert to WebP",
                    ActionVariant::Secondary,
                    move || {
                        run(ImageConverterOutputFormat::Webp, "webp");
                    },
                ))
                .child(action_button(
                    t,
                    "Convert to BMP",
                    ActionVariant::Secondary,
                    move || {
                        run(ImageConverterOutputFormat::Bmp, "bmp");
                    },
                )),
        )
        .child(
            text(move || status.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// Image Combiner, Splitter, Thumbnailer, Watermark, Comparer & Icon Converter studio.
pub(crate) fn image_batch_studio_tool(t: ShareXTheme) -> impl IntoElement {
    let watermark_text = signal("ShareX Canary".to_owned());
    let status = signal(
        "Run Combine, Split (2x2), Thumbnail (256px), Watermark, Compare, or ICO export."
            .to_owned(),
    );
    let preview: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_ImageCombiner),
        ))
        .child(
            input()
                .value(move || watermark_text.get())
                .on_change(move |v: &str| watermark_text.set(v.to_owned()))
                .p_2()
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    "Watermark",
                    ActionVariant::Primary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        let mut opts = ImageWatermarkOptions::default();
                        opts.text = watermark_text.get_untracked();
                        let out = image_watermark::apply(&src, None, &opts);
                        let (w, h) = out.dimensions();
                        preview.set(Some((ImageSrc::rgba(w, h, out.into_raw()), w, h)));
                        status.set(format!("Applied watermark '{}' ({w}x{h})", opts.text));
                    },
                ))
                .child(action_button(
                    t,
                    "Combine 2x",
                    ActionVariant::Secondary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        let mut opts = CombineOptions::default();
                        opts.orientation = Orientation::Horizontal;
                        opts.space = 8;
                        if let Some(out) = image_combiner::combine(&[src.clone(), src], &opts) {
                            let (w, h) = out.dimensions();
                            preview.set(Some((ImageSrc::rgba(w, h, out.into_raw()), w, h)));
                            status.set(format!("Combined side-by-side -> {w}x{h}"));
                        }
                    },
                ))
                .child(action_button(
                    t,
                    "Split 2x2",
                    ActionVariant::Secondary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        match image_splitter::split_image(&src, 2, 2) {
                            Ok(pieces) => {
                                if let Some(first) = pieces.first() {
                                    let (w, h) = first.image.dimensions();
                                    preview.set(Some((
                                        ImageSrc::rgba(w, h, first.image.clone().into_raw()),
                                        w,
                                        h,
                                    )));
                                }
                                status.set(format!("Split into {} tiles (2x2 grid)", pieces.len()));
                            }
                            Err(e) => status.set(format!("Split failed: {e}")),
                        }
                    },
                ))
                .child(action_button(
                    t,
                    "Thumbnail 256",
                    ActionVariant::Secondary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        match image_thumbnailer::create_thumbnail(&src, 256, 256) {
                            Ok(out) => {
                                let (w, h) = out.dimensions();
                                preview.set(Some((ImageSrc::rgba(w, h, out.into_raw()), w, h)));
                                status.set(format!("Generated {w}x{h} thumbnail"));
                            }
                            Err(e) => status.set(format!("Thumbnail failed: {e}")),
                        }
                    },
                ))
                .child(action_button(
                    t,
                    "Compare",
                    ActionVariant::Secondary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        let cmp = image_comparer::compare(&src, &src, 320);
                        status.set(format!(
                            "Compared images: {}/{} matching pixels",
                            cmp.matching_pixels, cmp.total_pixels
                        ));
                    },
                ))
                .child(action_button(
                    t,
                    "Convert to ICO",
                    ActionVariant::Secondary,
                    move || {
                        let (src, _) = latest_capture_or_sample();
                        match icon_converter::convert(
                            &src,
                            &[16, 32, 64, 128],
                            IconBitDepth::TrueColor32,
                        ) {
                            Ok(ico_bytes) => {
                                if !crate::store_settings::headless() {
                                    let p =
                                        capture_service::screenshots_dir().join("sharex-icon.ico");
                                    let _ = icon_converter::save_icon(&ico_bytes, &p);
                                    status.set(format!(
                                        "Saved multi-size ICO ({} bytes) -> {}",
                                        ico_bytes.len(),
                                        p.display()
                                    ));
                                } else {
                                    status.set(format!(
                                        "Generated multi-size ICO ({} bytes)",
                                        ico_bytes.len()
                                    ));
                                }
                            }
                            Err(e) => status.set(format!("ICO conversion failed: {e}")),
                        }
                    },
                )),
        )
        .child(preview_canvas(t, preview))
        .child(
            text(move || status.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// Directory Indexer backed by `sharex_tools::directory_indexer`.
pub(crate) fn directory_indexer_tool(t: ShareXTheme) -> impl IntoElement {
    let folder = signal(capture_service::screenshots_dir().display().to_string());
    let output = signal("Enter a directory path and click Index.".to_owned());

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_IndexFolder),
        ))
        .child(
            input()
                .value(move || folder.get())
                .on_change(move |v: &str| folder.set(v.to_owned()))
                .p_2()
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    "Index as Text",
                    ActionVariant::Primary,
                    move || {
                        let path = folder.get_untracked();
                        let mut s = IndexerSettings::default();
                        s.output = IndexerOutput::Txt;
                        match directory_indexer::index(&path, &s) {
                            Ok(txt) => output.set(txt.chars().take(1500).collect()),
                            Err(e) => output.set(format!("Indexer error: {e}")),
                        }
                    },
                ))
                .child(action_button(
                    t,
                    "Index as HTML",
                    ActionVariant::Secondary,
                    move || {
                        let path = folder.get_untracked();
                        let mut s = IndexerSettings::default();
                        s.output = IndexerOutput::Html;
                        match directory_indexer::index(&path, &s) {
                            Ok(html) => {
                                output.set(format!("Generated {} bytes of HTML index.", html.len()))
                            }
                            Err(e) => output.set(format!("Indexer error: {e}")),
                        }
                    },
                )),
        )
        .child(
            text(move || output.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// Image Metadata Viewer backed by `sharex_tools::metadata`.
pub(crate) fn metadata_viewer_tool(t: ShareXTheme) -> impl IntoElement {
    let file_path = signal(String::new());
    let output =
        signal("Inspect EXIF / PNG / WebP / JPEG metadata of a file or latest capture.".to_owned());

    card(t)
        .child(section_heading(t, tool_name(m::MainMenuBuilder_Metadata)))
        .child(
            input()
                .value(move || file_path.get())
                .on_change(move |v: &str| file_path.set(v.to_owned()))
                .p_2()
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text()),
        )
        .child(action_button(
            t,
            "Read Metadata",
            ActionVariant::Primary,
            move || {
                let raw = file_path.get_untracked();
                let target = if raw.trim().is_empty() {
                    latest_capture_or_sample().1
                } else {
                    Some(PathBuf::from(raw.trim()))
                };
                let Some(path) = target else {
                    output.set("No file path provided and no captures found yet.".to_owned());
                    return;
                };
                match metadata::read(&path) {
                    Ok(entries) => {
                        let text = metadata::build_text(&entries);
                        if text.is_empty() {
                            output.set(format!("No metadata tags found in {}", path.display()));
                        } else {
                            output.set(text.chars().take(1800).collect());
                        }
                    }
                    Err(e) => output.set(format!("Metadata read error: {e}")),
                }
            },
        ))
        .child(
            text(move || output.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// Inspect Window + Display Diagnostics + Monitor Test + Network Monitor + Video Tools.
pub(crate) fn system_and_video_tools(t: ShareXTheme) -> impl IntoElement {
    let output = signal("Select a diagnostic or media tool below.".to_owned());
    let pattern_preview: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);

    card(t)
        .child(section_heading(t, tool_name(m::MainMenuBuilder_MonitorTest)))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(t, "Inspect Windows", ActionVariant::Secondary, move || {
                    let wins = inspect_window::visible_windows(0);
                    let lines: Vec<String> = wins
                        .iter()
                        .take(15)
                        .map(|w| {
                            format!(
                                "{} ({}) — handle 0x{:x}",
                                w.title, w.process_name, w.handle
                            )
                        })
                        .collect();
                    output.set(if lines.is_empty() {
                        "No visible windows reported by compositor.".to_owned()
                    } else {
                        lines.join("\n")
                    });
                }))
                .child(action_button(t, "Display Diagnostics", ActionVariant::Secondary, move || {
                    match sharex_capture::monitors() {
                        Ok(mons) => {
                            let lines: Vec<String> = mons
                                .iter()
                                .map(|m| {
                                    format!(
                                        "{}: {}x{} @ ({},{}) scale={:.2} primary={}",
                                        m.name,
                                        m.bounds.width,
                                        m.bounds.height,
                                        m.bounds.x,
                                        m.bounds.y,
                                        m.scale_factor,
                                        m.primary
                                    )
                                })
                                .collect();
                            output.set(lines.join("\n"));
                        }
                        Err(e) => output.set(format!("Monitor query failed: {e}")),
                    }
                }))
                .child(action_button(t, "Monitor Test Pattern", ActionVariant::Secondary, move || {
                    let img = monitor_test::render_pattern(Pattern::Checkerboard, 16, 320, 180);
                    let (w, h) = img.dimensions();
                    pattern_preview.set(Some((ImageSrc::rgba(w, h, img.into_raw()), w, h)));
                    output.set("Rendered 16px Checkerboard monitor test pattern.".to_owned());
                }))
                .child(action_button(t, "Network Probe", ActionVariant::Secondary, move || {
                    if crate::store_settings::headless() {
                        output.set("Network probe ready (Cloudflare 1.1.1.1 / Google 8.8.8.8 / Quad9 9.9.9.9)".to_owned());
                        return;
                    }
                    let res = network_monitor::probe(
                        &network_monitor::TARGETS[0],
                        network_monitor::PROBE_TIMEOUT,
                    );
                    output.set(format!("Network probe result: {res:?}"));
                }))
                .child(action_button(t, "Video Converter Args", ActionVariant::Secondary, move || {
                    let s = VideoSettings {
                        input: PathBuf::from("input.mp4"),
                        codec: VideoCodec::X264,
                        use_bitrate: false,
                        quality: 23,
                        bitrate: 3000,
                    };
                    let args = video_converter::build_args(&s, Path::new("output.mp4"));
                    output.set(format!("FFmpeg H.264 pipeline:\nffmpeg {}", args.join(" ")));
                })),
        )
        .child(preview_canvas(t, pattern_preview))
        .child(
            text(move || output.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_tools_core_operations_succeed() {
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 170, 255, 255]));
        let resized = image_resizer::resize(&img, 32, 32, ImageResizeMode::Fit).unwrap();
        assert_eq!(resized.dimensions(), (32, 32));
        let split = image_splitter::split_image(&img, 2, 2).unwrap();
        assert_eq!(split.len(), 4);
        let thumb = image_thumbnailer::create_thumbnail(&img, 32, 32).unwrap();
        assert_eq!(thumb.dimensions(), (32, 32));
        let ico = icon_converter::convert(&img, &[16, 32], IconBitDepth::TrueColor32).unwrap();
        assert!(!ico.is_empty());
        let pat = monitor_test::render_pattern(Pattern::Checkerboard, 8, 64, 64);
        assert_eq!(pat.dimensions(), (64, 64));
    }
}
