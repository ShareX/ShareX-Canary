//! Viewport-relative camera and virtual scrollbar geometry for the Image Editor (SCIP001).
//!
//! Ported from `ShareX-GPUI` (`crates/sharex-editor/src/view.rs` and `scroll_bars.rs`) so the
//! editor keeps its backing surface clamped to the visible viewport instead of scaling layout
//! boxes by `(image_width * zoom) x (image_height * zoom)`.

use sharex_annotate::Point as ImagePoint;

/// Interactive minimum zoom factor (10%).
pub const MIN_ZOOM: f32 = 0.1;
/// Interactive maximum zoom factor (3200%).
pub const MAX_ZOOM: f32 = 32.0;
/// Minimum zoom factor used by Zoom to Fit (10%).
pub const FIT_MIN_ZOOM: f32 = MIN_ZOOM;
/// Maximum zoom factor used by Zoom to Fit (400%).
pub const FIT_MAX_ZOOM: f32 = 4.0;
/// Free margin inside the viewport when computing Zoom to Fit, in logical points.
pub const FIT_MARGIN: f32 = 24.0;
/// Standard discrete zoom presets.
pub const ZOOM_LEVELS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// The track is inset this far at both ends; expanded scrollbars show arrow buttons there.
pub const SCROLLBAR_INSET: f32 = 17.0;
/// The interactive thickness of a virtual scrollbar, in logical points.
pub const SCROLLBAR_THICKNESS: f32 = 16.0;
/// One arrow-button / wheel-line scroll step, in logical points.
pub const SCROLLBAR_LINE_STEP: f32 = 48.0;
/// Shortest allowed scrollbar thumb, in logical points.
pub const SCROLLBAR_MIN_THUMB: f32 = 16.0;

/// Sanitizes a display DPI scale factor (`>= 0.01`, finite).
pub fn sanitize_dpi_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.max(0.01)
    } else {
        1.0
    }
}

/// Snaps a logical coordinate to the nearest whole device pixel (half to even).
#[inline]
fn snap_to_device_pixel(v: f32, dpi_scale: f32) -> f32 {
    let s = sanitize_dpi_scale(dpi_scale);
    (v * s).round_ties_even() / s
}

/// Viewport-relative pan/zoom/DPI camera for the Image Editor canvas.
///
/// `zoom == 1.0` (100%) maps 1 image pixel to 1 device pixel at any display scale:
/// `effective_zoom() == zoom / dpi_scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// User-facing zoom factor (`1.0` = 100%, 1:1 device pixels).
    pub zoom: f32,
    /// Scroll offset into the scaled content, in logical viewport points.
    pub scroll: (f32, f32),
    /// Visible viewport size, in logical points.
    pub viewport_pts: (f32, f32),
    /// Device pixels per logical point (`>= 0.01`).
    pub dpi_scale: f32,
    /// Source image dimensions, in image pixels.
    pub image_dims: (u32, u32),
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            scroll: (0.0, 0.0),
            viewport_pts: (0.0, 0.0),
            dpi_scale: 1.0,
            image_dims: (0, 0),
        }
    }
}

impl Camera {
    /// Creates a new camera centered at 100% zoom.
    pub fn new(image_dims: (u32, u32), viewport_pts: (f32, f32), dpi_scale: f32) -> Self {
        Self {
            zoom: 1.0,
            scroll: (0.0, 0.0),
            viewport_pts: (viewport_pts.0.max(0.0), viewport_pts.1.max(0.0)),
            dpi_scale: sanitize_dpi_scale(dpi_scale),
            image_dims,
        }
    }

    /// Logical viewport points per image pixel (`zoom / dpi_scale`).
    ///
    /// At `zoom = 1.0` and `dpi_scale = 2.0`, one image pixel spans `0.5` logical points, which
    /// renders as exactly `1.0` physical device pixel.
    #[inline]
    pub fn effective_zoom(&self) -> f32 {
        self.zoom / sanitize_dpi_scale(self.dpi_scale)
    }

    /// Device pixels per image pixel (`effective_zoom() * dpi_scale == zoom`).
    #[inline]
    pub fn effective_zoom_px(&self) -> f32 {
        self.effective_zoom() * sanitize_dpi_scale(self.dpi_scale)
    }

    /// Scaled content dimensions `(width_pts, height_pts)` in logical viewport points.
    #[inline]
    pub fn content_size_pts(&self) -> (f32, f32) {
        let z = self.effective_zoom();
        (self.image_dims.0 as f32 * z, self.image_dims.1 as f32 * z)
    }

    /// Maximum legal scroll offset along each axis in logical points.
    #[inline]
    pub fn max_scroll(&self) -> (f32, f32) {
        let (cw, ch) = self.content_size_pts();
        (
            (cw - self.viewport_pts.0).max(0.0),
            (ch - self.viewport_pts.1).max(0.0),
        )
    }

    /// Top-left origin of the image in logical viewport points.
    ///
    /// Centers along any axis where the content fits inside the viewport; otherwise returns
    /// `-clamped_scroll` snapped to whole device pixels.
    pub fn image_origin_pts(&self) -> (f32, f32) {
        let (cw, ch) = self.content_size_pts();
        let (vw, vh) = self.viewport_pts;
        let s = sanitize_dpi_scale(self.dpi_scale);
        let place = |content: f32, available: f32, scroll: f32| -> f32 {
            if content <= available {
                snap_to_device_pixel((available - content) * 0.5, s)
            } else {
                snap_to_device_pixel(-scroll.clamp(0.0, content - available), s)
            }
        };
        (place(cw, vw, self.scroll.0), place(ch, vh, self.scroll.1))
    }

    /// Top-left origin of the image in physical device pixels.
    #[inline]
    pub fn image_origin_px(&self) -> (f32, f32) {
        let (ox, oy) = self.image_origin_pts();
        let s = sanitize_dpi_scale(self.dpi_scale);
        (ox * s, oy * s)
    }

    /// Viewport-clamped image rectangle `(x, y, width, height)` in logical viewport points.
    ///
    /// Used for `editor-canvas` hitbox and fallback placement compatibility.
    pub fn visible_image_rect_pts(&self) -> (f32, f32, f32, f32) {
        let (ox, oy) = self.image_origin_pts();
        let (cw, ch) = self.content_size_pts();
        let (vw, vh) = self.viewport_pts;
        let x0 = ox.clamp(0.0, vw.max(0.0));
        let y0 = oy.clamp(0.0, vh.max(0.0));
        let x1 = (ox + cw).clamp(0.0, vw.max(0.0));
        let y1 = (oy + ch).clamp(0.0, vh.max(0.0));
        (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    /// Converts a logical viewport point into image pixel coordinates.
    #[inline]
    pub fn screen_to_image(&self, pt: (f32, f32)) -> ImagePoint {
        let (ox, oy) = self.image_origin_pts();
        let z = self.effective_zoom().max(f32::MIN_POSITIVE);
        ImagePoint::new((pt.0 - ox) / z, (pt.1 - oy) / z)
    }

    /// Converts an image pixel coordinate into logical viewport points.
    #[inline]
    pub fn image_to_screen(&self, pt: ImagePoint) -> (f32, f32) {
        let (ox, oy) = self.image_origin_pts();
        let z = self.effective_zoom();
        (ox + pt.x * z, oy + pt.y * z)
    }

    /// Clamps `self.scroll` to valid bounds (`0` when the axis fits inside the viewport).
    pub fn clamp_scroll(&mut self) {
        let (mx, my) = self.max_scroll();
        self.scroll.0 = if mx <= 0.0 {
            0.0
        } else {
            self.scroll.0.clamp(0.0, mx)
        };
        self.scroll.1 = if my <= 0.0 {
            0.0
        } else {
            self.scroll.1.clamp(0.0, my)
        };
    }

    /// Updates `dpi_scale`, scaling `scroll` so the same image region remains visible across
    /// monitors with different scale factors.
    pub fn sync_dpi_scale(&mut self, new_scale: f32) {
        let next = sanitize_dpi_scale(new_scale);
        let prev = sanitize_dpi_scale(self.dpi_scale);
        if (next - prev).abs() <= 0.0001 {
            return;
        }
        let ratio = prev / next;
        self.dpi_scale = next;
        self.scroll = (self.scroll.0 * ratio, self.scroll.1 * ratio);
        self.clamp_scroll();
    }

    /// Zooms to `new_zoom` (clamped to `MIN_ZOOM..=MAX_ZOOM`), keeping the image point under
    /// `anchor_viewport_pts` (default: viewport center) fixed on screen.
    pub fn set_zoom_at(&mut self, new_zoom: f32, anchor_viewport_pts: Option<(f32, f32)>) {
        let next = if new_zoom.is_finite() {
            new_zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            self.zoom
        };
        if (next - self.zoom).abs() < f32::EPSILON {
            return;
        }
        let anchor =
            anchor_viewport_pts.unwrap_or((self.viewport_pts.0 * 0.5, self.viewport_pts.1 * 0.5));
        let image_pt = self.screen_to_image(anchor);
        self.zoom = next;
        let z = self.effective_zoom();
        self.scroll = (image_pt.x * z - anchor.0, image_pt.y * z - anchor.1);
        self.clamp_scroll();
    }

    /// Steps to the next or previous preset in [`ZOOM_LEVELS`] (or x/div 1.25 outside presets).
    pub fn step_zoom(&mut self, zoom_in: bool, anchor_viewport_pts: Option<(f32, f32)>) {
        let next = if zoom_in {
            ZOOM_LEVELS
                .iter()
                .copied()
                .find(|z| *z > self.zoom + 0.001)
                .unwrap_or(self.zoom * 1.25)
        } else {
            ZOOM_LEVELS
                .iter()
                .rev()
                .copied()
                .find(|z| *z < self.zoom - 0.001)
                .unwrap_or(self.zoom / 1.25)
        };
        self.set_zoom_at(next, anchor_viewport_pts);
    }

    /// Zoom factor that fits the image inside `viewport_pts` less horizontal/vertical insets,
    /// capped by `max_zoom` and clamped to `FIT_MIN_ZOOM..=FIT_MAX_ZOOM`.
    pub fn fit_zoom_in_insets(&self, max_zoom: f32, inset_x: f32, inset_y: f32) -> f32 {
        let cw = (self.image_dims.0 as f32).max(1.0);
        let ch = (self.image_dims.1 as f32).max(1.0);
        let w = (self.viewport_pts.0 - inset_x.max(0.0)).max(1.0);
        let h = (self.viewport_pts.1 - inset_y.max(0.0)).max(1.0);
        ((w / cw).min(h / ch) * sanitize_dpi_scale(self.dpi_scale))
            .min(max_zoom)
            .clamp(FIT_MIN_ZOOM, FIT_MAX_ZOOM)
    }

    /// Applies [`Self::fit_zoom_in_insets`] and resets scroll offsets.
    pub fn zoom_to_fit_with_insets(&mut self, max_zoom: f32, inset_x: f32, inset_y: f32) {
        self.zoom = self.fit_zoom_in_insets(max_zoom, inset_x, inset_y);
        self.scroll = (0.0, 0.0);
        self.clamp_scroll();
    }

    /// Zoom factor that fits the image inside `viewport_pts` (less [`FIT_MARGIN`]), capped by
    /// `max_zoom` and clamped to `FIT_MIN_ZOOM..=FIT_MAX_ZOOM`.
    pub fn fit_zoom(&self, max_zoom: f32) -> f32 {
        self.fit_zoom_in_insets(max_zoom, FIT_MARGIN, FIT_MARGIN)
    }

    /// Applies [`Self::fit_zoom`] and resets scroll offsets.
    pub fn zoom_to_fit(&mut self, max_zoom: f32) {
        self.zoom_to_fit_with_insets(max_zoom, FIT_MARGIN, FIT_MARGIN);
    }

    /// Pans the image on screen by `(dx_pts, dy_pts)` (positive moves the image right/down).
    pub fn pan_by(&mut self, dx_pts: f32, dy_pts: f32) {
        self.scroll.0 -= dx_pts;
        self.scroll.1 -= dy_pts;
        self.clamp_scroll();
    }

    /// Advances scroll offset by `(dx_pts, dy_pts)` (positive scrolls right/down).
    pub fn scroll_by(&mut self, dx_pts: f32, dy_pts: f32) {
        self.scroll.0 += dx_pts;
        self.scroll.1 += dy_pts;
        self.clamp_scroll();
    }

    /// Computes active virtual scrollbars for overflowing axes: `[vertical, horizontal]`.
    pub fn scroll_bars(&self) -> [Option<ScrollBar>; 2] {
        ScrollBar::both(self.viewport_pts, self.content_size_pts(), self.scroll)
    }
}

/// Axis of a virtual viewport scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    Horizontal,
    Vertical,
}

/// Interactive region of a virtual scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPart {
    LineBack,
    PageBack,
    Thumb,
    PageForward,
    LineForward,
}

/// Precomputed layout rectangle and thumb placement for rendering a virtual scrollbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBarMetrics {
    pub axis: ScrollAxis,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub thumb_pos: f32,
    pub thumb_len: f32,
    pub track_start: f32,
    pub track_len: f32,
}

/// One virtual overlay scrollbar in logical viewport points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBar {
    pub axis: ScrollAxis,
    viewport_pts: (f32, f32),
    content: f32,
    viewport: f32,
    /// Thumb start offset from the track start (`SCROLLBAR_INSET`).
    pub thumb_pos: f32,
    /// Thumb length along the axis.
    pub thumb_len: f32,
}

impl ScrollBar {
    /// Creates a scrollbar for `axis` when `content_pts` overflows `viewport_pts` on that axis.
    pub fn new(
        axis: ScrollAxis,
        viewport_pts: (f32, f32),
        content_pts: (f32, f32),
        scroll: (f32, f32),
    ) -> Option<Self> {
        let (content, viewport, offset) = match axis {
            ScrollAxis::Horizontal => (content_pts.0, viewport_pts.0, scroll.0),
            ScrollAxis::Vertical => (content_pts.1, viewport_pts.1, scroll.1),
        };
        if content <= viewport || viewport <= 0.0 {
            return None;
        }
        let track = (viewport - 2.0 * SCROLLBAR_INSET).max(0.0);
        let thumb_len = (track * viewport / content)
            .max(SCROLLBAR_MIN_THUMB)
            .min(track);
        let max_scroll = (content - viewport).max(f32::MIN_POSITIVE);
        let thumb_pos = (track - thumb_len) * (offset / max_scroll).clamp(0.0, 1.0);
        Some(Self {
            axis,
            viewport_pts,
            content,
            viewport,
            thumb_pos,
            thumb_len,
        })
    }

    /// Computes both bars: `[vertical, horizontal]`.
    pub fn both(
        viewport_pts: (f32, f32),
        content_pts: (f32, f32),
        scroll: (f32, f32),
    ) -> [Option<Self>; 2] {
        [
            Self::new(ScrollAxis::Vertical, viewport_pts, content_pts, scroll),
            Self::new(ScrollAxis::Horizontal, viewport_pts, content_pts, scroll),
        ]
    }

    /// Hit-tests `[vertical, horizontal]` bars at a viewport point.
    pub fn hit_test_both(
        bars: &[Option<Self>; 2],
        pt: (f32, f32),
    ) -> Option<(ScrollAxis, ScrollPart)> {
        for bar in bars.iter().flatten() {
            if bar.hit_test(pt) {
                return Some((bar.axis, bar.part_at(pt)));
            }
        }
        None
    }

    #[inline]
    fn track_len(&self) -> f32 {
        (self.viewport - 2.0 * SCROLLBAR_INSET).max(0.0)
    }

    #[inline]
    fn along(&self, pt: (f32, f32)) -> f32 {
        match self.axis {
            ScrollAxis::Horizontal => pt.0,
            ScrollAxis::Vertical => pt.1,
        }
    }

    /// Bounding rectangle `(x, y, width, height)` in logical viewport points.
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let (vw, vh) = self.viewport_pts;
        match self.axis {
            ScrollAxis::Vertical => (vw - SCROLLBAR_THICKNESS, 0.0, SCROLLBAR_THICKNESS, vh),
            ScrollAxis::Horizontal => (0.0, vh - SCROLLBAR_THICKNESS, vw, SCROLLBAR_THICKNESS),
        }
    }

    /// Geometry metrics ready to pass into the thin overlay painter.
    pub fn metrics(&self) -> ScrollBarMetrics {
        let (x, y, width, height) = self.bounds();
        ScrollBarMetrics {
            axis: self.axis,
            x,
            y,
            width,
            height,
            thumb_pos: self.thumb_pos,
            thumb_len: self.thumb_len,
            track_start: SCROLLBAR_INSET,
            track_len: self.track_len(),
        }
    }

    /// Returns `true` if `pt` (viewport logical points) lies inside this scrollbar's hitbox.
    pub fn hit_test(&self, pt: (f32, f32)) -> bool {
        let (x, y, w, h) = self.bounds();
        pt.0 >= x && pt.0 < x + w && pt.1 >= y && pt.1 < y + h
    }

    /// Classifies which region of the scrollbar lies at `pt`.
    pub fn part_at(&self, pt: (f32, f32)) -> ScrollPart {
        let a = self.along(pt);
        if a < SCROLLBAR_INSET {
            ScrollPart::LineBack
        } else if a >= self.viewport - SCROLLBAR_INSET {
            ScrollPart::LineForward
        } else if a < SCROLLBAR_INSET + self.thumb_pos {
            ScrollPart::PageBack
        } else if a < SCROLLBAR_INSET + self.thumb_pos + self.thumb_len {
            ScrollPart::Thumb
        } else {
            ScrollPart::PageForward
        }
    }

    /// New scroll offset after dragging the thumb from `from` to `to` starting at `start_scroll`.
    pub fn drag(&self, start_scroll: f32, from: (f32, f32), to: (f32, f32)) -> f32 {
        let free = self.track_len() - self.thumb_len;
        if free <= 0.0 {
            return start_scroll;
        }
        let max_scroll = (self.content - self.viewport).max(0.0);
        let moved = self.along(to) - self.along(from);
        (start_scroll + moved * max_scroll / free).clamp(0.0, max_scroll)
    }

    /// New scroll offset after stepping `part` once from `scroll`.
    pub fn step(&self, part: ScrollPart, scroll: f32) -> f32 {
        let delta = match part {
            ScrollPart::LineBack => -SCROLLBAR_LINE_STEP,
            ScrollPart::LineForward => SCROLLBAR_LINE_STEP,
            ScrollPart::PageBack => -self.viewport,
            ScrollPart::PageForward => self.viewport,
            ScrollPart::Thumb => 0.0,
        };
        (scroll + delta).clamp(0.0, (self.content - self.viewport).max(0.0))
    }

    /// Whether a held track/arrow repeat timer should keep stepping while pointer is at `pt`.
    pub fn repeats(&self, part: ScrollPart, pt: (f32, f32)) -> bool {
        part != ScrollPart::Thumb && self.hit_test(pt) && self.part_at(pt) == part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidpi_effective_zoom_maps_100_percent_to_one_device_pixel() {
        let cam1 = Camera::new((1920, 1080), (960.0, 540.0), 1.0);
        assert!((cam1.effective_zoom() - 1.0).abs() < 1e-6);
        assert!((cam1.effective_zoom_px() - 1.0).abs() < 1e-6);
        assert_eq!(cam1.content_size_pts(), (1920.0, 1080.0));

        let cam2 = Camera::new((1920, 1080), (960.0, 540.0), 2.0);
        assert!((cam2.effective_zoom() - 0.5).abs() < 1e-6);
        assert!((cam2.effective_zoom_px() - 1.0).abs() < 1e-6);
        assert_eq!(cam2.content_size_pts(), (960.0, 540.0));
        assert_eq!(cam2.image_origin_pts(), (0.0, 0.0));

        // 1.5x HiDPI scale
        let cam15 = Camera::new((1500, 900), (1000.0, 600.0), 1.5);
        assert!((cam15.effective_zoom() - (1.0 / 1.5)).abs() < 1e-6);
        assert!((cam15.effective_zoom_px() - 1.0).abs() < 1e-5);
        assert!((cam15.content_size_pts().0 - 1000.0).abs() < 1e-3);
    }

    #[test]
    fn invalid_dpi_scale_is_sanitized() {
        assert_eq!(sanitize_dpi_scale(0.0), 0.01);
        assert_eq!(sanitize_dpi_scale(-2.0), 0.01);
        assert_eq!(sanitize_dpi_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_dpi_scale(f32::INFINITY), 1.0);
    }

    #[test]
    fn cursor_anchored_zoom_keeps_image_point_under_cursor_fixed() {
        let mut cam = Camera::new((2000, 1500), (800.0, 600.0), 1.0);
        cam.scroll = (400.0, 300.0);
        let anchor = (320.0, 210.0);
        let before = cam.screen_to_image(anchor);

        cam.set_zoom_at(2.5, Some(anchor));
        let after = cam.screen_to_image(anchor);

        assert!(
            (before.x - after.x).abs() < 1.0,
            "x drifted: {before:?} -> {after:?}"
        );
        assert!(
            (before.y - after.y).abs() < 1.0,
            "y drifted: {before:?} -> {after:?}"
        );

        // Round-trip screen -> image -> screen.
        let round = cam.image_to_screen(after);
        assert!((round.0 - anchor.0).abs() < 1.0);
        assert!((round.1 - anchor.1).abs() < 1.0);

        // Clamps to 0.1..=32.0.
        cam.set_zoom_at(100.0, Some(anchor));
        assert_eq!(cam.zoom, MAX_ZOOM);
        cam.set_zoom_at(0.01, Some(anchor));
        assert_eq!(cam.zoom, MIN_ZOOM);
    }

    #[test]
    fn centering_pan_clamping_and_visible_rect() {
        // Smaller than viewport -> centered, scroll stays 0 even after pan.
        let mut cam = Camera::new((400, 200), (800.0, 600.0), 1.0);
        assert_eq!(cam.image_origin_pts(), (200.0, 200.0));
        assert_eq!(cam.visible_image_rect_pts(), (200.0, 200.0, 400.0, 200.0));
        cam.pan_by(120.0, -50.0);
        assert_eq!(cam.scroll, (0.0, 0.0));

        // Larger than viewport -> negative snapped origin, clamped scroll.
        let mut big = Camera::new((1600, 1200), (800.0, 600.0), 1.0);
        big.pan_by(-200.0, -150.0);
        assert_eq!(big.scroll, (200.0, 150.0));
        assert_eq!(big.image_origin_pts(), (-200.0, -150.0));
        assert_eq!(big.visible_image_rect_pts(), (0.0, 0.0, 800.0, 600.0));

        big.pan_by(-10_000.0, -10_000.0);
        assert_eq!(big.scroll, (800.0, 600.0));
        big.pan_by(10_000.0, 10_000.0);
        assert_eq!(big.scroll, (0.0, 0.0));
    }

    #[test]
    fn fit_zoom_respects_margin_dpi_and_caps() {
        // Image 1000x500 in 524x524 viewport (500 usable after 24pt margin) at 1x -> 0.5.
        let cam = Camera::new((1000, 500), (524.0, 524.0), 1.0);
        assert!((cam.fit_zoom(FIT_MAX_ZOOM) - 0.5).abs() < 1e-4);

        // Same at 2x DPI -> 1.0 (1:1 device pixels).
        let cam2 = Camera::new((1000, 500), (524.0, 524.0), 2.0);
        assert!((cam2.fit_zoom(FIT_MAX_ZOOM) - 1.0).abs() < 1e-4);

        // Open-time cap at 1.0 prevents magnifying small images.
        let small = Camera::new((100, 100), (800.0, 600.0), 1.0);
        assert_eq!(small.fit_zoom(1.0), 1.0);
        assert_eq!(small.fit_zoom(FIT_MAX_ZOOM), FIT_MAX_ZOOM);
    }

    #[test]
    fn fit_zoom_in_insets_clears_toolbars_and_fits_5k_below_quarter() {
        // 4K image in 1120x740 viewport with floating toolbar vertical inset 184pt.
        let mut cam_4k = Camera::new((3840, 2160), (1120.0, 740.0), 1.0);
        cam_4k.zoom_to_fit_with_insets(1.0, FIT_MARGIN, 184.0);
        let expected_4k = (740.0 - 184.0) / 2160.0;
        assert!(
            (cam_4k.zoom - expected_4k).abs() < 1e-4,
            "got {}",
            cam_4k.zoom
        );
        assert_eq!(cam_4k.scroll, (0.0, 0.0));

        // 5K image fits below 0.25 now that FIT_MIN_ZOOM == MIN_ZOOM (0.1).
        let cam_5k = Camera::new((5120, 2880), (1120.0, 740.0), 1.0);
        let z_5k = cam_5k.fit_zoom_in_insets(1.0, FIT_MARGIN, 184.0);
        let expected_5k = (740.0 - 184.0) / 2880.0;
        assert!(z_5k < 0.25, "expected 5K fit zoom < 0.25, got {z_5k}");
        assert!((z_5k - expected_5k).abs() < 1e-4);

        // Extreme capture clamps at FIT_MIN_ZOOM (0.1).
        let huge = Camera::new((10_000, 10_000), (500.0, 500.0), 1.0);
        assert_eq!(
            huge.fit_zoom_in_insets(1.0, FIT_MARGIN, 184.0),
            FIT_MIN_ZOOM
        );
        assert_eq!(FIT_MIN_ZOOM, MIN_ZOOM);
    }

    #[test]
    fn scrollbars_appear_only_when_overflowing_and_support_hit_drag_step() {
        let [v, h] = ScrollBar::both((400.0, 300.0), (800.0, 200.0), (0.0, 0.0));
        assert!(v.is_none());
        let h = h.unwrap();
        assert_eq!(h.axis, ScrollAxis::Horizontal);
        // Track = 400 - 34 = 366, thumb = 366 * 400 / 800 = 183.
        assert!((h.thumb_len - 183.0).abs() < 0.01);
        assert_eq!(h.thumb_pos, 0.0);

        let v = ScrollBar::new(
            ScrollAxis::Vertical,
            (400.0, 300.0),
            (400.0, 600.0),
            (0.0, 150.0),
        )
        .unwrap();
        let x = 400.0 - 5.0;
        assert!(v.hit_test((x, 100.0)));
        assert!(!v.hit_test((400.0 - 17.0, 100.0)));
        assert_eq!(v.part_at((x, 5.0)), ScrollPart::LineBack);
        assert_eq!(v.part_at((x, 40.0)), ScrollPart::PageBack);
        assert_eq!(v.part_at((x, 17.0 + 66.5 + 10.0)), ScrollPart::Thumb);
        assert_eq!(v.part_at((x, 17.0 + 66.5 + 140.0)), ScrollPart::PageForward);
        assert_eq!(v.part_at((x, 295.0)), ScrollPart::LineForward);

        // Dragging halfway along free track (133pt) scrolls halfway across 300pt overflow.
        let v0 = ScrollBar::new(
            ScrollAxis::Vertical,
            (400.0, 300.0),
            (400.0, 600.0),
            (0.0, 0.0),
        )
        .unwrap();
        assert!((v0.drag(0.0, (x, 40.0), (x, 40.0 + 66.5)) - 150.0).abs() < 0.01);
        assert_eq!(v0.drag(0.0, (x, 40.0), (x, 1000.0)), 300.0);
        assert_eq!(v0.drag(100.0, (x, 40.0), (x, -1000.0)), 0.0);

        // Step clamping.
        let h2 = ScrollBar::new(
            ScrollAxis::Horizontal,
            (400.0, 300.0),
            (1000.0, 200.0),
            (100.0, 0.0),
        )
        .unwrap();
        assert_eq!(h2.step(ScrollPart::PageForward, 100.0), 500.0);
        assert_eq!(h2.step(ScrollPart::PageForward, 500.0), 600.0);
        assert_eq!(h2.step(ScrollPart::PageBack, 100.0), 0.0);
        assert_eq!(h2.step(ScrollPart::LineForward, 100.0), 148.0);
        assert_eq!(h2.step(ScrollPart::LineBack, 10.0), 0.0);

        // Held track repeat stops once thumb covers pointer.
        let vr = ScrollBar::new(
            ScrollAxis::Vertical,
            (400.0, 300.0),
            (400.0, 1200.0),
            (0.0, 0.0),
        )
        .unwrap();
        assert!(vr.repeats(ScrollPart::PageForward, (395.0, 250.0)));
        let vr2 = ScrollBar::new(
            ScrollAxis::Vertical,
            (400.0, 300.0),
            (400.0, 1200.0),
            (0.0, 900.0),
        )
        .unwrap();
        assert!(!vr2.repeats(ScrollPart::PageForward, (395.0, 250.0)));
    }
}
