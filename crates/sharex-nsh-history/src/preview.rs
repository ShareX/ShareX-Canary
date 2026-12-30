//! The resize `BitmapConversionHelpers.CreatePreview` makes of the shell's thumbnail: `SKBitmap.Resize` with
//! `SKCubicResampler.Mitchell`. Skia samples each target pixel's centre from the 4 x 4 source pixels around it with
//! the Mitchell-Netravali cubic (B = C = 1/3), edges clamped, no mipmaps, so a shrink by less than half reads only
//! those 16 pixels. Separable here: across, then down.

/// Mitchell-Netravali weight at distance `t` (B = C = 1/3).
fn mitchell(t: f32) -> f32 {
    const B: f32 = 1.0 / 3.0;
    const C: f32 = 1.0 / 3.0;
    let t = t.abs();
    if t < 1.0 {
        ((12.0 - 9.0 * B - 6.0 * C) * t * t * t
            + (-18.0 + 12.0 * B + 6.0 * C) * t * t
            + (6.0 - 2.0 * B))
            / 6.0
    } else if t < 2.0 {
        ((-B - 6.0 * C) * t * t * t
            + (6.0 * B + 30.0 * C) * t * t
            + (-12.0 * B - 48.0 * C) * t
            + (8.0 * B + 24.0 * C))
            / 6.0
    } else {
        0.0
    }
}

/// For each of `dst` target pixels, the first of its four source pixels and their weights: the target pixel's centre
/// mapped into the `src` pixels, as Skia's bicubic stage places it.
fn taps(src: u32, dst: u32) -> Vec<(i64, [f32; 4])> {
    let scale = src as f32 / dst as f32;
    (0..dst)
        .map(|d| {
            let x = (d as f32 + 0.5) * scale - 0.5;
            let first = x.floor();
            let f = x - first;
            (
                first as i64 - 1,
                [
                    mitchell(f + 1.0),
                    mitchell(f),
                    mitchell(1.0 - f),
                    mitchell(2.0 - f),
                ],
            )
        })
        .collect()
}

/// `image` resized to `width` x `height` as `CreatePreview` resizes it. An opaque image (the shell's thumbnail after
/// `FromHBitmap`, a screenshot) is resized as it is; one with transparent pixels is resized premultiplied, as Skia
/// resizes into a `Premul` bitmap, so a transparent pixel's colour does not bleed into its neighbours.
pub fn resize_mitchell(image: &image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
    if image.pixels().all(|p| p.0[3] == 255) {
        return resize_straight(image, width, height);
    }
    let premultiplied = image::RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        let m = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        image::Rgba([m(r), m(g), m(b), a])
    });
    let mut out = resize_straight(&premultiplied, width, height);
    for p in out.pixels_mut() {
        let [r, g, b, a] = p.0;
        // A cubic can overshoot, so a colour is never more than its alpha before it is divided back.
        let d = |c: u8| {
            if a == 0 {
                0
            } else {
                ((c.min(a) as u32 * 255 + a as u32 / 2) / a as u32) as u8
            }
        };
        p.0 = [d(r), d(g), d(b), a];
    }
    out
}

/// The resize itself, every channel alike.
fn resize_straight(image: &image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
    let (sw, sh) = image.dimensions();
    if sw == 0 || sh == 0 || width == 0 || height == 0 {
        return image::RgbaImage::new(width, height);
    }
    let clamp = |i: i64, len: u32| i.clamp(0, len as i64 - 1) as u32;
    // Across: sw x sh -> width x sh, kept in floats.
    let across = taps(sw, width);
    let mut mid = vec![[0f32; 4]; (width * sh) as usize];
    for y in 0..sh {
        for (x, (first, weights)) in across.iter().enumerate() {
            let mut sum = [0f32; 4];
            for (k, w) in weights.iter().enumerate() {
                let px = image.get_pixel(clamp(first + k as i64, sw), y).0;
                for c in 0..4 {
                    sum[c] += w * px[c] as f32;
                }
            }
            mid[(y * width) as usize + x] = sum;
        }
    }
    // Down: width x sh -> width x height, rounded and clamped to bytes.
    let down = taps(sh, height);
    let mut out = image::RgbaImage::new(width, height);
    for (y, (first, weights)) in down.iter().enumerate() {
        for x in 0..width {
            let mut sum = [0f32; 4];
            for (k, w) in weights.iter().enumerate() {
                let px = mid[(clamp(first + k as i64, sh) * width + x) as usize];
                for c in 0..4 {
                    sum[c] += w * px[c];
                }
            }
            out.put_pixel(
                x,
                y as u32,
                image::Rgba(sum.map(|v| v.round().clamp(0.0, 255.0) as u8)),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weights_add_up_to_one() {
        for f in [0.0, 0.25, 0.5, 0.75, 0.99] {
            let w = [
                mitchell(f + 1.0),
                mitchell(f),
                mitchell(1.0 - f),
                mitchell(2.0 - f),
            ];
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-5, "{f}: {w:?}");
        }
        // Mitchell does not interpolate: the pixel itself weighs 8/9 and each neighbour 1/18.
        assert!((mitchell(0.0) - 8.0 / 9.0).abs() < 1e-6);
        assert!((mitchell(1.0) - 1.0 / 18.0).abs() < 1e-6);
        assert_eq!(mitchell(2.0), 0.0);
    }

    #[test]
    fn a_flat_colour_stays_flat_and_opaque() {
        let image = image::RgbaImage::from_pixel(250, 188, image::Rgba([10, 200, 30, 255]));
        let out = resize_mitchell(&image, 199, 150);
        assert_eq!(out.dimensions(), (199, 150));
        assert!(out.pixels().all(|p| p.0 == [10, 200, 30, 255]));
    }

    #[test]
    fn an_edge_is_softened_without_moving() {
        // Black left half, white right half, 8 px wide, halved: the edge stays between target pixels 1 and 2.
        let image = image::RgbaImage::from_fn(8, 1, |x, _| {
            if x < 4 {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let out = resize_mitchell(&image, 4, 1);
        let row: Vec<u8> = out.pixels().map(|p| p.0[0]).collect();
        assert_eq!(row[0], 0);
        assert_eq!(row[3], 255);
        assert!(row[1] < 128 && row[2] > 128, "{row:?}");
        assert_eq!(row[1] as u16 + row[2] as u16, 255);
    }

    #[test]
    fn transparent_pixels_do_not_bleed_their_colour() {
        // Opaque red beside fully transparent green, halved: the transparent green never tints the red.
        let image = image::RgbaImage::from_fn(8, 1, |x, _| {
            if x < 4 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 255, 0, 0])
            }
        });
        let out = resize_mitchell(&image, 4, 1);
        for p in out.pixels().filter(|p| p.0[3] > 0) {
            assert_eq!((p.0[0], p.0[1], p.0[2]), (255, 0, 0), "{:?}", out);
        }
        assert_eq!(out.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(3, 0).0[3], 0);
    }

    #[test]
    fn empty_sizes_give_an_empty_image() {
        assert_eq!(
            resize_mitchell(&image::RgbaImage::new(0, 0), 5, 5).dimensions(),
            (5, 5)
        );
        assert_eq!(
            resize_mitchell(&image::RgbaImage::new(5, 5), 0, 3).dimensions(),
            (0, 3)
        );
    }
}
