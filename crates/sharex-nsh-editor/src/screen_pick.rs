//! "Pick color from screen" (`ColorPickerPanel`'s eyedropper button).

use nsh_core::prelude::*;
use sharex_theme::Rgba8;

/// The eyedropper action of a color panel: asks the platform's screen color
/// sampler and hands the picked opaque color to `on_color`. `None` when the
/// platform has no sampler, so the panel does not show a button that cannot
/// work.
pub fn pick_screen<F>(on_color: F) -> Option<impl Fn() + Copy + 'static>
where
    F: Fn(Rgba8) + Copy + 'static,
{
    can_pick_screen_color().then_some(move || {
        let picked = pick_screen_color();
        spawn(async move {
            if let Some(c) = picked.await {
                let c = c.to_rgb();
                on_color(Rgba8 {
                    r: (c.r * 255.0).round() as u8,
                    g: (c.g * 255.0).round() as u8,
                    b: (c.b * 255.0).round() as u8,
                    a: 255,
                });
            }
        });
    })
}
