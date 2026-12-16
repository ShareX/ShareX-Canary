//! Times flattening a four-layer document at a few sizes, and three Image menu transforms:
//! `cargo run --release -p sharex-photo-editor --example bench_compositor`.

use std::time::Instant;

use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Color, Layer, LayerBlendMode, Mask, PhotoDocument, PointI, ResampleMethod, Surface, color, compositor, transforms};

fn pattern(kind: i32, x: i32, y: i32, w: i32, h: i32) -> u32 {
    let (a, r, g, b) = match kind {
        0 => ([255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize], x * 255 / (w - 1), y * 255 / (h - 1), ((x ^ y) * 16) & 255),
        1 => ([255, 180, 90, 255, 30][((x + 2 * y) % 5) as usize], 255 - x * 255 / (w - 1), (x * y * 7) & 255, y * 255 / (h - 1)),
        _ => ([255, 230, 140][((x + y) % 3) as usize], (x * 47) & 255, 255 - y * 255 / (h - 1), (x * y * 13) & 255),
    };
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn raster(name: &str, kind: i32, w: i32, h: i32) -> Layer {
    let mut pixmap = Pixmap::new(w as u32, h as u32).unwrap();
    for (i, px) in pixmap.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(kind, i as i32 % w, i as i32 / w, w, h));
    }
    Layer::raster(name, Surface::from_pixmap(pixmap), PointI::default())
}

fn main() {
    for size in [512, 1920, 4000] {
        let (w, h) = (size, size * 9 / 16);
        let mut doc = PhotoDocument::with_options(w, h, 72.0, false, None);
        let root = doc.root().id();
        doc.add_to_group(root, raster("Base", 0, w, h), None);
        let mut two = raster("Two", 1, w, h);
        two.opacity = 0.7;
        doc.add_to_group(root, two, None);
        let mut three = raster("Three", 2, w, h);
        three.blend_mode = LayerBlendMode::Multiply;
        doc.add_to_group(root, three, None);
        let mut four = raster("Four", 1, w, h);
        four.blend_mode = LayerBlendMode::LinearBurn;
        four.mask = Some(Mask::from_data(w, h, (0..w * h).map(|i| ((i % w + i / w) * 255 / (w + h - 2)) as u8).collect()));
        doc.add_to_group(root, four, None);
        let _ = compositor::flatten(&doc);
        let runs = 5;
        let start = Instant::now();
        for _ in 0..runs {
            let _ = compositor::flatten(&doc);
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / runs as f64;
        println!("{w}x{h}: {ms:.1} ms per flatten (4 layers: Normal, 70% Normal, Multiply, Linear Burn with a mask)");
    }
    // Image menu transforms of a 1920 x 1080 document with one pixel layer and a layer mask.
    type Transform = fn(&mut PhotoDocument);
    let cases: [(&str, Transform); 3] = [
        ("rotate 30 degrees", |d| transforms::rotate(d, 30.0, Color::WHITE)),
        ("resize to half, bicubic", |d| transforms::resize_image(d, 960, 540, ResampleMethod::Bicubic, None)),
        ("flip horizontally", |d| transforms::flip(d, true)),
    ];
    for (name, transform) in cases {
        let runs = 3;
        let mut total = 0.0;
        for i in 0..=runs {
            let (w, h) = (1920, 1080);
            let mut doc = PhotoDocument::with_options(w, h, 72.0, false, None);
            let root = doc.root().id();
            let mut layer = raster("Base", 0, w, h);
            layer.mask = Some(Mask::from_data(w, h, (0..w * h).map(|i| ((i % w + i / w) * 255 / (w + h - 2)) as u8).collect()));
            doc.add_to_group(root, layer, None);
            let start = Instant::now();
            transform(&mut doc);
            if i > 0 {
                total += start.elapsed().as_secs_f64() * 1000.0;
            }
        }
        println!("1920x1080 {name}: {:.1} ms", total / runs as f64);
    }
}
