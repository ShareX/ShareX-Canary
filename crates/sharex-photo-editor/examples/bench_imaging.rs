//! Times the imaging operations on a 1920 x 1080 layer:
//! `cargo run --release -p sharex-photo-editor --example bench_imaging`.

use std::hint::black_box;
use std::time::Instant;

use sharex_photo_editor::imaging::{SelectionMode, color_math as cm, image_ops, mask_ops};
use sharex_photo_editor::tiny_skia::{PathBuilder, Pixmap};
use sharex_photo_editor::{ColorLut, FillType, Mask, PointI, RectI, color};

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

fn main() {
    let soft = Mask::from_data(W, H, (0..W * H).map(|i| if i % W < W / 2 { 255 } else { ((i / W) * 255 / (H - 1)) as u8 }).collect());
    let disc = PathBuilder::from_circle(960.0, 540.0, 400.0).unwrap();
    let disc_mask = mask_ops::from_path(Some(&disc), FillType::Winding, W, H, true);
    let mut surface = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in surface.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(i as i32 % W, i as i32 / W));
    }
    time("MaskOps.FromPath (disc, antialiased)", || drop(black_box(mask_ops::from_path(Some(&disc), FillType::Winding, W, H, true))));
    time("MaskOps.Combine (intersect)", || drop(black_box(mask_ops::combine(Some(&soft), &disc_mask, SelectionMode::Intersect))));
    time("MaskOps.Blur (radius 10)", || {
        let mut m = soft.deep_clone();
        mask_ops::blur(m.make_mut(), 10.0);
        black_box(m);
    });
    time("MaskOps.Morph (grow 5)", || drop(black_box(mask_ops::morph(&disc_mask, 5.0))));
    time("MaskOps.Morph (shrink 5)", || drop(black_box(mask_ops::morph(&disc_mask, -5.0))));
    time("MaskOps.Smooth (radius 2)", || drop(black_box(mask_ops::smooth(&disc_mask, 2.0))));
    time("MaskOps.TraceOutline (disc)", || drop(black_box(mask_ops::trace_outline(disc_mask.as_data(), 400_000))));
    time("MaskOps.ToPath (disc)", || drop(black_box(mask_ops::to_path(disc_mask.as_data(), 0.75))));
    time("ImageOps.Rotate (30 degrees)", || drop(black_box(image_ops::rotate(&surface, 30.0, None))));
    time("ImageOps.ExtractMasked (whole layer)", || drop(black_box(image_ops::extract_masked(&surface, PointI::new(0, 0), &soft, RectI::new(0, 0, W, H)))));
    let pixels = image_ops::to_premul_array(&surface);
    time("ColorMath HSL round trip (every pixel)", || {
        let mut sum = 0f32;
        for &p in &pixels {
            let (r, g, b, _) = cm::unpack(p);
            let (h, s, l) = cm::rgb_to_hsl(r, g, b);
            sum += cm::hsl_to_rgb(h, s, l).0;
        }
        black_box(sum);
    });
    time("ColorMath Lab round trip (every pixel)", || {
        let mut sum = 0f32;
        for &p in &pixels {
            let (r, g, b, _) = cm::unpack(p);
            let (l, a, bb) = cm::rgb_to_lab(r, g, b);
            sum += cm::lab_to_rgb(l, a, bb).0;
        }
        black_box(sum);
    });
    let cube = std::env::temp_dir().join("sxpe-bench-33-rs.cube");
    let mut text = String::from("LUT_3D_SIZE 33\n");
    for b in 0..33 {
        for g in 0..33 {
            for r in 0..33 {
                text += &format!("{} {} {}\n", r as f32 / 32.0, g as f32 / 32.0 * 0.9, (b as f32 / 32.0).sqrt());
            }
        }
    }
    std::fs::write(&cube, text).unwrap();
    time("ColorLut.Load (33-point .cube)", || drop(black_box(ColorLut::load(&cube).unwrap())));
    let lut = ColorLut::load(&cube).unwrap();
    let sampler = lut.sampler().unwrap();
    time("ColorLut.Sample (every pixel, 33 points)", || {
        let mut sum = 0f32;
        for &p in &pixels {
            let (r, g, b, _) = cm::unpack(p);
            sum += sampler.sample(r, g, b).0;
        }
        black_box(sum);
    });
}
