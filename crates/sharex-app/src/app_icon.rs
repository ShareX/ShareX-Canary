//! The ShareX icon (`ShareXResources.IconBytes`): the one place every window, the tray and the notifications take it
//! from. `UseWhiteShareXIcon` swaps it for the white one everywhere at once (`MainForm.ApplyIconSetting`, which sets the
//! `ShareX.WindowIcon` resource every window's `Icon` is bound to).
//!
//! - The windows' frames, the taskbar and Alt+Tab: [`init`] hands [`image()`] to `sharex_ui::window_icon`, which gives
//!   it to every window ShareX opens and again to the open ones when [`set_use_white_icon`] changes it.
//! - The title bars ShareX draws itself (the main window, the Photo editor): [`render_image`], asked every
//!   frame.
//! - The tray (`tray::refresh_icon`) and the notifications (`notification`): [`image()`] and [`use_white_icon`].

use gpui::RenderImage;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The icon of the Rust build (`assets/ShareX.ico`, 16 to 256 pixels). The executable embeds the same file
/// (`crates/sharex/build.rs`), which Windows shows for the file and for a pinned taskbar button.
static APP_ICON_ICO: &[u8] = include_bytes!("../assets/ShareX.ico");

/// The white ShareX icon (`ShareX_Icon_White.ico`, 16 to 256 pixels), shown instead when `UseWhiteShareXIcon` is on.
static WHITE_ICON_ICO: &[u8] = include_bytes!("../assets/ShareX_White.ico");

/// `ShareXResources.UseWhiteIcon`: whether the windows, the tray and the notifications show the white icon.
static USE_WHITE_ICON: AtomicBool = AtomicBool::new(false);

/// Gives the windows ShareX opens from now on the ShareX icon, white when `white` (`ShareXResources.UseWhiteIcon`).
/// Call it before the first window opens.
pub(crate) fn init(white: bool) {
    USE_WHITE_ICON.store(white, Ordering::Relaxed);
    sharex_ui::window_icon::set_source(image);
}

/// Sets `ShareXResources.UseWhiteIcon`, and shows the icon on every open window's frame when it changed; returns
/// whether it changed, so the caller redraws the title bars and the tray.
pub(crate) fn set_use_white_icon(white: bool) -> bool {
    let changed = USE_WHITE_ICON.swap(white, Ordering::Relaxed) != white;
    if changed {
        sharex_ui::window_icon::changed();
    }
    changed
}

/// Whether the white icon is shown (`ShareXResources.UseWhiteIcon`).
pub(crate) fn use_white_icon() -> bool {
    USE_WHITE_ICON.load(Ordering::Relaxed)
}

/// The ShareX icon at `size` pixels, for a title bar ShareX draws: made once per size and icon, so title bars can ask
/// for it every frame and follow `UseWhiteShareXIcon` when it changes.
pub fn render_image(size: u32) -> Option<Arc<RenderImage>> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<(bool, u32), Option<Arc<RenderImage>>>> = Default::default();
    }
    let white = use_white_icon();
    CACHE.with_borrow_mut(|cache| {
        cache
            .entry((white, size))
            .or_insert_with(|| {
                let image = icon_rgba(white, size)?;
                Some(sharex_editor::surface::render_image(&image, 0, 0, size, size))
            })
            .clone()
    })
}

/// The ShareX icon at `size` pixels (`ShareXResources.IconBytes`: the white one when `UseWhiteShareXIcon` is on).
pub fn image(size: u32) -> Option<image::RgbaImage> {
    icon_rgba(use_white_icon(), size)
}

/// The colour or white ShareX icon at `size` pixels: the icon's smallest frame at least that big (its largest when
/// none is), scaled to `size` only when no frame has that size.
fn icon_rgba(white: bool, size: u32) -> Option<image::RgbaImage> {
    let frame = ico_frame(if white { WHITE_ICON_ICO } else { APP_ICON_ICO }, size)?;
    let image = image::load_from_memory_with_format(&frame, image::ImageFormat::Ico).ok()?.into_rgba8();
    if image.dimensions() == (size, size) {
        return Some(image);
    }
    Some(resize_premultiplied(&image, size))
}

/// `image` scaled to `size` square with its colours weighted by alpha, so the transparent pixels around the icon (black
/// with no alpha) do not darken its anti-aliased edge.
fn resize_premultiplied(image: &image::RgbaImage, size: u32) -> image::RgbaImage {
    let mut premultiplied = image::Rgba32FImage::new(image.width(), image.height());
    for (to, from) in premultiplied.pixels_mut().zip(image.pixels()) {
        let a = from[3] as f32 / 255.0;
        *to = image::Rgba([from[0] as f32 / 255.0 * a, from[1] as f32 / 255.0 * a, from[2] as f32 / 255.0 * a, a]);
    }
    let resized = image::imageops::resize(&premultiplied, size, size, image::imageops::FilterType::Lanczos3);
    let mut out = image::RgbaImage::new(size, size);
    for (to, from) in out.pixels_mut().zip(resized.pixels()) {
        let a = from[3].clamp(0.0, 1.0);
        let channel = |c: f32| if a > 0.0 { (c / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        *to = image::Rgba([channel(from[0]), channel(from[1]), channel(from[2]), (a * 255.0).round() as u8]);
    }
    out
}

/// The frame of `ico` for `size` pixels, as an ICO of that one frame (the `image` decoder takes the largest frame).
fn ico_frame(ico: &[u8], size: u32) -> Option<Vec<u8>> {
    let count = u16::from_le_bytes([*ico.get(4)?, *ico.get(5)?]) as usize;
    let entries: Vec<&[u8]> = (0..count).filter_map(|i| ico.get(6 + 16 * i..22 + 16 * i)).collect();
    // A width byte of 0 means 256.
    let dim = |e: &[u8]| if e[0] == 0 { 256 } else { e[0] as u32 };
    let larger = entries.iter().copied().filter(|e| dim(e) >= size).min_by_key(|e| dim(e));
    let best = larger.or_else(|| entries.iter().copied().max_by_key(|e| dim(e)))?;
    let len = u32::from_le_bytes(best[8..12].try_into().ok()?) as usize;
    let offset = u32::from_le_bytes(best[12..16].try_into().ok()?) as usize;
    let data = ico.get(offset..offset.checked_add(len)?)?;
    let mut out = Vec::with_capacity(22 + len);
    out.extend_from_slice(&ico[..4]);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&best[..12]);
    out.extend_from_slice(&22u32.to_le_bytes());
    out.extend_from_slice(data);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_frames_match_the_size() {
        for size in [16, 32, 48, 64, 128, 256] {
            let frame = ico_frame(APP_ICON_ICO, size).unwrap();
            let image = image::load_from_memory_with_format(&frame, image::ImageFormat::Ico).unwrap();
            assert_eq!((image.width(), image.height()), (size, size));
        }
        // Between frames the next larger one is scaled down; past the largest it is scaled up.
        assert_eq!(icon_rgba(false, 20).unwrap().dimensions(), (20, 20));
        assert_eq!(icon_rgba(false, 300).unwrap().dimensions(), (300, 300));
    }

    #[test]
    fn the_white_icon_has_every_tray_and_title_bar_size_and_only_white_pixels() {
        // The tray's and title bars' sizes, and the frames' small and big icons at 100% to 200% (16 to 32, 32 to 64).
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            let image = icon_rgba(true, size).unwrap();
            assert_eq!(image.dimensions(), (size, size));
            // Visible pixels are white: the edges are anti-aliased through alpha, also when scaled, not grey.
            let bad: Vec<_> = image.pixels().filter(|p| p[3] >= 32 && !(p[0] > 240 && p[1] > 240 && p[2] > 240)).take(5).collect();
            assert!(bad.is_empty(), "{size}: {bad:?}");
            assert!(image.pixels().any(|p| p[3] >= 128));
        }
        // The colour icon is not white.
        assert!(icon_rgba(false, 32).unwrap().pixels().any(|p| p[3] >= 128 && p.0[..3].iter().any(|&c| c < 200)));
    }
}
