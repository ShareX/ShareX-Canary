//! The compositor against the C# one: every case compared with `tests/golden/compositor.bin`, which the C# core
//! wrote.

mod common;

use std::collections::HashMap;

use common::*;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Color, Layer, LayerBlendMode, Mask, PointI, RectI, Surface, compositor};

fn flat(layers: Vec<Layer>) -> Pixmap {
    compositor::flatten(&doc(layers))
}

fn group(name: &str, children: Vec<Layer>) -> Layer {
    let mut g = Layer::group(name);
    g.as_group_mut().unwrap().children = children;
    g
}

pub fn produce() -> HashMap<String, Pixmap> {
    let mut out = HashMap::new();
    for mode in LayerBlendMode::ALL {
        let m = mode.id();
        for opacity in [1.0f32, 0.6, 0.25] {
            let mut top = raster("Top", 1);
            top.blend_mode = mode;
            top.opacity = opacity;
            out.insert(format!("blend/{m}/{}", f(opacity)), flat(vec![raster("Base", 0), top]));
        }
        for opacity in [1.0f32, 0.6] {
            let mut top = raster("Top", 1);
            top.blend_mode = mode;
            top.opacity = opacity;
            top.mask = Some(mask(0));
            out.insert(format!("masked/{m}/{}", f(opacity)), flat(vec![raster("Base", 0), top]));
        }
        {
            let mut top = raster("Top", 1);
            top.blend_mode = mode;
            top.opacity = 0.9;
            top.fill_opacity = 0.5;
            top.mask = Some(mask(1));
            top.mask_enabled = false;
            out.insert(format!("fill/{m}"), flat(vec![raster("Base", 0), top]));
        }
        {
            let mut clipped = raster("Clipped", 2);
            clipped.blend_mode = mode;
            clipped.opacity = 0.7;
            clipped.is_clipped = true;
            let mut middle = raster("Middle", 1);
            middle.opacity = 0.8;
            out.insert(format!("clip/{m}"), flat(vec![raster("Base", 0), middle, clipped]));
        }
        {
            let mut inner = raster("Inner", 2);
            inner.blend_mode = LayerBlendMode::Multiply;
            inner.opacity = 0.5;
            let mut g = group("Group", vec![raster("Top", 1), inner]);
            g.blend_mode = if mode == LayerBlendMode::PassThrough { LayerBlendMode::Normal } else { mode };
            g.opacity = 0.8;
            out.insert(format!("group/{m}"), flat(vec![raster("Base", 0), g]));
        }
        {
            let mut top = raster("Top", 1);
            top.blend_mode = mode;
            let mut g = group("Group", vec![top, raster_at("Inner", 2, 8, 8, 4, 4)]);
            g.opacity = 0.6;
            g.mask = Some(mask(1));
            out.insert(format!("passthrough/{m}"), flat(vec![raster("Base", 0), g]));
        }
    }
    {
        let mut top = raster("Top", 1);
        top.blend_mode = LayerBlendMode::Overlay;
        out.insert("passthrough_plain".into(), flat(vec![raster("Base", 0), group("Group", vec![top])]));
    }
    {
        let mut top = raster("Top", 1);
        top.blend_mode = LayerBlendMode::Screen;
        let mut clipped = raster("Clipped", 2);
        clipped.is_clipped = true;
        clipped.blend_mode = LayerBlendMode::Multiply;
        out.insert("passthrough_clipped".into(), flat(vec![raster("Base", 0), group("Group", vec![top]), clipped]));
    }
    {
        let mut middle = raster("Middle", 1);
        middle.visible = false;
        let mut clipped = raster("Clipped", 2);
        clipped.is_clipped = true;
        let mut hidden_clipped = raster_at("Hidden clipped", 1, 6, 6, 2, 2);
        hidden_clipped.is_clipped = true;
        hidden_clipped.visible = false;
        let top = raster_at("Top", 2, 8, 8, 6, 1);
        let mut clipped_to_top = raster_at("Clipped to top", 1, 16, 16, 0, 0);
        clipped_to_top.is_clipped = true;
        out.insert("hidden".into(), flat(vec![raster("Base", 0), middle, clipped, top, hidden_clipped, clipped_to_top]));
    }
    for mode in [LayerBlendMode::Normal, LayerBlendMode::Multiply, LayerBlendMode::LinearBurn] {
        let mut top = raster_at("Top", 1, 10, 10, 9, -4);
        top.blend_mode = mode;
        let mut left = raster_at("Left", 2, 7, 20, -3, 2);
        left.opacity = 0.5;
        out.insert(format!("offset/{}", mode.id()), flat(vec![raster("Base", 0), top, left]));
    }
    for background in [Color::rgba(200, 220, 255, 255), Color::rgba(10, 200, 30, 128)] {
        let mut board = group("Artboard", vec![raster_at("Top", 1, 16, 16, -3, -2)]);
        board.blend_mode = LayerBlendMode::Normal;
        let g = board.as_group_mut().unwrap();
        g.artboard_bounds = Some(RectI::new(2, 3, 13, 12));
        g.artboard_background = background;
        out.insert(format!("artboard/{}", background.a), flat(vec![raster("Base", 0), board]));
    }
    {
        let mut inner = group("Inner", vec![raster("Top", 1)]);
        inner.blend_mode = LayerBlendMode::Multiply;
        let mut outer = group("Outer", vec![raster("Middle", 2), inner]);
        outer.opacity = 0.5;
        out.insert("nested".into(), flat(vec![raster("Base", 0), outer]));
    }
    {
        let mut top = raster("Top", 1);
        top.blend_mode = LayerBlendMode::Difference;
        let d = doc(vec![raster("Base", 0), top]);
        let mut target = pixmap(2, SIZE, SIZE);
        compositor::render(&d, &mut target, RectI::new(3, 4, 11, 20));
        out.insert("render_area".into(), target);
        let mut untouched = pixmap(2, SIZE, SIZE);
        compositor::render(&d, &mut untouched, RectI::new(5, 0, 5, 16));
        out.insert("render_area_zero_width".into(), untouched);
    }
    {
        let mut top = Layer::raster("Top", Surface::filled(SIZE, SIZE, Color::rgba(200, 100, 50, 253)), PointI::default());
        top.mask = Some(Mask::new(SIZE, SIZE, 191));
        out.insert("rounding/dst_in".into(), flat(vec![top]));
    }
    {
        let mut top = raster("Top", 1);
        top.opacity = 0.01;
        top.fill_opacity = 0.01;
        out.insert("zero_alpha".into(), flat(vec![raster("Base", 0), top]));
    }
    {
        let mut top = raster_at("Top", 1, 12, 12, 2, 3);
        top.fill_opacity = 0.7;
        top.opacity = 0.3;
        top.mask = Some(mask(0));
        let d = doc(vec![raster("Base", 0), top]);
        let layers = d.root().children();
        out.insert("render_layer/no_mask".into(), compositor::render_layer(&d, &layers[1], false));
        out.insert("render_layer/mask".into(), compositor::render_layer(&d, &layers[1], true));
        out.insert("render_layers".into(), compositor::render_layers(&d, &[&layers[0], &layers[1]]));
    }
    out
}

/// Every case matches the C# pixels exactly except where Skia draws Color Burn or Color Dodge, in floats with its
/// approximate reciprocal instruction (`_mm256_rcp_ps`, whose result differs between processors): those are at most
/// 1 level apart, in at most 3 channels of a case. Clipped layers blend on the CPU, so `clip/` cases stay exact.
#[test]
fn compositor_matches_csharp() {
    compare_all("compositor.bin", &produce(), &|name| {
        let skia_float = (name.contains("ColorBurn") || name.contains("ColorDodge")) && !name.starts_with("clip/");
        skia_float.then_some((1, 3))
    });
}
