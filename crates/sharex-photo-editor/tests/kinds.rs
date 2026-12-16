//! Fill, frame and smart object layers, layer styles and adjustment settings against the C# core: rendered and
//! described here, compared with `tests/golden/kinds.bin` and `adjustments.txt`, which C# wrote.

mod common;

use std::collections::HashMap;

use common::*;
use sharex_photo_editor::geometry::Rect;
use sharex_photo_editor::resources::FOREGROUND_TO_TRANSPARENT;
use sharex_photo_editor::shape::StrokePosition;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{
    AdjustmentKind, AdjustmentSettings, Color, FillContent, FillKind, FrameContent, GradientDefinition, GradientStop, GradientType, Layer, LayerBlendMode,
    LayerStyle, Matrix, PatternDefinition, PhotoDocument, PointI, SmartObjectContent, compositor,
};

const S: i32 = 32;

fn flat(layers: Vec<Layer>) -> Pixmap {
    flat_sized(S, layers)
}

fn flat_sized(size: i32, layers: Vec<Layer>) -> Pixmap {
    flat_wh(size, size, layers)
}

fn flat_wh(width: i32, height: i32, layers: Vec<Layer>) -> Pixmap {
    let mut doc = PhotoDocument::with_options(width, height, 72.0, false, None);
    let root = doc.root().id();
    for l in layers {
        doc.add_to_group(root, l, None);
    }
    compositor::flatten(&doc)
}

fn gradient(t: GradientType, reverse: bool, angle: f32) -> GradientDefinition {
    GradientDefinition {
        name: "Test".into(),
        gradient_type: t,
        reverse,
        angle,
        stops: vec![
            GradientStop::new(0.0, Color::rgb(255, 0, 0)),
            GradientStop::new(0.4, Color::rgba(0, 200, 50, 128)),
            GradientStop::new(1.0, Color::rgb(20, 40, 255)),
        ],
        ..GradientDefinition::default()
    }
}

fn fill(f: FillContent) -> Layer {
    Layer::fill("Fill", f)
}

fn styled(set: impl Fn(&mut LayerStyle)) -> Layer {
    let mut style = LayerStyle::default();
    set(&mut style);
    let mut shape = Layer::raster("Shape", surface(2, 14, 12), PointI::new(8, 9));
    shape.style = Some(style);
    shape.fill_opacity = 0.8;
    shape
}

/// A one-pixel-high tile: the first row of a pattern two pixels high.
fn row(kind: i32, w: i32) -> Pixmap {
    let mut p = Pixmap::new(w as u32, 1).unwrap();
    for x in 0..w {
        sharex_photo_editor::color::store(&mut p.data_mut()[(x * 4) as usize..(x * 4 + 4) as usize], pattern(kind, x, 0, w, 2));
    }
    p
}

type StyleCase = (&'static str, Box<dyn Fn(&mut LayerStyle)>);

fn produce() -> HashMap<String, Pixmap> {
    let mut out = HashMap::new();
    out.insert("fill/solid".into(), flat(vec![fill(FillContent { color: Color::rgba(40, 90, 200, 180), ..FillContent::default() })]));
    for t in [GradientType::Linear, GradientType::Radial, GradientType::Angle, GradientType::Reflected, GradientType::Diamond] {
        for reverse in [false, true] {
            let f = FillContent { fill_kind: FillKind::Gradient, gradient: gradient(t, reverse, 30.0), ..FillContent::default() };
            out.insert(format!("fill/{}/{}", t.id(), if reverse { "True" } else { "False" }), flat(vec![fill(f)]));
        }
    }
    let tile = PatternDefinition { name: "Tile".into(), tile: std::sync::Arc::new(pixmap(2, 6, 5)) };
    for (name, scale) in [("fill/pattern", 1.0), ("fill/pattern_scaled", 2.0), ("fill/pattern_half", 0.5), ("fill/pattern_odd", 0.75)] {
        let f = FillContent { fill_kind: FillKind::Pattern, pattern: Some(tile.clone()), pattern_scale: scale, ..FillContent::default() };
        out.insert(name.into(), flat(vec![fill(f)]));
    }
    out.insert("fill/pattern_missing".into(), flat(vec![fill(FillContent { fill_kind: FillKind::Pattern, ..FillContent::default() })]));
    let hard = GradientDefinition {
        name: "Hard".into(),
        gradient_type: GradientType::Angle,
        stops: vec![GradientStop::new(0.0, Color::rgb(255, 0, 0)), GradientStop::new(0.0, Color::rgb(0, 0, 255)), GradientStop::new(1.0, Color::rgb(0, 255, 0))],
        ..GradientDefinition::default()
    };
    let mut turned = hard.clone();
    turned.angle = 45.0;
    out.insert("fill/Angle/hard_stop".into(), flat_sized(31, vec![fill(FillContent { fill_kind: FillKind::Gradient, gradient: hard, ..FillContent::default() })]));
    out.insert("fill/Angle/hard_stop_45".into(), flat_sized(64, vec![fill(FillContent { fill_kind: FillKind::Gradient, gradient: turned, ..FillContent::default() })]));
    let wide_tile = PatternDefinition { name: "Tile".into(), tile: std::sync::Arc::new(pixmap(2, 12, 12)) };
    let wide = FillContent { fill_kind: FillKind::Pattern, pattern: Some(wide_tile), pattern_scale: 0.5, ..FillContent::default() };
    out.insert("fill/pattern_wide".into(), flat_wh(600, 2, vec![fill(wide)]));
    for (name, tile, scale) in [
        ("fill/pattern_tiny", pixmap(2, 6, 5), 0.01f32),
        ("fill/pattern_stripe_half", pixmap(1, 3, 2), 0.5),
        ("fill/pattern_zero", pixmap(2, 6, 5), 0.0),
        ("fill/pattern_column", pixmap(2, 1, 5), 0.01),
        ("fill/pattern_row", row(2, 5), 0.01),
    ] {
        let pattern = PatternDefinition { name: "Tile".into(), tile: std::sync::Arc::new(tile) };
        let f = FillContent { fill_kind: FillKind::Pattern, pattern: Some(pattern), pattern_scale: scale, ..FillContent::default() };
        out.insert(name.into(), flat(vec![fill(f)]));
    }
    for ellipse in [false, true] {
        let mut frame = FrameContent::new(Rect::new(4.0, 5.0, 27.0, 24.0), ellipse);
        frame.stroke_color = Color::rgb(200, 30, 30);
        frame.stroke_width = 2.0;
        frame.place_content(surface(1, 12, 9));
        let name = format!("frame/{}", if ellipse { "ellipse" } else { "rect" });
        out.insert(name, flat(vec![raster_at("Base", 0, S, S, 0, 0), Layer::frame("Frame", frame)]));
    }
    let mut empty = FrameContent::new(Rect::new(4.0, 5.0, 27.0, 24.0), false);
    empty.stroke_color = Color::BLACK;
    empty.stroke_width = 1.5;
    out.insert("frame/empty".into(), flat(vec![Layer::frame("Frame", empty)]));
    let mut native = FrameContent::new(Rect::new(4.0, 5.0, 16.0, 14.0), false);
    native.place_content(surface(1, 12, 9));
    out.insert("frame/native".into(), flat(vec![Layer::frame("Frame", native)]));
    let mut moved = FrameContent::new(Rect::new(4.0, 5.0, 16.0, 14.0), false);
    moved.place_content(surface(1, 12, 9));
    moved.translate(1.25, 0.5);
    out.insert("frame/native_fractional".into(), flat(vec![Layer::frame("Frame", moved)]));
    let mut smart = SmartObjectContent::new(surface(1, 16, 12));
    smart.transform = Matrix::translation(5.0, 7.0);
    out.insert("smart/translate".into(), flat(vec![Layer::smart_object("Smart", smart)]));
    let mut turned = SmartObjectContent::new(surface(1, 16, 12));
    turned.transform = Matrix::scale(1.5, 1.25).post_concat(&Matrix::rotation_degrees(20.0)).post_concat(&Matrix::translation(9.0, 2.0));
    out.insert("smart/rotate_scale".into(), flat(vec![Layer::smart_object("Smart", turned)]));
    let mut fractional = SmartObjectContent::new(surface(1, 16, 12));
    fractional.transform = Matrix::translation(5.25, 7.5);
    out.insert("smart/fractional_move".into(), flat(vec![Layer::smart_object("Smart", fractional)]));
    let mut perspective = SmartObjectContent::new(surface(1, 16, 12));
    perspective.transform = Matrix::new([1.1, 0.2, 3.0, 0.05, 0.9, 4.0, 0.004, 0.002, 1.0]);
    out.insert("smart/perspective".into(), flat(vec![Layer::smart_object("Smart", perspective)]));
    let mut horizon = SmartObjectContent::new(surface(1, 16, 12));
    horizon.transform = Matrix::new([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -0.125, 0.0, 1.0]);
    out.insert("smart/horizon".into(), flat(vec![Layer::smart_object("Smart", horizon)]));

    let styles: Vec<StyleCase> = vec![
        ("drop_shadow", Box::new(|s| s.drop_shadow = true)),
        (
            "drop_shadow_angle",
            Box::new(|s| {
                s.drop_shadow = true;
                s.shadow_angle = 45.0;
                s.shadow_distance = 3.0;
                s.shadow_size = 2.0;
                s.shadow_color = Color::rgb(0, 0, 120);
            }),
        ),
        ("stroke_outside", Box::new(|s| s.stroke = true)),
        (
            "stroke_inside",
            Box::new(|s| {
                s.stroke = true;
                s.stroke_position = StrokePosition::Inside;
                s.stroke_size = 2.0;
                s.stroke_color = Color::rgb(255, 0, 0);
            }),
        ),
        (
            "stroke_center",
            Box::new(|s| {
                s.stroke = true;
                s.stroke_position = StrokePosition::Center;
                s.stroke_size = 3.0;
                s.stroke_opacity = 0.6;
            }),
        ),
        (
            "outer_glow",
            Box::new(|s| {
                s.outer_glow = true;
                s.glow_size = 4.0;
            }),
        ),
        (
            "color_overlay",
            Box::new(|s| {
                s.color_overlay = true;
                s.overlay_opacity = 0.7;
            }),
        ),
        ("inner_shadow", Box::new(|s| s.inner_shadow = true)),
        (
            "shadow_half_pixel",
            Box::new(|s| {
                s.drop_shadow = true;
                s.shadow_size = 0.0;
                s.shadow_angle = 180.0;
                s.shadow_distance = 2.5;
                s.shadow_opacity = 1.0;
            }),
        ),
        (
            "all",
            Box::new(|s| {
                s.drop_shadow = true;
                s.stroke = true;
                s.outer_glow = true;
                s.glow_size = 3.0;
                s.color_overlay = true;
                s.overlay_opacity = 0.3;
                s.inner_shadow = true;
                s.inner_shadow_distance = 2.0;
            }),
        ),
    ];
    for (name, set) in styles {
        out.insert(format!("style/{name}"), flat(vec![styled(set)]));
    }
    let mut on_base = Layer::raster("Shape", surface(2, 14, 12), PointI::new(8, 9));
    on_base.style = Some(LayerStyle { stroke: true, drop_shadow: true, ..LayerStyle::default() });
    on_base.blend_mode = LayerBlendMode::Multiply;
    on_base.opacity = 0.8;
    out.insert("style/on_base".into(), flat(vec![raster_at("Base", 0, S, S, 0, 0), on_base]));
    let mut edge = Layer::raster("Full", surface(2, S, S), PointI::new(0, 0));
    edge.style = Some(LayerStyle { inner_shadow: true, inner_shadow_size: 4.0, inner_shadow_distance: 1.0, ..LayerStyle::default() });
    out.insert("style/inner_shadow_edge".into(), flat(vec![edge]));
    let mut none = Layer::raster("Shape", surface(2, 14, 12), PointI::new(8, 9));
    none.style = Some(LayerStyle::default());
    none.fill_opacity = 0.5;
    out.insert("style/none".into(), flat(vec![none]));
    out
}

/// Measured against C#, per case:
/// - solid and pattern fills (also at 50% and 75%), rectangle frames, strokes, color overlays, inner shadows and
///   styles without effects: the same pixels;
/// - gradients: 1 level in about 750 of 4096 channels (Skia interpolates in its float pipeline); a hard stop on the
///   sweep's start ray is exact, and rotated by 45 degrees one pixel of 4096 lands on the other side of the seam;
/// - an ellipse frame: 3 levels on its antialiased edge (tiny-skia supersamples, Skia computes coverage); a frame at
///   its content's size: 1 level in up to 8 channels, also at a fractional position;
/// - smart objects, through perspective and across the horizon too: the same pixels (drawn by the resampler);
/// - outer glow, drop shadows and an inner shadow at the document's edge: 1 level in up to 126 channels.
#[test]
fn kinds_and_styles_match_csharp() {
    compare_all("kinds.bin", &produce(), &|name| match name {
        "fill/Angle/hard_stop" => None,
        "fill/Angle/hard_stop_45" => Some((255, 4)),
        n if n.starts_with("fill/") && !n.contains("pattern") && n != "fill/solid" => Some((1, 800)),
        "frame/ellipse" => Some((3, 250)),
        "frame/native" => Some((1, 4)),
        "frame/native_fractional" => Some((1, 10)),
        "style/inner_shadow_edge" => Some((1, 100)),
        "style/outer_glow" | "style/drop_shadow" | "style/drop_shadow_angle" | "style/shadow_half_pixel" | "style/all" | "style/on_base" => Some((1, 130)),
        _ => None,
    });
}

fn produce_adjustments() -> String {
    let f = |v: f32| v.to_string();
    let mut s = String::new();
    for &kind in AdjustmentKind::ALL {
        let a = AdjustmentSettings::new(kind);
        s += &format!("## {}\nname={} color=#{}\n", kind.id(), kind.name(), a.color.to_hex(true));
        s += &format!("values={}\n", a.values.iter().map(|(k, v)| format!("{k}={}", f(*v))).collect::<Vec<_>>().join(","));
        let curves: Vec<String> = a
            .curves
            .iter()
            .map(|c| match c {
                None => "-".to_string(),
                Some(points) => points.iter().map(|p| format!("{},{}", f(p.x), f(p.y))).collect::<Vec<_>>().join(" "),
            })
            .collect();
        s += &format!("curves={}\n", curves.join("|"));
    }
    s += "## gradients\n";
    for g in GradientDefinition::presets(Color::rgb(10, 20, 30), Color::rgb(250, 240, 230)) {
        let lut: Vec<u8> = g.build_lut().iter().flat_map(|v| v.to_le_bytes()).collect();
        let samples: Vec<String> = [0.0f32, 0.1, 0.33, 0.5, 0.99, 1.0].iter().map(|&t| g.sample(t).to_hex(true)).collect();
        s += &format!(
            "{} display={} dynamic={} lut={} samples={}\n",
            g.name,
            g.display_name(),
            if g.is_dynamic() { "1" } else { "0" },
            hash(&lut),
            samples.join(" ")
        );
    }
    let r = gradient(GradientType::Linear, true, 30.0);
    s += &format!("reverse samples={}\n", [0.0f32, 0.25, 0.6, 1.0].iter().map(|&t| r.sample(t).to_hex(true)).collect::<Vec<_>>().join(" "));
    let resolved = GradientDefinition::two_color(Color::rgb(255, 0, 0), Color::rgb(0, 0, 255), FOREGROUND_TO_TRANSPARENT)
        .resolve_colors(Color::rgb(1, 2, 3), Color::rgb(4, 5, 6));
    s += &format!("resolved={}\n", resolved.stops.iter().map(|st| format!("{}:{}", f(st.position), st.color.to_hex(true))).collect::<Vec<_>>().join(" "));
    s
}

#[test]
fn adjustment_settings_and_gradients_match_csharp() {
    let expected = sections(&read_text("adjustments.txt"));
    let actual = sections(&produce_adjustments());
    assert_eq!(actual.len(), expected.len());
    for ((label, a), (el, e)) in actual.iter().zip(&expected) {
        assert_eq!(label, el);
        assert_eq!(a, e, "{label}");
    }
}
