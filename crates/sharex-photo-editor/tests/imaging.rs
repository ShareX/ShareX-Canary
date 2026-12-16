//! Parity tests for the imaging port's first part (PE-03 part 1): `ColorMath`, `ColorLut`, `ImageOps` and `MaskOps`,
//! against goldens written from the C# core.
//!
//! Text goldens are compared token by token: integers exactly, floats (written as `f` and their bits) within a
//! number of ULPs per case, which the test prints.

mod common;

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

use common::*;
use sharex_photo_editor::imaging::{color_math as cm, image_ops, mask_ops};
use sharex_photo_editor::imaging::{LutError, SelectionMode};
use sharex_photo_editor::tiny_skia::{Path as SkPath, PathBuilder, Pixmap};
use sharex_photo_editor::{Color, ColorLut, FillType, Mask, PointI, RectI};

const CHANNEL: [f32; 9] = [0.0, 0.0031, 0.04, 0.1, 0.25, 0.5, 0.73, 0.9, 1.0];

#[test]
fn color_math_matches_csharp() {
    let mut s = String::new();
    for r in CHANNEL {
        for g in CHANNEL {
            for b in CHANNEL {
                let (h, sat, l) = cm::rgb_to_hsl(r, g, b);
                let (r1, g1, b1) = cm::hsl_to_rgb(h, sat, l);
                let (hv, sv, v) = cm::rgb_to_hsv(r, g, b);
                let (r2, g2, b2) = cm::hsv_to_rgb(hv, sv, v);
                let (ll, la, lb) = cm::rgb_to_lab(r, g, b);
                let (r3, g3, b3) = cm::lab_to_rgb(ll, la, lb);
                writeln!(
                    s,
                    "rgb {} hsl {} back {} hsv {} back {} lab {} back {} lum {}",
                    bits_all(&[r, g, b]),
                    bits_all(&[h, sat, l]),
                    bits_all(&[r1, g1, b1]),
                    bits_all(&[hv, sv, v]),
                    bits_all(&[r2, g2, b2]),
                    bits_all(&[ll, la, lb]),
                    bits_all(&[r3, g3, b3]),
                    bits(cm::luminance(r, g, b))
                )
                .unwrap();
            }
        }
    }
    for h in [-30.0f32, 0.0, 59.9, 120.0, 359.99, 360.0, 725.0, -725.5] {
        for sat in [0.0f32, 0.4, 1.0] {
            let (r, g, b) = cm::hsl_to_rgb(h, sat, 0.35);
            let (r2, g2, b2) = cm::hsv_to_rgb(h, sat, 0.8);
            writeln!(
                s,
                "hue {} hsl {} hsv {} fromHsv {} fromHsl {}",
                bits_all(&[h, sat]),
                bits_all(&[r, g, b]),
                bits_all(&[r2, g2, b2]),
                c(cm::from_hsv(h, sat, 0.8, 200)),
                c(cm::from_hsl(h, sat, 0.35, 255))
            )
            .unwrap();
        }
    }
    for (l, a, b) in [(50.0f32, 120.0f32, -90.0f32), (100.0, 0.0, 0.0), (0.0, 0.0, 0.0), (70.0, -128.0, 127.0), (5.0, 60.0, 60.0)] {
        let (r, g, bb) = cm::lab_to_rgb(l, a, b);
        writeln!(s, "labToRgb {} {}", bits_all(&[l, a, b]), bits_all(&[r, g, bb])).unwrap();
    }
    for i in -10..=265 {
        let v = i as f32 / 255.0;
        writeln!(s, "linear {} {} {}", bits(v), bits(cm::to_linear(v)), bits(cm::from_linear(v))).unwrap();
    }
    for kind in 0..3 {
        for y in 0..SIZE {
            for x in 0..SIZE {
                let p = pattern(kind, x, y, SIZE, SIZE);
                let (r, g, b, a) = cm::unpack(p);
                writeln!(s, "pixel {p:08x} {} {} {:08x}", c(cm::to_color(p)), bits_all(&[r, g, b, a]), cm::from_color(cm::to_color(p))).unwrap();
            }
        }
    }
    // Lab and the sRGB curves go through `powf` and `cbrt`. On Windows both sides call the same C runtime and match
    // exactly; glibc's differ in the last bits.
    // Lab channels run to about 100, so 1e-4 is a few ULPs there and far below a level (1/255) in sRGB.
    let pow = Tol { ulps: 16, abs: 1e-4 };
    compare_text("imaging_color.txt", &s, &|line| if line.starts_with("rgb") || line.starts_with("linear") || line.starts_with("labToRgb") { pow } else { EXACT });
}

fn dotnet_type(e: &LutError) -> &'static str {
    match e {
        LutError::Io(_) => "IOException",
        LutError::Format(_) => "FormatException",
        LutError::Overflow => "OverflowException",
        LutError::MissingValue => "IndexOutOfRangeException",
        _ => "InvalidDataException",
    }
}

#[test]
fn color_lut_matches_csharp() {
    let golden = read_text("imaging_lut.txt");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/lut");
    let names: Vec<&str> = golden.lines().filter(|l| !l.starts_with("  ")).map(|l| l.split(':').next().unwrap()).collect();
    assert!(names.len() > 20);
    let mut s = String::new();
    let points = [-0.2f32, 0.0, 0.13, 0.5, 0.77, 1.0, 1.6];
    for name in names {
        match ColorLut::load(&folder.join(name)) {
            Err(e) => writeln!(s, "{name}: {} {e}", dotnet_type(&e)).unwrap(),
            Ok(lut) => {
                writeln!(s, "{name}: {} size={} data={} min={} max={}", lut.name, lut.size, hash(&lut.data), bits_all(&lut.domain_min), bits_all(&lut.domain_max)).unwrap();
                let sampler = lut.sampler().expect("a loaded table samples");
                for r in points {
                    for g in points {
                        for b in points {
                            let (rr, gg, bb) = sampler.sample(r, g, b);
                            writeln!(s, "  {} {}", bits_all(&[r, g, b]), bits_all(&[rr, gg, bb])).unwrap();
                        }
                    }
                }
            }
        }
    }
    compare_text("imaging_lut.txt", &s, &|_| EXACT);
}

/// The test path of a case, by index.
fn path_case(index: i32) -> SkPath {
    let mut p = PathBuilder::new();
    match index {
        0 => {
            p.move_to(2.5, 3.25);
            p.line_to(12.75, 3.25);
            p.line_to(12.75, 11.5);
            p.line_to(2.5, 11.5);
        }
        1 => {
            p.move_to(8.0, 1.0);
            p.line_to(14.6, 13.3);
            p.line_to(1.2, 10.1);
        }
        2 => {
            p.move_to(8.0, 0.5);
            p.line_to(10.6, 14.2);
            p.line_to(0.9, 5.4);
            p.line_to(15.1, 5.6);
            p.line_to(5.2, 14.6);
        }
        3 => {
            let (cx, cy, r) = (8.3f32, 7.6f32, 5.4f32);
            let k = 0.5522847 * r;
            p.move_to(cx + r, cy);
            p.cubic_to(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
            p.cubic_to(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
            p.cubic_to(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
            p.cubic_to(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
        }
        4 => {
            p.move_to(1.0, 1.0);
            p.line_to(15.0, 2.0);
            p.line_to(15.0, 2.4);
        }
        5 => {
            p.move_to(-0.6923077, 10.347826);
            p.cubic_to(9.307693, 0.347826, 29.636364, 15.166667, 35.636364, 13.347826);
            p.line_to(30.166666, 22.363636);
            p.line_to(23.636364, 32.347824);
        }
        6 => {
            p.move_to(-5.0, -3.0);
            p.line_to(20.5, 4.25);
            p.line_to(37.0, -2.0);
            p.line_to(30.3, 40.0);
            p.line_to(-4.0, 28.6);
        }
        _ => {
            for i in 0..40 {
                let angle = i as f32 * std::f32::consts::PI * 2.0 / 40.0;
                let radius = if i % 2 == 0 { 21.3 } else { 12.7 };
                let (x, y) = (16.2 + radius * angle.cos(), 15.7 + radius * angle.sin());
                if i == 0 {
                    p.move_to(x, y);
                } else {
                    p.line_to(x, y);
                }
            }
        }
    }
    p.close();
    p.finish().unwrap()
}

fn path_size(index: i32) -> i32 {
    if index >= 5 { 32 } else { SIZE }
}

const PATH_FILLS: [(i32, FillType); 14] = [
    (0, FillType::Winding),
    (1, FillType::Winding),
    (2, FillType::Winding),
    (2, FillType::EvenOdd),
    (2, FillType::InverseWinding),
    (2, FillType::InverseEvenOdd),
    (3, FillType::Winding),
    (3, FillType::InverseEvenOdd),
    (4, FillType::Winding),
    (5, FillType::Winding),
    (6, FillType::Winding),
    (6, FillType::InverseWinding),
    (7, FillType::Winding),
    (7, FillType::EvenOdd),
];

fn mask_hash(m: &Mask) -> String {
    hash(m.data())
}

fn pt(p: sharex_photo_editor::Point) -> String {
    format!("{},{}", p.x, p.y)
}

/// What C# wrote for the operation cases: the images, the masks (by name) and the text.
fn ops_cases() -> (HashMap<String, Pixmap>, HashMap<String, Mask>, String) {
    let mut images = HashMap::new();
    let mut masks = HashMap::new();
    let mut s = String::new();

    let source = pixmap(0, 13, 9);
    images.insert("flip/h".to_string(), image_ops::flip(&source, true));
    images.insert("flip/v".to_string(), image_ops::flip(&source, false));
    for degrees in [30.0f32, -45.0, 90.0, 180.0, 12.5, 271.0] {
        for background in [None, Some(Color::rgba(40, 90, 200, 160))] {
            let (rotated, offset) = image_ops::rotate(&source, degrees, background);
            let name = format!("rotate/{degrees}/{}", if background.is_none() { "clear" } else { "fill" });
            writeln!(s, "{name} {}x{} offset {}", rotated.width(), rotated.height(), bits_all(&[offset.x, offset.y])).unwrap();
            images.insert(name, rotated);
        }
    }
    let source = pixmap(1, 10, 12);
    images.insert("extract/inside".into(), image_ops::extract_masked(&source, PointI::new(3, -2), &mask(0), RectI::new(-2, 1, 14, 17)));
    images.insert("extract/offset".into(), image_ops::extract_masked(&source, PointI::new(-4, 5), &mask(1), RectI::new(2, 2, 9, 20)));
    for (name, rect, offset) in [("all", RectI::new(0, 0, 16, 16), PointI::new(1, 2)), ("part", RectI::new(-3, 4, 9, 30), PointI::new(-2, 1))] {
        let mut target = pixmap(2, SIZE, SIZE);
        image_ops::erase_masked(&mut target, offset, &mask(1), rect);
        images.insert(format!("erase/{name}"), target);
    }
    images.insert("maskToGray".into(), image_ops::mask_to_gray(&mask(0)));
    let source = pixmap(0, SIZE, SIZE);
    images.insert("toMask/alpha".into(), image_ops::mask_to_gray(&image_ops::to_mask(&source, true)));
    images.insert("toMask/luminance".into(), image_ops::mask_to_gray(&image_ops::to_mask(&source, false)));
    for (x, y) in [(0, 0), (5, 7), (15, 15), (-1, 3), (8, 20), (17, 0)] {
        for size in [1, 2, 3, 5, 11] {
            writeln!(s, "sample {x},{y} {size}: {}", c(image_ops::sample_average(&source, x, y, size))).unwrap();
        }
    }
    for threshold in [-1, 0, 100, 200, 254, 255] {
        let b = image_ops::opaque_bounds_above(&source, threshold);
        let mb = image_ops::mask_bounds_above(blobs().as_data(), threshold);
        writeln!(s, "bounds {threshold}: {},{},{},{} mask {},{},{},{}", b.left, b.top, b.right, b.bottom, mb.left, mb.top, mb.right, mb.bottom).unwrap();
    }

    for (index, fill) in PATH_FILLS {
        for aa in [true, false] {
            let path = path_case(index);
            masks.insert(format!("fromPath/{index}/{}/{}", fill.id(), if aa { "aa" } else { "aliased" }), mask_ops::from_path(Some(&path), fill, path_size(index), path_size(index), aa));
        }
    }
    masks.insert("fromPath/empty".into(), mask_ops::from_path(None, FillType::Winding, SIZE, SIZE, true));
    masks.insert("fromPath/emptyInverse".into(), mask_ops::from_path(None, FillType::InverseWinding, SIZE, SIZE, true));
    for r in [RectI::new(2, 3, 9, 14), RectI::new(-4, -2, 5, 30), RectI::new(20, 0, 30, 5)] {
        masks.insert(format!("fromRect/{},{},{},{}", r.left, r.top, r.right, r.bottom), mask_ops::from_rect(r, SIZE, SIZE));
    }
    let small = mask_sized(1, 12, 10);
    for mode in SelectionMode::ALL {
        masks.insert(format!("combine/{}", mode.id()), mask_ops::combine(Some(&mask(0)), &mask(1), mode).unwrap());
        masks.insert(format!("combine/small/{}", mode.id()), mask_ops::combine(Some(&small), &mask(0), mode).unwrap());
        let none = mask_ops::combine(None, &mask(0), mode);
        writeln!(s, "combine none {}: {}", mode.id(), none.map_or("-".to_string(), |m| mask_hash(&m))).unwrap();
    }
    for radius in [0.0f32, 0.5, 1.0, 2.5, 7.0, 20.0] {
        let mut m = mask(1);
        mask_ops::blur(m.make_mut(), radius);
        masks.insert(format!("blur/{radius}"), m);
        let mut b = blobs();
        mask_ops::blur(b.make_mut(), radius);
        masks.insert(format!("blur/blobs/{radius}"), b);
    }
    for sigma in [0.1f32, 0.25, 0.5, 0.75, 1.0, 1.25, 2.5, 3.5, 5.0, 10.0, 33.3] {
        let join = |v: Vec<i32>| v.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(",");
        writeln!(s, "boxes {}: {} {}", bits(sigma), join(mask_ops::boxes_for_gauss(sigma, 3)), join(mask_ops::boxes_for_gauss(sigma, 2))).unwrap();
    }
    for to_selected in [true, false] {
        for threshold in [128u8, 200, 1] {
            let d = mask_ops::distance_transform(blobs().as_data(), to_selected, threshold);
            let bytes: Vec<u8> = d.iter().flat_map(|v| v.to_le_bytes()).collect();
            writeln!(s, "distance {} {threshold}: {}", if to_selected { "True" } else { "False" }, hash(&bytes)).unwrap();
        }
    }
    for radius in [0.3f32, -0.4, 1.0, 2.0, -2.0, 3.7, -3.7, 5.5] {
        masks.insert(format!("morph/{radius}"), mask_ops::morph(&blobs(), radius));
        masks.insert(format!("morph/soft/{radius}"), mask_ops::morph(&mask(1), radius));
    }
    for width in [1.0f32, 2.0, 5.0] {
        masks.insert(format!("border/{width}"), mask_ops::border(&blobs(), width));
    }
    for radius in [0.5f32, 1.0, 2.5] {
        masks.insert(format!("smooth/{radius}"), mask_ops::smooth(&blobs(), radius));
    }
    for level in [1u8, 128, 255] {
        let mut m = mask(0);
        mask_ops::threshold(m.make_mut(), level);
        masks.insert(format!("threshold/{level}"), m);
    }
    for max in [400_000usize, 5, 0] {
        let segments = mask_ops::trace_outline(blobs().as_data(), max);
        let list: Vec<String> = segments.iter().map(|(a, b)| format!("{}-{}", pt(*a), pt(*b))).collect();
        writeln!(s, "outline {max}: {} {}", segments.len(), list.join(" ")).unwrap();
    }
    for (name, m) in [("blobs", blobs()), ("soft", mask(1)), ("empty", Mask::new(5, 4, 0)), ("full", Mask::new(5, 4, 255))] {
        for contour in mask_ops::trace_contours(m.as_data()) {
            writeln!(s, "contour {name}: {}", contour.iter().map(|&p| pt(p)).collect::<Vec<_>>().join(" ")).unwrap();
        }
        for tolerance in [0.75f32, 1.5, 4.0] {
            let polygons = mask_ops::to_polygons(m.as_data(), tolerance);
            let path = mask_ops::to_path(m.as_data(), tolerance);
            // The path has each polygon's points, the closing repeat of the first merged into it.
            let anchors: Vec<_> = path.anchors().map(|a| a.point).collect();
            let open: Vec<_> = polygons.iter().flat_map(|p| p[..p.len() - 1].iter().copied()).collect();
            assert_eq!(anchors, open, "toPath {name} {tolerance}");
            let points: Vec<String> = polygons.into_iter().flatten().map(pt).collect();
            writeln!(s, "toPath {name} {tolerance}: {} {}", path.fill_type.id(), points.join(" ")).unwrap();
        }
    }
    for (w, h, ox, oy, fill) in [(20, 18, 2, 1, 0u8), (10, 8, -3, -5, 255), (16, 16, 0, 0, 7), (24, 20, 30, 2, 99)] {
        masks.insert(format!("reframe/{w}x{h}/{ox},{oy}/{fill}"), mask_ops::reframe(&mask(1), w, h, ox, oy, fill));
    }
    (images, masks, s)
}

/// The largest level difference and the number of differing values allowed for an image or mask case (`None`:
/// exact).
fn ops_tolerance(_name: &str) -> Option<(u8, usize)> {
    // Path masks go through Skia's own scan converters (`sharex_render::scan`), so every case is exact.
    None
}

#[test]
fn image_and_mask_ops_match_csharp() {
    let (images, masks, text) = ops_cases();
    compare_text("imaging_ops.txt", &text, &|_| EXACT);
    let goldens = read_pixels("imaging_ops.bin");
    assert_eq!(goldens.len(), images.len() + masks.len(), "number of cases");
    let (mut exact, mut report, mut failures) = (0, String::new(), Vec::new());
    for (name, g) in &goldens {
        let (w, h, data): (i32, i32, &[u8]) = match name.strip_prefix("mask/") {
            Some(key) => {
                let m = masks.get(key).unwrap_or_else(|| panic!("no Rust result for {name}"));
                (m.width(), m.height(), m.data())
            }
            None => {
                let p = images.get(name).unwrap_or_else(|| panic!("no Rust result for {name}"));
                (p.width() as i32, p.height() as i32, p.data())
            }
        };
        assert_eq!((w, h), (g.width, g.height), "{name}: size");
        let d = diff(data, &g.rgba);
        if d.max == 0 {
            exact += 1;
        } else {
            writeln!(report, "{name}: max {} in {} values", d.max, d.channels).unwrap();
        }
        let (allowed, count) = ops_tolerance(name).unwrap_or((0, 0));
        if d.max > allowed || d.channels > count {
            failures.push(format!("{name}: max {} in {} values, allowed {allowed} in {count}", d.max, d.channels));
        }
    }
    println!("imaging_ops.bin: {exact} of {} exact\n{report}", goldens.len());
    assert!(failures.is_empty(), "imaging_ops.bin:\n{}", failures.join("\n"));
}

#[test]
fn premultiplied_array_reads_every_pixel() {
    let source = pixmap(2, 5, 3);
    let values = image_ops::to_premul_array(&source);
    assert_eq!(values.len(), 15);
    assert_eq!(values[7], pattern(2, 2, 1, 5, 3));
    assert_eq!(image_ops::get_pixel(&source, 2, 1), values[7]);
    assert_eq!(image_ops::get_pixel(&source, 5, 0), 0);
}
