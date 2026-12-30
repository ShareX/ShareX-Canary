use crate::rows::{RowBlock, align_rows};
use image::{Rgba, RgbaImage};

/// A rectangle in pixels: `x..x + width`, `y..y + height`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct CompareOptions {
    /// A pixel differs when any colour channel differs by more than this (0 to 255).
    pub threshold: u8,
    /// Drop a black window border (up to 3 pixels a side) from each image before comparing. Off by default: a border
    /// is part of what must match. The amounts cropped are reported, and the boxes stay in the reference's own
    /// coordinates.
    pub crop_border: bool,
    /// The differing pixels are grouped on a grid of cells this many pixels wide; occupied cells that touch (diagonals
    /// too) form one region. So pixels in the same or neighbouring cells merge, up to `2 * merge_distance - 1` apart.
    pub merge_distance: u32,
    /// Align rows first (see [`crate::rows`]), so content that only moved up or down is compared with itself. Needs
    /// the two images (after any border crop) to be the same width; otherwise it is skipped. When it runs, the boxes
    /// are in the port's coordinates, because the port's rows are the ones every row is compared at.
    pub align_rows: bool,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            threshold: 8,
            crop_border: false,
            merge_distance: 8,
            align_rows: false,
        }
    }
}

/// What the comparison found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The sizes of the two images, when they differ. Only the overlapping part is compared.
    pub size_differs: Option<((u32, u32), (u32, u32))>,
    /// The pixels cropped off the left and top of the reference and of the port (0, 0 unless `crop_border` is on).
    pub crop_reference: (u32, u32),
    pub crop_port: (u32, u32),
    /// The compared area in pixels.
    pub compared: u64,
    pub differing: u64,
    /// The box around every differing pixel, in the reference's original coordinates.
    pub bounds: Option<Rect>,
    /// The differing areas, largest first, in the reference's original coordinates (the port's with `aligned`).
    pub regions: Vec<Region>,
    /// Rows were aligned, so the boxes are in the port's coordinates.
    pub aligned: bool,
    /// With `aligned`: runs of rows that match but moved (port coordinates), and how many reference rows the port
    /// does not have at all.
    pub shifted: Vec<RowBlock>,
    pub removed_rows: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub rect: Rect,
    pub pixels: u64,
}

impl Report {
    pub fn identical(&self) -> bool {
        self.differing == 0 && self.size_differs.is_none() && self.removed_rows == 0
    }

    /// The share of compared pixels that differ, in percent.
    pub fn percent(&self) -> f64 {
        if self.compared == 0 {
            0.0
        } else {
            self.differing as f64 * 100.0 / self.compared as f64
        }
    }
}

/// The report and the three images.
pub struct Comparison {
    pub report: Report,
    /// A on the left and B on the right, at the same scale, with a grey gap between them.
    pub side_by_side: RgbaImage,
    /// A dimmed, with the differing pixels in magenta.
    pub diff: RgbaImage,
    /// A and B blended 50/50: an offset shows as doubled edges.
    pub overlay: RgbaImage,
    /// The two images as compared (after any border crop, before row alignment).
    pub reference: RgbaImage,
    pub port: RgbaImage,
    /// With row alignment: the reference rearranged onto the port's rows, grey where the port has inserted rows. Crop
    /// it and the port at the same box to see the same content side by side.
    pub aligned_reference: Option<RgbaImage>,
}

const GAP: u32 = 4;
const MAGENTA: Rgba<u8> = Rgba([255, 0, 255, 255]);

/// Compares `a` (the reference) with `b` (the port).
pub fn compare(a: &RgbaImage, b: &RgbaImage, options: &CompareOptions) -> Comparison {
    let ((a, crop_reference), (b, crop_port)) = if options.crop_border {
        (crop_with_offset(a), crop_with_offset(b))
    } else {
        ((a.clone(), (0, 0)), (b.clone(), (0, 0)))
    };
    let size_differs = (a.dimensions() != b.dimensions()).then(|| (a.dimensions(), b.dimensions()));
    // With alignment, each port row is compared with the reference row it matches; inserted rows have none.
    let alignment = (options.align_rows && a.width() == b.width()).then(|| align_rows(&a, &b));
    let (w, h) = match &alignment {
        Some(_) => (b.width(), b.height()),
        None => (a.width().min(b.width()), a.height().min(b.height())),
    };
    let reference_row = |y: u32| -> Option<u32> {
        match &alignment {
            Some(al) => al.source[y as usize],
            None => Some(y),
        }
    };

    let mut diff = RgbaImage::new(w, h);
    let mut overlay = RgbaImage::new(w, h);
    let mut aligned_reference = alignment
        .as_ref()
        .map(|_| RgbaImage::from_pixel(w, h, Rgba([128, 128, 128, 255])));
    let mut mask = vec![false; (w as usize) * (h as usize)];
    let mut differing = 0u64;
    for y in 0..h {
        let ay = reference_row(y);
        for x in 0..w {
            let pb = b.get_pixel(x, y);
            // An inserted row has no reference: show the port there, and count all of it as differing.
            let pa = ay.map_or(pb, |ay| a.get_pixel(x, ay));
            if let (Some(out), Some(_)) = (aligned_reference.as_mut(), ay) {
                out.put_pixel(x, y, *pa);
            }
            let delta = (0..3).map(|i| pa[i].abs_diff(pb[i])).max().unwrap_or(0);
            if ay.is_none() || delta > options.threshold {
                differing += 1;
                mask[(y * w + x) as usize] = true;
                diff.put_pixel(x, y, MAGENTA);
            } else {
                diff.put_pixel(x, y, Rgba([pa[0] / 3, pa[1] / 3, pa[2] / 3, 255]));
            }
            let mix = |i: usize| ((pa[i] as u16 + pb[i] as u16) / 2) as u8;
            overlay.put_pixel(x, y, Rgba([mix(0), mix(1), mix(2), 255]));
        }
    }

    let mut regions = regions(&mask, w, h, options.merge_distance);
    let (mut shifted, mut removed_rows) = (Vec::new(), 0);
    if let Some(al) = &alignment {
        // Removed content leaves no differing pixel behind: mark where it was with a thin band across the width.
        for &(y, rows) in &al.removed {
            let top = y.saturating_sub(1).min(h.saturating_sub(1));
            regions.push(Region {
                rect: Rect {
                    x: 0,
                    y: top,
                    width: w,
                    height: 2.min(h - top),
                },
                pixels: rows as u64 * w as u64,
            });
        }
        regions.sort_by_key(|r| std::cmp::Reverse(r.pixels));
        shifted = al.shifted(4);
        removed_rows = al.removed_rows();
    }
    // Boxes are reported in the original coordinates of the image they were measured in, so they can be fed to
    // `align` or looked up in the file.
    let offset = if alignment.is_some() {
        crop_port
    } else {
        crop_reference
    };
    for r in &mut regions {
        r.rect.x += offset.0;
        r.rect.y += offset.1;
    }
    let bounds = regions.iter().map(|r| r.rect).reduce(union);
    Comparison {
        report: Report {
            size_differs,
            crop_reference,
            crop_port,
            compared: w as u64 * h as u64,
            differing,
            bounds,
            regions,
            aligned: alignment.is_some(),
            shifted,
            removed_rows,
        },
        side_by_side: side_by_side(&a, &b),
        diff,
        overlay,
        reference: a,
        port: b,
        aligned_reference,
    }
}

/// Removes the outer rows and columns that are a window border rather than content: up to 3 lines of black at each
/// edge, as the Windows window frame leaves in a capture. Every pixel of a line must be black. An image with no such
/// border, or an all-black one, comes back unchanged.
pub fn crop_border(image: &RgbaImage) -> RgbaImage {
    crop_with_offset(image).0
}

/// [`crop_border`], and how much was cut off the left and the top.
fn crop_with_offset(image: &RgbaImage) -> (RgbaImage, (u32, u32)) {
    let (w, h) = image.dimensions();
    if w < 8 || h < 8 {
        return (image.clone(), (0, 0));
    }
    let black = |p: &Rgba<u8>| p[0] < 8 && p[1] < 8 && p[2] < 8;
    let col_black = |x: u32| (0..h).all(|y| black(image.get_pixel(x, y)));
    let row_black = |y: u32| (0..w).all(|x| black(image.get_pixel(x, y)));
    let (mut left, mut right, mut top, mut bottom) = (0, 0, 0, 0);
    while left < 3 && col_black(left) {
        left += 1;
    }
    while right < 3 && col_black(w - 1 - right) {
        right += 1;
    }
    while top < 3 && row_black(top) {
        top += 1;
    }
    while bottom < 3 && row_black(h - 1 - bottom) {
        bottom += 1;
    }
    if (left, right, top, bottom) == (0, 0, 0, 0) || left + right >= w || top + bottom >= h {
        return (image.clone(), (0, 0));
    }
    let cropped =
        image::imageops::crop_imm(image, left, top, w - left - right, h - top - bottom).to_image();
    // A black screen has no border to remove: if what is left is black too, there is nothing to tell them apart.
    if cropped.pixels().all(black) {
        return (image.clone(), (0, 0));
    }
    (cropped, (left, top))
}

fn side_by_side(a: &RgbaImage, b: &RgbaImage) -> RgbaImage {
    let height = a.height().max(b.height());
    let mut out = RgbaImage::from_pixel(
        a.width() + GAP + b.width(),
        height,
        Rgba([128, 128, 128, 255]),
    );
    image::imageops::replace(&mut out, a, 0, 0);
    image::imageops::replace(&mut out, b, (a.width() + GAP) as i64, 0);
    out
}

fn union(a: Rect, b: Rect) -> Rect {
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

/// Groups the differing pixels into areas: the mask is cut into square cells of `merge` pixels, touching occupied cells
/// (diagonals included) form one area, and each area gets the exact box and pixel count of its pixels.
fn regions(mask: &[bool], w: u32, h: u32, merge: u32) -> Vec<Region> {
    let cell = merge.max(1);
    let (cw, ch) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut seen = vec![false; (cw * ch) as usize];
    let mut found: Vec<Region> = Vec::new();
    let mut stack: Vec<(u32, u32)> = Vec::new();
    let occupied = |cx: u32, cy: u32| {
        (cy * cell..((cy + 1) * cell).min(h))
            .any(|y| (cx * cell..((cx + 1) * cell).min(w)).any(|x| mask[(y * w + x) as usize]))
    };
    for cy in 0..ch {
        for cx in 0..cw {
            if seen[(cy * cw + cx) as usize] || !occupied(cx, cy) {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1, mut pixels) =
                (u32::MAX, u32::MAX, 0u32, 0u32, 0u64);
            seen[(cy * cw + cx) as usize] = true;
            stack.push((cx, cy));
            while let Some((ux, uy)) = stack.pop() {
                for y in uy * cell..((uy + 1) * cell).min(h) {
                    for x in ux * cell..((ux + 1) * cell).min(w) {
                        if mask[(y * w + x) as usize] {
                            pixels += 1;
                            x0 = x0.min(x);
                            y0 = y0.min(y);
                            x1 = x1.max(x);
                            y1 = y1.max(y);
                        }
                    }
                }
                for ny in uy.saturating_sub(1)..=(uy + 1).min(ch - 1) {
                    for nx in ux.saturating_sub(1)..=(ux + 1).min(cw - 1) {
                        let slot = (ny * cw + nx) as usize;
                        if !seen[slot] && occupied(nx, ny) {
                            seen[slot] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            found.push(Region {
                rect: Rect {
                    x: x0,
                    y: y0,
                    width: x1 - x0 + 1,
                    height: y1 - y0 + 1,
                },
                pixels,
            });
        }
    }
    found.sort_by_key(|r| std::cmp::Reverse(r.pixels));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, c: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(c))
    }

    fn opts() -> CompareOptions {
        CompareOptions::default()
    }

    fn crop_opts() -> CompareOptions {
        CompareOptions {
            crop_border: true,
            ..Default::default()
        }
    }

    #[test]
    fn identical_images_have_no_differences() {
        let a = solid(20, 10, [10, 20, 30, 255]);
        let c = compare(&a, &a.clone(), &opts());
        assert!(c.report.identical());
        assert_eq!(c.report.differing, 0);
        assert_eq!(c.report.bounds, None);
        assert!(c.report.regions.is_empty());
        assert_eq!(c.report.percent(), 0.0);
    }

    #[test]
    fn a_single_pixel_is_found_with_its_exact_box() {
        let a = solid(20, 10, [0, 0, 0, 255]);
        let mut b = a.clone();
        b.put_pixel(7, 3, Rgba([200, 0, 0, 255]));
        let c = compare(&a, &b, &opts());
        assert_eq!(c.report.differing, 1);
        assert_eq!(
            c.report.bounds,
            Some(Rect {
                x: 7,
                y: 3,
                width: 1,
                height: 1
            })
        );
        assert_eq!(c.diff.get_pixel(7, 3), &MAGENTA);
        assert_ne!(c.diff.get_pixel(8, 3), &MAGENTA);
        assert_eq!(c.report.compared, 200);
    }

    #[test]
    fn the_threshold_decides_what_differs() {
        let a = solid(4, 4, [100, 100, 100, 255]);
        let b = solid(4, 4, [108, 100, 100, 255]);
        assert!(
            compare(
                &a,
                &b,
                &CompareOptions {
                    threshold: 8,
                    ..opts()
                }
            )
            .report
            .identical()
        );
        assert_eq!(
            compare(
                &a,
                &b,
                &CompareOptions {
                    threshold: 7,
                    ..opts()
                }
            )
            .report
            .differing,
            16
        );
    }

    #[test]
    fn different_sizes_are_reported_and_the_overlap_is_compared() {
        let a = solid(10, 10, [0, 0, 0, 255]);
        let b = solid(8, 12, [0, 0, 0, 255]);
        let c = compare(&a, &b, &opts());
        assert_eq!(c.report.size_differs, Some(((10, 10), (8, 12))));
        assert!(!c.report.identical());
        assert_eq!(c.report.compared, 80);
        assert_eq!(c.diff.dimensions(), (8, 10));
    }

    #[test]
    fn far_apart_differences_are_separate_regions_largest_first() {
        let a = solid(100, 40, [0, 0, 0, 255]);
        let mut b = a.clone();
        for y in 5..9 {
            for x in 5..9 {
                b.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        for y in 20..30 {
            for x in 70..90 {
                b.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        let r = compare(&a, &b, &opts()).report;
        assert_eq!(r.regions.len(), 2);
        assert_eq!(
            r.regions[0],
            Region {
                rect: Rect {
                    x: 70,
                    y: 20,
                    width: 20,
                    height: 10
                },
                pixels: 200
            }
        );
        assert_eq!(
            r.regions[1],
            Region {
                rect: Rect {
                    x: 5,
                    y: 5,
                    width: 4,
                    height: 4
                },
                pixels: 16
            }
        );
        assert_eq!(
            r.bounds,
            Some(Rect {
                x: 5,
                y: 5,
                width: 85,
                height: 25
            })
        );
    }

    #[test]
    fn near_differences_merge_into_one_region() {
        let a = solid(60, 20, [0, 0, 0, 255]);
        let mut b = a.clone();
        b.put_pixel(10, 10, Rgba([255, 255, 255, 255]));
        b.put_pixel(15, 10, Rgba([255, 255, 255, 255]));
        let r = compare(&a, &b, &opts()).report;
        assert_eq!(r.regions.len(), 1);
        assert_eq!(
            r.regions[0].rect,
            Rect {
                x: 10,
                y: 10,
                width: 6,
                height: 1
            }
        );
    }

    #[test]
    fn side_by_side_and_overlay_have_the_expected_shape_and_colours() {
        let a = solid(6, 4, [200, 0, 0, 255]);
        let b = solid(5, 6, [0, 0, 200, 255]);
        let c = compare(&a, &b, &opts());
        assert_eq!(c.side_by_side.dimensions(), (6 + GAP + 5, 6));
        assert_eq!(c.side_by_side.get_pixel(0, 0), &Rgba([200, 0, 0, 255]));
        assert_eq!(
            c.side_by_side.get_pixel(6 + GAP, 0),
            &Rgba([0, 0, 200, 255])
        );
        assert_eq!(c.side_by_side.get_pixel(6, 0), &Rgba([128, 128, 128, 255]));
        assert_eq!(c.overlay.dimensions(), (5, 4));
        assert_eq!(c.overlay.get_pixel(0, 0), &Rgba([100, 0, 100, 255]));
    }

    #[test]
    fn a_black_window_border_is_cropped_and_content_is_not() {
        let mut framed = solid(30, 20, [90, 90, 90, 255]);
        for x in 0..30 {
            framed.put_pixel(x, 0, Rgba([0, 0, 0, 255]));
        }
        for y in 0..20 {
            framed.put_pixel(0, y, Rgba([0, 0, 0, 255]));
        }
        assert_eq!(crop_border(&framed).dimensions(), (29, 19));
        // The corner pixel (0, 0) is black: a column with one bright pixel is not a border.
        let mut not_border = framed.clone();
        not_border.put_pixel(0, 5, Rgba([255, 255, 255, 255]));
        assert_eq!(crop_border(&not_border).dimensions(), (30, 19));
        let plain = solid(30, 20, [90, 90, 90, 255]);
        assert_eq!(crop_border(&plain).dimensions(), (30, 20));
        // A fully black image is not "all border".
        assert_eq!(
            crop_border(&solid(30, 20, [0, 0, 0, 255])).dimensions(),
            (30, 20)
        );
    }

    #[test]
    fn cropping_makes_a_framed_capture_match_an_unframed_one() {
        let plain = solid(30, 20, [90, 90, 90, 255]);
        let mut framed = solid(31, 21, [0, 0, 0, 255]);
        image::imageops::replace(&mut framed, &plain, 1, 1);
        let r = compare(&plain, &framed, &crop_opts()).report;
        assert!(r.identical());
        assert_eq!((r.crop_reference, r.crop_port), ((0, 0), (1, 1)));
        assert!(!compare(&plain, &framed, &opts()).report.identical());
    }

    #[test]
    fn cropping_never_hides_a_difference_in_the_border_strip() {
        // Both have a black first column; the port has one bright pixel in it, on a row a sampling check would skip.
        let mut a = solid(100, 60, [90, 90, 90, 255]);
        for y in 0..60 {
            a.put_pixel(0, y, Rgba([0, 0, 0, 255]));
        }
        let mut b = a.clone();
        b.put_pixel(0, 1, Rgba([255, 255, 255, 255]));
        // The port's column is no longer all black, so it is not a border there: it is not cropped and the
        // difference is not hidden. Only the reference is cropped, so the images no longer line up and the sizes
        // are reported as different.
        let r = compare(&a, &b, &crop_opts()).report;
        assert!(!r.identical());
        assert!(r.size_differs.is_some());
        assert_eq!((r.crop_reference, r.crop_port), ((1, 0), (0, 0)));
        assert!(r.differing > 0);
    }

    #[test]
    fn boxes_are_in_the_reference_coordinates_when_cropped() {
        let plain = solid(30, 20, [90, 90, 90, 255]);
        let mut a = solid(32, 22, [0, 0, 0, 255]);
        image::imageops::replace(&mut a, &plain, 1, 1);
        let mut b = a.clone();
        b.put_pixel(11, 6, Rgba([255, 255, 255, 255]));
        let r = compare(&a, &b, &crop_opts()).report;
        assert_eq!(r.crop_reference, (1, 1));
        assert_eq!(
            r.bounds,
            Some(Rect {
                x: 11,
                y: 6,
                width: 1,
                height: 1
            })
        );
    }

    #[test]
    fn differences_in_neighbouring_cells_merge_and_distant_ones_do_not() {
        let a = solid(100, 20, [0, 0, 0, 255]);
        let mut b = a.clone();
        // x = 7 and x = 9 are in cells 0 and 1 of the 8 pixel grid: one region.
        for x in [7, 9] {
            b.put_pixel(x, 10, Rgba([255, 255, 255, 255]));
        }
        assert_eq!(compare(&a, &b, &opts()).report.regions.len(), 1);
        // x = 7 and x = 40 are five cells apart: two regions.
        let mut c = a.clone();
        for x in [7, 40] {
            c.put_pixel(x, 10, Rgba([255, 255, 255, 255]));
        }
        assert_eq!(compare(&a, &c, &opts()).report.regions.len(), 2);
    }

    /// A 30-wide white image with one distinct dark mark per row, so every row is unique.
    fn marked(rows: &[u32]) -> RgbaImage {
        let mut im = solid(30, rows.len() as u32, [255, 255, 255, 255]);
        for (y, &p) in rows.iter().enumerate() {
            im.put_pixel(p % 30, y as u32, Rgba([0, 0, 0, 255]));
            im.put_pixel((p / 30) % 30, y as u32, Rgba([0, 0, 160, 255]));
        }
        im
    }

    #[test]
    fn aligned_rows_count_only_the_inserted_content() {
        let a: Vec<u32> = (1..40).collect();
        let mut b = a.clone();
        b.splice(8..8, [300, 301]);
        let (ra, rb) = (marked(&a), marked(&b));
        let plain = compare(&ra, &rb, &opts()).report;
        let aligned = compare(
            &ra,
            &rb,
            &CompareOptions {
                align_rows: true,
                ..opts()
            },
        )
        .report;
        assert!(plain.differing > 60);
        assert!(aligned.aligned);
        assert_eq!(aligned.differing, 2 * 30);
        assert_eq!(
            aligned.regions[0].rect,
            Rect {
                x: 0,
                y: 8,
                width: 30,
                height: 2
            }
        );
        assert_eq!(aligned.shifted.len(), 1);
        assert_eq!(aligned.shifted[0].dy, 2);
    }

    #[test]
    fn aligned_removed_rows_are_not_identical() {
        let a: Vec<u32> = (1..40).collect();
        let mut b = a.clone();
        b.drain(10..13);
        let r = compare(
            &marked(&a),
            &marked(&b),
            &CompareOptions {
                align_rows: true,
                ..opts()
            },
        )
        .report;
        assert_eq!(r.differing, 0);
        assert_eq!(r.removed_rows, 3);
        assert!(!r.identical());
        assert_eq!(r.regions.len(), 1);
    }

    #[test]
    fn alignment_is_skipped_when_widths_differ() {
        let r = compare(
            &solid(10, 10, [0, 0, 0, 255]),
            &solid(12, 10, [0, 0, 0, 255]),
            &CompareOptions {
                align_rows: true,
                ..opts()
            },
        )
        .report;
        assert!(!r.aligned);
    }
}
