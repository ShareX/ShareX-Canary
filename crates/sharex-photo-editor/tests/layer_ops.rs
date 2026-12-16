//! Painting onto and erasing pixel layers against the C# `LayerOps` and `BlendModes`: every case compared with
//! `tests/golden/layer_ops.bin`, which the C# core wrote.

mod common;

use std::collections::HashMap;

use common::*;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Color, LayerBlendMode, RectI, blend, color, layer_ops};

fn layer_pixels(doc: &sharex_photo_editor::PhotoDocument, id: u64) -> Pixmap {
    doc.find_layer(id).unwrap().as_raster().unwrap().surface.pixmap().clone()
}

fn produce() -> HashMap<String, Pixmap> {
    let mut out = HashMap::new();
    let top = pixmap(1, SIZE, SIZE);
    let source = |x: i32, y: i32| color::load(&top.data()[((y * SIZE + x) * 4) as usize..][..4]);
    for mode in blend::paint_modes().into_iter().filter(|&m| m != LayerBlendMode::Dissolve) {
        for locked in [false, true] {
            let mut layer = raster("Base", 0);
            layer.lock_transparency = locked;
            let id = layer.id();
            let mut d = doc(vec![layer]);
            d.set_selection_live(Some(mask(1)));
            layer_ops::composite_masked(&mut d, id, source, Some(&mask(0)), 0.7, mode, None);
            out.insert(format!("composite/{}/{}", mode.id(), if locked { "locked" } else { "free" }), layer_pixels(&d, id));
        }
    }
    {
        let layer = raster("Base", 0);
        let id = layer.id();
        let mut d = doc(vec![layer]);
        let c = color::from_color(Color::rgba(30, 90, 200, 150));
        layer_ops::composite_masked(&mut d, id, |_, _| c, None, 1.0, LayerBlendMode::Normal, Some(RectI::new(2, 2, 9, 30)));
        out.insert("composite/limit".into(), layer_pixels(&d, id));
    }
    {
        let layer = raster_at("Small", 0, 8, 6, 4, 5);
        let id = layer.id();
        let mut d = doc(vec![layer]);
        let c = color::from_color(Color::rgba(250, 10, 100, 255));
        layer_ops::composite_masked(&mut d, id, |_, _| c, Some(&mask(0)), 0.5, LayerBlendMode::Multiply, None);
        let offset = d.find_layer(id).unwrap().as_raster().unwrap().offset;
        out.insert(format!("composite/grow/{},{}", offset.x, offset.y), layer_pixels(&d, id));
    }
    for with_coverage in [true, false] {
        let layer = raster("Base", 0);
        let id = layer.id();
        let mut d = doc(vec![layer]);
        d.set_selection_live(Some(mask(1)));
        if with_coverage {
            layer_ops::erase_masked(&mut d, id, Some(&mask(0)), 0.8);
            out.insert("erase/coverage".into(), layer_pixels(&d, id));
        } else {
            layer_ops::erase_masked(&mut d, id, None, 1.0);
            out.insert("erase/selection".into(), layer_pixels(&d, id));
        }
    }
    for mode in LayerBlendMode::ALL {
        let mut dst = pixmap(0, SIZE, SIZE);
        blend::blend_bitmaps(&mut dst, &top, mode, 0.65, RectI::new(1, 2, 15, 16), false);
        out.insert(format!("blend_bitmaps/{}", mode.id()), dst);
        let mut kept = pixmap(0, SIZE, SIZE);
        blend::blend_bitmaps(&mut kept, &top, mode, 0.65, RectI::new(0, 0, 16, 16), true);
        out.insert(format!("blend_bitmaps_preserve/{}", mode.id()), kept);
    }
    for position in sharex_photo_editor::shape::StrokePosition::ALL {
        let layer = raster("Base", 0);
        let id = layer.id();
        let mut d = doc(vec![layer]);
        d.set_selection_live(Some(mask(1)));
        layer_ops::stroke_selection(&mut d, id, 3.0, Color::rgba(200, 40, 90, 220), position, 0.8, LayerBlendMode::Normal);
        out.insert(format!("stroke_selection/{position:?}"), layer_pixels(&d, id));
    }
    for pattern in sharex_photo_editor::resources::PatternDefinition::create_defaults() {
        out.insert(format!("pattern/{}", pattern.name), (*pattern.tile).clone());
    }
    out
}

/// The CPU blend maths is a line-for-line port in the same float precision, so every case matches exactly.
#[test]
fn layer_ops_match_csharp() {
    // Two patterns' antialiased edges are tiny-skia's coverage, not Skia's: a diagonal line by a level, the dot's rim
    // by more. Every other case is exact.
    compare_all("layer_ops.bin", &produce(), &|name| match name {
        "pattern/Diagonal Lines" => Some((1, 4)),
        "pattern/Dots" => Some((48, 32)),
        _ => None,
    });
}
