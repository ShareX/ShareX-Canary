//! The brush engine against goldens written from the C# core: every stroke in `brushes_cases.txt` runs here as it ran
//! in C#, and its target, coverage masks and dirty area are compared with `brushes.bin` and `brushes.txt`.

mod common;

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

use common::*;
use sharex_photo_editor::blend::LayerBlendMode;
use sharex_photo_editor::imaging::brush_engine::*;
use sharex_photo_editor::surface::MaskData;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{BrushPreset, BrushTipShape, Color, Mask, Point, PointI, RectI};

const W: i32 = 64;
const H: i32 = 48;
const DOC_W: i32 = 70;
const DOC_H: i32 = 50;

fn color_of(fields: &[&str]) -> Color {
    let c: Vec<u8> = fields.iter().map(|v| v.parse().unwrap()).collect();
    Color::rgba(c[0], c[1], c[2], c[3])
}

/// One stroke as a line of `brushes_cases.txt` holds it.
struct Case {
    name: String,
    mask: bool,
    offset: PointI,
    tip: BrushPreset,
    mode: StrokeMode,
    size: f32,
    opacity: f32,
    flow: f32,
    blend: LayerBlendMode,
    lock: bool,
    aliased: bool,
    color: Color,
    source: bool,
    selection: bool,
    spacing_pixels: f32,
    processor: String,
    points: Vec<(f32, f32, f32)>,
}

fn sampled_tip() -> Pixmap {
    pixmap(1, 9, 7)
}

fn cases() -> Vec<Case> {
    read_text("brushes_cases.txt")
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('|').collect();
            assert_eq!(f.len(), 18, "{line}");
            let t: Vec<&str> = f[4].split(':').collect();
            let num = |s: &str| s.parse::<f32>().unwrap();
            let tip = BrushPreset {
                shape: [BrushTipShape::Round, BrushTipShape::Square, BrushTipShape::Sampled][t[0].parse::<usize>().unwrap()],
                size: num(t[1]),
                hardness: num(t[2]),
                spacing: num(t[3]),
                roundness: num(t[4]),
                angle: num(t[5]),
                pressure_size: t[6] == "1",
                pressure_opacity: t[7] == "1",
                size_jitter: num(t[8]),
                scatter: num(t[9]),
                sampled_tip: (t[10] == "1").then(|| Arc::new(sampled_tip())),
                ..BrushPreset::default()
            };
            Case {
                name: f[0].to_string(),
                mask: f[1] == "1",
                offset: PointI::new(f[2].parse().unwrap(), f[3].parse().unwrap()),
                tip,
                mode: if f[5] == "1" { StrokeMode::Direct } else { StrokeMode::Accumulate },
                size: num(f[6]),
                opacity: num(f[7]),
                flow: num(f[8]),
                blend: LayerBlendMode::ALL[f[9].parse::<usize>().unwrap()],
                lock: f[10] == "1",
                aliased: f[11] == "1",
                color: color_of(&f[12].split(':').collect::<Vec<_>>()),
                source: f[13] == "1",
                selection: f[14] == "1",
                spacing_pixels: num(f[15]),
                processor: f[16].to_string(),
                points: f[17]
                    .split(';')
                    .map(|p| {
                        let v: Vec<f32> = p.split(':').map(float).collect();
                        (v[0], v[1], v[2])
                    })
                    .collect(),
            }
        })
        .collect()
}

/// The dab processor a case's spec describes, as C# made it.
fn processor(spec: &str) -> Option<Box<dyn DabProcessor>> {
    let a: Vec<&str> = spec.split(':').collect();
    let fl = |i: usize| a[i].parse::<f32>().unwrap();
    let col = |i: usize| (a[i] != "-").then(|| color_of(&a[i..i + 4]));
    let next = |i: usize| if a[i] == "-" { i + 1 } else { i + 4 };
    Some(match a[0] {
        "-" => return None,
        "blur" => Box::new(Blur(fl(1))),
        "sharpen" => Box::new(Sharpen { strength: fl(1), protect_detail: a[2] == "1" }),
        "smudge" => Box::new(Smudge::new(fl(1), col(2))),
        "dodgeburn" => Box::new(DodgeBurn {
            dodge: a[1] == "1",
            range: [ToneRange::Shadows, ToneRange::Midtones, ToneRange::Highlights][a[2].parse::<usize>().unwrap()],
            exposure: fl(3),
            protect_tones: a[4] == "1",
        }),
        "sponge" => Box::new(Sponge { saturate: a[1] == "1", flow: fl(2), vibrance: a[3] == "1" }),
        "replace" => Box::new(ColorReplace::new(
            col(1).unwrap(),
            [ReplaceMode::Hue, ReplaceMode::Saturation, ReplaceMode::Color, ReplaceMode::Luminosity][a[5].parse::<usize>().unwrap()],
            a[6].parse().unwrap(),
            a[7] == "1",
        )),
        "eraser" => Box::new(BackgroundEraser::new(a[1].parse().unwrap(), a[2] == "1", a[3] == "1", col(4), col(next(4)))),
        "mixer" => Box::new(Mixer::new(col(1).unwrap(), fl(5), fl(6), fl(7), a[8] == "1")),
        other => panic!("unknown processor {other}"),
    })
}

fn source_pixel(x: i32, y: i32) -> u32 {
    pattern(2, x.rem_euclid(16), y.rem_euclid(16), 16, 16)
}

enum Target {
    Color(Pixmap),
    Mask(MaskData),
}

impl Target {
    fn as_stroke_target(&mut self) -> StrokeTarget<'_> {
        match self {
            Target::Color(p) => StrokeTarget::Color(p),
            Target::Mask(m) => StrokeTarget::Mask(m),
        }
    }
}

fn stroke(c: &Case, target: &mut Target) -> BrushStroke {
    let mut s = BrushStroke::new(&target.as_stroke_target(), c.offset, c.tip.clone(), c.mode);
    s.size = c.size;
    s.opacity = c.opacity;
    s.flow = c.flow;
    s.blend_mode = c.blend;
    s.lock_transparency = c.lock;
    s.aliased = c.aliased;
    s.color = c.color;
    s.spacing_pixels = c.spacing_pixels;
    s.processor = processor(&c.processor);
    if c.source {
        s.source = Some(Box::new(source_pixel));
    }
    if c.selection {
        s.selection = Some(mask_sized(1, DOC_W, DOC_H));
    }
    s
}

fn paint(s: &mut BrushStroke, target: &mut Target, points: &[(f32, f32, f32)]) {
    let (x, y, p) = points[0];
    s.begin(&mut target.as_stroke_target(), Point::new(x, y), p);
    for &(x, y, p) in &points[1..] {
        s.line_to(&mut target.as_stroke_target(), Point::new(x, y), p);
    }
}

fn r(r: RectI) -> String {
    format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
}

/// Runs every case: the images by name, and the text C# wrote to `brushes.txt`.
fn run() -> (HashMap<String, Vec<u8>>, String) {
    let mut images = HashMap::new();
    let mut text = String::new();
    for c in cases() {
        let mut target = if c.mask { Target::Mask(mask_sized(0, W, H).as_data().clone()) } else { Target::Color(pixmap(0, W, H)) };
        let mut s = stroke(&c, &mut target);
        paint(&mut s, &mut target, &c.points);
        let image = |t: &Target| match t {
            Target::Color(p) => p.data().to_vec(),
            Target::Mask(m) => m.data().to_vec(),
        };
        images.insert(format!("{}stroke/{}", if c.mask { "mask/" } else { "" }, c.name), image(&target));
        write!(text, "{}: dirty={} painted={}", c.name, r(s.dirty()), b(s.has_painted())).unwrap();
        if !c.mask {
            write!(text, " base={:08x},{:08x},{:08x},{:08x}", s.base_pixel(0, 0), s.base_pixel(33, 21), s.base_pixel(-1, 3), s.base_pixel(W, 0)).unwrap();
        }
        text.push('\n');
        images.insert(format!("mask/coverage/{}", c.name), s.coverage_mask(DOC_W, DOC_H).data().to_vec());
        images.insert(format!("mask/local/{}", c.name), s.local_coverage_mask(0).data().to_vec());
        images.insert(format!("mask/local128/{}", c.name), s.local_coverage_mask(128).data().to_vec());
        if let Target::Color(p) = &mut target
            && (c.name.starts_with("preset") || c.name.starts_with("direct/blur"))
        {
            images.insert(format!("base/{}", c.name), s.base_pixmap().data().to_vec());
            s.restore_base(p, RectI::new(10, 6, 40, 30));
            images.insert(format!("restored/{}", c.name), p.data().to_vec());
            s.restore_base(p, RectI::new(-5, 40, 80, 60));
            images.insert(format!("restored2/{}", c.name), p.data().to_vec());
        }
    }
    let preset = |label: &str, p: &BrushPreset| {
        format!(
            "{label} {}: shape={:?} size={} hardness={} spacing={} roundness={} angle={} pressureSize={} pressureOpacity={} jitter={} scatter={}\n",
            p.name,
            p.shape,
            bits(p.size),
            bits(p.hardness),
            bits(p.spacing),
            bits(p.roundness),
            bits(p.angle),
            b(p.pressure_size),
            b(p.pressure_opacity),
            bits(p.size_jitter),
            bits(p.scatter)
        )
    };
    for p in BrushPreset::defaults() {
        text.push_str(&preset("preset", &p));
    }
    text.push_str(&preset("default", &BrushPreset::default()));
    (images, text)
}

/// The largest level difference and the number of differing values allowed (`None`: exact), as measured.
fn tolerance(_name: &str) -> Option<(u8, usize)> {
    None
}

#[test]
fn brushes_match_csharp() {
    let (images, text) = run();
    let goldens = read_pixels("brushes.bin");
    assert_eq!(goldens.len(), images.len(), "number of images");
    let (mut exact, mut failures, mut report) = (0, Vec::new(), String::new());
    let mut skipped = 0;
    for (name, g) in &goldens {
        let actual = images.get(name).unwrap_or_else(|| panic!("no Rust result for {name}"));
        // C# paints Dissolve with `Random.Shared`, so its pixels differ from run to run; its coverage does not.
        if name.starts_with("stroke/") && name.ends_with("/Dissolve") {
            skipped += 1;
            continue;
        }
        let d = diff(actual, &g.rgba);
        let (allowed, channels) = tolerance(name).unwrap_or((0, 0));
        if d.max == 0 {
            exact += 1;
        } else {
            writeln!(report, "{name}: max {} in {} values", d.max, d.channels).unwrap();
        }
        if d.max > allowed || d.channels > channels {
            failures.push(format!("{name}: max {} in {} values, allowed {allowed} in {channels}", d.max, d.channels));
        }
    }
    println!("brushes.bin: {exact} of {} exact, {skipped} not compared (Dissolve)\n{report}", goldens.len());
    assert_eq!(skipped, 2);
    assert!(failures.is_empty(), "brushes.bin:\n{}", failures.join("\n"));
    let expected = read_text("brushes.txt");
    for (a, e) in text.lines().zip(expected.lines()) {
        assert_eq!(a, e);
    }
    assert_eq!(text.lines().count(), expected.lines().count());
}

#[test]
fn dissolve_paints_whole_pixels_about_as_often_as_csharp() {
    use sharex_photo_editor::blend::composite_pixel;
    use sharex_photo_editor::color;
    let (images, _) = run();
    let goldens: HashMap<String, Golden> = read_pixels("brushes.bin").into_iter().collect();
    for c in cases().iter().filter(|c| c.blend == LayerBlendMode::Dissolve) {
        let name = format!("stroke/{}", c.name);
        let base = pixmap(0, W, H);
        let (sr, sg, sb) = (c.color.r as f32 / 255.0, c.color.g as f32 / 255.0, c.color.b as f32 / 255.0);
        let painted = |data: &[u8]| {
            let mut count = 0usize;
            for (i, (px, b)) in data.chunks_exact(4).zip(base.data().chunks_exact(4)).enumerate() {
                let (p, b) = (color::load(px), color::load(b));
                if p != b {
                    // A pixel Dissolve paints gets the colour at full strength.
                    assert_eq!(p, composite_pixel(b, sr, sg, sb, 1.0, LayerBlendMode::Normal, c.lock), "{name}: pixel {i}");
                    count += 1;
                }
            }
            count
        };
        let (rust, csharp) = (painted(&images[&name]), painted(&goldens[&name].rgba));
        println!("{name}: {rust} pixels painted, {csharp} in C#");
        // Both are random: a third apart is several standard deviations for these counts.
        assert!(rust.abs_diff(csharp) * 3 <= csharp.max(20), "{name}: {rust} pixels painted, {csharp} in C#");
    }
}

#[test]
fn a_stroke_can_paint_into_a_shared_mask() {
    // The target is borrowed only for each call, so a tool can hand the stroke a layer mask's data between dabs.
    let mut mask = Mask::new(20, 20, 0);
    let tip = BrushPreset { hardness: 1.0, ..BrushPreset::default() };
    let mut stroke = BrushStroke::new(&StrokeTarget::Mask(mask.make_mut()), PointI::new(0, 0), tip, StrokeMode::Accumulate);
    stroke.size = 6.0;
    stroke.color = Color::WHITE;
    stroke.begin(&mut StrokeTarget::Mask(mask.make_mut()), Point::new(10.0, 10.0), 1.0);
    assert_eq!(mask.get(10, 10), 255);
    assert_eq!(mask.get(0, 0), 0);
    assert_eq!(stroke.dirty(), RectI::new(6, 6, 14, 14));
    // A history snapshot shares the mask; the next dab writes to a copy and leaves the snapshot as it was.
    let snapshot = mask.clone();
    stroke.line_to(&mut StrokeTarget::Mask(mask.make_mut()), Point::new(3.0, 3.0), 1.0);
    assert_eq!(mask.get(3, 3), 255);
    assert_eq!(snapshot.get(3, 3), 0);
    assert_eq!(snapshot.get(10, 10), 255);
}
