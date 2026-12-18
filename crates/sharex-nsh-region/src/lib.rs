//! Native Shell (NSH) fullscreen region capture overlay.
//!
//! Opens a fullscreen `WindowLevel::AboveDock` surface (activating `zwlr_layer_shell_v1` via
//! `ShareX/nsh` fork patch #1 on Wayland compositors) and composites the frozen screen capture
//! in-memory with `Painter::draw_image_src` (fork patch #4).

use nsh_core::{
    color::hsla,
    desktop::{WindowAttributes, WindowLevel, WindowMode},
    element::{ImageSrc, desktop::window as app_window},
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_capture::PixelRect;
use sharex_nsh_ui::Rgba8Ext;

/// Normalized selection rectangle in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionSelection {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RegionSelection {
    /// Builds a normalized selection from drag start and current cursor positions.
    pub fn from_drag(start: (f32, f32), current: (f32, f32)) -> Self {
        let x = start.0.min(current.0);
        let y = start.1.min(current.1);
        let width = (current.0 - start.0).abs();
        let height = (current.1 - start.1).abs();
        Self { x, y, width, height }
    }

    /// Converts the logical selection into a `sharex_capture::PixelRect` using `scale`.
    pub fn to_pixel_rect(self, scale: f32) -> PixelRect {
        PixelRect {
            x: (self.x * scale).round() as i32,
            y: (self.y * scale).round() as i32,
            width: (self.width * scale).round().max(1.0) as u32,
            height: (self.height * scale).round().max(1.0) as u32,
        }
    }

    pub fn to_bounds(self) -> Bounds<Points> {
        bounds(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)))
    }
}

/// Renders the region-capture overlay window when `open` is true.
pub fn region_overlay_window(
    open: Signal<bool>,
    backdrop: Signal<Option<(ImageSrc, f32, f32)>>,
    on_confirm: impl Fn(RegionSelection) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let selection = signal(Option::<RegionSelection>::None);
    let accent = sharex_theme::DEFAULT_ACCENT.to_hsla();
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::AboveDock);

    app_window()
        .id("sharex-region-overlay")
        .default_mode(WindowMode::FullScreen)
        .attributes(attrs)
        .open(move || open.get())
        .on_open_change(move |change| {
            if !change.open {
                selection.set(None);
                on_cancel();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .bg(hsla(0.0, 0.0, 0.0, 0.35))
                .child(
                    canvas(move || {
                        let mut painter = Painter::new();
                        if let Some((ref src, w, h)) = backdrop.get() {
                            let full = bounds(point(px(0.0), px(0.0)), size(px(w), px(h)));
                            painter = painter
                                .draw_image_src(src, full)
                                .fill_color(hsla(0.0, 0.0, 0.0, 0.42))
                                .fill_rect(0.0, 0.0, w, h);
                            if let Some(sel) = selection.get() {
                                let rect = sel.to_bounds();
                                painter = painter
                                    .draw_image_src(src, rect)
                                    .stroke_color(accent)
                                    .line_width(2.0)
                                    .stroke_rect(rect);
                            }
                        }
                        painter
                    })
                    .flex_1(),
                )
                .child(
                    view()
                        .absolute()
                        .top(px(20.0))
                        .left(px(20.0))
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .rounded(px(8.0))
                        .bg(hsla(0.0, 0.0, 0.08, 0.88))
                        .child(
                            sharex_nsh_ui::action_button(
                                "Capture Region (1280x720)",
                                sharex_nsh_ui::ActionVariant::Primary,
                                move || {
                                    let sel = selection.get_untracked().unwrap_or(RegionSelection {
                                        x: 160.0,
                                        y: 120.0,
                                        width: 1280.0,
                                        height: 720.0,
                                    });
                                    selection.set(None);
                                    on_confirm(sel);
                                },
                            ),
                        )
                        .child(sharex_nsh_ui::action_button(
                            "Cancel",
                            sharex_nsh_ui::ActionVariant::Secondary,
                            move || {
                                selection.set(None);
                                on_cancel();
                            },
                        )),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_normalizes_reverse_coordinates() {
        let sel = RegionSelection::from_drag((400.0, 300.0), (100.0, 50.0));
        assert_eq!(sel, RegionSelection { x: 100.0, y: 50.0, width: 300.0, height: 250.0 });
        assert_eq!(
            sel.to_pixel_rect(1.25),
            PixelRect { x: 125, y: 63, width: 375, height: 313 }
        );
    }
}
