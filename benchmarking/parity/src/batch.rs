//! Compares a folder of reference screenshots with a folder of port screenshots and writes a report.
//!
//! Screens are paired by their path under each folder (`main/window.png` with `main/window.png`). For each screen
//! that differs it writes a reference | port | difference composite and zoomed crops of the largest changed areas,
//! and `report.md` lists every screen. The composite and crop layout follows imuratalpay/ui-diff (MIT), which does
//! the same for web pages; the code is our own.

use crate::compare::{CompareOptions, Comparison, Rect, Report, compare};
use anyhow::{Context, Result};
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const BACKGROUND: Rgba<u8> = Rgba([128, 128, 128, 255]);
const MAGENTA: Rgba<u8> = Rgba([255, 0, 255, 255]);
const SHIFT: Rgba<u8> = Rgba([255, 160, 0, 255]);
/// Colours of the bar above each panel: reference, port, difference.
const ACCENTS: [Rgba<u8>; 3] = [Rgba([59, 130, 246, 255]), Rgba([34, 197, 94, 255]), MAGENTA];
const GAP: u32 = 8;
const BAR: u32 = 4;

#[derive(Clone, Debug)]
pub struct BatchOptions {
    pub compare: CompareOptions,
    /// Zoomed crops per screen, largest area first. 0 turns them off.
    pub focus: usize,
}

impl Default for BatchOptions {
    fn default() -> Self {
        Self {
            compare: CompareOptions::default(),
            focus: 3,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Identical,
    Differs(Report),
    MissingInPort,
    MissingInReference,
    Unreadable(String),
}

#[derive(Clone, Debug)]
pub struct Screen {
    /// The path under both folders without `.png`, with `/` separators.
    pub name: String,
    pub outcome: Outcome,
    /// Images written for this screen, relative to the output folder.
    pub images: Vec<String>,
}

impl Screen {
    pub fn percent(&self) -> Option<f64> {
        match &self.outcome {
            Outcome::Differs(r) => Some(r.percent()),
            Outcome::Identical => Some(0.0),
            _ => None,
        }
    }
}

/// The `.png` files under `dir`, as names without the extension, skipping anything under `skip`.
pub fn list_screens(dir: &Path, skip: Option<&Path>) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        if skip.is_some_and(|s| folder.canonicalize().is_ok_and(|f| f == s)) {
            continue;
        }
        for entry in
            std::fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                let rel = path.strip_prefix(dir).unwrap_or(&path).with_extension("");
                out.insert(
                    rel.components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/"),
                );
            }
        }
    }
    Ok(out)
}

/// Finds `name` in `dir` (`name.png`, or `name.PNG` and other spellings of the extension).
fn file_for(dir: &Path, name: &str) -> PathBuf {
    let base = dir.join(name);
    for ext in ["png", "PNG", "Png"] {
        let p = base.with_extension(ext);
        if p.exists() {
            return p;
        }
    }
    base.with_extension("png")
}

/// Compares every screen and writes the images and `report.md` to `out`.
pub fn run(
    reference: &Path,
    port: &Path,
    out: &Path,
    options: &BatchOptions,
) -> Result<Vec<Screen>> {
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let skip = out.canonicalize().ok();
    let a = list_screens(reference, skip.as_deref())?;
    let b = list_screens(port, skip.as_deref())?;
    let mut screens = Vec::new();
    for name in a.union(&b) {
        let outcome = match (a.contains(name), b.contains(name)) {
            (true, false) => Outcome::MissingInPort,
            (false, true) => Outcome::MissingInReference,
            _ => {
                let load = |dir: &Path| image::open(file_for(dir, name)).map(|i| i.into_rgba8());
                match (load(reference), load(port)) {
                    (Ok(ra), Ok(rb)) => {
                        let c = compare(&ra, &rb, &options.compare);
                        if c.report.identical() {
                            Outcome::Identical
                        } else {
                            let images = write_images(&c, out, name, options.focus)?;
                            screens.push(Screen {
                                name: name.clone(),
                                outcome: Outcome::Differs(c.report),
                                images,
                            });
                            continue;
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => Outcome::Unreadable(e.to_string()),
                }
            }
        };
        screens.push(Screen {
            name: name.clone(),
            outcome,
            images: Vec::new(),
        });
    }
    let md = markdown(
        &screens,
        &format!(
            "Reference `{}`, port `{}`. {}",
            reference.display(),
            port.display(),
            describe(&options.compare)
        ),
    );
    std::fs::write(out.join("report.md"), md).context("writing report.md")?;
    Ok(screens)
}

fn describe(o: &CompareOptions) -> String {
    let mut s = format!("Threshold {}", o.threshold);
    if o.crop_border {
        s.push_str(", window border cropped");
    }
    if o.align_rows {
        s.push_str(", rows aligned");
    }
    s.push('.');
    s
}

/// The regions of a report in the coordinates of the compared images (the report gives them in the original files').
fn local_regions(r: &Report) -> Vec<Rect> {
    let (ox, oy) = if r.aligned {
        r.crop_port
    } else {
        r.crop_reference
    };
    r.regions
        .iter()
        .map(|g| Rect {
            x: g.rect.x - ox,
            y: g.rect.y - oy,
            ..g.rect
        })
        .collect()
}

fn write_images(c: &Comparison, out: &Path, name: &str, focus: usize) -> Result<Vec<String>> {
    let dir = out.join(name);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let regions = local_regions(&c.report);
    let mut diff = c.diff.clone();
    for r in &regions {
        stroke(&mut diff, *r, MAGENTA, 2);
    }
    for s in &c.report.shifted {
        fill(
            &mut diff,
            Rect {
                x: 0,
                y: s.port_y,
                width: 3,
                height: s.height,
            },
            SHIFT,
        );
    }
    let mut written = Vec::new();
    let mut save = |file: &str, image: &RgbaImage| -> Result<()> {
        let path = dir.join(file);
        image
            .save(&path)
            .with_context(|| format!("writing {}", path.display()))?;
        written.push(format!("{name}/{file}"));
        Ok(())
    };
    save("compare.png", &composite([&c.reference, &c.port, &diff]))?;
    let reference = c.aligned_reference.as_ref().unwrap_or(&c.reference);
    for (i, b) in focus_boxes(&regions, diff.width(), diff.height(), focus)
        .into_iter()
        .enumerate()
    {
        let crop = |im: &RgbaImage| {
            let mut panel = RgbaImage::from_pixel(b.width, b.height, BACKGROUND);
            let (w, h) = (
                b.width.min(im.width().saturating_sub(b.x)),
                b.height.min(im.height().saturating_sub(b.y)),
            );
            if w > 0 && h > 0 {
                imageops::replace(
                    &mut panel,
                    &imageops::crop_imm(im, b.x, b.y, w, h).to_image(),
                    0,
                    0,
                );
            }
            // Small areas are doubled with nearest-neighbour scaling, so single pixels stay sharp.
            if b.width < 320 {
                imageops::resize(&panel, b.width * 2, b.height * 2, FilterType::Nearest)
            } else {
                panel
            }
        };
        save(
            &format!("focus-{}.png", i + 1),
            &composite([&crop(reference), &crop(&c.port), &crop(&diff)]),
        )?;
    }
    Ok(written)
}

/// Three panels side by side on grey, each under a coloured bar (reference blue, port green, difference magenta).
pub fn composite(panels: [&RgbaImage; 3]) -> RgbaImage {
    let w = panels.iter().map(|p| p.width()).max().unwrap_or(0);
    let h = panels.iter().map(|p| p.height()).max().unwrap_or(0);
    let mut out = RgbaImage::from_pixel(3 * w + 4 * GAP, h + BAR + 2 * GAP, BACKGROUND);
    for (i, panel) in panels.iter().enumerate() {
        let x = GAP + i as u32 * (w + GAP);
        fill(
            &mut out,
            Rect {
                x,
                y: GAP,
                width: w,
                height: BAR,
            },
            ACCENTS[i],
        );
        imageops::replace(&mut out, *panel, x as i64, (GAP + BAR) as i64);
    }
    out
}

/// Up to `max` crop boxes around the largest areas, padded, at least 240 x 120, merged where they overlap. None when
/// one box would cover most of the image anyway.
pub fn focus_boxes(regions: &[Rect], width: u32, height: u32, max: usize) -> Vec<Rect> {
    if max == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let (min_w, min_h, pad) = (240.min(width), 120.min(height), 16);
    let grow = |r: &Rect| {
        let (mut x0, mut y0) = (
            r.x.saturating_sub(pad) as i64,
            r.y.saturating_sub(pad) as i64,
        );
        let (mut w, mut h) = (
            (r.width + 2 * pad).min(width) as i64,
            (r.height + 2 * pad).min(height) as i64,
        );
        if w < min_w as i64 {
            x0 -= (min_w as i64 - w) / 2;
            w = min_w as i64;
        }
        if h < min_h as i64 {
            y0 -= (min_h as i64 - h) / 2;
            h = min_h as i64;
        }
        let x0 = x0.clamp(0, width as i64 - w) as u32;
        let y0 = y0.clamp(0, height as i64 - h) as u32;
        Rect {
            x: x0,
            y: y0,
            width: w as u32,
            height: h as u32,
        }
    };
    let mut boxes: Vec<Rect> = Vec::new();
    for r in regions {
        let mut b = grow(r);
        // Merge with every box it overlaps, until it overlaps none.
        while let Some(i) = boxes.iter().position(|o| overlaps(o, &b)) {
            b = union(&boxes.remove(i), &b);
        }
        boxes.push(b);
    }
    boxes.sort_by_key(|b| std::cmp::Reverse(b.width as u64 * b.height as u64));
    boxes.truncate(max);
    if boxes.len() == 1
        && boxes[0].width as u64 * boxes[0].height as u64 * 10 > width as u64 * height as u64 * 7
    {
        return Vec::new();
    }
    boxes
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

fn union(a: &Rect, b: &Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = (
        (a.x + a.width).max(b.x + b.width),
        (a.y + a.height).max(b.y + b.height),
    );
    Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

fn fill(im: &mut RgbaImage, r: Rect, c: Rgba<u8>) {
    for y in r.y..(r.y + r.height).min(im.height()) {
        for x in r.x..(r.x + r.width).min(im.width()) {
            im.put_pixel(x, y, c);
        }
    }
}

fn stroke(im: &mut RgbaImage, r: Rect, c: Rgba<u8>, t: u32) {
    let (x0, y0) = (r.x.saturating_sub(t), r.y.saturating_sub(t));
    let (x1, y1) = (r.x + r.width + t, r.y + r.height + t);
    fill(
        im,
        Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: t,
        },
        c,
    );
    fill(
        im,
        Rect {
            x: x0,
            y: y1 - t,
            width: x1 - x0,
            height: t,
        },
        c,
    );
    fill(
        im,
        Rect {
            x: x0,
            y: y0,
            width: t,
            height: y1 - y0,
        },
        c,
    );
    fill(
        im,
        Rect {
            x: x1 - t,
            y: y0,
            width: t,
            height: y1 - y0,
        },
        c,
    );
}

fn cell(name: &str) -> String {
    format!("`{}`", name.replace('`', "'").replace('|', "/"))
}

/// The report: a summary table of every screen, then the images of each screen that differs.
pub fn markdown(screens: &[Screen], header: &str) -> String {
    let count = |f: fn(&Outcome) -> bool| screens.iter().filter(|s| f(&s.outcome)).count();
    let identical = count(|o| matches!(o, Outcome::Identical));
    let differs = count(|o| matches!(o, Outcome::Differs(_)));
    let missing = count(|o| matches!(o, Outcome::MissingInPort | Outcome::MissingInReference));
    let unreadable = count(|o| matches!(o, Outcome::Unreadable(_)));
    let mut md = format!("# Parity report\n\n{header}\n\n");
    md += &format!(
        "{} screens: {identical} identical, {differs} differ, {missing} missing",
        screens.len()
    );
    if unreadable > 0 {
        md += &format!(", {unreadable} unreadable");
    }
    md += ".\n\n| Screen | Result | Pixels differing | Areas | Notes |\n|---|---|---:|---:|---|\n";
    for s in screens {
        let (result, pct, areas, notes) = match &s.outcome {
            Outcome::Identical => ("identical", "0%".into(), "0".into(), String::new()),
            Outcome::MissingInPort => ("missing in port", "".into(), "".into(), String::new()),
            Outcome::MissingInReference => {
                ("missing in reference", "".into(), "".into(), String::new())
            }
            Outcome::Unreadable(e) => (
                "unreadable",
                "".into(),
                "".into(),
                e.replace('|', "/").replace('\n', " "),
            ),
            Outcome::Differs(r) => {
                let mut notes = Vec::new();
                if let Some(((aw, ah), (bw, bh))) = r.size_differs {
                    notes.push(format!("size {aw}x{ah} vs {bw}x{bh}"));
                }
                if !r.shifted.is_empty() {
                    let rows: u32 = r.shifted.iter().map(|b| b.height).sum();
                    notes.push(format!("{rows} rows only moved"));
                }
                if r.removed_rows > 0 {
                    notes.push(format!("{} rows removed", r.removed_rows));
                }
                (
                    "differs",
                    format!("{:.3}%", r.percent()),
                    r.regions.len().to_string(),
                    notes.join("; "),
                )
            }
        };
        md += &format!(
            "| {} | {result} | {pct} | {areas} | {notes} |\n",
            cell(&s.name)
        );
    }
    for s in screens.iter().filter(|s| !s.images.is_empty()) {
        md += &format!(
            "\n## {}\n\nReference (blue) | port (green) | difference (magenta, boxed; orange edge: rows that only moved)\n\n",
            cell(&s.name)
        );
        for (i, img) in s.images.iter().enumerate() {
            if i == 1 {
                md += "Largest areas, zoomed:\n\n";
            }
            md += &format!(
                "![{}]({})\n\n",
                s.name.replace(']', ")"),
                img.replace(' ', "%20")
            );
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("parity-batch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn save(dir: &Path, name: &str, im: &RgbaImage) {
        let p = dir.join(format!("{name}.png"));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        im.save(p).unwrap();
    }

    #[test]
    fn focus_boxes_grow_merge_and_skip_whole_image_changes() {
        let boxes = focus_boxes(
            &[
                Rect {
                    x: 100,
                    y: 100,
                    width: 4,
                    height: 4,
                },
                Rect {
                    x: 110,
                    y: 104,
                    width: 2,
                    height: 2,
                },
            ],
            1000,
            800,
            3,
        );
        assert_eq!(boxes.len(), 1);
        let b = boxes[0];
        assert_eq!(b.width, 240);
        assert!(b.height >= 120 && b.height < 130);
        assert!(b.x <= 100 && b.x + b.width >= 112 && b.y <= 100 && b.y + b.height >= 106);
        let far = focus_boxes(
            &[
                Rect {
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 4,
                },
                Rect {
                    x: 900,
                    y: 700,
                    width: 4,
                    height: 4,
                },
            ],
            1000,
            800,
            3,
        );
        assert_eq!(far.len(), 2);
        assert_eq!((far[0].x, far[0].y), (0, 0));
        assert!(
            focus_boxes(
                &[Rect {
                    x: 0,
                    y: 0,
                    width: 300,
                    height: 200
                }],
                300,
                200,
                3
            )
            .is_empty()
        );
        assert!(
            focus_boxes(
                &[Rect {
                    x: 0,
                    y: 0,
                    width: 4,
                    height: 4
                }],
                300,
                200,
                0
            )
            .is_empty()
        );
    }

    #[test]
    fn composite_has_three_panels_and_accent_bars() {
        let a = RgbaImage::from_pixel(10, 6, Rgba([1, 2, 3, 255]));
        let b = RgbaImage::from_pixel(8, 9, Rgba([4, 5, 6, 255]));
        let c = composite([&a, &b, &a]);
        assert_eq!(c.dimensions(), (3 * 10 + 4 * GAP, 9 + BAR + 2 * GAP));
        assert_eq!(c.get_pixel(GAP, GAP), &ACCENTS[0]);
        assert_eq!(c.get_pixel(GAP, GAP + BAR), &Rgba([1, 2, 3, 255]));
        assert_eq!(c.get_pixel(2 * GAP + 10, GAP + BAR), &Rgba([4, 5, 6, 255]));
    }

    #[test]
    fn a_batch_pairs_screens_and_writes_a_report() {
        let root = temp("run");
        let (r, p, o) = (root.join("ref"), root.join("port"), root.join("out"));
        let base = RgbaImage::from_pixel(400, 300, Rgba([200, 200, 200, 255]));
        let mut changed = base.clone();
        changed.put_pixel(5, 5, Rgba([0, 0, 0, 255]));
        save(&r, "same", &base);
        save(&p, "same", &base);
        save(&r, "main/window", &base);
        save(&p, "main/window", &changed);
        save(&r, "only-ref", &base);
        save(&p, "only-port", &base);
        let screens = run(&r, &p, &o, &BatchOptions::default()).unwrap();
        let by = |n: &str| screens.iter().find(|s| s.name == n).unwrap();
        assert!(matches!(by("same").outcome, Outcome::Identical));
        assert!(matches!(by("only-ref").outcome, Outcome::MissingInPort));
        assert!(matches!(
            by("only-port").outcome,
            Outcome::MissingInReference
        ));
        let w = by("main/window");
        assert!(matches!(&w.outcome, Outcome::Differs(r) if r.differing == 1));
        assert_eq!(
            w.images,
            vec![
                "main/window/compare.png".to_string(),
                "main/window/focus-1.png".to_string()
            ]
        );
        assert!(
            o.join("main/window/compare.png").exists()
                && o.join("main/window/focus-1.png").exists()
        );
        let md = std::fs::read_to_string(o.join("report.md")).unwrap();
        assert!(md.contains("4 screens: 1 identical, 1 differ, 2 missing."));
        assert!(md.contains("| `main/window` | differs | 0.001% | 1 |"));
        assert!(md.contains("![main/window](main/window/focus-1.png)"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_output_folder_is_not_read_as_screens() {
        let root = temp("skip");
        let im = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255]));
        save(&root, "a", &im);
        save(&root.join("out"), "b", &im);
        let skip = root.join("out").canonicalize().unwrap();
        assert_eq!(
            list_screens(&root, Some(&skip))
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            vec!["a".to_string()]
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
