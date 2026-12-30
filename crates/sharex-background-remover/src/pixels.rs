//! The pixel work around the model (`BackgroundRemovalService`'s `ResizeBitmap`, `CreateInputTensor`,
//! `CreateMaskBitmap` and `ApplyAlphaMask`), on premultiplied RGBA as Skia keeps it.

use image::RgbaImage;
use sharex_onnx::catmull_rom_weights;

/// Premultiplied RGBA, four floats a pixel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Premul {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Premul {
    pub fn from_rgba(image: &RgbaImage) -> Self {
        let mut data = Vec::with_capacity(image.as_raw().len());
        for p in image.pixels() {
            let [r, g, b, a] = p.0;
            let k = a as f32 / 255.0;
            data.extend_from_slice(&[
                (r as f32 * k).round(),
                (g as f32 * k).round(),
                (b as f32 * k).round(),
                a as f32,
            ]);
        }
        Self {
            width: image.width() as usize,
            height: image.height() as usize,
            data,
        }
    }

    /// An alpha-only image (black, alpha `values`), as `CreateMaskBitmap` makes it.
    pub fn from_alpha(width: usize, height: usize, alpha: &[u8]) -> Self {
        let mut data = vec![0.0; width * height * 4];
        for (px, &a) in data.chunks_exact_mut(4).zip(alpha) {
            px[3] = a as f32;
        }
        Self {
            width,
            height,
            data,
        }
    }

    fn quantized(mut self) -> Self {
        for px in self.data.chunks_exact_mut(4) {
            // Premultiplied: no channel above alpha.
            let a = px[3].round().clamp(0.0, 255.0);
            px[3] = a;
            for c in &mut px[..3] {
                *c = c.round().clamp(0.0, a);
            }
        }
        self
    }
}

fn axis_taps(src: usize, dst: usize) -> Vec<[(usize, f32); 4]> {
    let scale = src as f32 / dst as f32;
    (0..dst)
        .map(|i| {
            let p = (i as f32 + 0.5) * scale - 0.5;
            let f = p.floor();
            let w = catmull_rom_weights(p - f);
            std::array::from_fn(|k| {
                (
                    ((f as isize) - 1 + k as isize).clamp(0, src as isize - 1) as usize,
                    w[k],
                )
            })
        })
        .collect()
}

/// `ResizeBitmap`: Catmull-Rom (`SKCubicResampler.CatmullRom`, with no mipmaps, so a big shrink samples as Skia
/// does), edges repeated, rounded to 8 bits a channel. The same size is a copy.
pub(crate) fn resize(source: &Premul, width: usize, height: usize) -> Premul {
    if source.width == width && source.height == height {
        return source.clone();
    }
    let columns = axis_taps(source.width, width);
    let rows = axis_taps(source.height, height);
    // Rows first, then columns; each pass split into bands of rows across the cores (a photo is millions of pixels).
    let mut horizontal = vec![0.0f32; width * source.height * 4];
    in_bands(&mut horizontal, width * 4, |y, dst| {
        let src = &source.data[y * source.width * 4..(y + 1) * source.width * 4];
        for (x, taps) in columns.iter().enumerate() {
            for &(sx, w) in taps {
                for c in 0..4 {
                    dst[x * 4 + c] += src[sx * 4 + c] * w;
                }
            }
        }
    });
    let mut data = vec![0.0f32; width * height * 4];
    in_bands(&mut data, width * 4, |y, dst| {
        for &(sy, w) in &rows[y] {
            let src = &horizontal[sy * width * 4..(sy + 1) * width * 4];
            for (d, s) in dst.iter_mut().zip(src) {
                *d += s * w;
            }
        }
    });
    Premul {
        width,
        height,
        data,
    }
    .quantized()
}

/// Runs `row(y, row_data)` for every row of `data` (`stride` floats a row), in bands across the available cores.
fn in_bands(data: &mut [f32], stride: usize, row: impl Fn(usize, &mut [f32]) + Sync) {
    let rows = data.len() / stride.max(1);
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(rows.max(1));
    let band = rows.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, chunk) in data.chunks_mut(band * stride).enumerate() {
            let row = &row;
            scope.spawn(move || {
                for (k, dst) in chunk.chunks_exact_mut(stride).enumerate() {
                    row(i * band + k, dst);
                }
            });
        }
    });
}

/// `CreateInputTensor`: un-premultiplied RGB scaled to 0..1, less the ImageNet mean, over its deviation; NCHW unless
/// the model takes channels last (NHWC).
pub(crate) fn input_tensor(image: &Premul, channels_last: bool) -> Vec<f32> {
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];
    let count = image.width * image.height;
    let mut tensor = vec![0.0f32; count * 3];
    for (i, px) in image.data.chunks_exact(4).enumerate() {
        let a = px[3];
        let scale = if a > 0.0 && a < 255.0 { 255.0 / a } else { 1.0 };
        for c in 0..3 {
            let v = ((px[c] * scale).min(255.0) / 255.0 - MEAN[c]) / STD[c];
            let index = if channels_last {
                i * 3 + c
            } else {
                c * count + i
            };
            tensor[index] = v;
        }
    }
    tensor
}

/// `CreateMaskBitmap`'s values: stretched to 0..255 between their minimum and maximum, after a sigmoid when the model
/// gave logits (anything below 0).
pub(crate) fn mask_alpha(values: &[f32]) -> Vec<u8> {
    let (mut min, mut max) = min_max(values);
    let owned;
    let values = if min < 0.0 {
        owned = values
            .iter()
            .map(|v| 1.0 / (1.0 + (-v).exp()))
            .collect::<Vec<f32>>();
        (min, max) = min_max(&owned);
        &owned[..]
    } else {
        values
    };
    let range = (max - min).max(0.000_001);
    // `MathF.Round` rounds halves to even.
    values
        .iter()
        .map(|v| (((v - min) / range).clamp(0.0, 1.0) * 255.0).round_ties_even() as u8)
        .collect()
}

fn min_max(values: &[f32]) -> (f32, f32) {
    values
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)))
}

/// `ResolveOutputShape`: the mask's width and height from the output tensor's dimensions.
pub(crate) fn output_size(dimensions: &[i64]) -> (i64, i64) {
    let n = dimensions.len();
    if n >= 4 {
        let channels_last = dimensions[n - 1] == 1 && dimensions[n - 3] > 1;
        if channels_last {
            (dimensions[n - 2], dimensions[n - 3])
        } else {
            (dimensions[n - 1], dimensions[n - 2])
        }
    } else if n >= 2 {
        (dimensions[n - 1], dimensions[n - 2])
    } else {
        (1, 1)
    }
}

/// `ResolveInputShape`: the model's input width, height and channel order; 1024 x 1024 NCHW unless it says otherwise.
pub(crate) fn input_shape(dimensions: &[i64]) -> (usize, usize, bool) {
    let (mut width, mut height) = (1024, 1024);
    if dimensions.len() != 4 {
        return (width, height, false);
    }
    let channels_last = dimensions[1] != 3 && dimensions[3] == 3;
    let (h, w) = if channels_last { (1, 2) } else { (2, 3) };
    if dimensions[h] > 0 {
        height = dimensions[h] as usize;
    }
    if dimensions[w] > 0 {
        width = dimensions[w] as usize;
    }
    (width, height, channels_last)
}

/// `ApplyAlphaMask`: the source drawn with the mask over it in `DstIn`, so each pixel keeps the mask's share of
/// itself; back to straight RGBA.
pub(crate) fn apply_mask(source: &Premul, mask: &Premul) -> RgbaImage {
    let mut out = RgbaImage::new(source.width as u32, source.height as u32);
    for ((o, s), m) in out
        .pixels_mut()
        .zip(source.data.chunks_exact(4))
        .zip(mask.data.chunks_exact(4))
    {
        let k = m[3] / 255.0;
        let a = (s[3] * k).round();
        if a <= 0.0 {
            continue;
        }
        let un = |c: f32| ((c * k).round() * 255.0 / a).round().clamp(0.0, 255.0) as u8;
        o.0 = [un(s[0]), un(s[1]), un(s[2]), a as u8];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_and_output_shapes_follow_the_model() {
        assert_eq!(input_shape(&[1, 3, 320, 480]), (480, 320, false));
        assert_eq!(input_shape(&[1, 512, 640, 3]), (640, 512, true));
        assert_eq!(input_shape(&[-1, 3, -1, -1]), (1024, 1024, false));
        assert_eq!(input_shape(&[1, 3]), (1024, 1024, false));
        assert_eq!(output_size(&[1, 1, 320, 480]), (480, 320));
        assert_eq!(output_size(&[1, 320, 480, 1]), (480, 320));
        assert_eq!(output_size(&[320, 480]), (480, 320));
        assert_eq!(output_size(&[7]), (1, 1));
    }

    #[test]
    fn the_mask_is_stretched_and_logits_go_through_a_sigmoid() {
        assert_eq!(mask_alpha(&[0.25, 0.5, 0.75]), [0, 128, 255]);
        let logits = mask_alpha(&[-4.0, 0.0, 4.0]);
        assert_eq!((logits[0], logits[1], logits[2]), (0, 128, 255));
        assert_eq!(mask_alpha(&[0.3, 0.3]), [0, 0]);
    }

    #[test]
    fn input_is_unpremultiplied_and_normalized() {
        let image = RgbaImage::from_raw(1, 1, vec![255, 0, 128, 128]).unwrap();
        let tensor = input_tensor(&Premul::from_rgba(&image), false);
        assert!((tensor[0] - (1.0 - 0.485) / 0.229).abs() < 1e-3);
        assert!((tensor[1] - (0.0 - 0.456) / 0.224).abs() < 1e-3);
        assert!((tensor[2] - (128.0 / 255.0 - 0.406) / 0.225).abs() < 1e-2);
        assert_eq!(input_tensor(&Premul::from_rgba(&image), true).len(), 3);
    }

    #[test]
    fn a_half_mask_halves_alpha_and_keeps_colour() {
        let image = RgbaImage::from_raw(2, 1, vec![200, 100, 50, 255, 10, 20, 30, 255]).unwrap();
        let mask = Premul::from_alpha(2, 1, &[128, 0]);
        let out = apply_mask(&Premul::from_rgba(&image), &mask);
        // Within 1 of the colour: 8-bit premultiplied pixels lose a little at half alpha, as Skia's do.
        let p = out.get_pixel(0, 0).0;
        assert_eq!(p[3], 128);
        assert!(
            p.iter()
                .zip([200u8, 100, 50])
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "{p:?}"
        );
        assert_eq!(out.get_pixel(1, 0).0[3], 0);
    }

    #[test]
    fn resizing_keeps_a_flat_image_flat_and_the_same_size_is_a_copy() {
        let image = RgbaImage::from_pixel(5, 3, image::Rgba([10, 20, 30, 255]));
        let premul = Premul::from_rgba(&image);
        assert_eq!(resize(&premul, 5, 3), premul);
        let resized = resize(&premul, 8, 6);
        assert!(
            resized
                .data
                .chunks_exact(4)
                .all(|p| p == [10.0, 20.0, 30.0, 255.0])
        );
    }
}
