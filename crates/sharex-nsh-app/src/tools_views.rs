//! The Tools page on NSH: each ShareX tool with its translated labels, working on real files and the clipboard.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use crate::store::AppStore;
use nsh_base::input;
use nsh_core::file_dialog::FileFilter;
use nsh_core::{
    element::ImageSrc,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_l10n::{main as m, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, section_heading};
use sharex_theme::Rgba8;
use sharex_tools::{
    hash_checker::{self, HashType},
    qr_code,
};
use std::path::PathBuf;

/// Active tool inside the ShareX Tools workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveTool {
    QrCode,
    HashChecker,
    ColorPicker,
    ClipboardViewer,
    Ocr,
    BackgroundRemover,
    ImageEffects,
    ScreenRecorder,
    ImageResizer,
    ImageConverter,
    ImageCombiner,
    ImageSplitter,
    ImageThumbnailer,
    ImageWatermark,
    ImageComparer,
    IconConverter,
    ImageViewer,
    ImageStudio,
    DirectoryIndexer,
    MetadataViewer,
    InspectWindow,
    MonitorTest,
    DisplayDiagnostics,
    NetworkMonitor,
    AnalyzeImage,
    BorderlessWindow,
    AnimatedGifMaker,
    AnimatedGifTrimmer,
    VideoConverter,
    VideoPlayer,
    VideoThumbnailer,
    VideoTrimmer,
    VideoEditor,
    AudioEditor,
    AutoCapture,
    ScrollingCapture,
    Ruler,
    MouseHighlighter,
    ScreenColorPicker,
    RemoteStorageBrowser,
    SystemAndVideo,
}

/// A tool's name from the Tools menu, without the menu's trailing "...".
pub(crate) fn tool_name(key: sharex_l10n::Key) -> String {
    tr(key)
        .trim_end_matches("...")
        .trim_end_matches('\u{2026}')
        .trim()
        .to_owned()
}

/// The tools on this page, named as in the GPUI app's Tools menu.
const TOOLS: &[(ActiveTool, sharex_l10n::Key)] = &[
    (ActiveTool::ColorPicker, m::MainMenuBuilder_ColorPicker),
    (ActiveTool::QrCode, m::MainMenuBuilder_QRCode),
    (ActiveTool::HashChecker, m::MainMenuBuilder_HashChecker),
    (ActiveTool::Ocr, m::MainMenuBuilder_OCR),
    (
        ActiveTool::BackgroundRemover,
        m::MainMenuBuilder_BackgroundRemover,
    ),
    (ActiveTool::ImageEffects, m::MainMenuBuilder_ImageEffects),
    (ActiveTool::ImageResizer, m::MainMenuBuilder_ImageResizer),
    (
        ActiveTool::ImageConverter,
        m::MainMenuBuilder_ImageConverter,
    ),
    (ActiveTool::ImageStudio, m::MainMenuBuilder_ImageCombiner),
    (ActiveTool::MetadataViewer, m::MainMenuBuilder_Metadata),
    (ActiveTool::DirectoryIndexer, m::MainMenuBuilder_IndexFolder),
    (
        ActiveTool::ClipboardViewer,
        m::MainMenuBuilder_ClipboardViewer,
    ),
    (
        ActiveTool::ScreenRecorder,
        m::MainMenuBuilder_ScreenRecording,
    ),
    (ActiveTool::SystemAndVideo, m::MainMenuBuilder_MonitorTest),
];

pub(crate) fn tools_workspace(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let active = store.active_tool;
    let mut picker = view().flex_row().flex_wrap().items_center().gap_2();
    for &(tool, key) in TOOLS {
        picker = picker.child(action_button(
            theme,
            tool_name(key),
            ActionVariant::Secondary,
            move || active.set(tool),
        ));
    }
    scroll().flex_1().child(
        view()
            .flex_1()
            .gap_4()
            .child(picker)
            .child(when(
                move || active.get() == ActiveTool::QrCode,
                move || qr_code_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::HashChecker,
                move || hash_checker_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ColorPicker,
                move || color_picker_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ClipboardViewer,
                move || clipboard_viewer_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::Ocr,
                move || ocr_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::BackgroundRemover,
                move || background_remover_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ImageEffects,
                move || image_effects_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ScreenRecorder,
                move || screen_recorder_tool(theme, store),
            ))
            .child(when(
                move || active.get() == ActiveTool::ImageResizer,
                move || crate::tools_extra::image_resizer_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ImageConverter,
                move || crate::tools_extra::image_converter_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::ImageStudio,
                move || crate::tools_extra::image_batch_studio_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::DirectoryIndexer,
                move || crate::tools_extra::directory_indexer_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::MetadataViewer,
                move || crate::tools_extra::metadata_viewer_tool(theme),
            ))
            .child(when(
                move || active.get() == ActiveTool::SystemAndVideo,
                move || crate::tools_extra::system_and_video_tools(theme),
            )),
    )
}

/// A text field in the ShareX style.
fn field(t: ShareXTheme, value: Signal<String>, placeholder: String) -> impl IntoElement {
    input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(placeholder)
        .h(px(34.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

fn caption(t: ShareXTheme, label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    text(label)
        .text_size(px(12.0))
        .text_color(move || t.text_secondary())
}

fn body(t: ShareXTheme, label: impl IntoReactive<SharedString> + 'static) -> impl IntoElement {
    text(label).text_size(px(13.0)).text_color(move || t.text())
}

/// A choice's label, ticked when it is the selected one.
fn checked(selected: bool, name: &str) -> String {
    if selected {
        format!("\u{2713} {name}")
    } else {
        name.to_owned()
    }
}

/// Image files the tools open, for the open dialog.
fn image_filter() -> FileFilter {
    FileFilter::new(
        tr(m::MainWindow_FilterImages),
        [
            "png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff", "ico",
        ],
    )
}

/// Shows the open dialog for one image, then hands its path to `then` (nothing when cancelled).
fn pick_image(title: String, then: impl FnOnce(PathBuf) + 'static) {
    let picked = pick_paths(OpenDialog::files().filter(image_filter()).title(title));
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            then(path);
        }
    });
}

/// `QRCodeWindow`: encodes the text as you type; Save as PNG and Copy image.
fn qr_code_tool(t: ShareXTheme) -> impl IntoElement {
    let content = signal(String::new());
    let status = signal(String::new());
    let qr = computed(move || {
        let text = content.get();
        if text.trim().is_empty() {
            None
        } else {
            qr_code::generate(&text, 256)
        }
    });
    let src = computed(move || {
        qr.get()
            .map(|img| ImageSrc::rgba(img.width(), img.height(), img.into_raw()))
    });

    card(t)
        .child(section_heading(t, tool_name(m::MainMenuBuilder_QRCode)))
        .child(caption(t, tr(tl::QRCodeWindow_Content)))
        .child(field(
            t,
            content,
            tr(tl::QRCodeWindow_Enter_text_or_a_URL_to_encode).to_owned(),
        ))
        .child(
            canvas(move || {
                let mut p = Painter::new();
                if let Some(ref src) = src.get() {
                    p = p.draw_image_src(
                        src,
                        bounds(point(px(0.0), px(0.0)), size(px(256.0), px(256.0))),
                    );
                }
                p
            })
            .size(px(256.0)),
        )
        .child(when(
            move || src.with(|s| s.is_none()),
            move || caption(t, tr(tl::QRCodeWindow_Enter_content_to_generate_a_QR_code)),
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(tl::QRCodeWindow_Save),
                    ActionVariant::Primary,
                    move || {
                        let Some(img) = qr.get_untracked() else {
                            return;
                        };
                        let picked = pick_save_path(
                            SaveDialog::new()
                                .file_name("QRCode.png")
                                .filter(FileFilter::new(tr(tl::QRCodeWindow_PNG_image), ["png"])),
                        );
                        spawn(async move {
                            if let Ok(Some(path)) = picked.await {
                                status.set(match img.save(&path) {
                                    Ok(()) => path.display().to_string(),
                                    Err(e) => e.to_string(),
                                });
                            }
                        });
                    },
                ))
                .child(action_button(
                    t,
                    tr(tl::QRCodeWindow_Copy_image),
                    ActionVariant::Secondary,
                    move || {
                        let Some(img) = qr.get_untracked() else {
                            return;
                        };
                        let copied = sharex_core::clipboard::copy_image(&img);
                        status.set(match copied {
                            Ok(()) => tr(tl::OCRWindow_Copied_to_clipboard).to_owned(),
                            Err(e) => e.to_string(),
                        });
                    },
                )),
        )
        .child(caption(t, move || status.get()))
}

/// `HashCheckerWindow`: a file's hash in the chosen algorithm, compared with a pasted hash.
fn hash_checker_tool(t: ShareXTheme) -> impl IntoElement {
    let path = signal(String::new());
    let hash_type = signal(HashType::Sha256);
    let target = signal(String::new());
    let result = signal(String::new());
    let status = signal(String::new());

    let run = move || {
        let file = PathBuf::from(path.get_untracked().trim());
        if !file.is_file() {
            status.set(tr(tl::HashCheckerViewModel_Select_existing_file).to_owned());
            return;
        }
        let kind = hash_type.get_untracked();
        status.set(tr(tl::HashCheckerViewModel_Calculating_hash).to_owned());
        let job = blocking(move || hash_checker::hash_file(&file, kind, &mut |_| {}, &|| false));
        spawn(async move {
            match job.await {
                Ok(Ok(Some(hex))) => {
                    result.set(hash_checker::display_hash(&hex));
                    status.set(tr(tl::HashCheckerViewModel_Hash_complete).to_owned());
                }
                Ok(Ok(None)) => {
                    status.set(tr(tl::HashCheckerViewModel_Hash_check_stopped).to_owned())
                }
                Ok(Err(e)) => status
                    .set(tr(tl::HashCheckerViewModel_Hash_failed).replace("{0}", &e.to_string())),
                Err(e) => status
                    .set(tr(tl::HashCheckerViewModel_Hash_failed).replace("{0}", &e.to_string())),
            }
        });
    };

    let mut types = view().flex_row().flex_wrap().gap_2();
    for kind in HashType::ALL {
        types = types.child(action_button(
            t,
            move || checked(hash_type.get() == kind, kind.display_name()),
            ActionVariant::Secondary,
            move || hash_type.set(kind),
        ));
    }

    let comparison = move || {
        let (r, want) = (result.get(), target.get());
        if hash_checker::hashes_match(&r, &want) {
            tr(tl::HashCheckerViewModel_Files_matching_hashes).to_owned()
        } else if hash_checker::hashes_differ(&r, &want) {
            tr(tl::HashCheckerViewModel_Files_different_hashes).to_owned()
        } else {
            String::new()
        }
    };

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_HashChecker),
        ))
        .child(caption(t, tr(tl::HashCheckerWindow_File)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(view().flex_1().child(field(
                    t,
                    path,
                    tr(tl::HashCheckerWindow_Choose_a_file_or_drop_it_here).to_owned(),
                )))
                .child(action_button(
                    t,
                    tr(tl::HashCheckerWindow_Browse),
                    ActionVariant::Secondary,
                    move || {
                        let picked = pick_paths(
                            OpenDialog::files()
                                .title(tr(tl::HashCheckerViewModel_Select_file_dialog)),
                        );
                        spawn(async move {
                            if let Ok(Some(paths)) = picked.await
                                && let Some(p) = paths.into_iter().next()
                            {
                                path.set(p.display().to_string());
                            }
                        });
                    },
                )),
        )
        .child(caption(t, tr(tl::HashCheckerWindow_Hash_type)))
        .child(types)
        .child(caption(t, tr(tl::HashCheckerViewModel_Target_hash)))
        .child(field(
            t,
            target,
            tr(tl::HashCheckerWindow_Paste_a_hash_to_compare).to_owned(),
        ))
        .child(action_button(
            t,
            tr(tl::HashCheckerWindow_Check),
            ActionVariant::Primary,
            run,
        ))
        .child(caption(t, tr(tl::HashCheckerViewModel_Result)))
        .child(body(t, move || {
            let r = result.get();
            if r.is_empty() {
                tr(tl::HashCheckerWindow_Calculated_hash_will_appear_here).to_owned()
            } else {
                r
            }
        }))
        .child(body(t, comparison))
        .child(caption(t, move || status.get()))
}

/// Parses `#RRGGBB`, `RRGGBB` or `#RGB`.
fn parse_hex(s: &str) -> Option<Rgba8> {
    let h = s.trim().trim_start_matches('#');
    let h = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => h.to_owned(),
        _ => return None,
    };
    u32::from_str_radix(&h, 16).ok().map(Rgba8::rgb)
}

/// Hue (degrees), saturation and brightness (percent) of `c`.
fn hsb(c: Rgba8) -> (u32, u32, u32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (
        h.round() as u32 % 360,
        (s * 100.0).round() as u32,
        (max * 100.0).round() as u32,
    )
}

/// `ColorPickerForm`: a color from its hex code (or the screen, where the system offers a sampler), shown as hex,
/// RGB and HSB, with Copy.
fn color_picker_tool(t: ShareXTheme) -> impl IntoElement {
    let hex = signal(format!(
        "#{:02X}{:02X}{:02X}",
        sharex_theme::DEFAULT_ACCENT.r,
        sharex_theme::DEFAULT_ACCENT.g,
        sharex_theme::DEFAULT_ACCENT.b
    ));
    let color = computed(move || {
        hex.with(|h| parse_hex(h))
            .unwrap_or(sharex_theme::DEFAULT_ACCENT)
    });
    let values = move || {
        let c = color.get();
        let (h, s, b) = hsb(c);
        format!(
            "Hex  #{:02X}{:02X}{:02X}\nRGB  {}, {}, {}\nHSB  {h}\u{b0}, {s}%, {b}%",
            c.r, c.g, c.b, c.r, c.g, c.b
        )
    };

    let mut actions = view().flex_row().gap_2().child(action_button(
        t,
        tr(tl::OCRWindow_Copy_all),
        ActionVariant::Secondary,
        move || {
            let _ = set_clipboard_text(values());
        },
    ));
    if can_pick_screen_color() {
        actions = actions.child(action_button(
            t,
            tool_name(m::MainMenuBuilder_ScreenColorPicker),
            ActionVariant::Primary,
            move || {
                let picked = pick_screen_color();
                spawn(async move {
                    if let Some(c) = picked.await {
                        let c = c.to_rgb();
                        hex.set(format!(
                            "#{:02X}{:02X}{:02X}",
                            (c.r * 255.0).round() as u8,
                            (c.g * 255.0).round() as u8,
                            (c.b * 255.0).round() as u8
                        ));
                    }
                });
            },
        ));
    }

    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_ColorPicker),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_4()
                .child(
                    view()
                        .size(px(64.0))
                        .rounded(px(6.0))
                        .bg(move || color.get().to_hsla())
                        .border_1()
                        .border_color(move || t.control_border()),
                )
                .child(
                    view()
                        .w(px(140.0))
                        .child(field(t, hex, "#RRGGBB".to_owned())),
                )
                .child(body(t, values)),
        )
        .child(actions)
}

/// `ClipboardViewerWindow`: what the clipboard holds (text or image), on Refresh.
fn clipboard_viewer_tool(t: ShareXTheme) -> impl IntoElement {
    let details = signal(String::new());
    let content = signal(String::new());
    let refresh = move || {
        let (d, c) = match arboard::Clipboard::new() {
            Ok(mut cb) => match cb.get_text() {
                Ok(txt) => (
                    tr(tl::ClipboardViewerViewModel_Text_details)
                        .replace("{0:N0}", &txt.chars().count().to_string()),
                    txt,
                ),
                Err(_) => match cb.get_image() {
                    Ok(img) => (
                        tr(tl::ClipboardViewerViewModel_Image_details)
                            .replace("{0}", &img.width.to_string())
                            .replace("{1}", &img.height.to_string()),
                        String::new(),
                    ),
                    Err(_) => (
                        tr(tl::ClipboardViewerViewModel_Clipboard_empty).to_owned(),
                        String::new(),
                    ),
                },
            },
            Err(e) => (
                tr(tl::ClipboardViewerViewModel_Unable_read_clipboard)
                    .replace("{0}", &e.to_string()),
                String::new(),
            ),
        };
        details.set(d);
        content.set(c);
    };
    refresh();

    card(t)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(
                    t,
                    tool_name(m::MainMenuBuilder_ClipboardViewer),
                ))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button(
                            t,
                            tr(tl::ClipboardViewerWindow_Refresh),
                            ActionVariant::Primary,
                            refresh,
                        ))
                        .child(action_button(
                            t,
                            tr(tl::ClipboardViewerWindow_Clear),
                            ActionVariant::Secondary,
                            move || {
                                let _ = sharex_core::clipboard::clear();
                                refresh();
                            },
                        )),
                ),
        )
        .child(caption(t, move || details.get()))
        .child(body(t, move || content.get()))
}

/// Runs OCR on `img` off the engine thread and shows the text.
fn run_ocr(img: image::RgbaImage, result: Signal<String>) {
    let job = blocking(move || sharex_ocr::recognize(&img).map(|ocr| ocr.text(false, true, "\n")));
    spawn(async move {
        result.set(match job.await {
            Ok(Ok(txt)) if !txt.trim().is_empty() => txt,
            Ok(Ok(_)) => tr(tl::OCRWindow_No_text_found).to_owned(),
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
        });
    });
}

/// `OCRWindow`: text from an image file or the clipboard's image, with Copy all.
fn ocr_tool(t: ShareXTheme) -> impl IntoElement {
    let result = signal(String::new());
    card(t)
        .child(section_heading(t, tool_name(m::MainMenuBuilder_OCR)))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(tl::OCRWindow_Select_image),
                    ActionVariant::Primary,
                    move || {
                        pick_image(
                            tr(tl::OCRWindow_Select_image_dialog).to_owned(),
                            move |path| match image::open(&path) {
                                Ok(img) => run_ocr(img.to_rgba8(), result),
                                Err(e) => result.set(e.to_string()),
                            },
                        );
                    },
                ))
                .child(action_button(
                    t,
                    tr(tl::ClipboardViewerViewModel_Clipboard_content),
                    ActionVariant::Secondary,
                    move || match arboard::Clipboard::new().and_then(|mut cb| cb.get_image()) {
                        Ok(img) => match image::RgbaImage::from_raw(
                            img.width as u32,
                            img.height as u32,
                            img.bytes.into_owned(),
                        ) {
                            Some(rgba) => run_ocr(rgba, result),
                            None => result.set(
                                tr(tl::ClipboardViewerViewModel_Preview_unavailable).to_owned(),
                            ),
                        },
                        Err(_) => {
                            result.set(tr(tl::ClipboardViewerViewModel_Clipboard_empty).to_owned())
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(tl::OCRWindow_Copy_all),
                    ActionVariant::Secondary,
                    move || {
                        let _ = set_clipboard_text(result.get_untracked());
                    },
                )),
        )
        .child(caption(t, tr(tl::OCRWindow_Result)))
        .child(body(t, move || result.get()))
}

/// `BackgroundRemoverWindow`: pick an image and a model, remove the background, save the PNG.
fn background_remover_tool(t: ShareXTheme) -> impl IntoElement {
    let models_dir = sharex_ocr::OcrEngine::default_models_folder();
    let models = sharex_background_remover::Model::list(&models_dir).unwrap_or_default();
    let model = signal(0usize);
    let status = signal(String::new());

    let mut model_row = view().flex_row().flex_wrap().gap_2();
    for (index, item) in models.iter().enumerate() {
        let name = item.display_name();
        model_row = model_row.child(action_button(
            t,
            move || checked(model.get() == index, &name),
            ActionVariant::Secondary,
            move || model.set(index),
        ));
    }
    let has_models = !models.is_empty();
    let folder = models_dir.clone();

    card(t)
        .child(section_heading(t, tool_name(m::MainMenuBuilder_BackgroundRemover)))
        .child(caption(t, tr(tl::BackgroundRemoverWindow_Models)))
        .child(model_row)
        .child(caption(t, models_dir.display().to_string()))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(t, tr(tl::BackgroundRemoverWindow_Remove_Background), ActionVariant::Primary, move || {
                    if !has_models {
                        status.set(tr(tl::BackgroundRemoverWindow_Models).to_owned());
                        return;
                    }
                    let models = models.clone();
                    pick_image(tr(tl::BackgroundRemoverViewModel_Select_image_dialog).to_owned(), move |path| {
                        let Some(chosen) = models.get(model.get_untracked()).cloned() else { return };
                        let job = blocking(move || -> anyhow::Result<(PathBuf, u128)> {
                            let source = image::open(&path)?.to_rgba8();
                            let removal = sharex_background_remover::Service::new().remove_background(
                                &source,
                                &chosen,
                                sharex_background_remover::Device::Auto,
                            )?;
                            let out = path.with_file_name(format!(
                                "{}-nobg.png",
                                path.file_stem().and_then(|s| s.to_str()).unwrap_or("image")
                            ));
                            removal.image.save(&out)?;
                            Ok((out, removal.inference_ms))
                        });
                        spawn(async move {
                            status.set(match job.await {
                                Ok(Ok((out, ms))) => format!(
                                    "{}\n{}",
                                    tr(tl::BackgroundRemoverViewModel_Background_removed_ms).replace("{0}", &ms.to_string()),
                                    tr(tl::BackgroundRemoverViewModel_Image_saved_file_path).replace("{0}", &out.display().to_string())
                                ),
                                Ok(Err(e)) => e.to_string(),
                                Err(e) => e.to_string(),
                            });
                        });
                    });
                }))
                .child(action_button(t, tr(tl::BackgroundRemoverWindow_Open_models_folder), ActionVariant::Secondary, move || {
                    let _ = std::fs::create_dir_all(&folder);
                    let _ = open_path(folder.clone());
                })),
        )
        .child(caption(t, move || status.get()))
}

/// The image effects ShareX has, and whether this build applies each yet.
fn image_effects_tool(t: ShareXTheme) -> impl IntoElement {
    let effects = [
        "Grayscale",
        "Invert",
        "GaussianBlur",
        "Pixelate",
        "Shadow",
        "Border",
        "RoundedCorners",
        "Sharpen",
    ];
    let mut list = view().gap_1();
    for name in effects {
        let ready = sharex_image_effects::is_ported(name);
        list = list.child(body(
            t,
            format!("{} {name}", if ready { "\u{2713}" } else { "\u{2014}" }),
        ));
    }
    card(t)
        .child(section_heading(
            t,
            tool_name(m::MainMenuBuilder_ImageEffects),
        ))
        .child(list)
}

/// Screen recorder launcher tool view.
fn screen_recorder_tool(t: ShareXTheme, store: AppStore) -> impl IntoElement {
    crate::screen_recording::screen_recorder_launcher_card(t, store)
}
