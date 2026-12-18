//! Native Shell (NSH) fullscreen region capture overlay.
//!
//! Opens a fullscreen `WindowLevel::AboveDock` surface (activating `zwlr_layer_shell_v1` via
//! `ShareX/nsh` fork patch #1 on Wayland compositors) and composites the frozen screen capture
//! in-memory with `Painter::draw_image_src` and `draw_image_part_src` (fork patch #4).

use nsh_core::{
    color::hsla,
    desktop::{WindowAttributes, WindowLevel, WindowMode},
    element::{ImageSrc, desktop::window as app_window},
    geometry::{Bounds, Points, ScaledPixels, bounds, point, px, size},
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

/// Captured screen backdrop handed to the region overlay.
#[derive(Clone, PartialEq)]
pub struct RegionBackdrop {
    pub image: ImageSrc,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale: f32,
}

/// Renders the interactive region-capture overlay window when `open` is true.
pub fn region_overlay_window(
    theme: sharex_nsh_ui::ShareXTheme,
    open: Signal<bool>,
    backdrop: Signal<Option<RegionBackdrop>>,
    on_confirm: impl Fn(RegionSelection) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let drag_start = signal(Option::<(f32, f32)>::None);
    let cursor = signal((0.0f32, 0.0f32));
    let selection = signal(Option::<RegionSelection>::None);
    let viewport = signal((1920.0f32, 1080.0f32));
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
                drag_start.set(None);
                selection.set(None);
                on_cancel();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .bg(hsla(0.0, 0.0, 0.0, 0.35))
                .on_layout(move |b: &Bounds<Points>| {
                    let w = b.size.width.0.max(1.0);
                    let h = b.size.height.0.max(1.0);
                    viewport.set((w, h));
                })
                .on_press_down(move |e: &PressEvent| {
                    let p = (e.position.x.0, e.position.y.0);
                    drag_start.set(Some(p));
                    cursor.set(p);
                    selection.set(Some(RegionSelection::from_drag(p, p)));
                })
                .on_mouse_move(move |e: &MouseEvent| {
                    let p = (e.position.x.0, e.position.y.0);
                    cursor.set(p);
                    if let Some(start) = drag_start.get_untracked() {
                        selection.set(Some(RegionSelection::from_drag(start, p)));
                    }
                })
                .on_mouse_up(move |e: &MouseEvent| {
                    if let Some(start) = drag_start.get_untracked() {
                        let end = (e.position.x.0, e.position.y.0);
                        let sel = RegionSelection::from_drag(start, end);
                        drag_start.set(None);
                        if sel.width >= 4.0 && sel.height >= 4.0 {
                            selection.set(None);
                            on_confirm(sel);
                        } else {
                            selection.set(None);
                        }
                    }
                })
                .child(
                    canvas(move || {
                        let (vw, vh) = viewport.get();
                        let (cx, cy) = cursor.get();
                        let mut painter = Painter::new();

                        if let Some(ref bg) = backdrop.get() {
                            let full = bounds(point(px(0.0), px(0.0)), size(px(vw), px(vh)));
                            painter = painter
                                .draw_image_src(&bg.image, full)
                                .fill_color(hsla(0.0, 0.0, 0.0, 0.45))
                                .fill_rect(0.0, 0.0, vw, vh);

                            if let Some(sel) = selection.get()
                                && sel.width > 1.0
                                && sel.height > 1.0
                            {
                                let sx = bg.pixel_width as f32 / vw;
                                let sy = bg.pixel_height as f32 / vh;
                                let src_rect = Bounds::<ScaledPixels>::new(
                                    point(ScaledPixels(sel.x * sx), ScaledPixels(sel.y * sy)),
                                    size(
                                        ScaledPixels(sel.width * sx),
                                        ScaledPixels(sel.height * sy),
                                    ),
                                );
                                let dst_rect = sel.to_bounds();
                                painter = painter
                                    .draw_image_part_src(&bg.image, Some(src_rect), dst_rect)
                                    .stroke_color(accent)
                                    .line_width(2.0)
                                    .stroke_rect(dst_rect);
                            }
                        }

                        // Subtle crosshair lines
                        painter = painter
                            .fill_color(hsla(0.0, 0.0, 1.0, 0.35))
                            .fill_rect(cx, 0.0, 1.0, vh)
                            .fill_rect(0.0, cy, vw, 1.0);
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
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded(px(8.0))
                        .bg(hsla(0.0, 0.0, 0.08, 0.88))
                        .child(
                            text(move || match selection.get() {
                                Some(sel) => format!(
                                    "Drag to capture · {} × {}",
                                    sel.width.round() as u32,
                                    sel.height.round() as u32
                                ),
                                None => "Drag anywhere to capture region".to_owned(),
                            })
                            .text_color(hsla(0.0, 0.0, 0.96, 1.0)),
                        )
                        .child(sharex_nsh_ui::action_button(
                            theme,
                            "Cancel",
                            sharex_nsh_ui::ActionVariant::Secondary,
                            move || {
                                drag_start.set(None);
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
