//! Times every filter of the Filter menu at its defaults on a 1920 x 1080 layer, and the conversion a library smart
//! filter adds: `cargo run --release -p sharex-photo-editor --example bench_filters`.

use std::hint::black_box;
use std::time::Instant;

use sharex_photo_editor::imaging::filters::{self, FilterContext};
use sharex_photo_editor::imaging::library_effects;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Color, color};

const W: i32 = 1920;
const H: i32 = 1080;

fn pattern(x: i32, y: i32) -> u32 {
    let a = [255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize];
    let (r, g, b) = (x * 255 / (W - 1), y * 255 / (H - 1), ((x ^ y) * 16) & 255);
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn main() {
    let mut source = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in source.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(i as i32 % W, i as i32 / W));
    }
    let context = FilterContext { foreground: Color::rgb(20, 40, 200), background: Color::rgba(250, 240, 210, 230), seed: 7 };
    for f in filters::all() {
        let values = f.defaults();
        black_box(f.apply(&source, &values, &context));
        const RUNS: u32 = 3;
        let start = Instant::now();
        for _ in 0..RUNS {
            black_box(f.apply(&source, &values, &context));
        }
        println!("{}|{}: {:.1} ms", f.category, f.name, start.elapsed().as_secs_f64() * 1000.0 / RUNS as f64);
    }
    // What a library smart filter adds around its effect: the straight copy and the premultiplied result.
    let start = Instant::now();
    for _ in 0..3 {
        black_box(library_effects::premultiply(&library_effects::unpremultiply(&source)));
    }
    println!("Library round trip: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0 / 3.0);
}
