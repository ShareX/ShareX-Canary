//! Layout shifts: how far a region of the reference has to move to match the port best.

use image::RgbaImage;

/// One tried offset and its error (the sum of channel differences over the region; smaller is better).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    pub dx: i64,
    pub dy: i64,
    pub error: u64,
}

/// Tries every offset in `-range..=range` on both axes and returns them best first. The region is
/// `(x, y, width, height)` in `a`; parts that fall outside either image count as the largest possible error. The
/// 0,0 offset is always among the results, so a caller can show the error "as it is" next to the best one.
pub fn best_shifts(
    a: &RgbaImage,
    b: &RgbaImage,
    region: (i64, i64, i64, i64),
    range: i64,
) -> Vec<Shift> {
    let (x, y, w, h) = region;
    let outside = |px: i64, py: i64, im: &RgbaImage| {
        px < 0 || py < 0 || px >= im.width() as i64 || py >= im.height() as i64
    };
    let score = |dx: i64, dy: i64| -> u64 {
        let mut sum = 0u64;
        for yy in y..y + h {
            for xx in x..x + w {
                let (bx, by) = (xx + dx, yy + dy);
                if outside(xx, yy, a) || outside(bx, by, b) {
                    sum += 255 * 3;
                    continue;
                }
                let (pa, pb) = (
                    a.get_pixel(xx as u32, yy as u32),
                    b.get_pixel(bx as u32, by as u32),
                );
                sum += (0..3).map(|i| pa[i].abs_diff(pb[i]) as u64).sum::<u64>();
            }
        }
        sum
    };
    let mut results = Vec::new();
    for dy in -range..=range {
        for dx in -range..=range {
            results.push(Shift {
                dx,
                dy,
                error: score(dx, dy),
            });
        }
    }
    // Best first; among equal errors the smaller shift wins, so an exact match at 0,0 is reported as no shift.
    results.sort_by_key(|s| (s.error, s.dx.abs() + s.dy.abs()));
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn image_with_square(x0: u32, y0: u32) -> RgbaImage {
        let mut im = RgbaImage::from_pixel(40, 30, Rgba([0, 0, 0, 255]));
        for y in y0..y0 + 6 {
            for x in x0..x0 + 8 {
                im.put_pixel(x, y, Rgba([255, 255, 255, 255]));
            }
        }
        im
    }

    #[test]
    fn a_known_shift_is_found() {
        let a = image_with_square(10, 10);
        let b = image_with_square(12, 9);
        let best = best_shifts(&a, &b, (6, 6, 20, 14), 4)[0];
        assert_eq!((best.dx, best.dy, best.error), (2, -1, 0));
    }

    #[test]
    fn identical_images_report_no_shift() {
        let a = image_with_square(10, 10);
        let best = best_shifts(&a, &a.clone(), (6, 6, 20, 14), 4)[0];
        assert_eq!((best.dx, best.dy, best.error), (0, 0, 0));
    }

    #[test]
    fn the_unshifted_error_is_in_the_results() {
        let a = image_with_square(10, 10);
        let b = image_with_square(12, 10);
        let all = best_shifts(&a, &b, (6, 6, 20, 14), 4);
        assert_eq!(all.len(), 81);
        assert!(all.iter().find(|s| s.dx == 0 && s.dy == 0).unwrap().error > 0);
    }
}
