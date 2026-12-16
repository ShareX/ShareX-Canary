//! Parity tests for the imaging port's second part (PE-03 part 2): `Adjustments`, `ColorMatch`, `HdrToning`,
//! `FloodFill` and adjustment layers in the compositor, against goldens written from the C# core. The settings of
//! every case are read from `adjustments_cases.txt`, which C# wrote, so both sides run the same settings.

mod common;

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

use common::*;
use sharex_photo_editor::imaging::{adjustments, color_match, flood_fill, image_ops, mask_ops};
use sharex_photo_editor::resources::GradientStop;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{
    AdjustmentKind, AdjustmentSettings, Color, ColorLut, GradientDefinition, Layer, LayerBlendMode, Mask, Point, RectI, compositor,
};

const WEIGHTED_AREA: RectI = RectI::new(3, 2, 13, 15);

fn colors(field: &str) -> Vec<Color> {
    if field.is_empty() { Vec::new() } else { field.split(',').map(color_of).collect() }
}

fn points(field: &str) -> Option<Vec<Point>> {
    if field == "-" {
        return None;
    }
    if field.is_empty() {
        return Some(Vec::new());
    }
    Some(
        field
            .split(',')
            .map(|p| {
                let (x, y) = p.split_once(':').unwrap();
                Point::new(float(x), float(y))
            })
            .collect(),
    )
}

/// The settings cases C# wrote: name, settings, and the table file of a Color Lookup.
fn cases() -> Vec<(String, AdjustmentSettings)> {
    let lut_folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/lut");
    read_text("adjustments_cases.txt")
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('|').collect();
            assert_eq!(f.len(), 12, "{line}");
            let kind = AdjustmentKind::from_id(f[1]).unwrap_or_else(|| panic!("kind {}", f[1]));
            let mut s = AdjustmentSettings::new(kind);
            s.values.clear();
            for pair in f[2].split(',').filter(|p| !p.is_empty()) {
                let (key, value) = pair.split_once('=').unwrap();
                s.set(key, float(value));
            }
            s.color = color_of(f[3]);
            for i in 0..4 {
                s.curves[i] = points(f[4 + i]);
            }
            s.gradient = (f[8] != "-").then(|| GradientDefinition {
                stops: f[8]
                    .split(',')
                    .map(|stop| {
                        let (position, color) = stop.split_once(':').unwrap();
                        GradientStop::new(float(position), color_of(color))
                    })
                    .collect(),
                ..GradientDefinition::default()
            });
            s.sample_colors = colors(f[9]);
            s.excluded_colors = colors(f[10]);
            s.lut = (f[11] != "-").then(|| ColorLut::load(&lut_folder.join(f[11])).unwrap());
            (f[0].to_string(), s)
        })
        .collect()
}

fn weight(x: i32, y: i32) -> f32 {
    mask(0).get(x, y) as f32 / 255.0
}

/// What C# put in `adjustments.bin`, by name: images, and masks under `mask/`.
fn produced(cases: &[(String, AdjustmentSettings)]) -> (HashMap<String, Pixmap>, HashMap<String, Mask>) {
    let mut images = HashMap::new();
    let mut masks = HashMap::new();
    let full = RectI::new(0, 0, SIZE, SIZE);
    let weight_mask = mask(0);
    let w = |x: i32, y: i32| weight_mask.get(x, y) as f32 / 255.0;
    for (name, settings) in cases {
        for kind in [0, 2] {
            let mut image = pixmap(kind, SIZE, SIZE);
            adjustments::apply(settings, &mut image, full, None);
            images.insert(format!("apply/{name}/k{kind}"), image);
        }
        let mut weighted = pixmap(0, SIZE, SIZE);
        adjustments::apply(settings, &mut weighted, WEIGHTED_AREA, Some(&w));
        images.insert(format!("apply/{name}/weighted"), weighted);
    }
    for preset in [0usize, 5] {
        let mut h = AdjustmentSettings::new(AdjustmentKind::HdrToning);
        sharex_photo_editor::imaging::hdr_toning::apply_preset(&mut h, preset);
        let mut big = pixmap(0, 1600, 1300);
        adjustments::apply(&h, &mut big, RectI::new(0, 0, 1600, 1300), None);
        images.insert(format!("hdr/large/{preset}"), image_ops::crop(&big, RectI::from_xywh(700, 600, 48, 40)));
    }
    for name in ["hue/shift", "hdr/preset0"] {
        // An inverted area does nothing. C# throws for HDR Toning there, so its golden is the untouched image.
        let settings = &cases.iter().find(|(n, _)| n == name).unwrap().1;
        let mut image = pixmap(0, SIZE, SIZE);
        adjustments::apply(settings, &mut image, RectI::new(1, 9, 6, 2), None);
        images.insert(format!("apply/{name}/inverted"), image);
    }
    let mut image = pixmap(0, SIZE, SIZE);
    adjustments::equalize(&mut image, full, None);
    images.insert("equalize/all".into(), image);
    let mut image = pixmap(2, SIZE, SIZE);
    adjustments::equalize(&mut image, WEIGHTED_AREA, Some(&w));
    images.insert("equalize/weighted".into(), image);

    let source = pixmap(0, SIZE, SIZE);
    for (x, y) in [(0, 0), (7, 9), (15, 3), (20, 4)] {
        for tolerance in [0, 12, 60, 255] {
            for contiguous in [true, false] {
                for aa in [true, false] {
                    let name = format!(
                        "select/{x},{y}/{tolerance}/{}/{}",
                        if contiguous { "contiguous" } else { "global" },
                        if aa { "aa" } else { "aliased" }
                    );
                    masks.insert(name, flood_fill::select(&source, x, y, tolerance, contiguous, aa));
                }
            }
        }
    }
    masks.insert("selectColor/given".into(), flood_fill::select_color(&source, 0xC8C80000, 70, None, true));
    masks.insert("selectColor/transparent".into(), flood_fill::select_color(&source, 0, 0, Some((5, 5)), false));
    for fuzziness in [0.0f32, 25.0, 120.0] {
        masks.insert(format!("colorRange/{fuzziness}"), flood_fill::color_range(&source, &[Color::rgb(255, 0, 0), Color::rgb(40, 90, 200)], fuzziness));
    }
    for kind in [1, 2] {
        masks.insert(format!("select/kind{kind}"), flood_fill::select(&pixmap(kind, SIZE, SIZE), 4, 4, 40, true, true));
    }
    let mut b = blobs();
    mask_ops::threshold(b.make_mut(), 128);
    flood_fill::antialias_edges(b.make_mut());
    masks.insert("antialiasEdges/blobs".into(), b);

    let find = |name: &str| cases.iter().find(|(n, _)| n == name).unwrap().1.clone();
    let layer_cases =
        [("curves", find("curves/mixed")), ("hue", find("hue/shift")), ("hdr", find("hdr/custom")), ("invert", AdjustmentSettings::new(AdjustmentKind::Invert))];
    for (name, settings) in layer_cases {
        for mode in [LayerBlendMode::Normal, LayerBlendMode::Multiply, LayerBlendMode::Screen, LayerBlendMode::Luminosity, LayerBlendMode::Difference] {
            for (opacity, fill, masked) in [(1.0f32, 1.0f32, false), (0.6, 1.0, false), (1.0, 0.5, true), (0.8, 0.9, true)] {
                let mut layer = Layer::adjustment("Adjust", settings.clone());
                layer.blend_mode = mode;
                layer.opacity = opacity;
                layer.fill_opacity = fill;
                if masked {
                    layer.mask = Some(mask(1));
                }
                let d = doc(vec![raster("Base", 0), raster_at("Middle", 2, 10, 12, 3, 2), layer]);
                let key = format!("layer/{name}/{}/{opacity}/{fill}/{}", mode.id(), if masked { "masked" } else { "plain" });
                images.insert(key, compositor::flatten(&d));
            }
        }
        let mut clipped = Layer::adjustment("Adjust", settings.clone());
        clipped.is_clipped = true;
        clipped.opacity = 0.7;
        let d = doc(vec![raster("Base", 0), raster_at("Middle", 2, 10, 12, 3, 2), clipped]);
        images.insert(format!("layer/{name}/clippedToLayer"), compositor::flatten(&d));

        let mut above = raster_at("Above", 1, 8, 8, 4, 4);
        above.is_clipped = true;
        let mut hidden = Layer::adjustment("Hidden", AdjustmentSettings::new(AdjustmentKind::Invert));
        hidden.visible = false;
        let d = doc(vec![raster("Base", 0), Layer::adjustment("Adjust", settings.clone()), above, hidden]);
        images.insert(format!("layer/{name}/clippedAbove"), compositor::flatten(&d));

        let mut isolated = Layer::group("Isolated");
        isolated.blend_mode = LayerBlendMode::Normal;
        let mut pass = Layer::group("Pass");
        pass.opacity = 0.75;
        let mut masked = Layer::adjustment("Adjust", settings.clone());
        masked.mask = Some(mask(0));
        let mut d = doc(vec![raster("Base", 0)]);
        let root = d.root().id();
        let (isolated_id, pass_id) = (isolated.id(), pass.id());
        d.add_to_group(root, isolated, None);
        d.add_to_group(root, pass, None);
        d.add_to_group(isolated_id, raster_at("Inner", 2, 12, 12, 2, 2), None);
        d.add_to_group(isolated_id, Layer::adjustment("Adjust", settings.clone()), None);
        d.add_to_group(pass_id, masked, None);
        images.insert(format!("layer/{name}/groups"), compositor::flatten(&d));
    }
    (images, masks)
}

/// The largest level difference and the number of differing values allowed (`None`: exact).
fn tolerance(_name: &str) -> Option<(u8, usize)> {
    None
}

#[test]
fn adjustments_match_csharp() {
    let cases = cases();
    assert!(cases.len() > 50);
    let (images, masks) = produced(&cases);
    let goldens = read_pixels("adjustments.bin");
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
        let (allowed, count) = tolerance(name).unwrap_or((0, 0));
        if d.max > allowed || d.channels > count {
            failures.push(format!("{name}: max {} in {} values, allowed {allowed} in {count}", d.max, d.channels));
        }
    }
    println!("adjustments.bin: {exact} of {} exact\n{report}", goldens.len());
    assert!(failures.is_empty(), "adjustments.bin: {} cases differ\n{}", failures.len(), failures.join("\n"));
}

fn stats(s: Option<color_match::Statistics>) -> String {
    s.map_or("-".to_string(), |v| bits_all(&[v.mean_l, v.mean_a, v.mean_b, v.deviation_l, v.deviation_a, v.deviation_b]))
}

fn histogram_text(h: &[[i32; 256]; 4]) -> String {
    h.iter().map(|c| c.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(" ")
}

fn values_text(s: &AdjustmentSettings) -> String {
    s.values.iter().map(|(k, v)| format!("{k}={}", bits(*v))).collect::<Vec<_>>().join(",")
}

#[test]
fn adjustment_values_match_csharp() {
    let cases = cases();
    let mut s = String::new();
    for kind in [0, 1, 2] {
        let image = pixmap(kind, SIZE, SIZE);
        writeln!(s, "histogram {kind}: {}", histogram_text(&adjustments::histogram(&image, None))).unwrap();
        writeln!(s, "histogram {kind} part: {}", histogram_text(&adjustments::histogram(&image, Some(RectI::new(-4, 5, 9, 40))))).unwrap();
        for per_channel in [true, false] {
            for clip in [0.001f32, 0.005, 0.1, 0.45] {
                let a = adjustments::auto_levels(&image, per_channel, clip);
                writeln!(s, "autoLevels {kind} {} {}: {}", if per_channel { "True" } else { "False" }, bits(clip), values_text(&a)).unwrap();
            }
        }
        writeln!(s, "measure {kind}: {} weighted {}", stats(color_match::measure(&image, None)), stats(color_match::measure(&image, Some(&weight)))).unwrap();
    }
    let big = pixmap(1, 2100, 1950);
    writeln!(s, "histogram big: {}", histogram_text(&adjustments::histogram(&big, None))).unwrap();
    writeln!(s, "measure big: {}", stats(color_match::measure(&big, None))).unwrap();
    let empty = Pixmap::new(3, 3).unwrap();
    writeln!(s, "measure empty: {}", if color_match::measure(&empty, None).is_none() { "-" } else { "?" }).unwrap();
    for (name, settings) in cases.iter().filter(|(_, c)| c.kind == AdjustmentKind::Curves) {
        for i in 0..4 {
            writeln!(s, "curveLut {name} {i}: {}", bits_all(&adjustments::curve_lut(settings.curves[i].as_deref()))).unwrap();
        }
    }
    for (name, settings) in cases.iter().filter(|(_, c)| c.kind == AdjustmentKind::Levels) {
        for channel in sharex_photo_editor::adjustment::LEVELS_CHANNELS {
            writeln!(s, "levelsLut {name} {channel}: {}", bits_all(&adjustments::levels_lut(settings, channel))).unwrap();
        }
    }
    let samples = [Color::rgb(200, 40, 40), Color::rgb(30, 200, 90), Color::rgba(0, 0, 0, 0)];
    for range in [1.0f32, 40.0, 255.0] {
        for (r, g, b) in [(0.8f32, 0.15f32, 0.15f32), (0.1, 0.8, 0.4), (0.5, 0.5, 0.5), (0.0, 0.0, 0.0)] {
            writeln!(
                s,
                "coverage {} {}: {} {} replace {}",
                bits(range),
                bits_all(&[r, g, b]),
                bits(flood_fill::color_coverage(r, g, b, &samples, range)),
                bits(flood_fill::color_coverage(r, g, b, &[], range)),
                bits(adjustments::replace_coverage(r, g, b, &samples[..2], &samples[..1], range))
            )
            .unwrap();
        }
    }
    // Match Color's statistics go through cbrt; the levels tables through powf.
    let libm = Tol { ulps: 16, abs: 1e-4 };
    compare_text("adjustments_values.txt", &s, &|line| if line.starts_with("measure") || line.starts_with("levelsLut") { libm } else { EXACT });
}

#[test]
fn presets_and_methods() {
    use sharex_photo_editor::imaging::hdr_toning::{HdrMethod, PRESETS, apply_preset};
    assert_eq!(PRESETS[0].name(), "Default");
    // `AdjustmentSettings::new(HdrToning)` is the Default preset, as `HdrToning.ApplyPreset(this, 0)` sets it in C#.
    let mut s = AdjustmentSettings::new(AdjustmentKind::HdrToning);
    let before = s.clone();
    apply_preset(&mut s, 0);
    assert_eq!(s, before);
    assert_eq!(HdrMethod::from_value(2.9), HdrMethod::ExposureAndGamma);
    assert_eq!(HdrMethod::from_value(-1.0), HdrMethod::LocalAdaptation);
}
