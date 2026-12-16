//! Shape and text layers and the document's paths against the C# core: shapes, text layout, text rendering and path
//! history, compared with `tests/golden/shapes.bin`, `text.txt`, `text.bin` and `paths.txt`, which C# wrote.

mod common;

use std::collections::HashMap;

use common::*;
use sharex_photo_editor::document::ActivePath;
use sharex_photo_editor::font::Font;
use sharex_photo_editor::geometry::{Point, Size};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{
    Color, FillType, Layer, LayerBlendMode, Matrix, NamedPath, PathAnchor, PhotoDocument, PointI, ShapeContent, StrokeCap, StrokeJoin, StrokePosition, SubPath, Surface,
    TextAlignment, TextAntiAlias, TextContent, VectorPath, compositor,
};

fn pt(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn doc_sized(w: i32, h: i32, layers: Vec<Layer>) -> PhotoDocument {
    let mut doc = PhotoDocument::with_options(w, h, 72.0, false, None);
    let root = doc.root().id();
    for layer in layers {
        doc.add_to_group(root, layer, None);
    }
    doc
}

fn shape(set: impl Fn(&mut ShapeContent)) -> Layer {
    let outer = SubPath::new(vec![
            PathAnchor::corner(pt(5.0, 6.0)),
            PathAnchor::new(pt(26.0, 5.0), pt(20.0, 2.0), pt(30.0, 10.0), true),
            PathAnchor::corner(pt(24.5, 27.0)),
            PathAnchor::corner(pt(7.0, 22.0)),
        ], true);
    let hole = SubPath::new(vec![PathAnchor::corner(pt(11.0, 11.0)), PathAnchor::corner(pt(18.0, 12.0)), PathAnchor::corner(pt(15.0, 18.0))], true);
    let mut content = ShapeContent::new(VectorPath { sub_paths: vec![outer, hole], fill_type: FillType::Winding });
    set(&mut content);
    Layer::shape("Shape", content)
}

const NAVY: Color = Color::rgb(0, 0, 0x80);
const PURPLE: Color = Color::rgb(0x80, 0, 0x80);
const YELLOW: Color = Color::rgb(0xFF, 0xFF, 0);
const BROWN: Color = Color::rgb(0xA5, 0x2A, 0x2A);

type ShapeCase = (&'static str, Box<dyn Fn(&mut ShapeContent)>);

fn produce_shapes() -> HashMap<String, Pixmap> {
    let mut out = HashMap::new();
    let cases: Vec<ShapeCase> = vec![
        ("fill", Box::new(|_| {})),
        (
            "fill_evenodd",
            Box::new(|s| {
                s.path.fill_type = FillType::EvenOdd;
                s.fill_color = Some(Color::rgba(30, 120, 220, 200));
            }),
        ),
        (
            "stroke_center",
            Box::new(|s| {
                s.fill_color = None;
                s.stroke_color = Some(Color::rgb(200, 30, 60));
                s.stroke_width = 3.0;
            }),
        ),
        (
            "stroke_inside",
            Box::new(|s| {
                s.stroke_color = Some(Color::BLACK);
                s.stroke_width = 2.5;
                s.stroke_alignment = StrokePosition::Inside;
            }),
        ),
        (
            "stroke_outside",
            Box::new(|s| {
                s.stroke_color = Some(Color::rgba(0, 160, 0, 180));
                s.stroke_width = 2.0;
                s.stroke_alignment = StrokePosition::Outside;
            }),
        ),
        (
            "dashed",
            Box::new(|s| {
                s.fill_color = None;
                s.stroke_color = Some(NAVY);
                s.stroke_width = 1.5;
                s.dashed = true;
            }),
        ),
        (
            "round",
            Box::new(|s| {
                s.fill_color = None;
                s.stroke_color = Some(PURPLE);
                s.stroke_width = 4.0;
                s.stroke_cap = StrokeCap::Round;
                s.stroke_join = StrokeJoin::Round;
            }),
        ),
        (
            "bevel_square",
            Box::new(|s| {
                s.fill_color = Some(YELLOW);
                s.stroke_color = Some(BROWN);
                s.stroke_width = 3.0;
                s.stroke_cap = StrokeCap::Square;
                s.stroke_join = StrokeJoin::Bevel;
            }),
        ),
        (
            "hairline",
            Box::new(|s| {
                s.fill_color = None;
                s.stroke_color = Some(Color::BLACK);
                s.stroke_width = 0.5;
            }),
        ),
    ];
    for (name, set) in cases {
        out.insert(format!("shape/{name}"), compositor::flatten(&doc_sized(32, 32, vec![shape(set)])));
    }
    let mut moved = shape(|s| {
        s.stroke_color = Some(Color::BLACK);
        s.stroke_width = 1.0;
    });
    moved.translate(0.5, 1.25);
    let mut group = Layer::group("Group");
    group.blend_mode = LayerBlendMode::Multiply;
    group.opacity = 0.8;
    group.as_group_mut().unwrap().children.push(moved);
    let base = Layer::raster("Base", surface(0, 32, 32), Default::default());
    out.insert("shape/moved_in_group".into(), compositor::flatten(&doc_sized(32, 32, vec![base, group])));
    out
}

/// tiny-skia rasterizes paths with 4 x 4 supersampling where Skia computes coverage analytically, so edge pixels
/// differ; inside and outside the shape the pixels are the same. Measured: at most 2 levels on edge pixels, in at most
/// 262 channels of a 32 x 32 case, and 16 levels in 31 channels for the round joins and caps.
#[test]
fn shapes_match_csharp() {
    compare_all("shapes.bin", &produce_shapes(), &|name| Some(if name == "shape/round" { (16, 40) } else { (2, 300) }));
}

pub fn text_layers() -> Vec<(&'static str, TextContent)> {
    let t = |set: &dyn Fn(&mut TextContent)| {
        let mut t = TextContent { text: "Hello, world".into(), font_size: 20.0, position: pt(4.0, 3.0), ..TextContent::default() };
        set(&mut t);
        t
    };
    vec![
        ("point", t(&|_| {})),
        (
            "bold_italic",
            t(&|t| {
                t.bold = true;
                t.italic = true;
                t.color = Color::rgb(200, 40, 40);
            }),
        ),
        (
            "center",
            t(&|t| {
                t.alignment = TextAlignment::Center;
                t.position = pt(60.0, 3.0);
                t.text = "Ab\nlonger line".into();
            }),
        ),
        (
            "right",
            t(&|t| {
                t.alignment = TextAlignment::Right;
                t.position = pt(110.0, 3.0);
                t.text = "Right\nr".into();
                t.leading = 1.5;
            }),
        ),
        (
            "paragraph",
            t(&|t| {
                t.text = "The quick brown fox jumps over the lazy dog".into();
                t.box_size = Size::new(70.0, 60.0);
                t.font_size = 12.0;
            }),
        ),
        (
            "paragraph_center",
            t(&|t| {
                t.text = "One two  three four".into();
                t.box_size = Size::new(50.0, 40.0);
                t.font_size = 12.0;
                t.alignment = TextAlignment::Center;
            }),
        ),
        (
            "tracking",
            t(&|t| {
                t.tracking = 150.0;
                t.text = "Track".into();
            }),
        ),
        (
            "all_caps",
            t(&|t| {
                t.all_caps = true;
                t.text = "caps ß é".into();
                t.font_size = 16.0;
            }),
        ),
        (
            "vertical",
            t(&|t| {
                t.vertical = true;
                t.text = "Vert\nAB".into();
                t.font_size = 14.0;
            }),
        ),
        (
            "vertical_box",
            t(&|t| {
                t.vertical = true;
                t.text = "ABCDEFG".into();
                t.box_size = Size::new(40.0, 50.0);
                t.font_size = 12.0;
                t.tracking = 50.0;
            }),
        ),
        (
            "underline_strike",
            t(&|t| {
                t.underline = true;
                t.strikethrough = true;
                t.font_size = 18.0;
            }),
        ),
        (
            "faux",
            t(&|t| {
                t.faux_bold = true;
                t.faux_italic = true;
                t.font_size = 18.0;
            }),
        ),
        (
            "aliased",
            t(&|t| {
                t.anti_alias = TextAntiAlias::None;
                t.font_size = 18.0;
            }),
        ),
        (
            "rotated",
            t(&|t| {
                t.transform = Matrix::rotation_degrees(15.0);
                t.text = "Turn".into();
            }),
        ),
        ("empty", t(&|t| t.text = String::new())),
        (
            "aliased_fractional",
            t(&|t| {
                t.anti_alias = TextAntiAlias::None;
                t.font_size = 12.5;
                t.text = "Fractional size".into();
            }),
        ),
        (
            "aliased_no_vdmx",
            t(&|t| {
                t.anti_alias = TextAntiAlias::None;
                t.font_size = 12.5;
                t.font_family = "Candara".into();
                t.text = "Candara 12.5".into();
            }),
        ),
        (
            "other_font",
            t(&|t| {
                t.font_family = "Arial".into();
                t.text = "Arial text".into();
            }),
        ),
    ]
}

fn produce_text_layout() -> String {
    let mut s = String::new();
    for (name, t) in text_layers() {
        let font = t.font();
        let m = font.metrics();
        s += &format!("## {name}\nmetrics={},{} measure={}\n", f(m.ascent), f(m.descent), f(font.measure_text(&t.text)));
        for run in t.layout(&font) {
            s += &format!("run \"{}\" {},{} {}\n", run.text, f(run.origin.x), f(run.origin.y), f(run.width));
        }
        s += &format!("block={} content={}\n", r(t.block_bounds()), r(t.content_bounds()));
    }
    s
}

/// The C# text uses Segoe UI, Arial and Candara, which only Windows has; elsewhere the text tests have nothing to
/// compare.
fn fonts_available() -> bool {
    let ok = Font::family_exists("Segoe UI") && Font::family_exists("Arial") && Font::family_exists("Candara");
    if !ok {
        println!("Segoe UI, Arial or Candara is not installed: skipping the text comparison");
    }
    ok
}

/// The layout reads the same font tables as Skia's DirectWrite backend, so metrics, advances, line breaks and
/// positions match; measured, the largest difference is a float rounding step.
#[test]
fn text_layout_matches_csharp() {
    if !fonts_available() {
        return;
    }
    let expected = sections(&read_text("text.txt"));
    let actual = sections(&produce_text_layout());
    assert_eq!(actual.len(), expected.len(), "number of cases");
    let mut failures = Vec::new();
    let mut max = 0.0f64;
    for ((label, a), (expected_label, e)) in actual.iter().zip(&expected) {
        assert_eq!(label, expected_label);
        match compare_section(a, e, 1e-5) {
            Ok(d) => max = max.max(d),
            Err(err) => failures.push(format!("## {label}\n{err}")),
        }
    }
    println!("largest difference: {max}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The box around the pixels with alpha of at least `threshold`, and the sum of all alpha ("ink").
fn ink(alpha: &[u8], width: usize, threshold: u8) -> (Option<(usize, usize, usize, usize)>, u64) {
    let mut bbox: Option<(usize, usize, usize, usize)> = None;
    let mut total = 0u64;
    for (i, &a) in alpha.iter().enumerate() {
        total += a as u64;
        if a >= threshold {
            let (x, y) = (i % width, i / width);
            bbox = Some(bbox.map_or((x, y, x, y), |(l, t, r, b)| (l.min(x), t.min(y), r.max(x), b.max(y))));
        }
    }
    (bbox, total)
}

/// The text cases drawn as C# draws them. Where the system draws glyph masks as C#'s Skia does (DirectWrite on
/// Windows), every case matches C#'s alpha exactly except underlines and strikethroughs: Skia fills a stroked line as
/// a rectangle with its analytic anti-aliasing, tiny-skia with supersampling (#732), measured 12 levels on 77 pixels;
/// and the cases where DirectWrite itself varies from run to run (`directwrite_variation`).
/// Elsewhere the glyph outlines are filled unhinted, so only the box around the solidly inked pixels (within 1 px of
/// C#'s) and the total ink (0.85 to 1.30 times C#'s) are checked.
#[test]
fn text_renders_close_to_csharp() {
    if !fonts_available() {
        return;
    }
    let goldens = read_pixels("text.bin");
    let mut failures = Vec::new();
    for (name, t) in text_layers() {
        let color = t.color;
        let actual = compositor::flatten(&doc_sized(128, 64, vec![Layer::text("Text", t)]));
        let golden = &goldens.iter().find(|(n, _)| *n == format!("text/{name}")).expect("golden").1;
        // The golden holds only alpha.
        let alpha: Vec<u8> = actual.data().chunks_exact(4).map(|p| p[3]).collect();
        let (ab, ai) = ink(&alpha, 128, 128);
        let (eb, ei) = ink(&golden.rgba, 128, 128);
        let d = diff(&alpha, &golden.rgba);
        let ratio = if ei == 0 { if ai == 0 { 1.0 } else { f64::INFINITY } } else { ai as f64 / ei as f64 };
        let box_off = match (ab, eb) {
            (Some(a), Some(e)) => [a.0.abs_diff(e.0), a.1.abs_diff(e.1), a.2.abs_diff(e.2), a.3.abs_diff(e.3)].into_iter().max().unwrap_or(0),
            (None, None) => 0,
            _ => usize::MAX,
        };
        println!("text/{name}: box {box_off} px off, ink {:.3} of C#, alpha max {} in {} pixels", ratio, d.max, d.channels);
        if glyph_masks_available() {
            let line = if name == "underline_strike" { (12, 77) } else { (0, 0) };
            let varies = directwrite_variation(&format!("text/{name}"));
            let allowed = (line.0.max(varies.0), line.1.max(varies.1));
            if d.max > allowed.0 || d.channels > allowed.1 {
                failures.push(format!("text/{name}: alpha max {} in {} pixels, allowed {} in {}", d.max, d.channels, allowed.0, allowed.1));
            }
        } else if box_off > 1 || !(0.85..=1.30).contains(&ratio) {
            failures.push(format!("text/{name}: box {box_off} px off, ink {ratio:.3} of C#"));
        }
        // The golden has no colour; a fully inked pixel must be the layer's colour.
        if let Some(px) = actual.data().chunks_exact(4).find(|p| p[3] == 255)
            && px[..3] != [color.r, color.g, color.b]
        {
            failures.push(format!("text/{name}: solid pixel {px:?}, layer colour {color:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A case of `glyphs_cases.txt` (or on Linux `glyphs_linux_cases.txt`): the document size, background, text layer, C#'s
/// metrics and width, and on Linux the family and `head` revision of the face C# drew with.
struct GlyphCase {
    name: String,
    width: i32,
    height: i32,
    background: Option<Color>,
    text: TextContent,
    ascent: u32,
    descent: u32,
    measure: u32,
    /// The face C# drew with on Linux: family name, `head` revision and [`Font::face_fingerprint`].
    face: Option<(String, String, String)>,
}

fn glyph_cases() -> Vec<GlyphCase> {
    glyph_cases_from("glyphs_cases.txt")
}

fn glyph_cases_from(file: &str) -> Vec<GlyphCase> {
    let bits = |s: &str| f32::from_bits(u32::from_str_radix(s, 16).expect("float bits"));
    let argb = |s: &str| {
        let v = u32::from_str_radix(s, 16).expect("colour");
        Color::rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8)
    };
    read_text(file)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            assert!(f.len() == 21 || f.len() == 24, "fields in {line}");
            let values: Vec<f32> = f[14].split(',').map(bits).collect();
            let text = TextContent {
                text: f[20].replace("\\n", "\n").replace("\\\\", "\\"),
                font_family: f[4].into(),
                bold: f[5] == "1",
                italic: f[6] == "1",
                faux_bold: f[7] == "1",
                faux_italic: f[8] == "1",
                font_size: bits(f[9]),
                color: argb(f[10]),
                anti_alias: TextAntiAlias::from_id(f[11]).expect("anti-alias mode"),
                tracking: bits(f[12]),
                vertical: f[13] == "1",
                transform: Matrix::new(values.try_into().expect("nine values")),
                position: pt(bits(f[15]), bits(f[16])),
                ..TextContent::default()
            };
            let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
            GlyphCase {
                name: f[0].into(),
                width: f[1].parse().unwrap(),
                height: f[2].parse().unwrap(),
                background: (f[3] != "-").then(|| argb(f[3])),
                text,
                ascent: hex(f[17]),
                descent: hex(f[18]),
                measure: hex(f[19]),
                face: (f.len() == 24).then(|| (f[21].to_string(), f[22].to_string(), f[23].to_string())),
            }
        })
        .collect()
}

/// Glyphs drawn as C# draws them through Skia's DirectWrite backend (#700), and measured alike: the cases of
/// `glyphs_cases.txt`, every anti-alias mode, the sizes where Skia or DirectWrite change how glyphs are drawn, colours
/// over coloured layers, translucency, tracking, vertical text, transforms and faux styles. Where the system draws
/// glyph masks (Windows), the pixels match C#'s exactly except where Skia fills outlines: faux bold glyphs, made from
/// their outlines with Skia's own scan converter, and text drawn from paths (above 256 px or through perspective).
/// Elsewhere the outline fill stands in and only the layout is compared. Cases whose family a machine lacks are
/// skipped.
#[test]
fn glyphs_render_as_csharp() {
    let goldens: HashMap<String, Golden> = read_pixels("glyphs.bin").into_iter().collect();
    let mut failures = Vec::new();
    let mut compared = 0;
    for case in glyph_cases() {
        if std::env::var("PE_GLYPH_DIFF").is_ok_and(|v| !case.name.contains(&v)) {
            continue;
        }
        if !Font::family_exists(&case.text.font_family) || !Font::family_exists("Segoe UI") {
            println!("{}: {} is not installed, skipped", case.name, case.text.font_family);
            continue;
        }
        let font = case.text.font();
        let m = font.metrics();
        let measure = font.measure_text(&case.text.text);
        // Measured through the system scaler context where C#'s Skia measures through it, so to the bit; the font
        // tables elsewhere, whose layout `text_layout_matches_csharp` checks.
        if glyph_masks_available() && (m.ascent.to_bits(), m.descent.to_bits(), measure.to_bits()) != (case.ascent, case.descent, case.measure) {
            failures.push(format!(
                "{}: metrics {},{} width {}, C# {},{} {}",
                case.name,
                m.ascent,
                m.descent,
                measure,
                f32::from_bits(case.ascent),
                f32::from_bits(case.descent),
                f32::from_bits(case.measure)
            ));
        }
        let mut layers = Vec::new();
        if let Some(bg) = case.background {
            layers.push(Layer::raster("Background", Surface::filled(case.width, case.height, bg), PointI::new(0, 0)));
        }
        layers.push(Layer::text("Text", case.text.clone()));
        let actual = compositor::flatten(&doc_sized(case.width, case.height, layers));
        let golden = &goldens[&format!("glyphs/{}", case.name)];
        let d = diff(actual.data(), &golden.rgba);
        if std::env::var("PE_GLYPH_DIFF").is_ok_and(|v| case.name.contains(&v)) {
            for (i, (a, e)) in actual.data().chunks_exact(4).zip(golden.rgba.chunks_exact(4)).enumerate() {
                if a != e {
                    println!("  ({}, {}): rust {a:?} c# {e:?}", i as i32 % case.width, i as i32 / case.width);
                }
            }
        }
        compared += 1;
        let outlines = case.text.faux_bold || case.name.starts_with("path/") || case.name.ends_with("_path") || case.name == "transform/perspective";
        println!("{}: max {} in {} channels{}", case.name, d.max, d.channels, if outlines { " (outlines)" } else { "" });
        if !glyph_masks_available() {
            continue;
        }
        let (outline, varies) = (if outlines { glyph_outline_tolerance(&case.name) } else { (0, 0) }, directwrite_variation(&case.name));
        let allowed = (outline.0.max(varies.0), outline.1.max(varies.1));
        if d.max > allowed.0 || d.channels > allowed.1 {
            failures.push(format!("{}: max {} in {} channels, allowed {} in {}", case.name, d.max, d.channels, allowed.0, allowed.1));
        }
    }
    println!("{compared} cases compared");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Glyphs drawn as C# draws them on Linux through Skia's FreeType backend (#943): the cases of
/// `glyphs_linux_cases.txt`, each mode's hinting and advances, the 256 px path threshold, colours, tracking, vertical
/// text, transforms that turn hinting off, faux styles and the families an Ubuntu desktop has. Compared on Linux only,
/// for the cases whose face this machine matches to the same family, `head` revision and tables C#'s did; C# bundles
/// FreeType 2.13.2 and the core uses the system's, so cases may differ by the amounts [`freetype_version_tolerance`]
/// lists. Layout (metrics and width) must match to the bit.
#[test]
fn glyphs_render_as_csharp_on_linux() {
    let Some(version) = Font::glyph_engine_version() else {
        println!("FreeType draws the glyphs on Linux only");
        return;
    };
    let goldens: HashMap<String, Golden> = read_pixels("glyphs_linux.bin").into_iter().collect();
    println!("FreeType {}.{}.{}", version.0, version.1, version.2);
    let mut failures = Vec::new();
    let (mut compared, mut exact) = (0, 0);
    for case in glyph_cases_from("glyphs_linux_cases.txt") {
        if std::env::var("PE_GLYPH_DIFF").is_ok_and(|v| !case.name.contains(&v)) {
            continue;
        }
        let (family, revision, tables) = case.face.clone().expect("Linux cases name their face");
        let golden = &goldens[&format!("glyphs/{}", case.name)];
        if family.is_empty() {
            // C# found no face (`FromFamilyName` gave null and SkiaSharp's `SKTypeface.Default` is empty on Linux), so
            // it drew nothing; Rust draws with fontconfig's default face instead (D130).
            assert!(golden.rgba.iter().skip(3).step_by(4).all(|&a| a == 0), "{}: C# drew text without a face", case.name);
            println!("{}: C# drew nothing without a face (D130), skipped", case.name);
            continue;
        }
        let font = case.text.font();
        let have = font.revision().map(|r| format!("{r:08x}"));
        let have_tables = font.face_fingerprint().map(|hash| format!("{hash:016x}"));
        // The face C# drew with, found by its family name: two families can share a revision (Liberation Sans and
        // Liberation Serif), and the case's family can resolve to another face through fontconfig's aliases.
        let same_face = Font::family_exists(&family)
            && Font::new(&family, case.text.bold, case.text.italic, case.text.font_size).same_face(&font);
        if !same_face || have.as_deref() != Some(revision.as_str()) {
            println!("{}: C# drew with {family:?} {revision}, this machine has {have:?}, skipped", case.name);
            continue;
        }
        // The face C# hashed has tables to hash here too: were `face_fingerprint` to break, every case would skip.
        assert!(tables == "-" || have_tables.is_some(), "{}: no fingerprint for {family:?} {revision}", case.name);
        // And the same tables: a family and revision can still be another face. DejaVu Serif 2.37 bold italic is
        // DejaVuSerif-BoldItalic.ttf where fonts-dejavu-extra is installed (GitHub's Ubuntu runner) and
        // DejaVuSerif-Bold.ttf slanted by fontconfig where it isn't (#1738). Ubuntu 24.04's and 26.04's builds of the
        // same font differ only in their build dates, which the hash leaves out, so they still compare.
        if have_tables.as_deref() != Some(tables.as_str()) {
            println!("{}: C# drew with {family:?} {revision} (tables {tables}), this machine has {have_tables:?}, skipped", case.name);
            continue;
        }
        let Some(allowed) = freetype_version_tolerance(&case.name, version) else {
            println!("{}: FreeType {version:?} hints it differently, skipped", case.name);
            continue;
        };
        let m = font.metrics();
        let measure = font.measure_text(&case.text.text);
        // A version the cases weren't measured with is drawn but not compared.
        let measured = allowed != (u8::MAX, usize::MAX);
        if measured && (m.ascent.to_bits(), m.descent.to_bits(), measure.to_bits()) != (case.ascent, case.descent, case.measure) {
            failures.push(format!(
                "{}: metrics {},{} width {}, C# {},{} {}",
                case.name,
                m.ascent,
                m.descent,
                measure,
                f32::from_bits(case.ascent),
                f32::from_bits(case.descent),
                f32::from_bits(case.measure)
            ));
        }
        let mut layers = Vec::new();
        if let Some(bg) = case.background {
            layers.push(Layer::raster("Background", Surface::filled(case.width, case.height, bg), PointI::new(0, 0)));
        }
        layers.push(Layer::text("Text", case.text.clone()));
        let actual = compositor::flatten(&doc_sized(case.width, case.height, layers));
        let d = diff(actual.data(), &golden.rgba);
        if std::env::var("PE_GLYPH_DIFF").is_ok_and(|v| case.name.contains(&v)) {
            for (i, (a, e)) in actual.data().chunks_exact(4).zip(golden.rgba.chunks_exact(4)).enumerate() {
                if a != e {
                    println!("  ({}, {}): rust {a:?} c# {e:?}", i as i32 % case.width, i as i32 / case.width);
                }
            }
        }
        compared += 1;
        if d.channels == 0 {
            exact += 1;
        }
        println!("{}: max {} in {} channels", case.name, d.max, d.channels);
        if d.max > allowed.0 || d.channels > allowed.1 {
            failures.push(format!("{}: max {} in {} channels, allowed {} in {}", case.name, d.max, d.channels, allowed.0, allowed.1));
        }
    }
    println!("{compared} cases compared, {exact} exact");
    // CI's Ubuntu runner has the DejaVu and Liberation faces the goldens were drawn with (#1738), so a run there that
    // compares nothing has lost the check.
    let on_ci = std::env::var("CI").is_ok_and(|v| !matches!(v.as_str(), "" | "0" | "false"));
    assert!(compared > 0 || !on_ci || std::env::var_os("PE_GLYPH_DIFF").is_some(), "no case compared on CI");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The largest channel difference and the most channels that may differ on Linux (measured), or `None` for a case not
/// to compare: where the system's FreeType hints or rasterises a glyph differently from the one SkiaSharp 3.119
/// bundles, which hints as 2.13.2 does and drops out BW pixels as 2.14 does. Measured with FreeType 2.13.2 (Ubuntu
/// 24.04, CI) and 2.14.2 (Ubuntu 26.04). Other versions are only drawn, not compared.
fn freetype_version_tolerance(name: &str, version: (u32, u32, u32)) -> Option<(u8, usize)> {
    // One edge pixel of a fake bold glyph drawn from its hinted outline differs on every version (not found yet).
    if name == "faux/bold_sharp/40" {
        return Some((25, 1));
    }
    match (version.0, version.1) {
        // 2.13's mono rasteriser keeps or drops a dropout pixel here and there at 24 px and above.
        (2, 13) if name.contains("/None/") || name.contains("aliased") => Some((255, 20)),
        (2, 13) => Some((0, 0)),
        // 2.14 hints variable TrueType fonts' advances differently (a pixel wider), and its light autohinter and
        // TrueType interpreter move a few edge pixels.
        (2, 14) if name.contains("family/Ubuntu") && name.ends_with("/sharp") => None,
        (2, 14) => Some(match name {
            "mode/DejaVu Sans/Strong/9" | "mode/DejaVu Sans/Smooth/9" => (1, 2),
            "mode/Liberation Sans/Strong/13" | "mode/Liberation Sans/Smooth/13" | "family/Arial/13" => (16, 4),
            "size/smooth/12.7" => (11, 4),
            "family/Liberation Serif/13" => (44, 4),
            "family/Liberation Mono/13" => (38, 6),
            _ => (0, 0),
        }),
        _ => Some((u8::MAX, usize::MAX)),
    }
}

/// The cases where DirectWrite's mask for a glyph differs from one C# run to the next, even with each case drawn in a
/// process of its own: a pixel or a few edge pixels of one glyph, by the amount the two C# runs differ (measured, the
/// largest channel difference and the number of channels). C#'s Skia draws through DirectWrite's shared factory,
/// whose caches other processes share; ours draws through an isolated one, so it always lands on the same one of the
/// two.
fn directwrite_variation(name: &str) -> (u8, usize) {
    match name {
        "text/center" => (51, 3),
        "text/vertical_box" => (29, 1),
        "gasp/impact/21" => (24, 1),
        "nogasp/lucida/20" => (25, 1),
        "family/Times New Roman/13" => (35, 1),
        "family/Times New Roman/31" => (51, 61),
        "family/Courier New/13" => (29, 2),
        "family/Courier New/31" => (74, 83),
        "family/Consolas/31" => (15, 1),
        "family/Georgia/31" => (54, 68),
        "family/Tahoma/13" => (21, 1),
        "family/Verdana/13" => (25, 3),
        "family/Verdana/31" => (51, 60),
        "family/Calibri/31" => (51, 27),
        "simulated/lucida_italic" => (21, 1),
        "simulated/lucida_bold_italic_faux_italic" => (11, 1),
        // The plain "#" of Segoe UI Emoji next to colour glyphs: one C# batch matched this exactly, the next drew three
        // edge pixels of it differently (#1025).
        "colour/mixed" => (21, 12),
        _ => (0, 0),
    }
}

/// The largest channel difference and the most channels that may differ where Skia fills outlines, measured: none.
/// Faux bold glyphs are made from DirectWrite's outlines with the port of Skia's scan converters, and text drawn from
/// paths (above 256 px or through perspective) is filled as Skia's `drawPath` fills it (#1025).
fn glyph_outline_tolerance(_name: &str) -> (u8, usize) {
    (0, 0)
}

fn produce_paths() -> String {
    let mut s = String::new();
    let mut doc = PhotoDocument::new(16, 16);
    doc.title = "Test".into();
    let log = |doc: &PhotoDocument, label: &str| {
        let names: Vec<&str> = doc.history().entries().iter().map(|e| e.name.as_str()).collect();
        let paths: Vec<&str> = doc.paths.iter().map(|p| p.name.as_str()).collect();
        format!(
            "## {label}\nhistory=[{}] index={} paths=[{}] work={} active={}\n",
            names.join(", "),
            doc.history().index(),
            paths.join(", "),
            doc.work_path.as_ref().map_or("-".to_string(), |w| w.sub_paths.len().to_string()),
            doc.active_path_name().unwrap_or_else(|| "-".into())
        )
    };
    doc.init_history("Open");
    doc.work_path = Some(vector_sample());
    doc.active_path = Some(ActivePath::Work);
    doc.commit("Work");
    s += &log(&doc, "work");
    doc.paths.push(NamedPath { name: "Path 1".into(), path: vector_sample() });
    doc.paths.push(NamedPath { name: "Path 2".into(), path: VectorPath::default() });
    doc.active_path = Some(ActivePath::Saved(1));
    doc.commit("Save");
    s += &log(&doc, "saved");
    doc.undo();
    s += &log(&doc, "undo_saved");
    doc.redo();
    s += &log(&doc, "redo");
    doc.active_path = Some(ActivePath::Work);
    doc.jump_to(0);
    s += &log(&doc, "jump_start_from_work");
    doc.jump_to(2);
    s += &log(&doc, "jump_end");
    doc.active_path = Some(ActivePath::Saved(0));
    doc.commit("Edit");
    doc.undo();
    s += &log(&doc, "undo_keeps_saved");
    doc.active_path = Some(ActivePath::Work);
    doc.jump_to(1);
    s += &log(&doc, "jump_keeps_work");
    s
}

fn vector_sample() -> VectorPath {
    let a = SubPath::new(vec![
            PathAnchor::corner(pt(2.0, 3.0)),
            PathAnchor::new(pt(20.0, 4.0), pt(16.0, 1.0), pt(24.0, 8.0), true),
            PathAnchor::corner(pt(18.0, 22.0)),
            PathAnchor::new(pt(5.0, 19.0), pt(9.0, 23.0), pt(5.0, 19.0), false),
        ], true);
    let b = SubPath::new(vec![PathAnchor::corner(pt(26.0, 26.0)), PathAnchor::new(pt(30.0, 12.0), pt(31.0, 20.0), pt(29.0, 6.0), true)], false);
    VectorPath { sub_paths: vec![a, b], fill_type: FillType::Winding }
}

#[test]
fn paths_follow_history_as_in_csharp() {
    assert_eq!(produce_paths(), read_text("paths.txt"));
}
