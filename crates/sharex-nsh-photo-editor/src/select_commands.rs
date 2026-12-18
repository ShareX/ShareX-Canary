//! Select > Grow, Similar and Subject, and View > New Guides from Shape (#122 part 7d3, `EditorCommands.Select.cs`
//! and `EditorCommands.View.cs`).

use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::color;
use sharex_photo_editor::document::PhotoDocument;
use sharex_photo_editor::geometry::{Rect, RectI};
use sharex_photo_editor::imaging::mask_ops::{self, SelectionMode};
use sharex_photo_editor::imaging::{flood_fill, image_ops, retouch};
use sharex_photo_editor::items::Guide;
use sharex_photo_editor::surface::Mask;
use sharex_photo_editor::tools::MagicWandTool;
use tiny_skia::Pixmap;

use crate::editor::PhotoEditor;

/// `GrowSimilar`'s new selection from `selection` (with its `bounds`) on `sample`: Grow adds the colours flooding out
/// from up to 64 selected points on a 16 by 16 lattice over the bounds, each from its own colour; Similar adds every
/// pixel near the average colour of the bounds' middle, anywhere.
pub fn grow_similar(
    selection: &Mask,
    bounds: RectI,
    sample: &Pixmap,
    tolerance: i32,
    contiguous: bool,
    selection_at: impl Fn(i32, i32) -> f32,
) -> Mask {
    let mut result = selection.deep_clone();
    let add = |result: Mask, more: &Mask| mask_ops::combine(Some(&result), more, SelectionMode::Add).unwrap_or(result);
    if contiguous {
        let (step_x, step_y) = ((bounds.width() / 16).max(1), (bounds.height() / 16).max(1));
        let mut seeds = Vec::new();
        let mut y = bounds.top;
        while y < bounds.bottom {
            let mut x = bounds.left;
            while x < bounds.right {
                if selection_at(x, y) > 0.5 {
                    seeds.push((x, y));
                }
                x += step_x;
            }
            y += step_y;
        }
        for (x, y) in seeds.into_iter().take(64) {
            let grown = flood_fill::select_color(sample, image_ops::get_pixel(sample, x, y), tolerance, Some((x, y)), true);
            result = add(result, &grown);
        }
    } else {
        // `SKRectI.MidX`, `MidY`: integer middles.
        let (mid_x, mid_y) = (bounds.left + bounds.width() / 2, bounds.top + bounds.height() / 2);
        let average = image_ops::sample_average(sample, mid_x, mid_y, (bounds.width().min(bounds.height()) / 2).max(1));
        let similar = flood_fill::select_color(sample, color::from_color(average), tolerance, None, true);
        result = add(result, &similar);
    }
    result
}

/// `GuidesFromShape`: guides at the left, middle and right, and top, middle and bottom of `bounds`.
pub fn guides_around(bounds: Rect) -> [Guide; 6] {
    let v = |position| Guide {
        horizontal: false,
        position,
    };
    let h = |position| Guide {
        horizontal: true,
        position,
    };
    [
        v(bounds.left),
        v(bounds.mid_x()),
        v(bounds.right),
        h(bounds.top),
        h(bounds.mid_y()),
        h(bounds.bottom),
    ]
}

/// The bounds New Guides from Shape goes round: a pixel layer's opaque pixels, any other layer's content.
fn shape_bounds(doc: &PhotoDocument) -> Option<Rect> {
    let layer = doc.active()?;
    let bounds = match layer.as_raster() {
        Some(raster) => raster.opaque_bounds().to_rect(),
        None => layer.content_bounds(),
    };
    (!bounds.is_empty()).then_some(bounds)
}

impl PhotoEditor {
    /// Select > Grow and Similar (`GrowSimilar`), with the Magic Wand's tolerance, on what all layers show.
    pub fn grow_similar(&mut self, contiguous: bool) {
        let (tolerance, sample) = self.with_tools(|m, h| (m.get_as::<MagicWandTool>().map_or(32, |t| t.tolerance), h.sample_image(true)));
        let Some(doc) = self.active_entry().map(|e| &mut e.doc) else {
            return;
        };
        let Some(selection) = doc.selection().cloned() else { return };
        let bounds = doc.selection_bounds();
        let grown = grow_similar(&selection, bounds, &sample, tolerance, contiguous, |x, y| doc.selection_at(x, y));
        doc.set_selection(Some(grown));
        doc.commit(tr(if contiguous {
            s::EditorCommands_Grow
        } else {
            s::EditorCommands_Similar
        }));
        // `Commit`'s `InvalidateCanvas`: the Quick Mask tint is drawn with the canvas.
        doc.invalidate(None);
        self.touch();
    }
    pub fn select_subject(&mut self) {
        let sample = self.with_tools(|_, h| h.sample_image(true));
        let busy = tr(s::EditorCommands_SelectingSubject);
        // The work runs on this thread under the busy state ("Selecting subject...").
        self.tools.busy = true;
        self.tools.busy_message = busy.to_string();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| retouch::select_subject(&sample)));
        self.tools.busy = false;
        match outcome {
            Ok(mask) => {
                if let Some(d) = self.active_doc_mut() {
                    d.set_selection(Some(mask));
                    d.commit(tr(s::EditorCommands_SelectSubject));
                    d.invalidate(None)
                }
            }
            Err(panic) => {
                let reason = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                let text = tr(s::PhotoEditorWindow_OperationFailed).replacen("{0}", busy.trim_end_matches('.'), 1).replacen("{1}", &reason, 1);
                self.show_message(text);
            }
        }
        self.touch();
    }
    pub fn guides_from_shape(&mut self) {
        let Some(doc) = self.active_entry().map(|e| &mut e.doc) else {
            return;
        };
        let Some(bounds) = shape_bounds(doc) else { return };
        doc.guides.extend(guides_around(bounds));
        doc.commit(tr(s::EditorCommands_NewGuidesFromShape));
        self.settings.show_guides = true;
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixmap(width: u32, height: i32, color: impl Fn(i32, i32) -> [u8; 4]) -> Pixmap {
        let mut p = Pixmap::new(width, height as u32).expect("size");
        let w = width as i32;
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            let [r, g, b, a] = color(i as i32 % w, i as i32 / w);
            *px = tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, a).expect("opaque");
        }
        p
    }

    #[test]
    fn grow_and_similar() {
        // Red on the left half, blue on the right, and a red square apart from them at the bottom right.
        let sample = pixmap(40, 20, |x, y| {
            if x < 20 || (x >= 34 && y >= 14) {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let rect = RectI::new(2, 2, 6, 6);
        let selection = mask_ops::from_rect(rect, 40, 20);
        let at = |x: i32, y: i32| if (2..6).contains(&x) && (2..6).contains(&y) { 1.0 } else { 0.0 };
        // Grow floods the red half it touches, not the red square apart, nor the blue.
        let grown = grow_similar(&selection, rect, &sample, 32, true, at);
        assert!(grown.get(10, 10) > 200 && grown.get(19, 19) > 200);
        assert_eq!(grown.get(36, 16), 0);
        assert_eq!(grown.get(25, 5), 0);
        // Similar takes every red pixel.
        let similar = grow_similar(&selection, rect, &sample, 32, false, at);
        assert!(similar.get(36, 16) > 200 && similar.get(10, 10) > 200);
        assert_eq!(similar.get(25, 5), 0);
    }

    #[test]
    fn guides_round_bounds() {
        let guides = guides_around(Rect::new(10.0, 20.0, 30.0, 60.0));
        let at: Vec<(bool, f32)> = guides.iter().map(|g| (g.horizontal, g.position)).collect();
        assert_eq!(
            at,
            [
                (false, 10.0),
                (false, 20.0),
                (false, 30.0),
                (true, 20.0),
                (true, 40.0),
                (true, 60.0)
            ]
        );
    }
}
