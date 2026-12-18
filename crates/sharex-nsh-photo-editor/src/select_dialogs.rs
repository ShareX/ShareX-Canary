use sharex_l10n::{Key, photo_editor as s, tr};
use sharex_photo_editor::color::Color;
use sharex_photo_editor::geometry::{Matrix, RectI};
use sharex_photo_editor::imaging::{flood_fill, mask_ops};
use sharex_photo_editor::items::Guide;
use sharex_photo_editor::surface::Mask;
use sharex_photo_editor::{compositor, transforms};
/// Select and Mask's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Refine {
    pub smooth: f32,
    pub feather: f32,
    pub contrast: f32,
    /// Shift Edge's value over 5.
    pub shift: f32,
}

/// `SelectAndMask`'s `Update`: the original selection shifted, smoothed, feathered and given contrast, in that order.
pub(crate) fn refine(original: &Mask, r: Refine) -> Mask {
    let mut result = original.clone();
    if r.shift != 0.0 {
        result = mask_ops::morph(&result, r.shift);
    }
    if r.smooth > 0.0 {
        result = mask_ops::smooth(&result, r.smooth);
    }
    if r.feather > 0.0 {
        mask_ops::blur(result.make_mut(), r.feather);
    }
    if r.contrast > 0.0 {
        apply_contrast(&mut result, r.contrast / 100.0);
    }
    result
}

/// `ApplyContrast`: each coverage pushed away from 50% by `1 + amount * 8`, cut off at 0 and 255.
fn apply_contrast(mask: &mut Mask, amount: f32) {
    let k = 1.0 + amount * 8.0;
    for p in mask.make_mut().data_mut() {
        let v = (*p as f32 / 255.0 - 0.5) * k + 0.5;
        *p = (v.clamp(0.0, 1.0) * 255.0) as u8;
    }
}

/// A Modify command: its name, its amount's label and default, and what it does to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Modify {
    Border,
    Smooth,
    Expand,
    Contract,
    Feather,
}

impl Modify {
    pub fn from_id(id: &str) -> Option<Modify> {
        Some(match id {
            "select.modify.border" => Modify::Border,
            "select.modify.smooth" => Modify::Smooth,
            "select.modify.expand" => Modify::Expand,
            "select.modify.contract" => Modify::Contract,
            "select.modify.feather" => Modify::Feather,
            _ => return None,
        })
    }

    /// The history name, the amount's label and its starting value.
    fn spec(self) -> (Key, Key, f64) {
        match self {
            Modify::Border => (s::EditorCommands_Border, s::EditorCommands_WidthPxColon, 10.0),
            Modify::Smooth => (s::EditorCommands_Smooth, s::EditorCommands_SampleRadiusPxColon, 2.0),
            Modify::Expand => (s::EditorCommands_Expand, s::EditorCommands_ExpandByPxColon, 5.0),
            Modify::Contract => (s::EditorCommands_Contract, s::EditorCommands_ContractByPxColon, 5.0),
            Modify::Feather => (s::EditorCommands_Feather, s::EditorCommands_FeatherRadiusPxColon, 5.0),
        }
    }

    pub fn apply(self, mask: &Mask, value: f32) -> Mask {
        match self {
            Modify::Border => mask_ops::border(mask, value),
            Modify::Smooth => mask_ops::smooth(mask, value),
            Modify::Expand => mask_ops::morph(mask, value),
            Modify::Contract => mask_ops::morph(mask, -value),
            Modify::Feather => {
                let mut c = mask.deep_clone();
                mask_ops::blur(c.make_mut(), value);
                c
            }
        }
    }
}

/// `SKRectI.MidX` and `MidY`: the left or top plus half the size, in whole pixels.
fn mid(b: RectI) -> (f32, f32) {
    ((b.left + b.width() / 2) as f32, (b.top + b.height() / 2) as f32)
}

/// Transform Selection's matrix: scaled and turned about the selection's middle, then moved.
pub fn selection_matrix(bounds: RectI, scale_x: f64, scale_y: f64, angle: f64, dx: f64, dy: f64) -> Matrix {
    let (px, py) = mid(bounds);
    let (sx, sy) = ((scale_x as f32) / 100.0, (scale_y as f32) / 100.0);
    // `SKMatrix.CreateScale(sx, sy, px, py)`.
    let scale = Matrix::new([sx, 0.0, px - sx * px, 0.0, sy, py - sy * py, 0.0, 0.0, 1.0]);
    scale
        .post_concat(&Matrix::rotation_degrees_about(angle as f32, px, py))
        .post_concat(&Matrix::translation(dx as f32, dy as f32))
}

/// Color Range's choice as the colours it matches and the fuzziness it uses (the tonal ranges take 60% of it).
pub fn color_range_samples(choice: usize, foreground: Color, fuzziness: f32) -> (Vec<Color>, f32) {
    let colors = match choice {
        1 => vec![Color::rgb(235, 235, 235)],
        2 => vec![Color::rgb(128, 128, 128)],
        3 => vec![Color::rgb(20, 20, 20)],
        4 => vec![Color::rgb(255, 0, 0), Color::rgb(200, 30, 30)],
        5 => vec![Color::rgb(0, 255, 0), Color::rgb(30, 160, 30)],
        6 => vec![Color::rgb(0, 0, 255), Color::rgb(30, 60, 200)],
        7 => vec![Color::rgb(224, 172, 140), Color::rgb(198, 134, 98), Color::rgb(141, 85, 54)],
        _ => vec![foreground],
    };
    (colors, if (1..=3).contains(&choice) { fuzziness * 0.6 } else { fuzziness })
}

/// `GuideLayoutAsync`'s guides along one axis: `count` cells between the margins, `gutter` apart, a guide at each
/// cell's edges (one between cells without a gutter).
pub fn layout_guides(count: i32, size: i32, gutter: f64, margin: f64, horizontal: bool) -> Vec<Guide> {
    let mut guides = Vec::new();
    if count <= 0 {
        return guides;
    }
    let (start, end) = (margin, size as f64 - margin);
    let cell = (end - start - gutter * (count - 1) as f64) / count as f64;
    guides.push(Guide {
        horizontal,
        position: start as f32,
    });
    for i in 0..count {
        let a = start + i as f64 * (cell + gutter);
        if i > 0 {
            guides.push(Guide {
                horizontal,
                position: a as f32,
            });
        }
        if gutter > 0.0 || i == count - 1 {
            guides.push(Guide {
                horizontal,
                position: (a + cell) as f32,
            });
        }
    }
    guides
}

pub fn finish_selection(doc: &mut sharex_photo_editor::PhotoDocument, result: sharex_photo_editor::surface::Mask, name: &str) {
    doc.set_selection_live(Some(result));
    let current = doc.selection().cloned();
    doc.set_selection(current);
    doc.commit(name);
    doc.invalidate(None);
}

/// Where document `id` is among the open ones, active or not.
pub fn document_index(ids: impl Iterator<Item = u64>, id: u64) -> Option<usize> {
    ids.into_iter().position(|d| d == id)
}

use crate::{
    dialog::{FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
};
impl PhotoEditor {
    pub(crate) fn modify_selection(&mut self, op: Modify) {
        let (title, label, default) = op.spec();
        self.show_form(
            F::new(crate::edit_dialogs::format(tr(s::EditorCommands_ModifySelectionTitle), &[tr(title)]), 350.)
                .number("size", tr(label), N::decimal(0.5, 1000., default, 0.5, "0.#"))
                .on_ok(move |e, v| {
                    if let Some(d) = e.active_doc_mut()
                        && let Some(m) = d.selection()
                    {
                        let out = op.apply(m, v.num("size") as f32);
                        finish_selection(d, out, tr(title));
                    }
                }),
        )
    }
    pub fn select_and_mask(&mut self) {
        let Some(id) = self.active_doc_id() else { return };
        let Some(original) = self.active_doc().and_then(|d| d.selection().cloned()) else {
            return self.show_message(tr(s::EditorCommands_MakeSelectionFirst));
        };
        let quick_mask = {
            let d = self.active_doc_mut().expect("open");
            let q = d.quick_mask;
            d.quick_mask = true;
            d.invalidate(None);
            q
        };
        let refined = |v: &crate::dialog::Values| Refine {
            smooth: v.num("smooth") as f32,
            feather: v.num("feather") as f32,
            contrast: v.num("contrast") as f32,
            shift: v.num("shift") as f32 / 5.,
        };
        let (preview, undo) = (original.clone(), original);
        self.show_form(
            F::new(tr(s::EditorCommands_SelectAndMask), 440.)
                .slider("smooth", tr(s::EditorCommands_SmoothColon), N::decimal(0., 100., 0., 1., "0"))
                .slider("feather", tr(s::EditorCommands_FeatherColon), N::decimal(0., 250., 0., 0.5, "0.0"))
                .slider("contrast", tr(s::EditorCommands_ContrastColon), N::decimal(0., 100., 0., 1., "0"))
                .slider("shift", "Shift Edge:", N::decimal(-100., 100., 0., 1., "0"))
                .on_change(move |e, v, _| {
                    if let Some(i) = e.doc_index(id) {
                        let d = &mut e.docs[i].doc;
                        d.set_selection_live(Some(refine(&preview, refined(v))));
                        d.invalidate(None);
                    }
                })
                .on_cancel(move |e, ()| {
                    if let Some(i) = e.doc_index(id) {
                        let d = &mut e.docs[i].doc;
                        d.quick_mask = quick_mask;
                        d.set_selection_live(Some(undo));
                        d.invalidate(None);
                    }
                })
                .on_ok(move |e, _| {
                    if let Some(i) = e.doc_index(id) {
                        let d = &mut e.docs[i].doc;
                        d.quick_mask = quick_mask;
                        let current = d.selection().cloned();
                        d.set_selection(current);
                        d.commit(tr(s::EditorCommands_SelectAndMask));
                        d.invalidate(None);
                    }
                }),
        )
    }
    pub fn transform_selection(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_TransformSelection), 460.)
                .slider("w", tr(s::EditorCommands_WidthPercentColon), N::decimal(1., 500., 100., 1., "0"))
                .slider("h", tr(s::EditorCommands_HeightPercentColon), N::decimal(1., 500., 100., 1., "0"))
                .slider("angle", tr(s::EditorCommands_AngleDegreesColon), N::decimal(-180., 180., 0., 1., "0"))
                .slider("x", tr(s::EditorCommands_OffsetXColon), N::decimal(-5000., 5000., 0., 1., "0"))
                .slider("y", tr(s::EditorCommands_OffsetYColon), N::decimal(-5000., 5000., 0., 1., "0"))
                .on_ok(|e, v| {
                    if let Some(d) = e.active_doc_mut()
                        && let Some(m) = d.selection()
                    {
                        let matrix = selection_matrix(d.selection_bounds(), v.num("w"), v.num("h"), v.num("angle"), v.num("x"), v.num("y"));
                        let out = transforms::transform_mask(m, &matrix, d.width(), d.height(), true);
                        d.set_selection(Some(out));
                        d.commit(tr(s::EditorCommands_TransformSelection));
                        d.invalidate(None);
                    }
                }),
        )
    }
    pub fn color_range(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_ColorRange), 370.)
                .combo(
                    "choice",
                    tr(s::EditorCommands_SelectColon),
                    [
                        s::EditorCommands_SampledColorsForeground,
                        s::EditorCommands_Highlights,
                        s::EditorCommands_Midtones,
                        s::EditorCommands_Shadows,
                        s::EditorCommands_Reds,
                        s::EditorCommands_Greens,
                        s::EditorCommands_Blues,
                        s::EditorCommands_SkinTones,
                    ]
                    .map(|k| tr(k).to_string())
                    .to_vec(),
                    0,
                )
                .slider("fuzz", tr(s::EditorCommands_FuzzinessColon), N::whole(1, 200, 40))
                .note("tip", tr(s::EditorCommands_ColorRangeTip))
                .on_ok(|e, v| {
                    let (colors, fuzz) = color_range_samples(v.index("choice"), e.foreground, v.num("fuzz") as f32);
                    if let Some(d) = e.active_doc_mut() {
                        let m = flood_fill::color_range(&compositor::flatten(d), &colors, fuzz);
                        finish_selection(d, m, tr(s::EditorCommands_ColorRange))
                    }
                }),
        )
    }
    pub fn new_guide(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_NewGuide), 320.)
                .combo(
                    "dir",
                    tr(s::EditorCommands_OrientationColon),
                    vec![tr(s::EditorCommands_Horizontal).into(), tr(s::EditorCommands_Vertical).into()],
                    0,
                )
                .number("pos", tr(s::EditorCommands_PositionPxColon), N::whole(-30000, 30000, 0))
                .on_ok(|e, v| {
                    if let Some(d) = e.active_doc_mut() {
                        d.guides.push(Guide {
                            horizontal: v.index("dir") == 0,
                            position: v.num("pos") as f32,
                        });
                        d.commit(tr(s::EditorCommands_NewGuide));
                        e.settings.show_guides = true
                    }
                }),
        )
    }
    pub fn new_guide_layout(&mut self) {
        self.show_form(
            F::new(tr(s::EditorCommands_NewGuideLayout), 420.)
                .slider("cols", tr(s::EditorCommands_ColumnsColon), N::whole(0, 50, 3))
                .slider("rows", tr(s::EditorCommands_RowsColon), N::whole(0, 50, 0))
                .slider("gap", tr(s::EditorCommands_GutterPxColon), N::decimal(0., 500., 0., 1., "0"))
                .slider("margin", tr(s::EditorCommands_MarginPxColon), N::decimal(0., 1000., 0., 1., "0"))
                .on_ok(|e, v| {
                    if let Some(d) = e.active_doc_mut() {
                        for (k, size, h) in [("cols", d.width(), false), ("rows", d.height(), true)] {
                            d.guides.extend(layout_guides(v.int(k), size, v.num("gap"), v.num("margin"), h))
                        }
                        d.commit(tr(s::EditorCommands_NewGuideLayout));
                        e.settings.show_guides = true
                    }
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_dialog_finishes_on_the_document_it_was_opened_on() {
        // Document 7 was active when the dialog opened; 9 became active since. The step goes to 7 (D088).
        assert_eq!(document_index([3, 7, 9].into_iter(), 7), Some(1));
        assert_eq!(document_index([3, 9].into_iter(), 7), None);
        // Finished there: 7 gets the selection and the step, and 9, now active, neither.
        let mut docs = [
            (7u64, sharex_photo_editor::PhotoDocument::new(20, 10)),
            (9, sharex_photo_editor::PhotoDocument::new(20, 10)),
        ];
        let before = docs.iter().map(|(_, d)| d.history().entries().len()).collect::<Vec<_>>();
        let i = document_index(docs.iter().map(|(id, _)| *id), 7).expect("7 is open");
        let result = sharex_photo_editor::imaging::mask_ops::from_rect(sharex_photo_editor::geometry::RectI::new(2, 2, 8, 6), 20, 10);
        finish_selection(&mut docs[i].1, result, "Expand");
        assert_eq!(docs[0].1.history().entries().len(), before[0] + 1);
        assert_eq!(docs[0].1.history().entries().last().map(|e| e.name.as_str()), Some("Expand"));
        assert!(docs[0].1.selection().is_some());
        assert_eq!(docs[1].1.history().entries().len(), before[1]);
        assert!(docs[1].1.selection().is_none());
    }

    #[test]
    fn guide_layouts() {
        // Three columns over 300 without a gutter: 0, 100, 200, 300.
        let g: Vec<f32> = layout_guides(3, 300, 0.0, 0.0, false).iter().map(|g| g.position).collect();
        assert_eq!(g, vec![0.0, 100.0, 200.0, 300.0]);
        // Two with a 10 gutter and a 20 margin over 230: cells of 90 at 20 and 120.
        let g: Vec<f32> = layout_guides(2, 230, 10.0, 20.0, true).iter().map(|g| g.position).collect();
        assert_eq!(g, vec![20.0, 110.0, 120.0, 210.0]);
        assert!(layout_guides(0, 300, 0.0, 0.0, true).is_empty());
    }

    #[test]
    fn color_ranges() {
        let fg = Color::rgb(1, 2, 3);
        assert_eq!(color_range_samples(0, fg, 40.0), (vec![fg], 40.0));
        assert_eq!(color_range_samples(2, fg, 40.0).1, 24.0);
        assert_eq!(color_range_samples(7, fg, 40.0).0.len(), 3);
    }

    #[test]
    fn contrast_pushes_coverage_apart() {
        let mut m = Mask::new(3, 1, 0);
        m.make_mut().data_mut().copy_from_slice(&[64, 128, 200]);
        apply_contrast(&mut m, 0.5);
        // k = 5: 64 -> below 0; 128 -> 0.5098 of 255, cut to 130; 200 -> above 1.
        assert_eq!(m.as_data().data(), &[0, 130, 255]);
    }

    #[test]
    fn transform_selection_turns_about_the_whole_pixel_middle() {
        // Bounds 0..5: the middle is 2 (`SKRectI.MidX`), not 2.5.
        let m = selection_matrix(RectI::new(0, 0, 5, 5), 200.0, 100.0, 0.0, 3.0, 0.0);
        assert_eq!(m.values, [2.0, 0.0, -2.0 + 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        assert_eq!(Modify::from_id("select.modify.feather"), Some(Modify::Feather));
    }
}
