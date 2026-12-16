//! Times the retouching algorithms on a 1920 x 1080 layer:
//! `cargo run --release -p sharex-photo-editor --example bench_retouch`. Each time is the best of three (one for the
//! slow ones) after a first run.

use std::time::Instant;

use sharex_photo_editor::imaging::inpainting;
use sharex_photo_editor::imaging::retouch::{self, LiveWire};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Mask, Point, PointI, RectI, color};

const W: i32 = 1920;
const H: i32 = 1080;

fn pattern(kind: i32, x: i32, y: i32) -> u32 {
    let (a, r, g, b) = match kind {
        0 => ([255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize], x * 255 / (W - 1), y * 255 / (H - 1), ((x ^ y) * 16) & 255),
        _ => ([255, 230, 140][((x + y) % 3) as usize], (x * 47) & 255, 255 - y * 255 / (H - 1), (x * y * 13) & 255),
    };
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn image_of(value: impl Fn(i32, i32) -> u32) -> Pixmap {
    let mut p = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in p.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, value(i as i32 % W, i as i32 / W));
    }
    p
}

fn scene(x: i32, y: i32) -> u32 {
    let (dx, dy) = (x - W / 3, y - H / 2);
    if dx * dx + dy * dy < (W / 5) * (W / 5) {
        return 0xFF2040C0;
    }
    if x > W * 3 / 5 && x < W * 4 / 5 && y > H / 4 && y < H / 2 {
        return 0xFFE0D020;
    }
    pattern(2, x, y)
}

fn disc(cx: f32, cy: f32, radius: f32) -> Mask {
    let data = (0..W * H)
        .map(|i| {
            let (x, y) = ((i % W) as f32, (i / W) as f32);
            let d = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
            (((radius - d) * 64.0) as i32).clamp(0, 255) as u8
        })
        .collect();
    Mask::from_data(W, H, data)
}

fn time(name: &str, runs: u32, mut run: impl FnMut()) {
    run();
    let mut best = f64::MAX;
    for _ in 0..runs {
        let start = Instant::now();
        run();
        best = best.min(start.elapsed().as_secs_f64() * 1000.0);
    }
    println!("{name}: {best:.1} ms");
}

fn main() {
    let image = image_of(|x, y| pattern(0, x, y));
    let other = image_of(|x, y| pattern(2, x, y));
    let scene = image_of(scene);
    let heal = disc(900.0, 500.0, 60.0);
    time("poisson blend, 120 px disc", 3, || {
        let mut t = image.clone();
        retouch::poisson_blend(&mut t, &other, &heal, None);
    });
    time("live wire", 3, || {
        LiveWire::new(&scene);
    });
    let wire = LiveWire::new(&scene);
    time("live wire path, 400 px", 3, || {
        wire.find_path(PointI::new(500, 300), PointI::new(900, 600), 24);
    });
    time("object selection, 800 x 600", 1, || {
        retouch::select_object(&scene, RectI::new(300, 200, 1100, 800));
    });
    time("quick selection", 1, || {
        retouch::quick_select(&scene, &[Point::new(640.0, 540.0), Point::new(660.0, 560.0)], 20.0, &wire);
    });
    let hole = disc(900.0, 500.0, 30.0);
    time("content-aware fill, 60 px disc", 1, || {
        let mut t = image.clone();
        inpainting::fill(&mut t, &hole, 3, None, None).unwrap();
    });
}
