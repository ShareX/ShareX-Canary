//! Vector SVG icon bridge from `sharex-icons` into NSH `svg()`.

use nsh_core::{element::ImageSrc, prelude::*};
use sharex_icons::IconPack;

/// Renders a ShareX icon by its key (for example `"app/camera"` or `"app/settings"`).
///
/// Modern pack icons use `currentColor`, so they inherit the surrounding text color natively.
pub fn icon(key: &'static str, size_px: f32) -> impl IntoElement {
    icon_in_pack(key, IconPack::Modern, true, size_px)
}

/// Renders a ShareX icon using the selected `pack` (`Modern` or coloured `Legacy` when
/// `dark_background` is `false`, or white Legacy variants when `dark_background` is `true`).
pub fn icon_in_pack(
    key: &'static str,
    pack: IconPack,
    dark_background: bool,
    size_px: f32,
) -> impl IntoElement {
    let markup = sharex_icons::svg_source(key, pack, dark_background)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .unwrap_or("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'></svg>");
    svg(ImageSrc::svg_markup(markup)).size(px(size_px))
}
