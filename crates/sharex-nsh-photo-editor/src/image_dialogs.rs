use crate::{
    dialog::{Control, FileKind, FormDialog as F, NumberSpec as N},
    doc_commands::{alloc_failed, fits_bitmap},
    editor::PhotoEditor,
};
use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::{
    PhotoDocument, ResampleMethod,
    color::Color,
    compositor,
    geometry::Matrix,
    image_io,
    kinds::SmartObjectContent,
    layer::{Layer, LayerContent, LayerKind},
    transforms::{self, CanvasAnchor},
};
use std::path::PathBuf;
/// `string.Format` with positional arguments.
fn format(template: &str, args: &[&str]) -> String {
    args.iter()
        .enumerate()
        .fold(template.to_string(), |text, (i, a)| text.replace(&format!("{{{i}}}"), a))
}

/// `NewDocumentDialog`'s presets with a size (the clipboard's only when it holds an image): the name and the size.
pub fn new_document_presets(clipboard: (i32, i32)) -> Vec<(String, (i32, i32))> {
    let presets = [
        (tr(s::EditorCommands_Clipboard).to_string(), clipboard),
        (tr(s::NewDocumentDialog_PresetDefault).to_string(), (1920, 1080)),
        ("HD 1280 × 720".to_string(), (1280, 720)),
        ("4K UHD 3840 × 2160".to_string(), (3840, 2160)),
        (tr(s::NewDocumentDialog_PresetSquare).to_string(), (1080, 1080)),
        (tr(s::NewDocumentDialog_PresetWeb).to_string(), (1366, 768)),
        (tr(s::NewDocumentDialog_PresetLetter).to_string(), (2550, 3300)),
        (tr(s::NewDocumentDialog_PresetA4).to_string(), (2480, 3508)),
        (tr(s::NewDocumentDialog_PresetIcon).to_string(), (512, 512)),
    ];
    presets.into_iter().filter(|(_, (w, _))| *w > 0).collect()
}

/// A preset's resolution: print sizes (2480 wide or more) 300, the rest 72.
pub fn preset_resolution(width: i32) -> f64 {
    if width >= 2480 { 300.0 } else { 72.0 }
}

/// The New Document background choice's fill: White, Black, the background colour (opaque) or Transparent.
pub fn new_document_fill(choice: usize, background: Color) -> Color {
    match choice {
        1 => Color::BLACK,
        2 => Color { a: 255, ..background },
        3 => Color::TRANSPARENT,
        _ => Color::WHITE,
    }
}
pub fn canvas_result(w: f64, h: f64, relative: bool, width: i32, height: i32) -> (i32, i32) {
    let (mut nw, mut nh) = (w as i32, h as i32);
    if relative {
        nw += width;
        nh += height;
    }
    (nw.max(1), nh.max(1))
}

/// The Canvas Size extension colour choice: the background, the foreground, White, Black, Gray or Transparent.
pub fn extension_color(choice: usize, background: Color, foreground: Color) -> Color {
    match choice {
        1 => foreground,
        2 => Color::WHITE,
        3 => Color::BLACK,
        4 => Color::rgb(128, 128, 128),
        5 => Color::TRANSPARENT,
        _ => background,
    }
}

const ANCHORS: [CanvasAnchor; 9] = [
    CanvasAnchor::TopLeft,
    CanvasAnchor::Top,
    CanvasAnchor::TopRight,
    CanvasAnchor::Left,
    CanvasAnchor::Center,
    CanvasAnchor::Right,
    CanvasAnchor::BottomLeft,
    CanvasAnchor::Bottom,
    CanvasAnchor::BottomRight,
];

pub fn strip_invalid_file_name_chars(name: &str) -> String {
    let windows = std::path::MAIN_SEPARATOR == '\\';
    name.chars()
        .filter(|&c| {
            if windows {
                (c as u32) >= 32 && !matches!(c, '"' | '<' | '>' | '|' | ':' | '*' | '?' | '\\' | '/')
            } else {
                c != '\0' && c != '/'
            }
        })
        .collect()
}

/// A slice's file name without its extension: its name cleaned, or `slice_01` and on when it has none.
pub fn slice_file_name(name: &str, index: usize) -> String {
    if name.trim().is_empty() {
        format!("slice_{index:02}")
    } else {
        strip_invalid_file_name_chars(name)
    }
}

/// The clipboard image's size, or (0, 0) without one (`TryGetClipboardImage`).
fn clipboard_image_size() -> (i32, i32) {
    arboard::Clipboard::new()
        .ok()
        .and_then(|mut c| c.get_image().ok())
        .map_or((0, 0), |i| (i.width as i32, i.height as i32))
}

/// `Math.Max(1, Math.Round(value * to / from))`: a side kept in proportion.
pub(crate) fn proportional(value: f64, to: i32, from: i32) -> f64 {
    (value * to as f64 / from.max(1) as f64).round_ties_even().max(1.0)
}

/// `Math.Round(value * 100 / width, 2)`.
pub(crate) fn percent_of(value: f64, width: i32) -> f64 {
    (value * 10000.0 / width.max(1) as f64).round_ties_even() / 100.0
}

/// Which way one side goes: -1 when it shrinks (a negative change when relative, else smaller than now), else 1.
pub(crate) fn growth(relative: bool, value: f64, size: i32) -> i32 {
    if if relative { value < 0.0 } else { value < size as f64 } { -1 } else { 1 }
}

/// `UpdateAnchors`: the arrow (degrees from pointing right) each of the nine anchor cells shows around `anchor`,
/// pointing away from it where the canvas grows and towards it where it shrinks; the anchor itself and the cells two
/// away show none.
pub(crate) fn anchor_arrows(anchor: usize, grow_x: i32, grow_y: i32) -> [Option<f64>; 9] {
    let (ax, ay) = ((anchor % 3) as i32, (anchor / 3) as i32);
    std::array::from_fn(|i| {
        let (dx, dy) = (i as i32 % 3 - ax, i as i32 / 3 - ay);
        if (dx == 0 && dy == 0) || dx.abs() > 1 || dy.abs() > 1 {
            None
        } else {
            Some(((dy * grow_y) as f64).atan2((dx * grow_x) as f64) * 180.0 / std::f64::consts::PI)
        }
    })
}

/// The Export As formats: name and extension.
pub(crate) const EXPORT_FORMATS: [(&str, &str); 6] =
    [("PNG", ".png"), ("JPEG", ".jpg"), ("WebP", ".webp"), ("GIF", ".gif"), ("BMP", ".bmp"), ("TIFF", ".tif")];

/// Which optional Export As rows show: Lossless, JPEG's quality, WebP's quality (`UpdateOptions`).
pub(crate) fn export_rows(format: usize, lossless: bool) -> (bool, bool, bool) {
    let ext = EXPORT_FORMATS[format.min(EXPORT_FORMATS.len() - 1)].1;
    (ext == ".webp", ext == ".jpg", ext == ".webp" && !lossless)
}

fn current_size(f: F, w: i32, h: i32) -> F {
    f.note("current", format(tr(s::CanvasSizeDialog_CurrentSize), &[&w.to_string(), &h.to_string()]))
}

fn size(f: F, w: i32, h: i32) -> F {
    f.number("w", tr(s::EditorCommands_WidthPxColon), N::whole(1, 30000, w)).number(
        "h",
        tr(s::ExportDialog_HeightPxColon),
        N::whole(1, 30000, h),
    )
}
impl PhotoEditor {
    pub fn new_document(&mut self) {
        let presets = new_document_presets(clipboard_image_size());
        let (w, h) = presets[0].1;
        let f = F::new(tr(s::NewDocumentDialog_Title), 400.)
            .text("name", tr(s::EditorCommands_NameColon), tr(s::NewDocumentDialog_Untitled))
            .combo(
                "preset",
                tr(s::HdrToningEditor_PresetColon),
                presets.iter().map(|p| p.0.clone()).collect(),
                0,
            );
        self.show_form(
            size(f, w, h)
                .number("dpi", tr(s::NewDocumentDialog_ResolutionColon), N::whole(1, 10000, 72))
                .combo(
                    "fill",
                    tr(s::PropertiesPanel_BackgroundColon),
                    [
                        s::NewDocumentDialog_White,
                        s::NewDocumentDialog_Black,
                        s::ColorPanel_BackgroundColor,
                        s::NewDocumentDialog_Transparent,
                    ]
                    .map(|k| tr(k).to_string())
                    .to_vec(),
                    0,
                )
                .on_change(move |_, v, k| {
                    if k == "preset" {
                        let (w, h) = presets[v.index(k)].1;
                        v.set_num("w", w as f64);
                        v.set_num("h", h as f64);
                        v.set_num("dpi", preset_resolution(w))
                    }
                })
                .ok_text(tr(s::NewDocumentDialog_Create))
                .on_ok(|e, v| {
                    let (w, h) = (v.int("w"), v.int("h"));
                    if !fits_bitmap(w, h) {
                        return e.show_message(format(tr(s::EditorCommands_CouldNotCreateDocument), &[alloc_failed()]));
                    }
                    let mut d = PhotoDocument::with_options(
                        w,
                        h,
                        v.num("dpi") as f32,
                        true,
                        Some(new_document_fill(v.index("fill"), e.background)),
                    );
                    d.title = v.text("name");
                    if d.title.trim().is_empty() {
                        d.title = tr(s::NewDocumentDialog_Untitled).into()
                    }
                    e.open_document(d, Some(tr(s::EditorCommands_New)))
                }),
        )
    }
    pub fn image_size(&mut self) {
        let Some(d) = self.active_doc() else { return };
        let (w, h) = (d.width(), d.height());
        let methods = ResampleMethod::ALL;
        let form = current_size(F::new(tr(s::EditorCommands_ImageSize), 420.), w, h)
            .number("w", tr(s::EditorCommands_WidthPxColon), N::decimal(1., 30000., w as f64, 1., "0"))
            .number("h", tr(s::ExportDialog_HeightPxColon), N::decimal(1., 30000., h as f64, 1., "0"))
            .number("p", tr(s::ImageSizeDialog_PercentColon), N::decimal(1., 10000., 100., 1., "0.##"))
            .check("lock", tr(s::ImageSizeDialog_ConstrainProportions), true)
            .number("dpi", tr(s::NewDocumentDialog_ResolutionColon), N::decimal(1., 10000., d.resolution as f64, 1., "0"))
            .combo("method", tr(s::ImageSizeDialog_ResampleColon), methods.iter().map(|m| m.name().into()).collect(), 2);
        self.show_form(
            form.on_change(move |_, v, k| {
                // The boxes set each other (`Sync`): a change they make to each other sets off nothing more.
                let lock = v.check("lock");
                match k {
                    "w" => {
                        if lock {
                            v.set_num("h", proportional(v.num("w"), h, w))
                        }
                        v.set_num("p", percent_of(v.num("w"), w))
                    }
                    "h" if lock => v.set_num("w", proportional(v.num("h"), w, h)),
                    "p" => {
                        v.set_num("w", proportional(v.num("p"), w, 100));
                        v.set_num("h", proportional(v.num("p"), h, 100))
                    }
                    _ => {}
                }
            })
            .on_ok(move |e, v| {
                let (nw, nh, dpi, m) = (v.int("w"), v.int("h"), v.num("dpi") as f32, methods[v.index("method").min(methods.len() - 1)]);
                if (nw, nh) == (w, h) {
                    if let Some(d) = e.active_doc_mut() {
                        d.resolution = dpi;
                        d.commit(tr(s::EditorCommands_ImageSize));
                        d.invalidate(None);
                    }
                    return;
                }
                let action = tr(s::EditorCommands_ActionResizeImage);
                if !fits_bitmap(nw, nh) {
                    return e.show_message(crate::doc_commands::could_not(action));
                }
                e.edit_document(action, tr(s::EditorCommands_ImageSize), move |d| {
                    transforms::resize_image(d, nw, nh, m, Some(dpi));
                    Ok(true)
                })
            }),
        )
    }
    pub fn canvas_size(&mut self) {
        let Some(d) = self.active_doc() else { return };
        let (w, h) = (d.width(), d.height());
        let extensions = [
            s::LayerNames_Background,
            s::CanvasSizeDialog_Foreground,
            s::NewDocumentDialog_White,
            s::NewDocumentDialog_Black,
            s::CanvasSizeDialog_Gray,
            s::NewDocumentDialog_Transparent,
        ];
        let form = current_size(F::new(tr(s::EditorCommands_CanvasSize), 440.), w, h)
            .number("w", tr(s::EditorCommands_WidthPxColon), N::decimal(1., 30000., w as f64, 1., "0"))
            .number("h", tr(s::ExportDialog_HeightPxColon), N::decimal(1., 30000., h as f64, 1., "0"))
            .check("rel", tr(s::CanvasSizeDialog_Relative), false)
            .row(
                "anchor",
                tr(s::CanvasSizeDialog_AnchorColon),
                Control::Anchor { selected: 4, arrows: anchor_arrows(4, 1, 1) },
            )
            .combo("ext", tr(s::CanvasSizeDialog_ExtensionColorColon), extensions.iter().map(|k| tr(*k).into()).collect(), 0);
        self.show_form(
            form.on_change(move |_, v, k| {
                if k == "rel" {
                    // Relative: the boxes take changes from -30000, starting at 0; else sizes from 1, starting at the
                    // current one.
                    let rel = v.check("rel");
                    let min = if rel { -30000.0 } else { 1.0 };
                    v.set_range("w", min, 30000.0);
                    v.set_range("h", min, 30000.0);
                    v.set_num("w", if rel { 0.0 } else { w as f64 });
                    v.set_num("h", if rel { 0.0 } else { h as f64 });
                }
                let rel = v.check("rel");
                let (gx, gy) = (growth(rel, v.num("w"), w), growth(rel, v.num("h"), h));
                let anchor = v.index("anchor");
                if let Some(Control::Anchor { arrows, .. }) = v.get_mut("anchor").map(|r| &mut r.control) {
                    *arrows = anchor_arrows(anchor, gx, gy)
                }
            })
            .on_ok(move |e, v| {
                let (nw, nh) = canvas_result(v.num("w"), v.num("h"), v.check("rel"), w, h);
                let action = tr(s::EditorCommands_ActionChangeCanvasSize);
                if !fits_bitmap(nw, nh) {
                    return e.show_message(crate::doc_commands::could_not(action));
                }
                let a = ANCHORS[v.index("anchor").min(8)];
                let c = extension_color(v.index("ext"), e.background, e.foreground);
                e.edit_document(action, tr(s::EditorCommands_CanvasSize), move |d| {
                    transforms::canvas_size(d, nw, nh, a, c);
                    Ok(true)
                })
            }),
        )
    }
    pub fn rotate_arbitrary(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_RotateCanvas), 360.)
                .number("a", tr(s::EditorCommands_AngleDegreesColon), N::decimal(-359.99, 359.99, 0., 0.1, "0.00"))
                .combo(
                    "dir",
                    tr(s::EditorCommands_DirectionColon),
                    vec![tr(s::EditorCommands_Clockwise).into(), tr(s::EditorCommands_CounterClockwise).into()],
                    0,
                )
                .on_ok(|e, v| {
                    let angle = v.num("a");
                    if angle != 0.0 {
                        e.rotate_canvas(if v.index("dir") == 0 { angle } else { -angle } as f32)
                    }
                }),
        )
    }
    pub fn trim(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_Trim), 380.)
                .combo(
                    "mode",
                    tr(s::EditorCommands_BasedOnColon),
                    [
                        s::EditorCommands_TransparentPixels,
                        s::EditorCommands_TopLeftPixelColor,
                        s::EditorCommands_BottomRightPixelColor,
                    ]
                    .map(|k| tr(k).into())
                    .to_vec(),
                    0,
                )
                .on_ok(|e, v| {
                    let m = v.index("mode");
                    let bg = e.background;
                    e.edit_document(tr(s::EditorCommands_ActionTrimImage), tr(s::EditorCommands_Trim), move |d| {
                        let flat = compositor::flatten(d);
                        let r = transforms::trim_bounds(&flat, m == 0, m == 1);
                        if r.width() <= 0 || r.height() <= 0 || r == d.bounds() {
                            return Ok(false);
                        }
                        transforms::crop(d, r, true, bg);
                        Ok(true)
                    })
                }),
        )
    }
    pub fn export_as(&mut self) {
        let Some(d) = self.active_doc() else { return };
        let (width, height) = (d.width(), d.height());
        let st = &self.settings;
        let selected = EXPORT_FORMATS.iter().position(|f| f.1 == st.export_format).unwrap_or(0);
        let form = F::new(tr(s::EditorCommands_ExportAs), 420.)
            .combo("format", tr(s::ExportDialog_FormatColon), EXPORT_FORMATS.iter().map(|f| f.0.to_string()).collect(), selected)
            .check("lossless", tr(s::ExportDialog_Lossless), st.export_web_p_lossless)
            .slider("jq", tr(s::EditorCommands_QualityColon), N::whole(1, 100, st.export_jpeg_quality.clamp(1, 100)))
            .slider("wq", tr(s::EditorCommands_QualityColon), N::whole(1, 100, st.export_web_p_quality.clamp(1, 100)))
            .number("w", tr(s::EditorCommands_WidthPxColon), N::decimal(1., 30000., width as f64, 1., "0"))
            .number("h", tr(s::ExportDialog_HeightPxColon), N::decimal(1., 30000., height as f64, 1., "0"))
            .ok_text(tr(s::ExportDialog_ExportEllipsis));
        self.show_form(
            form.on_change(move |_, v, k| {
                match k {
                    "w" => v.set_num("h", proportional(v.num("w"), height, width)),
                    "h" => v.set_num("w", proportional(v.num("h"), width, height)),
                    _ => {}
                }
                let (lossless, jpeg, webp) = export_rows(v.index("format"), v.check("lossless"));
                v.set_visible("lossless", lossless);
                v.set_visible("jq", jpeg);
                v.set_visible("wq", webp);
            })
            .on_ok(move |e, v| {
                let (w, h) = (v.int("w"), v.int("h"));
                let fmt = v.index("format").min(EXPORT_FORMATS.len() - 1);
                let ext = EXPORT_FORMATS[fmt].1;
                let (jq, wq, lossless) = (v.int("jq").clamp(1, 100), v.int("wq").clamp(1, 100), v.check("lossless"));
                if !fits_bitmap(w, h) {
                    return e.show_message(alloc_failed());
                }
                e.settings.export_format = ext.to_string();
                e.settings.export_jpeg_quality = jq;
                e.settings.export_web_p_quality = wq;
                e.settings.export_web_p_lossless = lossless;
                let Some(id) = e.active_doc_id() else { return };
                let stem = e.active_doc().map(|d| sharex_core::files::file_stem(&d.title)).unwrap_or_default();
                e.request_files(
                    FileKind::SaveFile,
                    tr(s::EditorCommands_ExportAs),
                    format!("{stem}{ext}"),
                    crate::file_flow::save_types(false)
                        .into_iter()
                        .filter(|(_, ext)| !ext.iter().any(|s| s == "sxpe"))
                        .collect(),
                    e.services.default_folder.clone(),
                    Box::new(move |e, paths| {
                        if let (Some(i), Some(path)) = (e.doc_index(id), paths.first()) {
                            let doc = &e.docs[i].doc;
                            let flat = compositor::flatten(doc);
                            let out = if (w, h) != (doc.width(), doc.height()) {
                                transforms::resize_image_pixels(&flat, w, h, ResampleMethod::Bicubic)
                            } else {
                                flat
                            };
                            let (quality, lossless) = if ext == ".webp" { (wq, lossless) } else { (jq, false) };
                            match image_io::save_bitmap(&out, path, quality as u8, lossless) {
                                Ok(()) => e.set_status(Some(format(tr(s::EditorCommands_ExportedPath), &[&path.to_string_lossy()]))),
                                Err(err) => e.show_message(format(tr(s::EditorCommands_CouldNotExport), &[&err.to_string()])),
                            }
                        }
                    }),
                )
            }),
        );
        self.form_edit("format", |_| {});
    }
    fn pick_folder(&mut self, title: sharex_l10n::Key, f: impl FnOnce(&mut Self, PathBuf) + 'static) {
        self.request_files(
            FileKind::OpenFolder,
            tr(title),
            String::new(),
            vec![],
            self.services.default_folder.clone(),
            Box::new(move |e, paths| {
                if let Some(p) = paths.into_iter().next() {
                    f(e, p)
                }
            }),
        )
    }
    fn pick_place(&mut self, title: sharex_l10n::Key) {
        self.request_files(
            FileKind::OpenFile,
            tr(title),
            String::new(),
            crate::file_flow::open_file_types(),
            self.services.default_folder.clone(),
            Box::new(|e, paths| {
                if let Some(p) = paths.first() {
                    e.place_file(p)
                }
            }),
        )
    }
    /// `PlaceFile`: the image into the active frame layer, or as a smart object scaled down to fit the canvas and
    /// centred on it; a file that isn't an image says so.
    pub fn place_file(&mut self, path: &std::path::Path) {
        if self.active.is_none() {
            return;
        }
        match image_io::decode_image(path) {
            Some(pm) => self.place_pixmap(pm, sharex_core::files::file_stem(path)),
            None => self.show_message(format(
                tr(s::EditorCommands_CouldNotPlaceUnsupported),
                &[&sharex_core::files::file_name(path)],
            )),
        }
    }
    pub fn place(&mut self) {
        self.pick_place(s::EditorCommands_PlaceEmbedded)
    }
    pub fn place_into_frame(&mut self) {
        if !self
            .active_doc()
            .and_then(|d| d.active())
            .is_some_and(|l| l.kind() == LayerKind::Frame)
        {
            return self.show_message(tr(s::EditorCommands_SelectFrameLayerFirst));
        }
        self.pick_place(s::EditorCommands_PlaceImageIntoFrame)
    }
    pub fn export_slices(&mut self) {
        let Some(id) = self.active_doc_id() else { return };
        self.pick_folder(s::EditorCommands_SaveSlices, move |v, folder| {
            let Some(i) = v.doc_index(id) else { return };
            let doc = &v.docs[i].doc;
            let flat = compositor::flatten(doc);
            let mut index = 1;
            let mut result = Ok(());
            for slice in &doc.slices {
                let bounds = sharex_photo_editor::geometry::RectI::intersection(slice.bounds, doc.bounds());
                if bounds.width() <= 0 || bounds.height() <= 0 {
                    continue;
                }
                let part = sharex_photo_editor::surface::crop(&flat, bounds);
                let path = folder.join(format!("{}.png", slice_file_name(&slice.name, index)));
                if let Err(e) = image_io::save_bitmap(&part, &path, 90, false) {
                    result = Err(e.to_string());
                    break;
                }
                index += 1;
            }
            match result {
                Ok(()) => v.set_status(Some(format(
                    tr(s::EditorCommands_SavedSlicesTo),
                    &[&(index - 1).to_string(), &folder.to_string_lossy()],
                ))),
                Err(e) => v.show_message(format(tr(s::EditorCommands_CouldNotSaveSlices), &[&e])),
            }
        });
    }

    /// `ExportLayersAsync`: every layer that has pixels of its own (not groups or adjustments) rendered alone as a
    /// PNG in a picked folder, numbered from `000_`.
    pub fn export_layers(&mut self) {
        let Some(id) = self.active_doc_id() else { return };
        self.pick_folder(s::EditorCommands_LayersToFiles, move |v, folder| {
            let Some(i) = v.doc_index(id) else { return };
            let doc = &v.docs[i].doc;
            let mut index = 0;
            let mut result = Ok(());
            for layer in doc
                .all_layers()
                .into_iter()
                .filter(|l| !matches!(l.kind(), LayerKind::Group | LayerKind::Adjustment))
            {
                let image = compositor::render_layer(doc, layer, true);
                let path = folder.join(format!("{index:03}_{}.png", strip_invalid_file_name_chars(&layer.name)));
                index += 1;
                if let Err(e) = image_io::save_bitmap(&image, &path, 90, false) {
                    result = Err(e.to_string());
                    break;
                }
            }
            match result {
                Ok(()) => v.set_status(Some(format(
                    tr(s::EditorCommands_ExportedLayersTo),
                    &[&index.to_string(), &folder.to_string_lossy()],
                ))),
                Err(e) => v.show_message(format(tr(s::EditorCommands_CouldNotExportLayers), &[&e])),
            }
        });
    }

    pub fn place_pixmap(&mut self, pixmap: sharex_photo_editor::tiny_skia::Pixmap, name: String) {
        let Some(i) = self.active else { return };
        let doc = &mut self.docs[i].doc;
        let surface = sharex_photo_editor::surface::Surface::from_pixmap(pixmap);
        if let Some(Layer {
            content: LayerContent::Frame(frame),
            ..
        }) = doc.active_mut()
        {
            frame.place_content(surface);
            doc.commit(tr(s::EditorCommands_PlaceIntoFrame));
        } else {
            let (bw, bh) = (surface.width() as f32, surface.height() as f32);
            let (dw, dh) = (doc.width() as f32, doc.height() as f32);
            let scale = 1f32.min((dw / bw).min(dh / bh));
            let mut content = SmartObjectContent::new(surface);
            content.transform =
                Matrix::scale(scale, scale).post_concat(&Matrix::translation((dw - bw * scale) / 2.0, (dh - bh * scale) / 2.0));
            doc.add_layer(Layer::smart_object(name, content), None);
            doc.commit(tr(s::EditorCommands_PlaceEmbedded));
        }
        doc.invalidate(None);
        self.touch();
    }

    /// `RotateCanvasOrLayer` (the Ruler's Straighten): the canvas, or the active layer about its bounds' centre
    /// through Free Transform, recorded as "Straighten Layer".
    pub fn rotate_canvas_or_layer(&mut self, degrees: f32, canvas: bool) {
        if canvas {
            return self.rotate_canvas(degrees);
        }
        let history = tr(s::EditorCommands_StraightenLayer);
        self.with_tools(|m, h| m.apply_transform(h, &|b| Matrix::rotation_degrees_about(degrees, b.mid_x(), b.mid_y()), history));
    }
}
