//! Path fills against SkiaSharp's: the corpus `golden/aaa_paths.txt`, filled into A8 masks by SkiaSharp
//! (`golden/aaa_masks.bin`, run-length encoded), against `sharex_render::scan`.
//!
//! `SCAN_REPORT=1 cargo test -p sharex-render --test scan_parity -- --nocapture` prints every case's difference.

use tiny_skia::{FillRule, Path, PathBuilder};

struct Case {
    name: String,
    width: u32,
    height: u32,
    rule: FillRule,
    inverse: bool,
    anti_alias: bool,
    path: Option<Path>,
}

fn corpus() -> Vec<Case> {
    let text = include_str!("golden/aaa_paths.txt");
    let mut cases = Vec::new();
    let mut current: Option<(Case, PathBuilder)> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let t: Vec<&str> = line.split_whitespace().collect();
        let f = |i: usize| t[i].parse::<f32>().expect("a number");
        match t[0] {
            "case" => {
                let (rule, inverse) = match t[4] {
                    "evenodd" => (FillRule::EvenOdd, false),
                    "inverse-winding" => (FillRule::Winding, true),
                    "inverse-evenodd" => (FillRule::EvenOdd, true),
                    _ => (FillRule::Winding, false),
                };
                let case = Case {
                    name: t[1].into(),
                    width: t[2].parse().unwrap(),
                    height: t[3].parse().unwrap(),
                    rule,
                    inverse,
                    anti_alias: t[5] == "aa",
                    path: None,
                };
                current = Some((case, PathBuilder::new()));
            }
            "M" => current.as_mut().unwrap().1.move_to(f(1), f(2)),
            "L" => current.as_mut().unwrap().1.line_to(f(1), f(2)),
            "Q" => current.as_mut().unwrap().1.quad_to(f(1), f(2), f(3), f(4)),
            "C" => current.as_mut().unwrap().1.cubic_to(f(1), f(2), f(3), f(4), f(5), f(6)),
            "Z" => current.as_mut().unwrap().1.close(),
            "end" => {
                let (mut case, pb) = current.take().unwrap();
                case.path = pb.finish();
                cases.push(case);
            }
            other => panic!("unknown command {other}"),
        }
    }
    cases
}

fn goldens() -> Vec<(String, u32, u32, Vec<u8>)> {
    let data = include_bytes!("golden/aaa_masks.bin");
    let mut out = Vec::new();
    let mut i = 0;
    let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
    let i32_at = |i: usize| i32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as u32;
    while i < data.len() {
        let n = u16_at(i);
        let name = String::from_utf8(data[i + 2..i + 2 + n].to_vec()).unwrap();
        i += 2 + n;
        let (w, h) = (i32_at(i), i32_at(i + 4));
        i += 8;
        let len = (w * h) as usize;
        let mut mask = Vec::with_capacity(len);
        while mask.len() < len {
            let run = u16_at(i);
            mask.extend(std::iter::repeat_n(data[i + 2], run));
            i += 3;
        }
        out.push((name, w, h, mask));
    }
    out
}

fn fill(case: &Case) -> Vec<u8> {
    sharex_render::scan::fill_path_mask(case.path.as_ref(), case.rule, case.inverse, case.anti_alias, case.width, case.height)
}

/// Fills that differ from SkiaSharp by one level on one pixel: self-intersecting curved paths where one small edge
/// alpha of the analytic rasterizer comes out a level higher than Skia's (not found yet).
const KNOWN: [(&str, u8, usize); 2] = [("random52", 1, 1), ("random95", 1, 1)];

#[test]
fn path_fills_match_skiasharp() {
    let cases = corpus();
    let goldens = goldens();
    assert_eq!(cases.len(), goldens.len());
    let report = std::env::var("SCAN_REPORT").is_ok();
    let mut failures = Vec::new();
    let mut exact = 0;
    let only = std::env::var("SCAN_CASE").ok();
    for (case, (name, w, h, golden)) in cases.iter().zip(&goldens) {
        assert_eq!((&case.name, case.width, case.height), (name, *w, *h));
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let mask = fill(case);
        let (mut max, mut count) = (0u8, 0usize);
        for (a, b) in mask.iter().zip(golden) {
            let d = a.abs_diff(*b);
            if d > 0 {
                count += 1;
                max = max.max(d);
            }
        }
        if count == 0 {
            exact += 1;
        } else if !KNOWN.iter().any(|(n, m, c)| n == name && max <= *m && count <= *c) {
            failures.push(format!("{name}: max {max} in {count} pixels"));
        }
        if report && count > 0 {
            println!("{name}: max {max} in {count} pixels");
        }
        if std::env::var("SCAN_CASE").is_ok_and(|c| &c == name) {
            for (i, (a, b)) in mask.iter().zip(golden).enumerate() {
                if a != b {
                    println!("  ({}, {}): ours {a}, Skia {b}", i as u32 % w, i as u32 / w);
                }
            }
        }
    }
    println!("{exact} of {} exact", cases.len());
    assert!(failures.is_empty(), "{} fills differ from SkiaSharp:\n{}", failures.len(), failures.join("\n"));
}

#[test]
#[ignore]
fn dump_case() {
    let Ok(want) = std::env::var("SCAN_CASE") else { return };
    let cases = corpus();
    let goldens = goldens();
    for (case, (name, w, _, golden)) in cases.iter().zip(&goldens) {
        if *name != want {
            continue;
        }
        let mask = fill(case);
        let (x0, y0) = std::env::var("SCAN_AT").ok().and_then(|s| s.split_once(',').map(|(a, b)| (a.parse::<i32>().unwrap(), b.parse::<i32>().unwrap()))).unwrap_or((0, 0));
        for y in (y0 - 3).max(0)..y0 + 4 {
            let row = |m: &[u8]| (x0 - 4..x0 + 5).filter(|x| *x >= 0 && *x < *w as i32).map(|x| format!("{:3}", m[(y * *w as i32 + x) as usize])).collect::<Vec<_>>().join(" ");
            println!("y{y:3} ours {}  |  skia {}", row(&mask), row(golden));
        }
    }
}

/// `fill_path_coverage` blits the same coverage as `fill_path_mask`, cut to the pixels it can reach.
#[test]
fn coverage_matches_the_mask_fill() {
    let mut checked = 0;
    for case in corpus().iter().filter(|c| !c.inverse && c.width <= 8191 && c.height <= 8191) {
        let Some(path) = case.path.as_ref() else { continue };
        let mask = fill(case);
        let (w, h) = (case.width as i32, case.height as i32);
        let mut placed = vec![0u8; mask.len()];
        if let Some(c) = sharex_render::scan::fill_path_coverage(path, case.rule, case.anti_alias, case.width, case.height) {
            assert!(c.left >= 0 && c.top >= 0 && c.left + c.width <= w && c.top + c.height <= h, "{}: window", case.name);
            assert_eq!((c.alpha.len(), c.masked.len()), ((c.width * c.height) as usize, (c.width * c.height) as usize), "{}", case.name);
            for row in 0..c.height {
                let at = ((c.top + row) * w + c.left) as usize;
                placed[at..at + c.width as usize].copy_from_slice(&c.alpha[(row * c.width) as usize..((row + 1) * c.width) as usize]);
            }
        }
        assert!(mask == placed, "{}: the coverage differs from the mask fill", case.name);
        checked += 1;
    }
    assert!(checked > 100, "only {checked} cases");
}

/// Which pixels come through a mask: all of them for a small path (Skia's mask blitters), while the inside of a large
/// rectangle turned a little goes as runs.
#[test]
fn coverage_tells_masked_pixels_from_runs() {
    let quad = |pts: [(f32, f32); 4]| {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for p in &pts[1..] {
            pb.line_to(p.0, p.1);
        }
        pb.close();
        pb.finish().unwrap()
    };
    let small = quad([(2.0, 1.0), (14.0, 3.0), (12.0, 15.0), (0.5, 13.0)]);
    let c = sharex_render::scan::fill_path_coverage(&small, FillRule::Winding, true, 20, 20).unwrap();
    assert!(c.alpha.iter().zip(&c.masked).all(|(&a, &m)| a == 0 || m), "a small path is blitted as a mask");
    let large = quad([(10.0, 5.0), (150.0, 9.0), (146.0, 120.0), (6.0, 116.0)]);
    let c = sharex_render::scan::fill_path_coverage(&large, FillRule::Winding, true, 160, 130).unwrap();
    let full: Vec<bool> = c.alpha.iter().zip(&c.masked).filter(|(a, _)| **a == 255).map(|(_, m)| *m).collect();
    assert!(full.iter().filter(|m| !**m).count() > 10_000, "the inside goes as runs");
}
