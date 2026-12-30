//! Runs, times and compares image effects, to check them against the C# Image Editor's output for the same input and
//! values.
//!
//! cargo run -p sharex-imaging --example effect_parity -- gen <out.png>
//!     writes the test image: gradients, hard edges, noise, text-like strokes and a half transparent corner.
//!     `gen <out.png> <width> <height>` writes it at another size (the shapes stay where they are).
//! cargo run -p sharex-imaging --example effect_parity -- pattern <out.png> [<width> <height>]
//!     writes the Photo editor parity tests' translucent pattern, an input for `STRAIGHT=1` runs.
//! cargo run -p sharex-imaging --example effect_parity --release -- time <in.png>
//!     times every effect at its defaults.
//! cargo run -p sharex-imaging --example effect_parity -- run <effect id> <in.png> <out.png> [key=value ...]
//!     runs the Rust effect (with `STRAIGHT=1` as the Photo editor runs it, on an unpremultiplied bitmap).
//! cargo run -p sharex-imaging --example effect_parity -- diff <a.png> <b.png> [diff.png]
//!     prints how far apart two images are, and writes the difference amplified 8 times.
//! cargo run -p sharex-imaging --example effect_parity -- list
//!     prints the catalog.
//! cargo run -p sharex-imaging --example effect_parity -- impulse <out.png>
//!     writes a 41 x 41 transparent image with one white pixel in the middle, to measure a kernel.
//! cargo run -p sharex-imaging --example effect_parity -- row <in.png> <y>
//!     prints the pixels of row `y`.
//!
//! Values: numbers for sliders and number boxes, true/false for toggles, the option index for lists, #AARRGGBB or
//! #RRGGBB for colors, text as is.

use image::{Rgba, RgbaImage};
use sharex_imaging::effects::{self, ParamKind, Value};

pub fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gen") => {
            let size = |i: usize, d: u32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
            test_image(size(2, 320), size(3, 240))
                .save(&args[1])
                .expect("write the test image")
        }
        Some("pattern") => {
            // The Photo editor parity tests' translucent pattern (`Fixtures.Pattern(0, ...)`), here at any size.
            let size = |i: usize, d: u32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
            pattern(size(2, 320), size(3, 240))
                .save(&args[1])
                .expect("write the pattern")
        }
        Some("time") => {
            // Every effect at its defaults on the image, one line each: id and milliseconds.
            let src = image::open(&args[1]).expect("read the input").to_rgba8();
            for d in effects::catalog() {
                let start = std::time::Instant::now();
                let _ = d.apply(&src, &d.defaults());
                println!("{}	{}", d.id, start.elapsed().as_millis());
            }
        }
        Some("alt") => {
            let def = effects::find(&args[1]).expect("effect");
            let mut out = Vec::new();
            for p in def.params.iter() {
                let s = match p.kind {
                    ParamKind::Slider {
                        max,
                        default,
                        tick,
                        snap,
                        ..
                    } => format!(
                        "{}",
                        if snap && tick > 0.0 {
                            default + ((max - default) / 4.0 / tick).round_ties_even() * tick
                        } else {
                            default + (max - default) / 4.0
                        }
                    ),
                    ParamKind::Number { max, default, .. } => {
                        format!("{}", default + ((max - default) / 4.0).round_ties_even())
                    }
                    ParamKind::Toggle { default } => format!("{}", !default),
                    ParamKind::Choice { options, .. } => format!("{}", options.len() - 1),
                    ParamKind::Color { .. } => "#B40AC81E".into(),
                    ParamKind::Text { .. } => "Abc".into(),
                    ParamKind::FilePath { default } => default.into(),
                };
                out.push(format!("{}={}", p.key, s));
            }
            println!("{}", out.join(" "));
        }
        Some("run") => run(&args[1], &args[2], &args[3], &args[4..]),
        Some("diff") => diff(&args[1], &args[2], args.get(3).map(String::as_str)),
        Some("list") => {
            for d in effects::catalog() {
                println!(
                    "{:?}	{}	{}	{}	{}	{}	{}",
                    d.category,
                    d.id,
                    d.name,
                    if d.immediate {
                        "Immediate"
                    } else {
                        "Previewable"
                    },
                    d.icon,
                    d.params.len(),
                    d.description
                );
            }
        }
        Some("impulse") => {
            let mut im = RgbaImage::new(41, 41);
            im.put_pixel(20, 20, Rgba([255, 255, 255, 255]));
            im.save(&args[1]).expect("write the impulse");
        }
        Some("map") => {
            // Where two images differ, one character a pixel: `.` the same, digits the largest channel difference in
            // tens (premultiplied), `#` 100 or more. For images of a few hundred pixels across.
            let a = image::open(&args[1]).expect("read a").to_rgba8();
            let b = image::open(&args[2]).expect("read b").to_rgba8();
            let pm = |p: &Rgba<u8>| {
                [0usize, 1, 2].map(|i| ((p[i] as u32 * p[3] as u32 + 127) / 255) as i32)
            };
            for y in 0..a.height().min(b.height()) {
                let line: String = (0..a.width().min(b.width()))
                    .map(|x| {
                        let (pa, pb) = (a.get_pixel(x, y), b.get_pixel(x, y));
                        let (ca, cb) = (pm(pa), pm(pb));
                        let m = (0..3)
                            .map(|i| (ca[i] - cb[i]).abs())
                            .max()
                            .unwrap()
                            .max((pa[3] as i32 - pb[3] as i32).abs());
                        match m {
                            0 => '.',
                            1..=9 => '1',
                            10..=99 => char::from(b'0' + (m / 10) as u8),
                            _ => '#',
                        }
                    })
                    .collect();
                println!("{line}");
            }
        }
        Some("col") => {
            let im = image::open(&args[1]).expect("read").to_rgba8();
            let x: u32 = args[2].parse().expect("x");
            let col: Vec<String> = (0..im.height())
                .map(|y| format!("{y}:{:?}", &im.get_pixel(x, y).0[..3]))
                .collect();
            println!("{}", col.join(" "));
        }
        Some("row") => {
            let im = image::open(&args[1]).expect("read").to_rgba8();
            let y: u32 = args[2].parse().expect("y");
            let row: Vec<String> = (0..im.width())
                .map(|x| format!("{:?}", im.get_pixel(x, y).0))
                .collect();
            println!("{}", row.join(" "));
        }
        _ => eprintln!("usage: gen <out> | run <id> <in> <out> [k=v ...] | diff <a> <b> [diff]"),
    }
}

fn test_image(w: u32, h: u32) -> RgbaImage {
    let mut seed = 12345u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 41) as i32 - 20
    };
    RgbaImage::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let mut r = (fx * 255.0) as i32;
        let mut g = (fy * 255.0) as i32;
        let mut b = ((1.0 - fx) * 180.0 + 40.0) as i32;
        // A dark disc and a white bar: hard edges.
        let (dx, dy) = (x as f32 - 90.0, y as f32 - 110.0);
        if dx * dx + dy * dy < 45.0 * 45.0 {
            (r, g, b) = (30, 30, 40);
        }
        if (180..290).contains(&x) && (60..80).contains(&y) {
            (r, g, b) = (250, 250, 250);
        }
        // Thin strokes, like text.
        if (200..300).contains(&x) && (120..200).contains(&y) && (x % 9 < 2 || y % 13 < 2) {
            (r, g, b) = (20, 20, 20);
        }
        let n = noise();
        let c = |v: i32| (v + n / 2).clamp(0, 255) as u8;
        let a = if x > 260 && y > 190 { 128 } else { 255 };
        Rgba([c(r), c(g), c(b), a])
    })
}

/// `Fixtures.Pattern(0, x, y, w, h)`: alpha in diagonal bands from opaque to transparent over gradients, stored
/// premultiplied and read back straight as a PNG holds it.
fn pattern(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let (x, y, w, h) = (x as i32, y as i32, w as i32, h as i32);
        let a = [255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize];
        let (r, g, b) = (
            x * 255 / (w - 1).max(1),
            y * 255 / (h - 1).max(1),
            ((x ^ y) * 16) & 255,
        );
        let pm = |c: i32| (c * a + 127) / 255;
        let un = |p: i32| {
            if a == 0 {
                0
            } else {
                ((p * 255 + a / 2) / a).min(255) as u8
            }
        };
        Rgba([un(pm(r)), un(pm(g)), un(pm(b)), a as u8])
    })
}

fn parse_value(kind: ParamKind, text: &str) -> Value {
    match kind {
        ParamKind::Slider { .. } | ParamKind::Number { .. } => {
            Value::Number(text.parse().expect("a number"))
        }
        ParamKind::Toggle { .. } => Value::Bool(text.eq_ignore_ascii_case("true")),
        ParamKind::Choice { .. } => Value::Choice(text.parse().expect("an option index")),
        ParamKind::Color { .. } => {
            let hex = text.trim_start_matches('#');
            let v = u32::from_str_radix(hex, 16).expect("a hex color");
            let argb = if hex.len() == 6 { 0xFF00_0000 | v } else { v };
            Value::Color([
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8,
                (argb >> 24) as u8,
            ])
        }
        ParamKind::Text { .. } | ParamKind::FilePath { .. } => Value::Text(text.to_string()),
    }
}

fn run(id: &str, input: &str, output: &str, values: &[String]) {
    let def = effects::find(id).unwrap_or_else(|| panic!("no effect {id}"));
    let mut v = def.defaults();
    for kv in values {
        let (k, text) = kv.split_once('=').expect("key=value");
        let i = v
            .index_of(k)
            .unwrap_or_else(|| panic!("{id} has no parameter {k}"));
        v.set(i, parse_value(def.params[i].kind, text));
    }
    let mut src = image::open(input).expect("read the input").to_rgba8();
    // C# decodes the input premultiplied, and its straight mode unpremultiplies that, as the Photo editor's layers
    // (premultiplied) hand it over; `apply` does the same for the Image Editor's.
    if std::env::var("STRAIGHT").as_deref() == Ok("1") {
        if let Some(held) = effects::premultiplied_round_trip(&src) {
            src = held;
        }
    }
    let start = std::time::Instant::now();
    // STRAIGHT=1: as the Photo editor's smart filters run it, on an unpremultiplied bitmap.
    let out = if std::env::var("STRAIGHT").as_deref() == Ok("1") {
        def.apply_unpremultiplied(&src, &v)
    } else {
        def.apply(&src, &v)
    };
    eprintln!("{id}: {} ms", start.elapsed().as_millis());
    out.save(output).expect("write the output");
}

fn diff(a: &str, b: &str, out: Option<&str>) {
    let a = image::open(a).expect("read a").to_rgba8();
    let b = image::open(b).expect("read b").to_rgba8();
    if a.dimensions() != b.dimensions() {
        println!("SIZE {:?} vs {:?}", a.dimensions(), b.dimensions());
        return;
    }
    let (mut max, mut sum, mut over2, mut over16) = (0u8, 0u64, 0u64, 0u64);
    let mut d = RgbaImage::new(a.width(), a.height());
    for ((pa, pb), pd) in a.pixels().zip(b.pixels()).zip(d.pixels_mut()) {
        // Compared premultiplied, as they are seen: the color of a nearly transparent pixel barely counts.
        let pm =
            |p: &Rgba<u8>| [0usize, 1, 2].map(|i| ((p[i] as u32 * p[3] as u32 + 127) / 255) as u8);
        let (pa, pb) = (
            {
                let c = pm(pa);
                Rgba([c[0], c[1], c[2], pa[3]])
            },
            {
                let c = pm(pb);
                Rgba([c[0], c[1], c[2], pb[3]])
            },
        );
        let m = (0..4).map(|i| pa[i].abs_diff(pb[i])).max().unwrap();
        max = max.max(m);
        sum += (0..4).map(|i| pa[i].abs_diff(pb[i]) as u64).sum::<u64>();
        over2 += (m > 2) as u64;
        over16 += (m > 16) as u64;
        let amp = (m as u32 * 8).min(255) as u8;
        *pd = Rgba([amp, amp, amp, 255]);
    }
    // WHERE=<n> lists the n pixels furthest apart (premultiplied), with both colours (straight), to find what differs.
    if let Some(count) = std::env::var("WHERE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
    {
        let mut worst: Vec<(u8, u32, u32)> = a
            .enumerate_pixels()
            .map(|(x, y, pa)| {
                // Ranked premultiplied, as the summary compares them.
                let pm = |p: &Rgba<u8>| {
                    [0usize, 1, 2].map(|i| ((p[i] as u32 * p[3] as u32 + 127) / 255) as u8)
                };
                let (qa, qb) = (pm(pa), pm(b.get_pixel(x, y)));
                let m = (0..3)
                    .map(|i| qa[i].abs_diff(qb[i]))
                    .chain([pa[3].abs_diff(b.get_pixel(x, y)[3])])
                    .max()
                    .unwrap();
                (m, x, y)
            })
            .filter(|w| w.0 > 0)
            .collect();
        worst.sort_by(|p, q| q.0.cmp(&p.0).then((p.2, p.1).cmp(&(q.2, q.1))));
        for (m, x, y) in worst.into_iter().take(count) {
            println!(
                "  ({x}, {y}) {m}: {:?} vs {:?}",
                a.get_pixel(x, y).0,
                b.get_pixel(x, y).0
            );
        }
    }
    let n = (a.width() * a.height()) as f64;
    println!(
        "max {max}  mean {:.3}  >2: {:.2}%  >16: {:.2}%",
        sum as f64 / (n * 4.0),
        over2 as f64 * 100.0 / n,
        over16 as f64 * 100.0 / n
    );
    if let Some(out) = out {
        d.save(out).expect("write the difference");
    }
}
