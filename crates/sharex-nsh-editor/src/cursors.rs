//! Cursor tool images and localized display names (`WindowsCursorBitmapRenderer` / `CursorTypeDisplayNameConverter`).

use crate::drawn_cursors;

use image::RgbaImage;
use nsh_core::element::ImageSrc;
use sharex_annotate::CursorType;
use sharex_l10n::{image_editor as s, tr};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn bundled(t: CursorType) -> Option<&'static [u8]> {
    Some(match t {
        CursorType::HSplit => include_bytes!("../assets/cursors/hsplit.cur"),
        CursorType::VSplit => include_bytes!("../assets/cursors/vsplit.cur"),
        CursorType::NoMove2D => include_bytes!("../assets/cursors/nomove2d.cur"),
        CursorType::NoMoveHoriz => include_bytes!("../assets/cursors/nomoveh.cur"),
        CursorType::NoMoveVert => include_bytes!("../assets/cursors/nomovev.cur"),
        CursorType::PanEast => include_bytes!("../assets/cursors/east.cur"),
        CursorType::PanNE => include_bytes!("../assets/cursors/ne.cur"),
        CursorType::PanNorth => include_bytes!("../assets/cursors/north.cur"),
        CursorType::PanNW => include_bytes!("../assets/cursors/nw.cur"),
        CursorType::PanSE => include_bytes!("../assets/cursors/se.cur"),
        CursorType::PanSouth => include_bytes!("../assets/cursors/south.cur"),
        CursorType::PanSW => include_bytes!("../assets/cursors/sw.cur"),
        CursorType::PanWest => include_bytes!("../assets/cursors/west.cur"),
        _ => return None,
    })
}

fn system_id(t: CursorType) -> Option<u32> {
    Some(match t {
        CursorType::AppStarting => 32650,
        CursorType::Arrow | CursorType::Default => 32512,
        CursorType::Cross => 32515,
        CursorType::Hand => 32649,
        CursorType::Help => 32651,
        CursorType::IBeam => 32513,
        CursorType::No => 32648,
        CursorType::SizeAll => 32646,
        CursorType::SizeNESW => 32643,
        CursorType::SizeNS => 32645,
        CursorType::SizeNWSE => 32642,
        CursorType::SizeWE => 32644,
        CursorType::UpArrow => 32516,
        CursorType::WaitCursor => 32514,
        _ => return None,
    })
}

/// Decodes the first image of a `.cur` file.
pub fn decode_cur(data: &[u8]) -> Option<RgbaImage> {
    if data.len() < 22 || u16_at(data, 2)? != 2 || u16_at(data, 4)? == 0 {
        return None;
    }
    let len = u32_at(data, 14)? as usize;
    let offset = u32_at(data, 18)? as usize;
    if len == 0 || offset.checked_add(len)? > data.len() {
        return None;
    }
    let payload = &data[offset..offset + len];
    if payload.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        image::load_from_memory_with_format(payload, image::ImageFormat::Png)
            .ok()
            .map(|i| i.to_rgba8())
    } else {
        decode_dib(payload)
    }
}

fn decode_dib(d: &[u8]) -> Option<RgbaImage> {
    let header = u32_at(d, 0)? as usize;
    let raw_w = i32_at(d, 4)?;
    let raw_h = i32_at(d, 8)?;
    let bpp = u16_at(d, 14)?;
    let compression = u32_at(d, 16)?;
    let colors_used = u32_at(d, 32)? as usize;
    if header < 40 || compression != 0 {
        return None;
    }
    let w = raw_w.unsigned_abs() as usize;
    let h = (raw_h.unsigned_abs() / 2) as usize;
    if w == 0 || h == 0 || w > 256 || h > 256 {
        return None;
    }
    let bottom_up = raw_h > 0;
    let mask_stride = (w.div_ceil(8) + 3) & !3;
    let bit = |row: usize, x: usize| d[row + x / 8] & (0x80 >> (x % 8)) != 0;
    let mut out = RgbaImage::new(w as u32, h as u32);
    match bpp {
        1 => {
            let palette = header;
            let palette_count = if colors_used > 0 { colors_used } else { 2 };
            let xor = palette + palette_count * 4;
            let and = xor + mask_stride * h;
            if d.len() < and + mask_stride * h || d.len() < palette + 8 {
                return None;
            }
            let color = |i: usize| {
                [
                    d[palette + i * 4 + 2],
                    d[palette + i * 4 + 1],
                    d[palette + i * 4],
                    255,
                ]
            };
            let (background, foreground) = (color(0), color(1));
            for y in 0..h {
                let row = if bottom_up { h - 1 - y } else { y };
                for x in 0..w {
                    let (x_bit, a_bit) = (
                        bit(xor + row * mask_stride, x),
                        bit(and + row * mask_stride, x),
                    );
                    let px = match (a_bit, x_bit) {
                        (true, false) => [0, 0, 0, 0],
                        (true, true) => [255, 255, 255, 255],
                        (false, true) => foreground,
                        (false, false) => background,
                    };
                    out.put_pixel(x as u32, y as u32, image::Rgba(px));
                }
            }
        }
        32 => {
            let xor = header;
            let stride = w * 4;
            let and = xor + stride * h;
            if d.len() < and {
                return None;
            }
            let has_mask = d.len() >= and + mask_stride * h;
            let explicit_alpha =
                (0..h).any(|y| (0..w).any(|x| d[xor + y * stride + x * 4 + 3] != 0));
            for y in 0..h {
                let row = if bottom_up { h - 1 - y } else { y };
                for x in 0..w {
                    let i = xor + row * stride + x * 4;
                    let alpha = if explicit_alpha {
                        d[i + 3]
                    } else if has_mask && bit(and + row * mask_stride, x) {
                        0
                    } else {
                        255
                    };
                    out.put_pixel(
                        x as u32,
                        y as u32,
                        image::Rgba([d[i + 2], d[i + 1], d[i], alpha]),
                    );
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// Returns the cached RGBA bitmap for `CursorType`.
pub fn cursor_image(t: CursorType) -> Option<RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<CursorType, Option<RgbaImage>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(t)
        .or_insert_with(|| match bundled(t) {
            Some(data) => decode_cur(data),
            None => system_id(t)
                .and_then(sharex_capture::system_cursor_image)
                .or_else(|| drawn_cursors::drawn_cursor(t)),
        })
        .clone()
}

/// Returns a square `ImageSrc` preview for `CursorType` at `size` pixels.
pub fn preview_src(t: CursorType, size: u32) -> Option<ImageSrc> {
    let image = cursor_image(t)?;
    let canvas = size.max(16);
    let fit = (canvas - 4) as f32;
    let scale = (fit / image.width() as f32).min(fit / image.height() as f32);
    let (w, h) = (
        ((image.width() as f32 * scale).round() as u32).max(1),
        ((image.height() as f32 * scale).round() as u32).max(1),
    );
    let scaled = image::imageops::resize(&image, w, h, image::imageops::FilterType::Triangle);
    let mut out = RgbaImage::new(canvas, canvas);
    image::imageops::overlay(
        &mut out,
        &scaled,
        ((canvas - w) / 2) as i64,
        ((canvas - h) / 2) as i64,
    );
    Some(ImageSrc::rgba(canvas, canvas, out.into_raw()))
}

/// Localized display name matching `CursorTypeDisplayNameConverter`.
pub fn display_name(t: CursorType) -> &'static str {
    tr(match t {
        CursorType::AppStarting => s::CursorTypeDisplayNameConverter_AppStarting,
        CursorType::Arrow => s::CursorTypeDisplayNameConverter_Arrow,
        CursorType::Cross => s::CursorTypeDisplayNameConverter_Cross,
        CursorType::Default => s::CursorTypeDisplayNameConverter_Default,
        CursorType::Hand => s::CursorTypeDisplayNameConverter_Hand,
        CursorType::Help => s::CursorTypeDisplayNameConverter_Help,
        CursorType::HSplit => s::CursorTypeDisplayNameConverter_HSplit,
        CursorType::IBeam => s::CursorTypeDisplayNameConverter_IBeam,
        CursorType::No => s::CursorTypeDisplayNameConverter_No,
        CursorType::NoMove2D => s::CursorTypeDisplayNameConverter_NoMove2D,
        CursorType::NoMoveHoriz => s::CursorTypeDisplayNameConverter_NoMoveHoriz,
        CursorType::NoMoveVert => s::CursorTypeDisplayNameConverter_NoMoveVert,
        CursorType::PanEast => s::CursorTypeDisplayNameConverter_PanEast,
        CursorType::PanNE => s::CursorTypeDisplayNameConverter_PanNE,
        CursorType::PanNorth => s::CursorTypeDisplayNameConverter_PanNorth,
        CursorType::PanNW => s::CursorTypeDisplayNameConverter_PanNW,
        CursorType::PanSE => s::CursorTypeDisplayNameConverter_PanSE,
        CursorType::PanSouth => s::CursorTypeDisplayNameConverter_PanSouth,
        CursorType::PanSW => s::CursorTypeDisplayNameConverter_PanSW,
        CursorType::PanWest => s::CursorTypeDisplayNameConverter_PanWest,
        CursorType::SizeAll => s::CursorTypeDisplayNameConverter_SizeAll,
        CursorType::SizeNESW => s::CursorTypeDisplayNameConverter_SizeNESW,
        CursorType::SizeNS => s::CursorTypeDisplayNameConverter_SizeNS,
        CursorType::SizeNWSE => s::CursorTypeDisplayNameConverter_SizeNWSE,
        CursorType::SizeWE => s::CursorTypeDisplayNameConverter_SizeWE,
        CursorType::UpArrow => s::CursorTypeDisplayNameConverter_UpArrow,
        CursorType::VSplit => s::CursorTypeDisplayNameConverter_VSplit,
        CursorType::WaitCursor => s::CursorTypeDisplayNameConverter_WaitCursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_cursors_decode_and_every_cursor_has_name() {
        for t in CursorType::ALL {
            assert!(!display_name(t).is_empty());
            if let Some(data) = bundled(t) {
                let image = decode_cur(data).unwrap_or_else(|| panic!("{t:?} did not decode"));
                assert!(image.width() > 0 && image.pixels().any(|p| p.0[3] > 0));
            }
            #[cfg(not(target_os = "windows"))]
            {
                assert!(cursor_image(t).is_some(), "{t:?} missing image");
            }
        }
    }
}
