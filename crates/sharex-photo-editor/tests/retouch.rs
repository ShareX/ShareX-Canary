//! Retouching and Content-Aware Fill against goldens written from the C# core: the same inputs here, compared with
//! `retouch.bin` and `retouch.txt`.

mod common;

use std::collections::HashMap;
use std::fmt::Write;

use common::*;
use sharex_photo_editor::imaging::inpainting::{self, FillError};
use sharex_photo_editor::imaging::retouch::{self, LiveWire};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Mask, Point, PointI, RectI, color};

fn mask_of(w: i32, h: i32, value: impl Fn(i32, i32) -> u8) -> Mask {
    Mask::from_data(w, h, (0..w * h).map(|i| value(i % w, i / w)).collect())
}

fn image_of(w: i32, h: i32, value: impl Fn(i32, i32) -> u32) -> Pixmap {
    let mut p = Pixmap::new(w as u32, h as u32).unwrap();
    for (i, px) in p.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, value(i as i32 % w, i as i32 / w));
    }
    p
}

fn rect(x: i32, y: i32, l: i32, t: i32, r: i32, b: i32) -> u8 {
    if x >= l && x < r && y >= t && y < b { 255 } else { 0 }
}

/// A soft-edged disc's coverage at a pixel.
fn disc(x: i32, y: i32, cx: f32, cy: f32, radius: f32) -> u8 {
    let d = ((x as f32 - cx) * (x as f32 - cx) + (y as f32 - cy) * (y as f32 - cy)).sqrt();
    (((radius - d) * 64.0) as i32).clamp(0, 255) as u8
}

/// A pixel of a test scene: a disc and a box over a pattern or a plain background.
fn scene(kind: i32, x: i32, y: i32, w: i32, h: i32) -> u32 {
    let (dx, dy) = (x - w / 3, y - h / 2);
    if dx * dx + dy * dy < (w / 5) * (w / 5) {
        return 0xFF2040C0;
    }
    if x > w * 3 / 5 && x < w * 4 / 5 && y > h / 4 && y < h / 2 {
        return 0xFFE0D020;
    }
    if kind == 0 { pattern(2, x, y, w, h) } else { 0xFFF4F4F0 }
}

/// A pixel of a red-eye test image: two red pupils on skin.
fn eyes(x: i32, y: i32) -> u32 {
    for (cx, cy) in [(12, 14), (34, 15)] {
        let d = (x - cx) * (x - cx) + (y - cy) * (y - cy);
        if d < 25 {
            return 0xFFD01818;
        }
        if d < 49 {
            return 0xFFC06060;
        }
    }
    0xFFE0B090
}

/// The gradient C# printed on a `gradient…` line.
fn csharp_gradient(text: &str, label: &str) -> Vec<f32> {
    let line = text.lines().find(|l| l.split(' ').next() == Some(label)).unwrap_or_else(|| panic!("no {label}"));
    line.split(' ').skip(1).map(float).collect()
}

fn points(path: &[PointI]) -> String {
    path.iter().map(|p| format!("{},{}", p.x, p.y)).collect::<Vec<_>>().join(" ")
}

type Blend = (&'static str, i32, i32, fn(i32, i32) -> u8, Option<RectI>);
type Fill = (&'static str, i32, i32, i32, fn(i32, i32) -> u8, i32, Option<fn(i32, i32) -> bool>);

/// Runs every case: the images and masks by name, and the text C# wrote to `retouch.txt` except the gradients.
fn run() -> (HashMap<String, Vec<u8>>, String) {
    let mut images = HashMap::new();
    let mut text = String::new();

    let blends: [Blend; 7] = [
        ("rect", 40, 32, |x, y| rect(x, y, 8, 6, 30, 26), None),
        ("disc", 40, 32, |x, y| disc(x, y, 20.0, 15.0, 9.5), None),
        ("limited", 40, 32, |x, y| rect(x, y, 8, 6, 30, 26), Some(RectI::new(12, 0, 22, 32))),
        ("edge", 40, 32, |x, y| rect(x, y, 0, 0, 14, 32), None),
        ("empty", 40, 32, |_, _| 0, None),
        ("large", 80, 64, |x, y| rect(x, y, 5, 5, 75, 60), None),
        ("largeDisc", 90, 70, |x, y| disc(x, y, 44.0, 36.0, 30.0), None),
    ];
    for (name, w, h, m, limit) in blends {
        let (mut target, source) = (pixmap(0, w, h), pixmap(2, w, h));
        retouch::poisson_blend(&mut target, &source, &mask_of(w, h, m), limit);
        images.insert(format!("poisson/{name}"), target.data().to_vec());
    }

    let wire = LiveWire::new(&image_of(48, 40, |x, y| scene(0, x, y, 48, 40)));
    for (x, y, r) in [(16, 20, 4), (5, 5, 3), (30, 12, 6), (0, 0, 2), (47, 39, 5), (16, 12, 0)] {
        let s = wire.snap(PointI::new(x, y), r);
        writeln!(text, "snap {x},{y},{r}: {},{}", s.x, s.y).unwrap();
    }
    for (x0, y0, x1, y1, m) in [(6, 20, 26, 20, 24), (16, 8, 16, 32, 24), (30, 10, 38, 22, 4), (2, 2, 45, 37, 24), (-5, 50, 10, 10, 24), (20, 20, 20, 20, 24), (8, 30, 40, 6, 0)] {
        let path = wire.find_path(PointI::new(x0, y0), PointI::new(x1, y1), m);
        writeln!(text, "path {x0},{y0},{x1},{y1},{m}: {}", points(&path)).unwrap();
    }

    for kind in [0, 1] {
        let image = image_of(48, 40, |x, y| scene(kind, x, y, 48, 40));
        for (name, r) in [
            ("disc", RectI::new(4, 8, 28, 34)),
            ("all", RectI::new(0, 0, 48, 40)),
            ("square", RectI::new(26, 6, 42, 24)),
            ("thin", RectI::new(10, 10, 12, 30)),
            ("outside", RectI::new(-10, -10, 20, 15)),
        ] {
            images.insert(format!("mask/object{kind}/{name}"), retouch::select_object(&image, r).data().to_vec());
        }
        images.insert(format!("mask/subject{kind}"), retouch::select_subject(&image).data().to_vec());
        let edges = LiveWire::new(&image);
        let strokes: [(&str, Vec<Point>, f32); 5] = [
            ("dot", vec![Point::new(16.5, 20.5)], 3.0),
            ("stroke", vec![Point::new(12.0, 18.0), Point::new(16.0, 20.0), Point::new(20.0, 22.0)], 4.0),
            ("background", vec![Point::new(40.0, 34.0), Point::new(44.0, 30.0)], 2.5),
            ("edge", vec![Point::new(0.0, 0.0)], 5.0),
            ("none", vec![], 5.0),
        ];
        for (name, stroke, radius) in strokes {
            images.insert(format!("mask/quick{kind}/{name}"), retouch::quick_select(&image, &stroke, radius, &edges).data().to_vec());
        }
    }

    for (name, ox, oy, area, pupil, darken) in [
        ("both", 0, 0, RectI::new(0, 0, 48, 30), 50.0, 50.0),
        ("left", 0, 0, RectI::new(4, 6, 20, 22), 50.0, 80.0),
        ("offset", 3, -2, RectI::new(7, 4, 23, 20), 100.0, 20.0),
        ("small", 0, 0, RectI::new(8, 10, 16, 18), 5.0, 100.0),
        ("outside", 0, 0, RectI::new(60, 60, 70, 70), 50.0, 50.0),
    ] {
        let mut image = image_of(48, 30, eyes);
        retouch::remove_red_eye(&mut image, PointI::new(ox, oy), area, pupil, darken);
        images.insert(format!("redeye/{name}"), image.data().to_vec());
    }

    let fills: [Fill; 10] = [
        ("rect", 0, 64, 56, |x, y| rect(x, y, 24, 20, 36, 30), 3, None),
        ("disc", 1, 64, 56, |x, y| disc(x, y, 30.0, 28.0, 7.5), 3, None),
        ("patch2", 2, 64, 56, |x, y| rect(x, y, 20, 16, 30, 40), 2, None),
        ("filtered", 0, 64, 56, |x, y| rect(x, y, 24, 20, 36, 30), 3, Some(|x, _| x < 32)),
        ("edge", 1, 64, 56, |x, y| rect(x, y, 0, 10, 10, 30), 3, None),
        ("large", 2, 110, 96, |x, y| disc(x, y, 55.0, 48.0, 20.0), 3, None),
        ("thin", 0, 30, 20, |x, y| rect(x, y, 12, 0, 15, 20), 3, None),
        ("faint", 0, 64, 56, |x, y| rect(x, y, 24, 20, 36, 30) / 2, 3, None),
        ("whole", 0, 20, 16, |_, _| 255, 3, None),
        ("noSource", 0, 64, 56, |x, y| rect(x, y, 24, 20, 36, 30), 3, Some(|_, _| false)),
    ];
    for (name, kind, w, h, m, patch, filter) in fills {
        let mut image = pixmap(kind, w, h);
        let mut reported = Vec::new();
        let mut report = |v: f32| reported.push(v);
        let filter_fn = filter.map(|f| move |x: i32, y: i32| f(x, y));
        let source: Option<&dyn Fn(i32, i32) -> bool> = filter_fn.as_ref().map(|f| f as &dyn Fn(i32, i32) -> bool);
        let result = inpainting::fill(&mut image, &mask_of(w, h, m), patch, source, Some(&mut report));
        images.insert(format!("fill/{name}"), image.data().to_vec());
        // C# throws a null reference where this returns `NoSource`.
        let result = match result {
            Ok(()) => "ok",
            Err(FillError::NoSource) => "NullReferenceException",
        };
        writeln!(text, "fill {name}: {result} progress={}", reported.iter().map(|&v| bits(v)).collect::<Vec<_>>().join(",")).unwrap();
    }
    (images, text)
}

#[test]
fn retouching_matches_csharp() {
    let golden_text = read_text("retouch.txt");
    let (images, text) = run();
    let goldens = read_pixels("retouch.bin");
    assert_eq!(goldens.len(), images.len(), "number of images");
    let (mut exact, mut failures, mut report) = (0, Vec::new(), String::new());
    for (name, g) in &goldens {
        let actual = images.get(name).unwrap_or_else(|| panic!("no Rust result for {name}"));
        let d = diff(actual, &g.rgba);
        if d.max == 0 {
            exact += 1;
        } else {
            writeln!(report, "{name}: max {} in {} values", d.max, d.channels).unwrap();
            failures.push(name.clone());
        }
    }
    println!("retouch.bin: {exact} of {} exact\n{report}", goldens.len());
    assert!(failures.is_empty(), "retouch.bin: {failures:?}");
    let expected: Vec<&str> = golden_text.lines().filter(|l| !l.starts_with("gradient")).collect();
    let actual: Vec<&str> = text.lines().collect();
    assert_eq!(actual, expected);
}

/// The live wire's gradient, a Sobel filter after a 1.5 px Gaussian blur, to the bit.
#[test]
fn the_live_wire_gradient_matches_csharp() {
    let golden_text = read_text("retouch.txt");
    for (label, kind) in [("gradient", 0), ("gradient0", 0), ("gradient1", 1)] {
        let expected = csharp_gradient(&golden_text, label);
        let wire = LiveWire::new(&image_of(48, 40, |x, y| scene(kind, x, y, 48, 40)));
        for y in 0..40 {
            for x in 0..48 {
                assert_eq!(bits(wire.gradient_at(x, y)), bits(expected[(y * 48 + x) as usize]), "{label} at {x},{y}");
            }
        }
    }
}
