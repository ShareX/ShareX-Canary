//! Inputs and goldens shared by the parity tests. The patterns are the same integer formulas C# made the goldens'
//! inputs with, and the dumps print what C#'s dumps printed.
#![allow(dead_code)]

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{Color, Layer, LayerContent, Mask, PhotoDocument, Point, PointI, Rect, Surface, color};

pub mod project_doc;

/// The images C# wrote to `tests/golden/io`: name, and whether the pixels are opaque.
pub fn image_files() -> [(&'static str, bool); 8] {
    [("png.png", false), ("jpeg.jpg", true), ("lossless.webp", false), ("lossy.webp", false), ("bmp.bmp", false), ("opaque.bmp", true), ("gif.gif", false), ("tiff.tif", false)]
}

pub const SIZE: i32 = 16;

/// A premultiplied `0xAARRGGBB` pixel of a test pattern.
pub fn pattern(kind: i32, x: i32, y: i32, w: i32, h: i32) -> u32 {
    let (a, r, g, b) = match kind {
        0 => ([255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize], x * 255 / (w - 1), y * 255 / (h - 1), ((x ^ y) * 16) & 255),
        1 => ([255, 180, 90, 255, 30][((x + 2 * y) % 5) as usize], 255 - x * 255 / (w - 1), (x * y * 7) & 255, y * 255 / (h - 1)),
        _ => ([255, 230, 140][((x + y) % 3) as usize], (x * 47) & 255, 255 - y * 255 / (h - 1), (x * y * 13) & 255),
    };
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

pub fn mask_pattern(kind: i32, x: i32, y: i32, w: i32, h: i32) -> u8 {
    match kind {
        0 => ((x + y) * 255 / (w + h - 2)) as u8,
        _ => {
            if x < w / 2 {
                255
            } else {
                (y * 255 / (h - 1)) as u8
            }
        }
    }
}

pub fn pixmap(kind: i32, w: i32, h: i32) -> Pixmap {
    let mut pixmap = Pixmap::new(w as u32, h as u32).unwrap();
    for (i, px) in pixmap.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(kind, i as i32 % w, i as i32 / w, w, h));
    }
    pixmap
}

pub fn surface(kind: i32, w: i32, h: i32) -> Surface {
    Surface::from_pixmap(pixmap(kind, w, h))
}

pub fn mask(kind: i32) -> Mask {
    mask_sized(kind, SIZE, SIZE)
}

pub fn mask_sized(kind: i32, w: i32, h: i32) -> Mask {
    let data = (0..w * h).map(|i| mask_pattern(kind, i % w, i / w, w, h)).collect();
    Mask::from_data(w, h, data)
}

pub fn raster(name: &str, kind: i32) -> Layer {
    raster_at(name, kind, SIZE, SIZE, 0, 0)
}

pub fn raster_at(name: &str, kind: i32, w: i32, h: i32, ox: i32, oy: i32) -> Layer {
    Layer::raster(name, surface(kind, w, h), PointI::new(ox, oy))
}

/// A 16 x 16 document with no background holding these layers, the top one active.
pub fn doc(layers: Vec<Layer>) -> PhotoDocument {
    let mut doc = PhotoDocument::with_options(SIZE, SIZE, 72.0, false, None);
    doc.title = "Test".into();
    let root = doc.root().id();
    for layer in layers {
        doc.add_to_group(root, layer, None);
    }
    doc.active_layer = doc.root().children().last().map(|l| l.id());
    doc
}

pub fn rgba(pixmap: &Pixmap) -> Vec<u8> {
    pixmap.data().to_vec()
}

pub fn hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

pub struct Golden {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
}

/// Reads a pixel golden written by `PixelWriter`.
pub fn read_pixels(name: &str) -> Vec<(String, Golden)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(&data[..8], b"SXPEGLD1");
    let mut pos = 8;
    let take = |pos: &mut usize, n: usize| {
        let s = data[*pos..*pos + n].to_vec();
        *pos += n;
        s
    };
    let mut out = Vec::new();
    while pos < data.len() {
        let take = |n: usize| take(&mut pos, n);
        let mut take = take;
        let n = u16::from_le_bytes(take(2).try_into().unwrap()) as usize;
        let name = String::from_utf8(take(n)).unwrap();
        let width = i32::from_le_bytes(take(4).try_into().unwrap());
        let height = i32::from_le_bytes(take(4).try_into().unwrap());
        let len = i32::from_le_bytes(take(4).try_into().unwrap()) as usize;
        let rgba = take(len);
        out.push((name, Golden { width, height, rgba }));
    }
    out
}

pub fn read_text(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).replace("\r\n", "\n")
}

/// How far an image is from its golden: the largest channel difference and the number of differing channels.
#[derive(Default, Clone, Copy, Debug)]
pub struct Diff {
    pub max: u8,
    pub channels: usize,
}

pub fn diff(actual: &[u8], expected: &[u8]) -> Diff {
    assert_eq!(actual.len(), expected.len(), "image size");
    let mut d = Diff::default();
    for (a, e) in actual.iter().zip(expected) {
        let delta = a.abs_diff(*e);
        if delta > 0 {
            d.channels += 1;
            d.max = d.max.max(delta);
        }
    }
    d
}

/// Compares every produced image with its golden. `tolerance` gives, for a case name, the largest channel difference
/// and the most channels allowed to differ (`None`: exact). Prints the differences.
pub fn compare_all(golden: &str, produced: &HashMap<String, Pixmap>, tolerance: &dyn Fn(&str) -> Option<(u8, usize)>) {
    let goldens = read_pixels(golden);
    assert_eq!(goldens.len(), produced.len(), "{golden}: number of cases");
    let mut failures = Vec::new();
    let mut report = String::new();
    let (mut exact, mut within) = (0, 0);
    for (name, g) in &goldens {
        let actual = produced.get(name).unwrap_or_else(|| panic!("{golden}: no Rust result for {name}"));
        assert_eq!((actual.width() as i32, actual.height() as i32), (g.width, g.height), "{name}: size");
        let d = diff(actual.data(), &g.rgba);
        let (allowed, channels) = tolerance(name).unwrap_or((0, 0));
        if d.max == 0 {
            exact += 1;
        } else {
            within += 1;
            writeln!(report, "{name}: max {} in {} channels", d.max, d.channels).unwrap();
        }
        if d.max > allowed || d.channels > channels {
            failures.push(format!("{name}: max {} in {} channels, allowed {allowed} in {channels}", d.max, d.channels));
        }
    }
    println!("{golden}: {exact} exact, {within} within tolerance\n{report}");
    assert!(failures.is_empty(), "{golden}:\n{}", failures.join("\n"));
}

/// A float as C# prints it in the dumps.
pub fn f(v: f32) -> String {
    v.to_string()
}

pub fn p(v: Point) -> String {
    format!("{},{}", f(v.x), f(v.y))
}

pub fn r(v: Rect) -> String {
    format!("{},{},{},{}", f(v.left), f(v.top), f(v.right), f(v.bottom))
}

/// A float written as its bits (`f` and eight hex digits), as [`bits`] writes it.
pub fn float(token: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(token.strip_prefix('f').expect("a float"), 16).unwrap())
}

/// A color written as `r:g:b:a`.
pub fn color_of(token: &str) -> Color {
    let c: Vec<u8> = token.split(':').map(|v| v.parse().unwrap()).collect();
    Color::rgba(c[0], c[1], c[2], c[3])
}

/// Whether this platform rasterizes glyph masks as the C# goldens did.
pub fn glyph_masks_available() -> bool {
    cfg!(windows)
}

pub fn b(v: bool) -> &'static str {
    if v { "1" } else { "0" }
}

/// The document's structure as C#'s dump printed it.
pub fn dump_document(doc: &PhotoDocument) -> String {
    let mut s = String::new();
    let name = |id: Option<u64>| id.and_then(|id| doc.find_layer(id)).map_or("-".to_string(), |l| format!("\"{}\"", l.name));
    let selected: Vec<String> = doc.selected_layers().iter().map(|&id| doc.find_layer(id).unwrap().name.clone()).collect();
    let selection = doc.selection().map_or("-".to_string(), |m| hash(m.data()));
    writeln!(
        s,
        "doc {}x{} res={} active={} editingMask={} selected=[{}] selection={}",
        doc.width(),
        doc.height(),
        doc.resolution,
        name(doc.active_layer),
        b(doc.editing_mask),
        selected.join(","),
        selection
    )
    .unwrap();
    fn walk(s: &mut String, layer: &Layer, depth: usize) {
        for child in layer.children() {
            writeln!(s, "{}{}", " ".repeat(depth * 2), dump_layer(child)).unwrap();
            if child.is_group() {
                walk(s, child, depth + 1);
            }
        }
    }
    walk(&mut s, doc.root(), 1);
    s
}

pub fn dump_layer(l: &Layer) -> String {
    let mut s = format!(
        "{} \"{}\" vis={} op={} fill={} blend={} clip={} locks={}{}{}{} bg={} link={} mask={} maskOn={}",
        l.kind().id(),
        l.name,
        b(l.visible),
        l.opacity,
        l.fill_opacity,
        l.blend_mode.id(),
        b(l.is_clipped),
        b(l.lock_transparency),
        b(l.lock_pixels),
        b(l.lock_position),
        b(l.lock_all),
        b(l.is_background),
        l.link_id,
        l.mask.as_ref().map_or("-".to_string(), |m| hash(m.data())),
        b(l.mask_enabled)
    );
    match &l.content {
        LayerContent::Raster(r) => write!(
            s,
            " off={},{} size={}x{} px={}",
            r.offset.x,
            r.offset.y,
            r.surface.width(),
            r.surface.height(),
            hash(r.surface.pixmap().data())
        )
        .unwrap(),
        LayerContent::Group(g) => write!(
            s,
            " expanded={} artboard={}",
            b(g.expanded),
            g.artboard_bounds.map_or("-".to_string(), |a| format!("{},{},{},{}", a.left, a.top, a.right, a.bottom))
        )
        .unwrap(),
        LayerContent::Fill(f) => write!(
            s,
            " fill={} color={} gradient={} pattern={} scale={}",
            f.fill_kind.id(),
            f.color.to_hex(true),
            gradient(&f.gradient),
            f.pattern.as_ref().map_or("-", |p| p.name.as_str()),
            f.pattern_scale
        )
        .unwrap(),
        LayerContent::SmartObject(so) => write!(
            s,
            " source={}x{} px={} transform={} filters={}",
            so.source.width(),
            so.source.height(),
            hash(so.source.pixmap().data()),
            so.transform.values.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            so.filters.len()
        )
        .unwrap(),
        LayerContent::Adjustment(a) => write!(
            s,
            " adjustment={} values={} gradient={}",
            a.settings.kind.id(),
            a.settings.values.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";"),
            a.settings.gradient.as_ref().map_or("-".to_string(), gradient)
        )
        .unwrap(),
        _ => {}
    }
    match &l.style {
        None => s.push_str(" style=-"),
        Some(st) => write!(
            s,
            " style={}{}{}{}{}/{}",
            b(st.drop_shadow),
            b(st.stroke),
            b(st.outer_glow),
            b(st.color_overlay),
            b(st.inner_shadow),
            st.stroke_size
        )
        .unwrap(),
    }
    s
}

pub fn gradient(g: &sharex_photo_editor::GradientDefinition) -> String {
    let stops: Vec<String> = g.stops.iter().map(|s| format!("{}:{}", s.position, s.color.to_hex(true))).collect();
    format!("{}/{}/{}/{}/{}", g.name, g.gradient_type.id(), g.angle, b(g.reverse), stops.join(";"))
}

/// Splits a text golden into its `## label` sections.
pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(label) = line.strip_prefix("## ") {
            out.push((label.to_string(), String::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    out
}

/// Splits a line into its numbers and the text between them.
fn tokens(line: &str) -> (Vec<f64>, Vec<String>) {
    let mut numbers = Vec::new();
    let mut texts = vec![String::new()];
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        let starts_number = c.is_ascii_digit() || (c == '-' && texts.last().is_some_and(|t| !t.ends_with(|x: char| x.is_alphanumeric())));
        if starts_number {
            let mut n = String::new();
            n.push(c);
            chars.next();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() || d == '.' || d == 'E' || d == 'e' || ((d == '-' || d == '+') && n.ends_with(['E', 'e'])) {
                    n.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            match n.parse::<f64>() {
                Ok(v) => {
                    numbers.push(v);
                    texts.push(String::new());
                }
                Err(_) => texts.last_mut().unwrap().push_str(&n),
            }
        } else {
            texts.last_mut().unwrap().push(c);
            chars.next();
        }
    }
    (numbers, texts)
}

/// The largest difference between the numbers of two lines whose other text is the same, or `None` when the text
/// differs.
pub fn line_number_diff(a: &str, b: &str) -> Option<f64> {
    let (na, ta) = tokens(a);
    let (nb, tb) = tokens(b);
    if ta != tb || na.len() != nb.len() {
        return None;
    }
    Some(na.iter().zip(&nb).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max))
}

/// Compares two text sections line by line, allowing numbers to differ by up to `tolerance`. Returns the largest
/// number difference, or an error describing the first line that differs otherwise.
pub fn compare_section(actual: &str, expected: &str, tolerance: f64) -> Result<f64, String> {
    let (a, e): (Vec<&str>, Vec<&str>) = (actual.lines().collect(), expected.lines().collect());
    if a.len() != e.len() {
        return Err(format!("{} lines, C# has {}", a.len(), e.len()));
    }
    let mut max = 0.0f64;
    for (x, y) in a.iter().zip(&e) {
        match line_number_diff(x, y) {
            Some(d) if d <= tolerance => max = max.max(d),
            Some(d) => return Err(format!("numbers off by {d}:\nC#:   {y}\nRust: {x}")),
            None => return Err(format!("C#:   {y}\nRust: {x}")),
        }
    }
    Ok(max)
}

// Text and mask helpers for the imaging tests (PE-03).

pub fn bits(v: f32) -> String {
    format!("f{:08x}", v.to_bits())
}

pub fn bits_all(v: &[f32]) -> String {
    v.iter().map(|&v| bits(v)).collect::<Vec<_>>().join(" ")
}

pub fn c(c: Color) -> String {
    format!("{},{},{},{}", c.r, c.g, c.b, c.a)
}

/// ULPs between two floats given as bits; NaNs with the same bits are equal.
pub fn ulps(a: u32, b: u32) -> u64 {
    let key = |v: u32| if v & 0x8000_0000 != 0 { -((v & 0x7FFF_FFFF) as i64) } else { v as i64 };
    (key(a) - key(b)).unsigned_abs()
}

/// How far a float in a text golden may be from C#'s: within `ulps` ULPs, or within `abs` of it (for values near
/// zero, where a last-bit difference upstream is a huge number of ULPs).
#[derive(Clone, Copy)]
pub struct Tol {
    pub ulps: u64,
    pub abs: f32,
}

pub const EXACT: Tol = Tol { ulps: 0, abs: 0.0 };

/// Compares two text dumps token by token: integers exactly, floats within `allowed(line)` for a line of the golden.
/// Prints the largest ULP and absolute differences per line kind (the first word).
pub fn compare_text(name: &str, produced: &str, allowed: &dyn Fn(&str) -> Tol) {
    let golden = read_text(name);
    let (g, p): (Vec<&str>, Vec<&str>) = (golden.lines().collect(), produced.lines().collect());
    assert_eq!(g.len(), p.len(), "{name}: number of lines");
    let mut worst: HashMap<String, (u64, f32)> = HashMap::new();
    let mut failures = Vec::new();
    for (i, (gl, pl)) in g.iter().zip(&p).enumerate() {
        let kind = gl.split([' ', ':']).next().unwrap_or("").to_string();
        let (gt, pt): (Vec<&str>, Vec<&str>) = (gl.split(' ').collect(), pl.split(' ').collect());
        let tol = allowed(gl);
        let mut ok = gt.len() == pt.len();
        let (mut line_ulps, mut line_abs) = (0u64, 0f32);
        if ok {
            for (a, b) in gt.iter().zip(&pt) {
                let float = |t: &str| t.len() == 9 && t.starts_with('f') && u32::from_str_radix(&t[1..], 16).is_ok();
                if float(a) && float(b) {
                    let (x, y) = (u32::from_str_radix(&a[1..], 16).unwrap(), u32::from_str_radix(&b[1..], 16).unwrap());
                    let d = ulps(x, y);
                    let abs = (f32::from_bits(x) - f32::from_bits(y)).abs();
                    let abs = if d == 0 { 0.0 } else if abs.is_nan() { f32::INFINITY } else { abs };
                    line_ulps = line_ulps.max(d);
                    line_abs = line_abs.max(abs);
                    if d > tol.ulps && abs > tol.abs {
                        ok = false;
                    }
                } else if a != b {
                    ok = false;
                }
            }
        }
        let entry = worst.entry(kind).or_default();
        *entry = (entry.0.max(line_ulps), entry.1.max(line_abs));
        if !ok {
            failures.push(format!("line {}: {line_ulps} ULPs, {line_abs:e} apart
  C#:   {gl}
  Rust: {pl}", i + 1));
        }
    }
    let mut kinds: Vec<_> = worst.iter().collect();
    kinds.sort_by(|a, b| a.0.cmp(b.0));
    println!("{name}: largest (ULP, absolute) difference by case: {kinds:?}");
    assert!(failures.is_empty(), "{name}: {} lines differ
{}", failures.len(), failures.iter().take(20).cloned().collect::<Vec<_>>().join("
"));
}

/// A 30 x 24 mask of blobs: a disc, a box with a hole and a few partly covered pixels.
pub fn blobs() -> Mask {
    let (w, h) = (30, 24);
    let mut data = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let disc = (x - 10) * (x - 10) + (y - 9) * (y - 9) < 49;
            let boxed = x > 18 && x < 26 && y > 4 && y < 20 && !((21..=22).contains(&x) && (10..=12).contains(&y));
            let v = if disc || boxed {
                255
            } else if (x + y) % 7 == 0 && y > 15 {
                130
            } else if x == 3 && y > 18 {
                127
            } else {
                0
            };
            data[(y * w + x) as usize] = v;
        }
    }
    Mask::from_data(w, h, data)
}

