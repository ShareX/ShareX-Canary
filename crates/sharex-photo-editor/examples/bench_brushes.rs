//! Times brush strokes across a 1920 x 1080 layer:
//! `cargo run --release -p sharex-photo-editor --example bench_brushes`. Each time is the best of five and includes
//! starting the stroke (which keeps a copy of the target).

use std::time::Instant;

use sharex_photo_editor::blend::LayerBlendMode;
use sharex_photo_editor::imaging::brush_engine::*;
use sharex_photo_editor::surface::MaskData;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{BrushPreset, Color, Mask, Point, PointI, color};

type MakeProcessor = fn() -> Box<dyn DabProcessor>;

const W: i32 = 1920;
const H: i32 = 1080;

fn pattern(x: i32, y: i32) -> u32 {
    let a = [255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize];
    let (r, g, b) = (x * 255 / (W - 1), y * 255 / (H - 1), ((x ^ y) * 16) & 255);
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn color_target() -> Pixmap {
    let mut p = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in p.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(i as i32 % W, i as i32 / W));
    }
    p
}

fn mask_target() -> MaskData {
    let data = (0..W * H).map(|i| ((i % W + i / W) * 255 / (W + H - 2)) as u8).collect();
    Mask::from_data(W, H, data).as_data().clone()
}

fn time(name: &str, mask: bool, make: &dyn Fn(&StrokeTarget) -> BrushStroke) {
    let path: Vec<Point> = (0..41).map(|i| Point::new(40.0 + i as f32 * 45.0, 540.0 + (i as f32 * 0.4).sin() * 400.0)).collect();
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (mut pixels, mut values) = (None, None);
        let mut target = if mask {
            StrokeTarget::Mask(values.insert(mask_target()))
        } else {
            StrokeTarget::Color(pixels.insert(color_target()))
        };
        let start = Instant::now();
        let mut stroke = make(&target);
        stroke.begin(&mut target, path[0], 1.0);
        for &p in &path[1..] {
            stroke.line_to(&mut target, p, 1.0);
        }
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{name}: {best:.1} ms");
}

fn main() {
    let soft = BrushPreset { hardness: 0.0, spacing: 0.1, ..BrushPreset::default() };
    let hard = BrushPreset { hardness: 1.0, spacing: 0.25, ..BrushPreset::default() };
    time("soft round 100 px", false, &|t| {
        let mut s = BrushStroke::new(t, PointI::new(0, 0), soft.clone(), StrokeMode::Accumulate);
        s.size = 100.0;
        s.color = Color::rgb(200, 30, 60);
        s
    });
    time("hard round 30 px, multiply", false, &|t| {
        let mut s = BrushStroke::new(t, PointI::new(0, 0), hard.clone(), StrokeMode::Accumulate);
        s.size = 30.0;
        s.blend_mode = LayerBlendMode::Multiply;
        s
    });
    time("soft round 100 px on a mask", true, &|t| {
        let mut s = BrushStroke::new(t, PointI::new(0, 0), soft.clone(), StrokeMode::Accumulate);
        s.size = 100.0;
        s.color = Color::WHITE;
        s
    });
    let processors: [(&str, MakeProcessor); 4] = [
        ("blur 60 px", || Box::new(Blur(0.8))),
        ("smudge 60 px", || Box::new(Smudge::new(0.6, None))),
        ("dodge 60 px", || Box::new(DodgeBurn { dodge: true, range: ToneRange::Midtones, exposure: 0.6, protect_tones: true })),
        ("background eraser 60 px, contiguous", || Box::new(BackgroundEraser::new(60, true, true, None, None))),
    ];
    for (name, make) in processors {
        time(name, false, &|t| {
            let mut s = BrushStroke::new(t, PointI::new(0, 0), soft.clone(), StrokeMode::Direct);
            s.size = 60.0;
            s.processor = Some(make());
            s
        });
    }
}
