//! Times the adjustments, Match Color, flood fill and an adjustment layer on a 1920 x 1080 layer:
//! `cargo run --release -p sharex-photo-editor --example bench_adjustments`. It reads the settings from the golden
//! `adjustments_cases.txt`, as the parity test does.

use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use sharex_photo_editor::imaging::{adjustments, color_match, flood_fill};
use sharex_photo_editor::resources::GradientStop;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{
    AdjustmentKind, AdjustmentSettings, Color, ColorLut, GradientDefinition, Layer, Mask, PhotoDocument, Point, PointI, RectI, Surface, color,
    compositor,
};

const W: i32 = 1920;
const H: i32 = 1080;

fn pattern(x: i32, y: i32) -> u32 {
    let a = [255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize];
    let (r, g, b) = (x * 255 / (W - 1), y * 255 / (H - 1), ((x ^ y) * 16) & 255);
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn time(name: &str, mut run: impl FnMut()) {
    run();
    const RUNS: u32 = 5;
    let start = Instant::now();
    for _ in 0..RUNS {
        run();
    }
    println!("{name}: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / RUNS as f64);
}

fn float(t: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(&t[1..], 16).unwrap())
}

fn color_of(t: &str) -> Color {
    let c: Vec<u8> = t.split(':').map(|v| v.parse().unwrap()).collect();
    Color::rgba(c[0], c[1], c[2], c[3])
}

/// The settings cases from the golden `adjustments_cases.txt` (see `tests/adjustments.rs`).
fn cases() -> Vec<(String, AdjustmentSettings)> {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    std::fs::read_to_string(golden.join("adjustments_cases.txt"))
        .unwrap()
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('|').collect();
            let mut s = AdjustmentSettings::new(AdjustmentKind::from_id(f[1]).unwrap());
            s.values.clear();
            for pair in f[2].split(',').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap();
                s.set(k, float(v));
            }
            s.color = color_of(f[3]);
            for i in 0..4 {
                s.curves[i] = (f[4 + i] != "-").then(|| {
                    f[4 + i]
                        .split(',')
                        .filter(|p| !p.is_empty())
                        .map(|p| {
                            let (x, y) = p.split_once(':').unwrap();
                            Point::new(float(x), float(y))
                        })
                        .collect()
                });
            }
            s.gradient = (f[8] != "-").then(|| GradientDefinition {
                stops: f[8]
                    .split(',')
                    .map(|st| {
                        let (p, c) = st.split_once(':').unwrap();
                        GradientStop::new(float(p), color_of(c))
                    })
                    .collect(),
                ..GradientDefinition::default()
            });
            let list = |field: &str| if field.is_empty() { Vec::new() } else { field.split(',').map(color_of).collect() };
            s.sample_colors = list(f[9]);
            s.excluded_colors = list(f[10]);
            s.lut = (f[11] != "-").then(|| ColorLut::load(&golden.join("lut").join(f[11])).unwrap());
            (f[0].to_string(), s)
        })
        .collect()
}

fn main() {
    let cases = cases();
    let find = |name: &str| cases.iter().find(|(n, _)| n == name).unwrap().1.clone();
    let mut surface = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in surface.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(i as i32 % W, i as i32 / W));
    }
    let full = RectI::new(0, 0, W, H);
    for name in [
        "brightness/plain",
        "curves/mixed",
        "levels/channels",
        "exposure/up",
        "vibrance/up",
        "hue/shift",
        "hue/colorize",
        "balance/preserve",
        "bw/tint",
        "photoFilter/blue",
        "mixer/mixed",
        "lookup/warm",
        "posterize/4",
        "gradientMap/three",
        "selective",
        "match/neutralize",
        "replace/samples",
        "hdr/preset0",
        "hdr/preset5",
        "hdr/equalize",
    ] {
        let settings = find(name);
        let mut work = surface.clone();
        time(&format!("Adjustments.Apply {name}"), || adjustments::apply(&settings, &mut work, full, None));
    }
    let mask = Mask::from_data(W, H, (0..W * H).map(|i| ((i % W + i / W) * 255 / (W + H - 2)) as u8).collect());
    let hue = find("hue/shift");
    let weight = |x: i32, y: i32| mask.get(x, y) as f32 / 255.0;
    let mut work = surface.clone();
    time("Adjustments.Apply hue/shift weighted by a mask", || adjustments::apply(&hue, &mut work, full, Some(&weight)));
    time("Adjustments.Histogram", || {
        black_box(adjustments::histogram(&surface, None));
    });
    time("Adjustments.AutoLevels", || drop(black_box(adjustments::auto_levels(&surface, true, 0.001))));
    time("ColorMatch.Measure", || {
        black_box(color_match::measure(&surface, None));
    });
    time("FloodFill.Select (contiguous, tolerance 32, antialiased)", || drop(black_box(flood_fill::select(&surface, 960, 540, 32, true, true))));
    time("FloodFill.Select (global, tolerance 32)", || drop(black_box(flood_fill::select(&surface, 960, 540, 32, false, false))));
    time("FloodFill.ColorRange (2 samples)", || {
        drop(black_box(flood_fill::color_range(&surface, &[Color::rgb(255, 0, 0), Color::rgb(40, 90, 200)], 40.0)))
    });
    let mut doc = PhotoDocument::with_options(W, H, 72.0, false, None);
    let root = doc.root().id();
    doc.add_to_group(root, Layer::raster("Base", Surface::from_pixmap(surface.clone()), PointI::default()), None);
    let mut curves = Layer::adjustment("Curves", find("curves/mixed"));
    curves.mask = Some(Mask::from_data(W, H, (0..W * H).map(|i| if i % W < W / 2 { 255 } else { ((i / W) * 255 / (H - 1)) as u8 }).collect()));
    doc.add_to_group(root, curves, None);
    time("Compositor.Flatten (a layer and a masked Curves layer)", || drop(black_box(compositor::flatten(&doc))));
}
