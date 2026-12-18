use crate::doc_commands::{can_cover, could_not_complete, editable_raster};
use crate::{
    dialog::{FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
};
use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::color::Color;
use sharex_photo_editor::imaging::{image_ops, inpainting, mask_ops};
use sharex_photo_editor::layer::{LayerContent, LayerId, RasterContent};
use sharex_photo_editor::resources::{BrushPreset, BrushTipShape, PatternDefinition};
use sharex_photo_editor::shape::StrokePosition;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{LayerBlendMode, PhotoDocument, blend, compositor, layer_ops};
pub(crate) fn format(template: &str, args: &[&str]) -> String {
    args.iter()
        .enumerate()
        .fold(template.to_string(), |text, (i, a)| text.replace(&format!("{{{i}}}"), a))
}

/// A raster layer's content.
fn raster_of(doc: &mut PhotoDocument, id: LayerId) -> Option<&mut RasterContent> {
    match doc.find_layer_mut(id).map(|l| &mut l.content) {
        Some(LayerContent::Raster(r)) => Some(r),
        _ => None,
    }
}

/// What Fill's Contents choice fills with, once the dialog closed with OK.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FillContents {
    Color(Color),
    /// "Color...": the colour picker first.
    PickColor,
    ContentAware,
    Pattern,
    History,
}

/// `FillDialog`'s Contents choice (Foreground, Background, Color..., Content-Aware, Pattern, History, Black, 50%
/// Gray, White) as what it fills with.
pub(crate) fn fill_contents(choice: usize, foreground: Color, background: Color) -> FillContents {
    match choice {
        1 => FillContents::Color(background),
        2 => FillContents::PickColor,
        3 => FillContents::ContentAware,
        4 => FillContents::Pattern,
        5 => FillContents::History,
        6 => FillContents::Color(Color::BLACK),
        7 => FillContents::Color(Color::rgb(128, 128, 128)),
        8 => FillContents::Color(Color::WHITE),
        _ => FillContents::Color(foreground),
    }
}

/// Stroke's Location choices in the dialog's order (Inside, Center, Outside).
pub(crate) const STROKE_POSITIONS: [StrokePosition; 3] = [StrokePosition::Inside, StrokePosition::Center, StrokePosition::Outside];

/// The layer's pixels drawn onto a transparent document-sized bitmap at its offset (Fade's "after").
fn layer_on_canvas(raster: &RasterContent, width: i32, height: i32) -> Pixmap {
    let mut out = Pixmap::new(width.max(1) as u32, height.max(1) as u32).expect("document bitmap");
    let src = raster.surface.pixmap();
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (ox, oy) = (raster.offset.x, raster.offset.y);
    let (x0, x1) = (ox.max(0), (ox + sw).min(width));
    if x1 <= x0 {
        return out;
    }
    for y in oy.max(0)..(oy + sh).min(height) {
        let from = (((y - oy) * sw + (x0 - ox)) * 4) as usize;
        let to = ((y * width + x0) * 4) as usize;
        let len = ((x1 - x0) * 4) as usize;
        out.data_mut()[to..to + len].copy_from_slice(&src.data()[from..from + len]);
    }
    out
}
#[derive(Clone, Copy)]
struct FillOptions {
    mode: LayerBlendMode,
    opacity: f32,
    preserve: bool,
}
impl PhotoEditor {
    /// `FillWith`: the selection (or the whole layer) filled with a colour, recorded as "Fill". `id` is the command
    /// that runs it, which a failure names.
    pub fn fill_with(&mut self, id: &str, color: Color) {
        let Some(i) = self.active else { return };
        let doc = &mut self.docs[i].doc;
        let layer = match editable_raster(doc, tr(s::EditorCommands_ActionFill)) {
            Ok(layer) if !can_cover(doc, layer) => return self.show_message(could_not_complete(id)),
            Ok(layer) => layer,
            Err(message) => return self.show_message(message),
        };
        let c = sharex_photo_editor::color::from_color(color);
        layer_ops::composite_masked(doc, layer, |_, _| c, None, 1.0, LayerBlendMode::Normal, None);
        doc.commit(tr(s::EditorCommands_Fill));
        doc.invalidate(None);
        self.touch();
    }

    pub fn fill(&mut self) {
        let modes = blend::paint_modes();
        let patterns = self.tools.patterns.clone();
        let choices = [
            s::ColorPanel_ForegroundColor,
            s::ColorPanel_BackgroundColor,
            s::FillDialog_ColorEllipsis,
            s::Enum_HealType_ContentAware,
            s::EditorCommands_Pattern,
            s::EditorCommands_History,
            s::NewDocumentDialog_Black,
            s::FillDialog_HalfGray,
            s::NewDocumentDialog_White,
        ];

        self.show_form(
            F::new(tr(s::EditorCommands_Fill), 400.)
                .combo("what", tr(s::FillDialog_ContentsColon), choices.map(|k| tr(k).into()).to_vec(), 0)
                .color("color", tr(s::EditorCommands_ColorColon), self.foreground, tr(s::FillDialog_FillColor))
                .combo(
                    "pattern",
                    tr(s::FillDialog_PatternColon),
                    patterns.iter().map(|p| p.name.clone()).collect(),
                    0,
                )
                .combo(
                    "mode",
                    tr(s::EditorCommands_ModeColon),
                    modes.iter().map(|m| m.name().into()).collect(),
                    0,
                )
                .slider("opacity", tr(s::FillDialog_OpacityPercentColon), N::whole(0, 100, 100))
                .check("preserve", tr(s::FillDialog_PreserveTransparency), false)
                .on_change(|_, v, _| {
                    v.set_visible("pattern", v.index("what") == 4);
                    v.set_visible("color", v.index("what") == 2)
                })
                .on_ok(move |e, v| {
                    let mut what = fill_contents(v.index("what"), e.foreground, e.background);
                    if what == FillContents::PickColor {
                        what = FillContents::Color(v.color("color"))
                    }
                    e.apply_fill(
                        what,
                        patterns.get(v.index("pattern")).cloned(),
                        FillOptions {
                            opacity: v.num("opacity") as f32 / 100.,
                            mode: modes[v.index("mode")],
                            preserve: v.check("preserve"),
                        },
                    )
                }),
        )
    }
    fn apply_fill(&mut self, what: FillContents, pattern: Option<PatternDefinition>, options: FillOptions) {
        if what == FillContents::ContentAware {
            return self.content_aware_fill();
        }
        let Some(i) = self.active else { return };
        let doc = &mut self.docs[i].doc;
        let layer = match editable_raster(doc, tr(s::EditorCommands_ActionFill)) {
            Ok(layer) if !can_cover(doc, layer) => return self.show_message(could_not_complete("edit.fill")),
            Ok(layer) => layer,
            Err(message) => return self.show_message(message),
        };
        let source: Box<dyn Fn(i32, i32) -> u32> = match what {
            FillContents::Pattern => {
                let Some(pattern) = pattern else { return };
                Box::new(move |x, y| pattern.sample(x, y))
            }
            // No history source: nothing happens.
            FillContents::History => match sharex_photo_editor::tools::history_sampler(doc, Some(layer)) {
                Some(sampler) => sampler,
                None => return,
            },
            FillContents::Color(color) => {
                let c = sharex_photo_editor::color::from_color(color);
                Box::new(move |_, _| c)
            }
            FillContents::PickColor | FillContents::ContentAware => return,
        };
        let saved = doc.find_layer(layer).map(|l| l.lock_transparency).unwrap_or(false);
        if let Some(l) = doc.find_layer_mut(layer) {
            l.lock_transparency = saved || options.preserve;
        }
        layer_ops::composite_masked(doc, layer, source, None, options.opacity, options.mode, None);
        if let Some(l) = doc.find_layer_mut(layer) {
            l.lock_transparency = saved;
        }
        doc.commit(tr(s::EditorCommands_Fill));
        doc.invalidate(None);
        self.touch();
    }
    pub fn content_aware_fill(&mut self) {
        let Some(i) = self.active else { return };

        let doc = &mut self.docs[i].doc;
        let Some(selection) = doc.selection().cloned() else { return };
        let layer = match editable_raster(doc, tr(s::EditorCommands_ActionFill)) {
            Ok(layer) if !can_cover(doc, layer) => return self.show_message(could_not_complete("edit.contentAwareFill")),
            Ok(layer) => layer,
            Err(message) => return self.show_message(message),
        };
        let bounds = doc.bounds();
        let Some(raster) = raster_of(doc, layer) else { return };
        raster.ensure_covers(bounds);
        let (width, height, offset) = (raster.surface.width(), raster.surface.height(), raster.offset);
        let mut hole = mask_ops::reframe(&selection, width, height, -offset.x, -offset.y, 0);
        mask_ops::threshold(hole.make_mut(), 1);
        let mut pixels = raster.surface.pixmap().clone();

        if let Err(err) = inpainting::fill(&mut pixels, &hole, 3, None, None) {
            return self.show_message(err.message().to_string());
        }
        raster.surface = sharex_photo_editor::surface::Surface::from_pixmap(pixels);
        doc.commit(tr(s::EditorCommands_ContentAwareFillEllipsis));
        doc.invalidate(None)
    }
    pub fn stroke(&mut self) {
        let locations = [s::EditorCommands_Inside, s::EditorCommands_Center, s::EditorCommands_Outside];
        self.show_form(
            F::new(tr(s::EditorCommands_Stroke), 420.)
                .slider("w", tr(s::EditorCommands_WidthColon), N::decimal(1., 250., 3., 1., "0"))
                .color("c", tr(s::EditorCommands_ColorColon), self.foreground, tr(s::EditorCommands_StrokeColor))
                .combo("pos", tr(s::EditorCommands_LocationColon), locations.map(|k| tr(k).into()).to_vec(), 1)
                .slider("opacity", tr(s::EditorCommands_OpacityColon), N::decimal(1., 100., 100., 1., "0"))
                .on_ok(move |e, v| {
                    let Some(d) = e.active_doc_mut() else { return };
                    let id = match editable_raster(d, tr(s::EditorCommands_ActionStroke)) {
                        Ok(id) => id,
                        Err(m) => return e.show_message(m),
                    };
                    layer_ops::stroke_selection(
                        d,
                        id,
                        v.num("w") as f32,
                        v.color("c"),
                        STROKE_POSITIONS[v.index("pos").min(2)],
                        v.num("opacity") as f32 / 100.,
                        blend::LayerBlendMode::Normal,
                    );
                    d.commit(tr(s::EditorCommands_Stroke));
                    d.invalidate(None)
                }),
        )
    }
    pub fn fade(&mut self) {
        let Some(i) = self.active else { return };
        let id = self.docs[i].id;
        let doc = &self.docs[i].doc;
        let Some(previous) = doc.history().previous().map(|e| e.state().clone()) else {
            return;
        };
        let Some(current) = doc.active().filter(|l| l.is_raster()) else {
            return;
        };
        let layer = current.id();
        let Some(before) = previous.find_raster_layer(layer).cloned() else {
            return self.show_message(tr(s::EditorCommands_CannotFade).to_string());
        };
        let Some(LayerContent::Raster(now)) = doc.find_layer(layer).map(|l| &l.content) else {
            return;
        };
        let after = layer_on_canvas(now, doc.width(), doc.height());
        let name = doc.history().current().map(|e| e.name.clone()).unwrap_or_default();
        let modes = blend::layer_modes();

        self.show_form(
            F::new(format(tr(s::EditorCommands_FadeName), &[&name]), 420.)
                .slider("opacity", tr(s::EditorCommands_OpacityColon), N::whole(0, 100, 100))
                .combo(
                    "mode",
                    tr(s::EditorCommands_ModeColon),
                    modes.iter().map(|m| m.name().into()).collect(),
                    0,
                )
                .on_ok(move |v, values| {
                    let Some(i) = v.active.filter(|&i| v.docs[i].id == id) else {
                        return;
                    };
                    let doc = &mut v.docs[i].doc;
                    let bounds = doc.bounds();
                    let Some(raster) = raster_of(doc, layer) else { return };
                    // The layer as it was, then the step's result blended back on top.
                    raster.surface = before.surface.clone();
                    raster.offset = before.offset;
                    raster.ensure_covers(bounds);
                    let selection = doc.selection().cloned();
                    doc.set_selection_live(None);
                    let blend_mode = modes[values.index("mode").min(modes.len() - 1)];
                    layer_ops::composite_masked(
                        doc,
                        layer,
                        |x, y| image_ops::get_pixel(&after, x, y),
                        None,
                        values.num("opacity") as f32 / 100.0,
                        blend_mode,
                        None,
                    );
                    doc.set_selection_live(selection);
                    doc.commit(tr(s::EditorCommands_Fade));
                    doc.invalidate(None);
                }),
        )
    }
    pub fn define_brush(&mut self) {
        let Some(i) = self.active else { return };
        let doc = &self.docs[i].doc;
        let flat = compositor::flatten(doc);
        let bounds = doc.selection_bounds();
        let initial = format(
            tr(s::EditorCommands_SampledBrushNumber),
            &[&(self.brush_presets.len() + 1).to_string()],
        );

        self.prompt(
            tr(s::EditorCommands_BrushName).into(),
            tr(s::EditorCommands_NameColon).into(),
            initial,
            false,
            move |v, name| {
                let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                    return;
                };
                let tip = sharex_photo_editor::surface::crop(&flat, bounds);
                v.brush_presets.push(BrushPreset {
                    name,
                    shape: BrushTipShape::Sampled,
                    sampled_tip: Some(std::sync::Arc::new(tip)),
                    size: bounds.width().max(bounds.height()) as f32,
                    hardness: 1.0,
                    spacing: 0.25,
                    ..BrushPreset::default()
                });

                v.panels_refreshed()
            },
        )
    }
    pub fn define_pattern(&mut self) {
        let Some(i) = self.active else { return };
        let id = self.docs[i].id;
        let doc = &self.docs[i].doc;
        if doc.selection().is_none() && (doc.width() > 1024 || doc.height() > 1024) {
            return self.show_message(tr(s::EditorCommands_SelectPatternTileFirst).to_string());
        }
        let initial = format(tr(s::EditorCommands_PatternNumber), &[&(self.tools.patterns.len() + 1).to_string()]);

        self.prompt(
            tr(s::EditorCommands_PatternName).into(),
            tr(s::EditorCommands_NameColon).into(),
            initial,
            false,
            move |v, name| {
                let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
                    return;
                };
                if let Some(i) = v.doc_index(id) {
                    let d = &v.docs[i].doc;
                    let tile = sharex_photo_editor::surface::crop(&compositor::flatten(d), d.selection_bounds());
                    v.add_pattern(PatternDefinition {
                        name,
                        tile: std::sync::Arc::new(tile),
                    })
                }
            },
        )
    }
    pub fn define_shape(&mut self) {
        let Some(doc) = self.active_doc() else { return };
        let path = match doc.active().map(|l| &l.content) {
            Some(sharex_photo_editor::layer::LayerContent::Shape(shape)) => Some(shape.path.clone()),
            _ => crate::panel_commands::active_path(doc).cloned(),
        };
        let Some(path) = path.filter(|p| !p.is_empty()) else { return };
        let initial = format(
            tr(s::EditorCommands_ShapeNumber),
            &[&(sharex_photo_editor::tools::custom_shape_count() + 1).to_string()],
        );

        self.prompt(
            tr(s::EditorCommands_ShapeName).into(),
            tr(s::EditorCommands_NameColon).into(),
            initial,
            false,
            move |_, name| {
                if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
                    sharex_photo_editor::tools::define_custom_shape(n, &path);
                }
            },
        )
    }
}
