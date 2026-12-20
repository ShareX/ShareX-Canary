//! Replace Color sampling and mask preview, matching the GPUI adjustment editor.
use crate::dialog::{Control, Values};
use sharex_photo_editor::{adjustment::AdjustmentSettings, color::Color, imaging::adjustments};
use std::rc::Rc;
use tiny_skia::Pixmap;

pub const ROW: &str = "ui.replace";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleMode { Replace, Add, Subtract }

#[derive(Clone, Debug, PartialEq)]
pub struct ReplacePreview {
    pub source: Rc<Pixmap>,
    pub thumbnail: Rc<Pixmap>,
    pub samples: Vec<Color>,
    pub excluded: Vec<Color>,
    pub mode: SampleMode,
    pub show_image: bool,
    pub fuzziness: f32,
}

impl ReplacePreview {
    pub fn new(source: Rc<Pixmap>, initial: Color) -> Self {
        let scale = (240. / source.width().max(source.height()) as f32).min(1.);
        let w = (source.width() as f32 * scale).max(1.) as i32;
        let h = (source.height() as f32 * scale).max(1.) as i32;
        let thumbnail = Rc::new(sharex_photo_editor::transforms::resize_image_pixels(&source, w, h, sharex_photo_editor::resample::ResampleMethod::Bilinear));
        Self { source, thumbnail, samples: vec![initial], excluded: vec![], mode: SampleMode::Replace, show_image: false, fuzziness: 40. }
    }

    pub fn apply_sample(&mut self, color: Color, mode: SampleMode) {
        let remove = |list: &mut Vec<Color>| {
            if let Some(i) = list.iter().position(|c| *c == color) { list.remove(i); }
        };
        match mode {
            SampleMode::Replace => { self.samples.clear(); self.excluded.clear(); self.samples.push(color); }
            SampleMode::Add => { remove(&mut self.excluded); self.samples.push(color); }
            SampleMode::Subtract => {
                remove(&mut self.samples);
                if self.samples.is_empty() { self.samples.push(color); } else { self.excluded.push(color); }
            }
        }
    }

    /// Sample original full-resolution pixels, not the displayed mask or filtered preview.
    pub fn sample(&mut self, x: f32, y: f32, shift: bool, alt: bool) {
        let px = ((x as f64 / self.thumbnail.width() as f64 * self.source.width() as f64) as i32).clamp(0, self.source.width() as i32 - 1);
        let py = ((y as f64 / self.thumbnail.height() as f64 * self.source.height() as f64) as i32).clamp(0, self.source.height() as i32 - 1);
        let i = (py as usize * self.source.width() as usize + px as usize) * 4;
        let c = sharex_photo_editor::imaging::filter_ops::skia_unpremultiply(sharex_photo_editor::color::load(&self.source.data()[i..i + 4]));
        let mode = if shift { SampleMode::Add } else if alt { SampleMode::Subtract } else { self.mode };
        self.apply_sample(Color::rgb(c.r, c.g, c.b), mode);
    }

    pub fn picture(&self) -> Pixmap {
        let mut out = (*self.thumbnail).clone();
        if !self.show_image {
            for pixel in out.data_mut().chunks_exact_mut(4) {
                let (r, g, b, a) = sharex_photo_editor::color::unpack(sharex_photo_editor::color::load(pixel));
                let coverage = if a == 0. { 0. } else { adjustments::replace_coverage(r, g, b, &self.samples, &self.excluded, self.fuzziness.max(1.)) };
                let gray = (coverage * 255.) as u8;
                pixel.copy_from_slice(&[gray, gray, gray, 255]);
            }
        }
        out
    }
}

pub fn get(v: &Values) -> Option<&ReplacePreview> {
    match &v.get(ROW)?.control { Control::ReplacePreview(p) => Some(p), _ => None }
}
pub fn edit(v: &mut Values, f: impl FnOnce(&mut ReplacePreview)) {
    if let Some(Control::ReplacePreview(p)) = v.get_mut(ROW).map(|r| &mut r.control) { f(p); }
}
pub fn read(v: &Values, a: &mut AdjustmentSettings) {
    if let Some(p) = get(v) { a.sample_colors = p.samples.clone(); a.excluded_colors = p.excluded.clone(); }
}

pub fn set_result_swatch(v: &mut Values, color: Color) {
    if let Some(r) = v.get_mut("ui.result") {
        r.control = Control::Swatch(color);
    }
}

/// Flattens the document with `excluded` temporarily hidden so reopening an adjustment layer samples
/// the underlying image instead of its own already-applied output.
pub fn sample_source_without(doc: &mut sharex_photo_editor::PhotoDocument, excluded: sharex_photo_editor::layer::LayerId) -> Pixmap {
    let was_visible = doc.find_layer_mut(excluded).map(|l| {
        let prev = l.visible;
        l.visible = false;
        prev
    });
    let flat = sharex_photo_editor::compositor::flatten(doc);
    if let (Some(prev), Some(l)) = (was_visible, doc.find_layer_mut(excluded)) {
        l.visible = prev;
    }
    flat
}

pub fn attach(v: &mut Values, source: Rc<Pixmap>, a: &AdjustmentSettings) {
    let mut p = ReplacePreview::new(source, a.sample_colors.last().copied().unwrap_or(a.color));
    if !a.sample_colors.is_empty() { p.samples = a.sample_colors.clone(); }
    p.excluded = a.excluded_colors.clone();
    p.fuzziness = a.get("fuzziness", 40.);
    v.set_color("sample", *p.samples.last().unwrap());
    let at = v.rows.iter().position(|r| r.id == "ui.replacement").unwrap();
    v.rows.insert(at, crate::dialog::Row::new("ui.replace", None, Control::ReplacePreview(Box::new(p))));
}

pub fn changed(v: &mut Values, id: &str) {
    let color = v.color("sample");
    let fuzziness = v.num("fuzziness") as f32;
    edit(v, |p| {
        if id == "sample" { p.apply_sample(color, SampleMode::Replace); }
        p.fuzziness = fuzziness;
    });
    if let Some(color) = get(v).and_then(|p| p.samples.last().copied()) { v.set_color("sample", color); }
    let mut a = AdjustmentSettings::new(sharex_photo_editor::adjustment::AdjustmentKind::ReplaceColor);
    crate::adjustments::read(&mut a, v);
    let c = crate::adjustments::replace_result(&a);
    set_result_swatch(v, c);
}
