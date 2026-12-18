//! Native Shell (NSH) fullscreen region capture overlay.
//!
//! Opens a fullscreen `WindowLevel::AboveDock` surface (activating `zwlr_layer_shell_v1` via
//! `ShareX/nsh` fork patch #1 on Wayland compositors), composites the frozen screen capture with
//! `Painter::draw_image_src` / `draw_image_part_src` (fork patch #4), highlights hovered windows
//! for click-to-snap capture, and renders a zoomed Magnifier loupe with live `#RRGGBB` readout.

use nsh_core::{
    color::hsla,
    desktop::{WindowAttributes, WindowLevel, WindowMode},
    element::{ImageSrc, desktop::window as app_window},
    geometry::{Bounds, Points, ScaledPixels, bounds, point, px, size},
    prelude::*,
};
use sharex_capture::PixelRect;
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button};

/// Active interaction mode inside the region capture overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionMode {
    Select,
    AnnotateRect,
    AnnotateHighlight,
    AnnotateRedact,
}

/// An inline annotation drawn directly on the region overlay before confirming capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InlineAnnotation {
    pub mode: RegionMode,
    pub rect: RegionSelection,
}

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

    pub fn from_pixel_rect(rect: PixelRect, scale: f32) -> Self {
        let inv = if scale > 0.0 { 1.0 / scale } else { 1.0 };
        Self {
            x: rect.x as f32 * inv,
            y: rect.y as f32 * inv,
            width: rect.width as f32 * inv,
            height: rect.height as f32 * inv,
        }
    }

    pub fn to_bounds(self) -> Bounds<Points> {
        bounds(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)))
    }
}

/// Captured screen backdrop handed to the region overlay, including top-level window snap rects
/// and optional raw RGBA pixels for live hex color sampling.
#[derive(Clone, PartialEq)]
pub struct RegionBackdrop {
    pub image: ImageSrc,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale: f32,
    pub snap_rects: Vec<PixelRect>,
    pub raw_rgba: std::sync::Arc<Vec<u8>>,
}

impl RegionBackdrop {
    /// Samples the `#RRGGBB` hex color at capture pixel `(px_x, px_y)`.
    pub fn sample_hex(&self, px_x: u32, px_y: u32) -> Option<String> {
        if px_x >= self.pixel_width || px_y >= self.pixel_height {
            return None;
        }
        let idx = ((px_y * self.pixel_width + px_x) * 4) as usize;
        if idx + 2 >= self.raw_rgba.len() {
            return None;
        }
        Some(format!(
            "#{:02X}{:02X}{:02X}",
            self.raw_rgba[idx],
            self.raw_rgba[idx + 1],
            self.raw_rgba[idx + 2]
        ))
    }

    /// Finds the topmost window snap rectangle containing capture pixel `(px_x, px_y)`.
    pub fn snap_at(&self, px_x: i32, px_y: i32) -> Option<PixelRect> {
        self.snap_rects
            .iter()
            .copied()
            .find(|r| r.contains(px_x, px_y))
    }
}

/// Renders the interactive region-capture overlay window when `open` is true.
pub fn region_overlay_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    backdrop: Signal<Option<RegionBackdrop>>,
    on_confirm: impl Fn(RegionSelection) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let drag_start = signal(Option::<(f32, f32)>::None);
    let cursor = signal((0.0f32, 0.0f32));
    let selection = signal(Option::<RegionSelection>::None);
    let hovered_snap = signal(Option::<RegionSelection>::None);
    let mode = signal(RegionMode::Select);
    let annotations = signal(Vec::<InlineAnnotation>::new());
    let show_magnifier = signal(true);
    let viewport = signal((1920.0f32, 1080.0f32));
    let accent = sharex_theme::DEFAULT_ACCENT.to_hsla();

    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.transparent = Some(true);

    app_window()
        .id("sharex-region-overlay")
        .default_mode(WindowMode::FullScreen)
        .attributes(attrs)
        .open(move || open.get())
        .on_open_change(move |change| {
            if !change.open {
                drag_start.set(None);
                selection.set(None);
                hovered_snap.set(None);
                mode.set(RegionMode::Select);
                annotations.set(Vec::new());
                on_cancel();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .bg(move || {
                    if backdrop.get().is_some() {
                        hsla(0.0, 0.0, 0.0, 0.35)
                    } else {
                        hsla(0.0, 0.0, 0.0, 0.18)
                    }
                })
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
                        hovered_snap.set(None);
                    } else if let Some(ref bg) = backdrop.get_untracked() {
                        let (vw, vh) = viewport.get_untracked();
                        let px_x = (p.0 * bg.pixel_width as f32 / vw).round() as i32;
                        let px_y = (p.1 * bg.pixel_height as f32 / vh).round() as i32;
                        let snapped = bg
                            .snap_at(px_x, px_y)
                            .map(|r| RegionSelection::from_pixel_rect(r, bg.scale));
                        hovered_snap.set(snapped);
                    }
                })
                .on_mouse_up(move |e: &MouseEvent| {
                    if let Some(start) = drag_start.get_untracked() {
                        let end = (e.position.x.0, e.position.y.0);
                        let sel = RegionSelection::from_drag(start, end);
                        drag_start.set(None);
                        let current_mode = mode.get_untracked();
                        if current_mode != RegionMode::Select {
                            if sel.width >= 4.0 && sel.height >= 4.0 {
                                annotations.update(|list| {
                                    list.push(InlineAnnotation {
                                        mode: current_mode,
                                        rect: sel,
                                    });
                                });
                            }
                            selection.set(None);
                        } else if sel.width >= 4.0 && sel.height >= 4.0 {
                            selection.set(None);
                            hovered_snap.set(None);
                            annotations.set(Vec::new());
                            on_confirm(sel);
                        } else if let Some(snap) = hovered_snap.get_untracked() {
                            selection.set(None);
                            hovered_snap.set(None);
                            annotations.set(Vec::new());
                            on_confirm(snap);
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
                            // Stops the `SHAREX_PROFILE_STARTUP` clock on the first frame only.
                            sharex_capture::profile::finish("region capture: first overlay frame built");
                            let full = bounds(point(px(0.0), px(0.0)), size(px(vw), px(vh)));
                            painter = painter
                                .draw_image_src(&bg.image, full)
                                .fill_color(hsla(0.0, 0.0, 0.0, 0.45))
                                .fill_rect(0.0, 0.0, vw, vh);

                            let active_rect = selection.get().or_else(|| hovered_snap.get());
                            if let Some(sel) = active_rect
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

                            // Inline region annotations rendered live over the frozen backdrop
                            for ann in annotations.get() {
                                let r = ann.rect;
                                match ann.mode {
                                    RegionMode::AnnotateRect => {
                                        painter = painter
                                            .stroke_color(hsla(0.98, 0.85, 0.55, 1.0))
                                            .line_width(3.0)
                                            .stroke_rect(r.to_bounds());
                                    }
                                    RegionMode::AnnotateHighlight => {
                                        painter = painter
                                            .fill_color(hsla(0.15, 0.95, 0.55, 0.38))
                                            .fill_rect(r.x, r.y, r.width, r.height);
                                    }
                                    RegionMode::AnnotateRedact => {
                                        painter = painter
                                            .fill_color(hsla(0.0, 0.0, 0.04, 1.0))
                                            .fill_rect(r.x, r.y, r.width, r.height);
                                    }
                                    RegionMode::Select => {}
                                }
                            }

                            // Zoomed 4x Magnifier loupe (120x120) offset from cursor
                            if show_magnifier.get() && cx > 0.0 && cy > 0.0 {
                                let loupe = 120.0f32;
                                let lx = if cx + loupe + 28.0 < vw { cx + 20.0 } else { (cx - loupe - 20.0).max(8.0) };
                                let ly = if cy + loupe + 28.0 < vh { cy + 20.0 } else { (cy - loupe - 20.0).max(8.0) };
                                let sx = bg.pixel_width as f32 / vw;
                                let sy = bg.pixel_height as f32 / vh;
                                let half_sample = 15.0;
                                let src_x = (cx * sx - half_sample).clamp(0.0, (bg.pixel_width as f32 - 30.0).max(1.0));
                                let src_y = (cy * sy - half_sample).clamp(0.0, (bg.pixel_height as f32 - 30.0).max(1.0));
                                let loupe_src = Bounds::<ScaledPixels>::new(
                                    point(ScaledPixels(src_x), ScaledPixels(src_y)),
                                    size(ScaledPixels(30.0), ScaledPixels(30.0)),
                                );
                                let loupe_dst = bounds(point(px(lx), px(ly)), size(px(loupe), px(loupe)));
                                painter = painter
                                    .draw_image_part_src(&bg.image, Some(loupe_src), loupe_dst)
                                    .stroke_color(accent)
                                    .line_width(2.0)
                                    .stroke_rect(loupe_dst)
                                    .fill_color(hsla(0.0, 0.0, 1.0, 0.8))
                                    .fill_rect(lx + loupe * 0.5, ly, 1.0, loupe)
                                    .fill_rect(lx, ly + loupe * 0.5, loupe, 1.0);
                            }
                        }

                        // Full-screen crosshair
                        painter = painter
                            .fill_color(hsla(0.0, 0.0, 1.0, 0.32))
                            .fill_rect(cx, 0.0, 1.0, vh)
                            .fill_rect(0.0, cy, vw, 1.0);
                        painter
                    })
                    .flex_1(),
                )
                .child(
                    view()
                        .absolute()
                        .top(px(16.0))
                        .left(px(16.0))
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .bg(hsla(0.0, 0.0, 0.08, 0.9))
                        .child(
                            text(move || {
                                let (cx, cy) = cursor.get();
                                let hex = backdrop.with(|b| {
                                    let bg = b.as_ref()?;
                                    let (vw, vh) = viewport.get_untracked();
                                    let px_x = (cx * bg.pixel_width as f32 / vw).round() as u32;
                                    let px_y = (cy * bg.pixel_height as f32 / vh).round() as u32;
                                    bg.sample_hex(px_x, px_y)
                                });
                                match (selection.get(), hovered_snap.get(), hex) {
                                    (Some(sel), _, Some(h)) => format!(
                                        "{} × {} · ({}, {}) · {h}",
                                        sel.width.round() as u32,
                                        sel.height.round() as u32,
                                        cx.round() as i32,
                                        cy.round() as i32
                                    ),
                                    (None, Some(snap), Some(h)) => format!(
                                        "Click to snap window ({} × {}) · {h}",
                                        snap.width.round() as u32,
                                        snap.height.round() as u32
                                    ),
                                    (Some(sel), _, None) => format!(
                                        "{} × {}",
                                        sel.width.round() as u32,
                                        sel.height.round() as u32
                                    ),
                                    _ => "Drag to capture region · Click window to snap".to_owned(),
                                }
                            })
                            .text_size(px(12.0))
                            .text_color(hsla(0.0, 0.0, 0.96, 1.0)),
                        )
                        .child(action_button(
                            theme,
                            move || match mode.get() {
                                RegionMode::Select => "Mode: Select",
                                RegionMode::AnnotateRect => "Mode: Rect",
                                RegionMode::AnnotateHighlight => "Mode: Highlight",
                                RegionMode::AnnotateRedact => "Mode: Redact",
                            },
                            ActionVariant::Secondary,
                            move || {
                                let next = match mode.get_untracked() {
                                    RegionMode::Select => RegionMode::AnnotateRect,
                                    RegionMode::AnnotateRect => RegionMode::AnnotateHighlight,
                                    RegionMode::AnnotateHighlight => RegionMode::AnnotateRedact,
                                    RegionMode::AnnotateRedact => RegionMode::Select,
                                };
                                mode.set(next);
                            },
                        ))
                        .child(action_button(
                            theme,
                            move || format!("Clear ({})", annotations.with(Vec::len)),
                            ActionVariant::Ghost,
                            move || annotations.set(Vec::new()),
                        ))
                        .child(action_button(
                            theme,
                            move || if show_magnifier.get() { "Magnifier: On" } else { "Magnifier: Off" },
                            ActionVariant::Secondary,
                            move || show_magnifier.set(!show_magnifier.get_untracked()),
                        ))
                        .child(action_button(
                            theme,
                            "Fullscreen",
                            ActionVariant::Primary,
                            move || {
                                let (vw, vh) = viewport.get_untracked();
                                drag_start.set(None);
                                selection.set(None);
                                hovered_snap.set(None);
                                on_confirm(RegionSelection { x: 0.0, y: 0.0, width: vw, height: vh });
                            },
                        ))
                        .child(action_button(
                            theme,
                            "Cancel",
                            ActionVariant::Secondary,
                            move || {
                                drag_start.set(None);
                                selection.set(None);
                                hovered_snap.set(None);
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

    #[test]
    fn backdrop_samples_hex_and_window_snap() {
        let rgba = vec![0x09, 0xAA, 0xFF, 0xFF, 0, 0, 0, 255];
        let bg = RegionBackdrop {
            image: ImageSrc::rgba(2, 1, rgba.clone()),
            pixel_width: 2,
            pixel_height: 1,
            scale: 1.0,
            snap_rects: vec![PixelRect { x: 0, y: 0, width: 2, height: 1 }],
            raw_rgba: std::sync::Arc::new(rgba),
        };
        assert_eq!(bg.sample_hex(0, 0).as_deref(), Some("#09AAFF"));
        assert!(bg.snap_at(1, 0).is_some());
        assert!(bg.snap_at(5, 5).is_none());
    }
}
