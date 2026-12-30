//! Thin `overlay_ver` vector canvas for live Freehand/vector preview and UI chrome (SCIP001).
//!
//! Deliberately decoupled from `camera.rs` so Track A and Track B compile independently.
//! All `Painter` path ops execute synchronously inside the current paint frame with zero
//! `ImageSrc::rgba` allocation and zero async bitmap loader churn, fixing the SCIP001 §3
//! Freehand invisible-until-mouseup bug.

use crate::annotation_layers::paint_tool_region;
use nsh_core::canvas::{CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin};
use nsh_core::element::Painter;
use nsh_core::geometry::{Bounds, Points, Radians, bounds, point, px, size};
use sharex_annotate::{
    Annotation, ArrowStyle, BorderStyle, Editor, EditorTool, Handle, Kind, Point as ImagePoint,
    Rect, Rgba8,
};
use sharex_nsh_ui::Rgba8Ext;
use std::time::{Duration, Instant};

/// Maximum points emitted during live Freehand vector preview to keep path builds O(budget).
pub const MAX_LIVE_PREVIEW_POINTS: usize = 512;

/// Minimum spacing (in image pixels) between consecutive appended Freehand samples.
pub const MIN_FREEHAND_POINT_SPACING: f32 = 1.0;

/// Default frame ceiling (~60 Hz, matching `omasnap`'s `pointerRepaintTimer_`).
pub const POINTER_COALESCE_INTERVAL: Duration = Duration::from_millis(16);

/// Lightweight viewport transform passed to overlay painters (decoupled from `camera.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayView {
    /// Where image pixel `(0, 0)` lands in overlay painter points.
    pub origin: (f32, f32),
    /// Painter points per image pixel.
    pub zoom: f32,
    /// Overlay viewport dimensions in painter points `(width, height)`.
    pub viewport: (f32, f32),
}

impl OverlayView {
    #[inline]
    pub fn to_screen(&self, p: ImagePoint) -> (f32, f32) {
        let z = self.zoom.max(0.001);
        (self.origin.0 + p.x * z, self.origin.1 + p.y * z)
    }

    #[inline]
    pub fn rect_to_bounds(&self, r: Rect) -> Bounds<Points> {
        let z = self.zoom.max(0.001);
        bounds(
            point(
                px(self.origin.0 + r.left * z),
                px(self.origin.1 + r.top * z),
            ),
            size(px(r.width().max(0.0) * z), px(r.height().max(0.0) * z)),
        )
    }
}

/// Geometry of one virtual scrollbar rendered on the overlay canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayScrollbar {
    pub vertical: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub thumb_pos: f32,
    pub thumb_len: f32,
    pub expanded: bool,
}

/// Borrowed state painted on a single `overlay_ver` canvas pass.
pub struct OverlayPaintState<'a> {
    pub view: OverlayView,
    pub live_annotation: Option<(&'a Annotation, &'a Editor)>,
    pub active_effect_outline: Option<(&'a Annotation, &'a Editor)>,
    pub hover_rect: Option<Rect>,
    pub handles: &'a [(Handle, ImagePoint)],
    pub crop_rect: Option<Rect>,
    pub tool_region: Option<(EditorTool, Rect)>,
    pub resize_rect: Option<Rect>,
    pub scrollbars: &'a [OverlayScrollbar],
}

/// Action returned by [`PointerRepaintCoalescer::request_repaint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoalesceAction {
    /// Paint immediately without arming a timer.
    PaintNow,
    /// Schedule a single-shot timer for the given duration, then call `on_timer_fired`.
    ScheduleTimer(Duration),
    /// A single-shot frame timer is already armed; this sample is coalesced into it.
    AlreadyScheduled,
}

/// Frame-coalescing state machine for high-polling-rate mice (500-1000 Hz -> <= ~60 Hz repaints).
#[derive(Clone, Debug)]
pub struct PointerRepaintCoalescer {
    interval: Duration,
    last_paint: Option<Instant>,
    pending: bool,
    timer_armed: bool,
}

impl Default for PointerRepaintCoalescer {
    fn default() -> Self {
        Self::new(POINTER_COALESCE_INTERVAL)
    }
}

impl PointerRepaintCoalescer {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_paint: None,
            pending: false,
            timer_armed: false,
        }
    }

    pub fn request_repaint(&mut self, now: Instant) -> CoalesceAction {
        match self.last_paint {
            None => {
                self.last_paint = Some(now);
                self.pending = false;
                self.timer_armed = false;
                CoalesceAction::PaintNow
            }
            Some(last) => {
                let elapsed = now.saturating_duration_since(last);
                if elapsed >= self.interval {
                    self.last_paint = Some(now);
                    self.pending = false;
                    self.timer_armed = false;
                    CoalesceAction::PaintNow
                } else if self.timer_armed {
                    self.pending = true;
                    CoalesceAction::AlreadyScheduled
                } else {
                    self.pending = true;
                    self.timer_armed = true;
                    CoalesceAction::ScheduleTimer(self.interval.saturating_sub(elapsed))
                }
            }
        }
    }

    /// Invoked when the scheduled single-shot timer fires; returns `true` if a paint should run.
    pub fn on_timer_fired(&mut self, now: Instant) -> bool {
        self.timer_armed = false;
        if self.pending {
            self.pending = false;
            self.last_paint = Some(now);
            true
        } else {
            false
        }
    }

    /// Immediately flushes any pending move repaint (e.g., on `on_mouse_up`).
    pub fn flush_now(&mut self, now: Instant) -> bool {
        self.timer_armed = false;
        if std::mem::take(&mut self.pending) {
            self.last_paint = Some(now);
            true
        } else {
            false
        }
    }

    pub fn is_pending(&self) -> bool {
        self.pending
    }

    pub fn is_timer_armed(&self) -> bool {
        self.timer_armed
    }

    pub fn reset(&mut self) {
        self.last_paint = None;
        self.pending = false;
        self.timer_armed = false;
    }
}

/// Returns `true` when `a` should be painted synchronously as live vectors on `viewport_overlay`
/// (with `AnnotationLayers`'s `active` CPU raster suppressed to avoid churn and double-drawing).
///
/// While `is_drawing == true`, vector tools (`Freehand`, `Rectangle`, `Ellipse`, `Line`, `Arrow`,
/// `Step`, and `Highlight`) always preview synchronously even when a drop shadow is configured —
/// `sharex-render` bakes the exact shadow on mouse-up, keeping drag latency sub-frame.
pub fn can_live_vector_preview(a: &Annotation, is_drawing: bool) -> bool {
    if is_drawing {
        return matches!(
            a.kind,
            Kind::Freehand { .. }
                | Kind::Rectangle { .. }
                | Kind::Ellipse { .. }
                | Kind::Line { .. }
                | Kind::Arrow { .. }
                | Kind::Highlight
                | Kind::Step { .. }
        );
    }
    let has_shadow = a
        .shadow
        .is_some_and(|s| s.opacity > 0.0 && s.color.a > 0 && s.blur_radius > 0.0);
    matches!(a.kind, Kind::Freehand { .. }) && !has_shadow
}

/// Mode-aware live overlay predicate accounting for GPU availability (SCIP001).
///
/// - When `gpu_available && a.rotation == 0.0`, `Kind::Highlight` renders live in WGSL with true
///   multiply blend, so the overlay skips it to prevent double-drawing.
/// - When `!gpu_available` (software fallback), ALL interacting shapes preview in the overlay
///   (drawing AND moving/resizing, including dashed outlines for effects/text/bitmaps) so the
///   software fallback never triggers NSH `ImageSrc::rgba` async-loader starvation.
pub fn should_live_vector_preview(a: &Annotation, is_drawing: bool, gpu_available: bool) -> bool {
    if gpu_available && matches!(a.kind, Kind::Highlight) && a.rotation == 0.0 {
        return false;
    }
    if !gpu_available {
        return true;
    }
    can_live_vector_preview(a, is_drawing)
}

/// Minimum-spacing predicate to avoid flooding Freehand point lists with sub-pixel duplicates.
#[inline]
pub fn min_point_spacing(last: ImagePoint, next: ImagePoint, min_spacing: f32) -> bool {
    last.distance(next) >= min_spacing.max(0.0)
}

/// Deterministically bounds a Freehand stroke to at most `max_points` (O(max_points) stride),
/// always preserving the first and last points.
pub fn resample_freehand_points(points: &[ImagePoint], max_points: usize) -> Vec<ImagePoint> {
    let budget = max_points.max(2);
    if points.len() <= budget {
        return points.to_vec();
    }
    let last_idx = points.len() - 1;
    let mut out = Vec::with_capacity(budget);
    for i in 0..budget {
        let src_idx = ((i as u64) * (last_idx as u64) / (budget as u64 - 1)) as usize;
        out.push(points[src_idx]);
    }
    out
}

fn cap_for(border: BorderStyle) -> LineCap {
    if border.round_cap() {
        LineCap::Round
    } else {
        LineCap::Butt
    }
}

fn deflated(r: Rect, stroke: f32) -> Rect {
    let h = stroke * 0.5;
    let mut d = r.inflate(-h, -h);
    if d.width() < 0.0 {
        let c = r.center().x;
        d.left = c;
        d.right = c;
    }
    if d.height() < 0.0 {
        let c = r.center().y;
        d.top = c;
        d.bottom = c;
    }
    d
}

fn apply_dash(painter: Painter, border: BorderStyle, stroke_width: f32) -> Painter {
    let pattern = border.dash_pattern();
    if pattern.is_empty() {
        painter
    } else {
        let d: Vec<Points> = pattern.iter().map(|m| px(m * stroke_width)).collect();
        painter.line_dash(&d)
    }
}

struct CapPoints {
    left: ImagePoint,
    right: ImagePoint,
    back_control: ImagePoint,
}

fn cap_points(tip: ImagePoint, tangent: ImagePoint, half_width: f32) -> Option<CapPoints> {
    let len = tangent.length();
    if len <= 0.0 {
        return None;
    }
    let u = tangent * (1.0 / len);
    let perp = ImagePoint::new(-u.y, u.x);
    let head_length = half_width * 3.0;
    let base = tip - u * head_length;
    Some(CapPoints {
        left: base + perp * half_width,
        right: base - perp * half_width,
        back_control: tip - u * (half_width * 2.0),
    })
}

fn straight_head(
    tip: ImagePoint,
    tangent: ImagePoint,
    half_width: f32,
) -> Option<(ImagePoint, ImagePoint)> {
    let len = tangent.length();
    if len <= 0.0 {
        return None;
    }
    let u = tangent * (1.0 / len);
    let perp = ImagePoint::new(-u.y, u.x);
    let base = tip - u * (half_width * 3.0);
    Some((base + perp * half_width, base - perp * half_width))
}

fn paint_cap_figure(
    mut p: Painter,
    tip: ImagePoint,
    cap: &CapPoints,
    view: OverlayView,
) -> Painter {
    let (tx, ty) = view.to_screen(tip);
    let (lx, ly) = view.to_screen(cap.left);
    let (bx, by) = view.to_screen(cap.back_control);
    let (rx, ry) = view.to_screen(cap.right);
    p = p
        .begin_path()
        .move_to(tx, ty)
        .line_to(lx, ly)
        .quadratic_curve_to(point(px(bx), px(by)), point(px(rx), px(ry)))
        .close_path()
        .fill();
    p
}

fn tangent_at_end(a: &Annotation) -> ImagePoint {
    let t = if a.has_curve() {
        a.end - a.quadratic_control()
    } else {
        a.end - a.start
    };
    if t.x.abs() < 0.001 && t.y.abs() < 0.001 {
        a.end - a.start
    } else {
        t
    }
}

fn tangent_at_start(a: &Annotation) -> ImagePoint {
    let t = if a.has_curve() {
        a.quadratic_control() - a.start
    } else {
        a.end - a.start
    };
    if t.x.abs() < 0.001 && t.y.abs() < 0.001 {
        a.end - a.start
    } else {
        t
    }
}

fn freehand_head_points(points: &[ImagePoint], width: f32) -> Option<(ImagePoint, CapPoints)> {
    if points.len() < 2 {
        return None;
    }
    let half = width * 2.0;
    let tip = *points.last()?;
    let head_length = half * 3.0;
    let mut from = points[0];
    let mut travelled = 0.0;
    for i in (0..points.len() - 1).rev() {
        travelled += points[i + 1].distance(points[i]);
        if travelled >= head_length {
            from = points[i];
            break;
        }
    }
    let cap = cap_points(tip, tip - from, half)?;
    Some((tip, cap))
}

/// Synchronously paints a live preview of one vector annotation using `Painter` path ops only
/// (zero `ImageSrc::rgba` allocation, zero async bitmap fetch).
pub fn paint_live_annotation(
    mut p: Painter,
    a: &Annotation,
    editor: &Editor,
    view: OverlayView,
) -> Painter {
    let z = view.zoom.max(0.001);
    let stroke = a.stroke_color.to_hsla();
    let fill = a.fill_color.to_hsla();
    let img_w = a.stroke_width;
    let disp_w = (img_w * z).max(0.5);

    p = p.save();
    if a.rotation != 0.0 {
        let (cx, cy) = view.to_screen(editor.bounds_of(a).center());
        p = p
            .translate(cx, cy)
            .rotate(a.rotation.to_radians())
            .translate(-cx, -cy);
    }
    p = p
        .stroke_color(stroke)
        .fill_color(stroke)
        .line_width(disp_w)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);

    match &a.kind {
        Kind::Freehand {
            points,
            border_style,
            arrow_head,
        } => {
            let owned;
            let pts: &[ImagePoint] = if points.len() > MAX_LIVE_PREVIEW_POINTS {
                owned = resample_freehand_points(points, MAX_LIVE_PREVIEW_POINTS);
                &owned
            } else {
                points
            };
            if pts.len() >= 2 && a.stroke_color.a > 0 && img_w > 0.0 {
                p = apply_dash(
                    p.line_cap(cap_for(*border_style))
                        .line_join(LineJoin::Round),
                    *border_style,
                    disp_w,
                );
                let (x0, y0) = view.to_screen(pts[0]);
                p = p.begin_path().move_to(x0, y0);
                if pts.len() == 2 {
                    let (x1, y1) = view.to_screen(pts[1]);
                    p = p.line_to(x1, y1);
                } else {
                    // Exact quadratic midpoint smoothing matching `sharex-render/src/shapes.rs:159-175`.
                    let (mx, my) = view.to_screen(pts[0].midpoint(pts[1]));
                    p = p.line_to(mx, my);
                    for i in 1..pts.len() - 1 {
                        let (cx, cy) = view.to_screen(pts[i]);
                        let (nmx, nmy) = view.to_screen(pts[i].midpoint(pts[i + 1]));
                        p = p.quadratic_curve_to(point(px(cx), px(cy)), point(px(nmx), px(nmy)));
                    }
                    let (lx, ly) = view.to_screen(pts[pts.len() - 1]);
                    p = p.line_to(lx, ly);
                }
                p = p.stroke();
            }
            if *arrow_head
                && a.stroke_color.a > 0
                && img_w > 0.0
                && let Some((tip, cap)) = freehand_head_points(pts, img_w)
            {
                p = paint_cap_figure(p, tip, &cap, view);
            }
        }
        Kind::Rectangle {
            corner_radius,
            border_style,
        } => {
            let r = deflated(a.rect(), img_w);
            let b = view.rect_to_bounds(r);
            let cr = (*corner_radius).max(0.0) * z;
            p = apply_dash(
                p.line_cap(cap_for(*border_style))
                    .line_join(LineJoin::Miter),
                *border_style,
                disp_w,
            )
            .begin_path();
            p = if cr > 0.0 {
                p.round_rect(b, px(cr))
            } else {
                p.rect(b)
            };
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill().fill_color(stroke);
            }
            if a.stroke_color.a > 0 && img_w > 0.0 {
                p = p.stroke();
            }
        }
        Kind::Ellipse { border_style } => {
            let r = deflated(a.rect(), img_w);
            let (cx, cy) = view.to_screen(r.center());
            let rx = (r.width() * 0.5 * z).max(0.1);
            let ry = (r.height() * 0.5 * z).max(0.1);
            p = apply_dash(
                p.line_cap(cap_for(*border_style))
                    .line_join(LineJoin::Miter),
                *border_style,
                disp_w,
            )
            .begin_path()
            .ellipse(
                point(px(cx), px(cy)),
                size(px(rx), px(ry)),
                Radians(0.0),
                Radians(0.0),
                Radians(std::f32::consts::TAU),
                false,
            );
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill().fill_color(stroke);
            }
            if a.stroke_color.a > 0 && img_w > 0.0 {
                p = p.stroke();
            }
        }
        Kind::Line { border_style, .. } => {
            let (sx, sy) = view.to_screen(a.start);
            let (ex, ey) = view.to_screen(a.end);
            p = apply_dash(
                p.line_cap(cap_for(*border_style))
                    .line_join(LineJoin::Round),
                *border_style,
                disp_w,
            )
            .begin_path()
            .move_to(sx, sy);
            p = if a.has_curve() {
                let (cx, cy) = view.to_screen(a.quadratic_control());
                p.quadratic_curve_to(point(px(cx), px(cy)), point(px(ex), px(ey)))
            } else {
                p.line_to(ex, ey)
            };
            if a.stroke_color.a > 0 && img_w > 0.0 {
                p = p.stroke();
            }
        }
        Kind::Arrow {
            style,
            rounded_corners,
            ..
        } => {
            let (cap, join) = if *rounded_corners {
                (LineCap::Round, LineJoin::Round)
            } else {
                (LineCap::Butt, LineJoin::Miter)
            };
            p = p.line_cap(cap).line_join(join);
            if a.start.distance(a.end) <= 0.0 {
                let (sx, sy) = view.to_screen(a.start);
                p = p
                    .begin_path()
                    .arc(sx, sy, (2.0 * z).max(1.0), 0.0, std::f32::consts::TAU)
                    .fill();
            } else {
                let head = img_w * style.head_width_multiplier();
                let draw_shaft = |mut q: Painter| {
                    let (sx, sy) = view.to_screen(a.start);
                    let (ex, ey) = view.to_screen(a.end);
                    q = q.begin_path().move_to(sx, sy);
                    q = if a.has_curve() {
                        let (cx, cy) = view.to_screen(a.quadratic_control());
                        q.quadratic_curve_to(point(px(cx), px(cy)), point(px(ex), px(ey)))
                    } else {
                        q.line_to(ex, ey)
                    };
                    q.stroke()
                };
                match style {
                    ArrowStyle::Classic | ArrowStyle::Double => {
                        p = draw_shaft(p);
                        if *style == ArrowStyle::Double
                            && let Some(cp) =
                                cap_points(a.start, ImagePoint::ZERO - tangent_at_start(a), head)
                        {
                            p = paint_cap_figure(p, a.start, &cp, view);
                        }
                        if let Some(cp) = cap_points(a.end, tangent_at_end(a), head) {
                            p = paint_cap_figure(p, a.end, &cp, view);
                        }
                    }
                    ArrowStyle::Basic => {
                        p = draw_shaft(p);
                        if let Some((l, r)) = straight_head(a.end, tangent_at_end(a), head) {
                            let (ex, ey) = view.to_screen(a.end);
                            let (lx, ly) = view.to_screen(l);
                            let (rx, ry) = view.to_screen(r);
                            p = p
                                .begin_path()
                                .move_to(ex, ey)
                                .line_to(lx, ly)
                                .line_to(rx, ry)
                                .close_path()
                                .fill();
                        }
                    }
                    ArrowStyle::Line => {
                        p = draw_shaft(p);
                        if let Some((l, r)) = straight_head(a.end, tangent_at_end(a), head) {
                            let (ex, ey) = view.to_screen(a.end);
                            let (lx, ly) = view.to_screen(l);
                            let (rx, ry) = view.to_screen(r);
                            p = p
                                .begin_path()
                                .move_to(lx, ly)
                                .line_to(ex, ey)
                                .line_to(rx, ry)
                                .stroke();
                        }
                    }
                    ArrowStyle::Modern => {
                        let d = a.end - a.start;
                        let len = d.length().max(0.001);
                        let u = d * (1.0 / len);
                        let perp = ImagePoint::new(-u.y, u.x);
                        let head_height = head * 2.5;
                        let base_width = head * 1.5;
                        let wing = base_width * (std::f32::consts::PI / 5.14).tan();
                        let shaft_width = base_width * 0.25;
                        let base = a.end - u * head_height;
                        let pts = [
                            a.start,
                            base + perp * shaft_width,
                            base + perp * wing,
                            a.end,
                            base - perp * wing,
                            base - perp * shaft_width,
                        ];
                        let (x0, y0) = view.to_screen(pts[0]);
                        p = p.begin_path().move_to(x0, y0);
                        for pt in &pts[1..] {
                            let (px_, py_) = view.to_screen(*pt);
                            p = p.line_to(px_, py_);
                        }
                        p = p.close_path().fill();
                    }
                }
            }
        }
        Kind::Highlight => {
            // Multiply is applied when baked; cap alpha so content underneath stays legible.
            let base = if a.fill_color.a > 0 {
                a.fill_color
            } else {
                a.stroke_color
            };
            let b = view.rect_to_bounds(a.rect());
            p = p
                .fill_color(base.with_alpha(base.a.min(0x66)).to_hsla())
                .begin_path()
                .rect(b)
                .fill();
        }
        Kind::Step {
            number,
            step_type,
            text,
            ..
        } => {
            let (cx, cy) = view.to_screen(a.start);
            let radius = editor.step_radius(a).max(4.0) * z;
            p = p
                .begin_path()
                .arc(cx, cy, radius, 0.0, std::f32::consts::TAU);
            if a.fill_color.a > 0 {
                p = p.fill_color(fill).fill();
            }
            if a.stroke_color.a > 0 && img_w > 0.0 {
                p = p.stroke();
            }
            let font_px = (text.font_size * 0.6 * z).max(1.0);
            p = p
                .fill_color(text.color.to_hsla())
                .font(&format!(
                    "{}{}px sans-serif",
                    if text.bold { "bold " } else { "" },
                    font_px
                ))
                .text_align(CanvasTextAlign::Center)
                .text_baseline(CanvasTextBaseline::Middle)
                .fill_text(&step_type.format(*number), cx, cy);
        }
        _ => {
            // Effects and complex text/bitmap tools use a lightweight dashed bounds outline.
            let accent = if a.stroke_color.a > 0 {
                a.stroke_color
            } else {
                Rgba8::rgb(0x22d3ee)
            };
            let b = view.rect_to_bounds(editor.bounds_of(a));
            p = p
                .fill_color(accent.with_alpha(0x33).to_hsla())
                .stroke_color(accent.to_hsla())
                .line_width(1.5)
                .line_dash(&[px(6.0), px(4.0)])
                .begin_path()
                .rect(b)
                .fill()
                .stroke();
        }
    }
    p.restore()
}

fn paint_view_handles(
    mut p: Painter,
    handles: &[(Handle, ImagePoint)],
    view: OverlayView,
) -> Painter {
    for (_, hp) in handles {
        let (x, y) = view.to_screen(*hp);
        let hx = x - 4.0;
        let hy = y - 4.0;
        let hb = bounds(point(px(hx), px(hy)), size(px(8.0), px(8.0)));
        p = p
            .fill_color(Rgba8::WHITE.to_hsla())
            .fill_rect(hx, hy, 8.0, 8.0)
            .stroke_color(Rgba8::rgb(0x09AAFF).to_hsla())
            .line_width(1.5)
            .stroke_rect(hb);
    }
    p
}

fn paint_crop_overlay(mut p: Painter, cr: Rect, view: OverlayView) -> Painter {
    let vw = view.viewport.0.max(0.0);
    let vh = view.viewport.1.max(0.0);
    let b = view.rect_to_bounds(cr);
    let rx = b.origin.x.0;
    let ry = b.origin.y.0;
    let rw = b.size.width.0;
    let rh = b.size.height.0;
    let shade = Rgba8::argb(0x70000000).to_hsla();
    p = p.save().fill_color(shade);
    if ry > 0.0 {
        p = p.fill_rect(0.0, 0.0, vw, ry.min(vh));
    }
    if ry + rh < vh {
        let top = (ry + rh).max(0.0);
        p = p.fill_rect(0.0, top, vw, vh - top);
    }
    let mid_y = ry.max(0.0);
    let mid_h = ((ry + rh).min(vh) - mid_y).max(0.0);
    if mid_h > 0.0 {
        if rx > 0.0 {
            p = p.fill_rect(0.0, mid_y, rx.min(vw), mid_h);
        }
        if rx + rw < vw {
            let left = (rx + rw).max(0.0);
            p = p.fill_rect(left, mid_y, vw - left, mid_h);
        }
    }
    p = p
        .stroke_color(Rgba8::WHITE.to_hsla())
        .line_width(2.0)
        .stroke_rect(b);
    // Corner and edge handles for pending crop.
    let pts = [
        (rx, ry),
        (rx + rw * 0.5, ry),
        (rx + rw, ry),
        (rx + rw, ry + rh * 0.5),
        (rx + rw, ry + rh),
        (rx + rw * 0.5, ry + rh),
        (rx, ry + rh),
        (rx, ry + rh * 0.5),
    ];
    for (hx, hy) in pts {
        let hb = bounds(point(px(hx - 4.0), px(hy - 4.0)), size(px(8.0), px(8.0)));
        p = p
            .fill_color(Rgba8::WHITE.to_hsla())
            .fill_rect(hx - 4.0, hy - 4.0, 8.0, 8.0)
            .stroke_color(Rgba8::argb(0xCC000000).to_hsla())
            .line_width(1.0)
            .stroke_rect(hb);
    }
    p.restore()
}

fn paint_scrollbars(mut p: Painter, scrollbars: &[OverlayScrollbar]) -> Painter {
    for sb in scrollbars {
        if sb.width <= 0.0 || sb.height <= 0.0 || sb.thumb_len <= 0.0 {
            continue;
        }
        p = p.save();
        if sb.expanded {
            let track = bounds(point(px(sb.x), px(sb.y)), size(px(sb.width), px(sb.height)));
            p = p
                .fill_color(Rgba8::argb(0x38000000).to_hsla())
                .fill_rect(sb.x, sb.y, sb.width, sb.height)
                .stroke_color(Rgba8::argb(0x28FFFFFF).to_hsla())
                .line_width(1.0)
                .stroke_rect(track);
            let arrow_pad = if sb.vertical {
                sb.width.min(sb.height * 0.25)
            } else {
                sb.height.min(sb.width * 0.25)
            };
            let arrow_col = Rgba8::argb(0xAAFFFFFF).to_hsla();
            p = p.fill_color(arrow_col);
            if sb.vertical {
                let cx = sb.x + sb.width * 0.5;
                let s = arrow_pad * 0.25;
                p = p
                    .begin_path()
                    .move_to(cx, sb.y + arrow_pad * 0.35)
                    .line_to(cx - s, sb.y + arrow_pad * 0.65)
                    .line_to(cx + s, sb.y + arrow_pad * 0.65)
                    .close_path()
                    .fill()
                    .begin_path()
                    .move_to(cx, sb.y + sb.height - arrow_pad * 0.35)
                    .line_to(cx - s, sb.y + sb.height - arrow_pad * 0.65)
                    .line_to(cx + s, sb.y + sb.height - arrow_pad * 0.65)
                    .close_path()
                    .fill();
                let thumb = bounds(
                    point(px(sb.x + 2.0), px(sb.y + sb.thumb_pos)),
                    size(px((sb.width - 4.0).max(2.0)), px(sb.thumb_len)),
                );
                p = p
                    .fill_color(Rgba8::argb(0xBBFFFFFF).to_hsla())
                    .begin_path()
                    .round_rect(thumb, px((sb.width - 4.0).max(2.0) * 0.5))
                    .fill();
            } else {
                let cy = sb.y + sb.height * 0.5;
                let s = arrow_pad * 0.25;
                p = p
                    .begin_path()
                    .move_to(sb.x + arrow_pad * 0.35, cy)
                    .line_to(sb.x + arrow_pad * 0.65, cy - s)
                    .line_to(sb.x + arrow_pad * 0.65, cy + s)
                    .close_path()
                    .fill()
                    .begin_path()
                    .move_to(sb.x + sb.width - arrow_pad * 0.35, cy)
                    .line_to(sb.x + sb.width - arrow_pad * 0.65, cy - s)
                    .line_to(sb.x + sb.width - arrow_pad * 0.65, cy + s)
                    .close_path()
                    .fill();
                let thumb = bounds(
                    point(px(sb.x + sb.thumb_pos), px(sb.y + 2.0)),
                    size(px(sb.thumb_len), px((sb.height - 4.0).max(2.0))),
                );
                p = p
                    .fill_color(Rgba8::argb(0xBBFFFFFF).to_hsla())
                    .begin_path()
                    .round_rect(thumb, px((sb.height - 4.0).max(2.0) * 0.5))
                    .fill();
            }
        } else {
            // Collapsed thin pill.
            let thumb = if sb.vertical {
                bounds(
                    point(
                        px(sb.x + (sb.width - 4.0).max(0.0) * 0.5),
                        px(sb.y + sb.thumb_pos),
                    ),
                    size(px(sb.width.clamp(2.0, 4.0)), px(sb.thumb_len)),
                )
            } else {
                bounds(
                    point(
                        px(sb.x + sb.thumb_pos),
                        px(sb.y + (sb.height - 4.0).max(0.0) * 0.5),
                    ),
                    size(px(sb.thumb_len), px(sb.height.clamp(2.0, 4.0))),
                )
            };
            p = p
                .fill_color(Rgba8::argb(0x88FFFFFF).to_hsla())
                .begin_path()
                .round_rect(thumb, px(2.0))
                .fill();
        }
        p = p.restore();
    }
    p
}

/// Paints a crisp outline/border overlay for an active GPU effect annotation:
/// - `Blur`, `Pixelate`, `Spotlight`: subtle dual-contrast dashed bounds (no fill) so drags over
///   uniform/flat regions clearly show bounds.
/// - `Magnify`: live lens stroke border matching its `stroke_color`, `stroke_width`,
///   `border_style`, and `ellipse` (no fill) so the border doesn't pop in on mouse-up.
pub fn paint_active_effect_outline(
    mut p: Painter,
    a: &Annotation,
    editor: &Editor,
    view: OverlayView,
) -> Painter {
    let z = view.zoom.max(0.001);
    p = p.save();
    if a.rotation != 0.0 {
        let (cx, cy) = view.to_screen(editor.bounds_of(a).center());
        p = p
            .translate(cx, cy)
            .rotate(a.rotation.to_radians())
            .translate(-cx, -cy);
    }

    match &a.kind {
        Kind::Magnify {
            ellipse,
            border_style,
            ..
        } => {
            if a.stroke_color.a > 0 && a.stroke_width > 0.0 {
                let r = deflated(a.rect(), a.stroke_width);
                let disp_w = (a.stroke_width * z).max(0.5);
                p = apply_dash(
                    p.stroke_color(a.stroke_color.to_hsla())
                        .line_width(disp_w)
                        .line_cap(cap_for(*border_style))
                        .line_join(LineJoin::Miter),
                    *border_style,
                    disp_w,
                )
                .begin_path();
                if *ellipse {
                    let (cx, cy) = view.to_screen(r.center());
                    let rx = (r.width() * 0.5 * z).max(0.1);
                    let ry = (r.height() * 0.5 * z).max(0.1);
                    p = p.ellipse(
                        point(px(cx), px(cy)),
                        size(px(rx), px(ry)),
                        Radians(0.0),
                        Radians(0.0),
                        Radians(std::f32::consts::TAU),
                        false,
                    );
                } else {
                    p = p.rect(view.rect_to_bounds(r));
                }
                p = p.stroke();
            }
        }
        Kind::Blur { ellipse, .. }
        | Kind::Pixelate { ellipse, .. }
        | Kind::Spotlight { ellipse, .. } => {
            let r = a.rect();
            let b = view.rect_to_bounds(r);
            let trace = |mut q: Painter| {
                q = q.begin_path();
                if *ellipse {
                    let (cx, cy) = view.to_screen(r.center());
                    let rx = (r.width() * 0.5 * z).max(0.1);
                    let ry = (r.height() * 0.5 * z).max(0.1);
                    q.ellipse(
                        point(px(cx), px(cy)),
                        size(px(rx), px(ry)),
                        Radians(0.0),
                        Radians(0.0),
                        Radians(std::f32::consts::TAU),
                        false,
                    )
                } else {
                    q.rect(b)
                }
            };
            // Subtle dark halo + crisp light dash so bounds stay visible over any flat color.
            p = trace(
                p.stroke_color(Rgba8::argb(0x66000000).to_hsla())
                    .line_width(2.0),
            )
            .stroke();
            p = trace(
                p.stroke_color(Rgba8::argb(0xCCFFFFFF).to_hsla())
                    .line_width(1.0)
                    .line_dash(&[px(5.0), px(4.0)]),
            )
            .stroke();
        }
        _ => {}
    }

    p.restore()
}

/// Paints all thin `overlay_ver` vector chrome over the viewport in order:
/// live vector annotation -> active GPU effect outline -> hover outline -> selection handles ->
/// pending crop -> Clone/Cut Out tool region -> Canvas Size frame -> virtual scrollbars.
pub fn paint_overlay(mut painter: Painter, state: &OverlayPaintState<'_>) -> Painter {
    if let Some((a, editor)) = state.live_annotation {
        painter = paint_live_annotation(painter, a, editor, state.view);
    }
    if let Some((a, editor)) = state.active_effect_outline {
        painter = paint_active_effect_outline(painter, a, editor, state.view);
    }
    if let Some(hr) = state.hover_rect {
        let dest = state.view.rect_to_bounds(hr);
        painter = painter
            .save()
            .stroke_color(Rgba8::argb(0x8809AAFF).to_hsla())
            .line_width(1.0)
            .line_dash(&[px(4.0), px(3.0)])
            .stroke_rect(dest)
            .restore();
    }
    if !state.handles.is_empty() {
        painter = paint_view_handles(painter, state.handles, state.view);
    }
    if let Some(cr) = state.crop_rect {
        painter = paint_crop_overlay(painter, cr, state.view);
    }
    if let Some((tool, rr)) = state.tool_region {
        let dest = state.view.rect_to_bounds(rr);
        painter = paint_tool_region(painter, tool, dest, 1.5);
    }
    if let Some(rr) = state.resize_rect {
        let dest = state.view.rect_to_bounds(rr);
        painter = painter
            .save()
            .stroke_color(Rgba8::rgb(0x09AAFF).to_hsla())
            .line_width(2.0)
            .stroke_rect(dest)
            .restore();
    }
    if !state.scrollbars.is_empty() {
        painter = paint_scrollbars(painter, state.scrollbars);
    }
    painter
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation_layers::{AnnotationLayers, EffectTextures, LayerTarget};
    use image::RgbaImage;
    use nsh_core::canvas::{CanvasOp, PathOp};
    use sharex_annotate::{EditorOptions, Modifiers, Point as P};
    use sharex_render::{Renderer, View};

    fn test_image(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([
                ((x * 7) % 256) as u8,
                ((y * 11) % 256) as u8,
                (((x + y) * 3) % 256) as u8,
                255,
            ])
        })
    }

    #[test]
    fn freehand_live_preview_emits_sync_path_and_stroke_without_draw_image() {
        let mut e = Editor::new(test_image(400, 300), EditorOptions::default());
        e.options.shadow = true;
        e.set_tool(EditorTool::Freehand);
        e.press(P::new(20.0, 20.0), Modifiers::default());
        e.drag(P::new(50.0, 35.0), Modifiers::default());
        e.drag(P::new(90.0, 25.0), Modifiers::default());
        e.drag(P::new(140.0, 60.0), Modifiers::default());

        let active = e.document.annotations.last().expect("active freehand");
        assert!(
            can_live_vector_preview(active, true),
            "Freehand must ALWAYS live-preview during drag (SCIP001 §3 bug fix)"
        );

        let view = OverlayView {
            origin: (10.0, 20.0),
            zoom: 1.5,
            viewport: (600.0, 450.0),
        };
        let drawing = paint_live_annotation(Painter::new(), active, &e, view).finish();

        let has_path = drawing.ops.iter().any(|op| matches!(op, CanvasOp::Path(_)));
        let has_quad = drawing
            .ops
            .iter()
            .any(|op| matches!(op, CanvasOp::Path(PathOp::QuadTo(_))));
        let has_stroke = drawing
            .ops
            .iter()
            .any(|op| matches!(op, CanvasOp::Stroke(_)));
        let has_draw_image = drawing
            .ops
            .iter()
            .any(|op| matches!(op, CanvasOp::DrawImage { .. }));

        assert!(has_path, "expected synchronous CanvasOp::Path");
        assert!(has_quad, "expected quadratic midpoint smoothing");
        assert!(has_stroke, "expected synchronous CanvasOp::Stroke");
        assert!(
            !has_draw_image,
            "live Freehand drag must emit ZERO DrawImage / ImageSrc ops"
        );
    }

    #[test]
    fn bounded_freehand_budget_handles_20k_points_without_stall() {
        let mut pts = Vec::with_capacity(20_000);
        for i in 0..20_000 {
            let t = i as f32 * 0.05;
            pts.push(P::new(t, (t * 0.3).sin() * 40.0 + 100.0));
        }
        let resampled = resample_freehand_points(&pts, MAX_LIVE_PREVIEW_POINTS);
        assert_eq!(resampled.len(), MAX_LIVE_PREVIEW_POINTS);
        assert_eq!(resampled[0], pts[0]);
        assert_eq!(resampled[MAX_LIVE_PREVIEW_POINTS - 1], pts[19_999]);

        let mut e = Editor::new(test_image(2000, 400), EditorOptions::default());
        e.options.shadow = false;
        let mut a = Annotation::new(
            EditorTool::Freehand,
            Kind::Freehand {
                points: pts,
                border_style: BorderStyle::Solid,
                arrow_head: true,
            },
            P::new(0.0, 100.0),
        );
        a.stroke_width = 3.0;
        let view = OverlayView {
            origin: (0.0, 0.0),
            zoom: 1.0,
            viewport: (1280.0, 720.0),
        };
        let drawing = paint_live_annotation(Painter::new(), &a, &e, view).finish();
        let path_ops = drawing
            .ops
            .iter()
            .filter(|op| matches!(op, CanvasOp::Path(_)))
            .count();
        assert!(
            path_ops <= MAX_LIVE_PREVIEW_POINTS + 16,
            "expected bounded path ops, got {path_ops}"
        );
    }

    #[test]
    fn pointer_repaint_coalescer_caps_1000hz_moves_and_flushes_on_release() {
        let mut c = PointerRepaintCoalescer::default();
        let t0 = Instant::now();
        let mut paints = 0usize;
        let mut timer_due: Option<Instant> = None;

        for ms in 0..1000u64 {
            let now = t0 + Duration::from_millis(ms);
            if let Some(due) = timer_due
                && now >= due
            {
                timer_due = None;
                if c.on_timer_fired(now) {
                    paints += 1;
                }
            }
            match c.request_repaint(now) {
                CoalesceAction::PaintNow => paints += 1,
                CoalesceAction::ScheduleTimer(wait) => {
                    timer_due = Some(now + wait);
                }
                CoalesceAction::AlreadyScheduled => {}
            }
        }
        assert!(
            paints <= 65,
            "1000 moves at 1 ms spacing produced {paints} repaints (expected <= 65)"
        );
        assert!(paints >= 55, "too few repaints: {paints}");

        // Release flushes immediately if a move was pending.
        let release_now = t0 + Duration::from_millis(1000);
        if c.is_pending() {
            assert!(c.flush_now(release_now));
        }
        assert!(!c.is_pending());
        assert!(!c.is_timer_armed());
    }

    fn premul_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
        let inv = 255u32.saturating_sub(src[3] as u32);
        [
            src[0].saturating_add(((dst[0] as u32 * inv + 127) / 255) as u8),
            src[1].saturating_add(((dst[1] as u32 * inv + 127) / 255) as u8),
            src[2].saturating_add(((dst[2] as u32 * inv + 127) / 255) as u8),
            src[3].saturating_add(((dst[3] as u32 * inv + 127) / 255) as u8),
        ]
    }

    #[test]
    fn multi_dpi_premul_layers_match_full_render_at_1x_1_5x_and_2x() {
        let mut e = Editor::new(test_image(240, 180), EditorOptions::default());
        e.options.shadow = false;

        // Rectangle (below), Freehand (active), Arrow (above).
        e.set_tool(EditorTool::Rectangle);
        e.press(P::new(16.0, 20.0), Modifiers::default());
        e.drag(P::new(110.0, 95.0), Modifiers::default());
        e.release(P::new(110.0, 95.0), Modifiers::default());

        e.set_tool(EditorTool::Freehand);
        e.press(P::new(30.0, 120.0), Modifiers::default());
        e.drag(P::new(80.0, 60.0), Modifiers::default());
        e.drag(P::new(140.0, 110.0), Modifiers::default());
        e.drag(P::new(190.0, 45.0), Modifiers::default());
        e.release(P::new(190.0, 45.0), Modifiers::default());
        let freehand_id = e.document.annotations.last().unwrap().id;

        e.set_tool(EditorTool::Arrow);
        e.press(P::new(180.0, 150.0), Modifiers::default());
        e.drag(P::new(70.0, 50.0), Modifiers::default());
        e.release(P::new(70.0, 50.0), Modifiers::default());

        // Enter active split on the middle Freehand stroke so below + active + above all exist.
        // Click on the exposed tail near (190, 45), well away from the Arrow (180, 150) -> (70, 50).
        e.set_tool(EditorTool::Select);
        e.select(Some(freehand_id));
        e.press(P::new(188.0, 47.0), Modifiers::default());
        assert_eq!(
            e.interacting_id(),
            Some(freehand_id),
            "expected to grab middle freehand stroke"
        );
        e.drag(P::new(192.0, 49.0), Modifiers::default());

        for dpi in [1.0f32, 1.5, 2.0] {
            let pw = (240.0 * dpi).ceil() as u32;
            let ph = (180.0 * dpi).ceil() as u32;
            let target = LayerTarget::for_viewport((pw, ph), (0.0, 0.0), dpi, dpi);
            let mut layers = AnnotationLayers::default();
            let mut renderer = Renderer::new();
            let mut textures = EffectTextures::default();
            layers.update_with_mode(&mut renderer, &e, &mut textures, &target, true, false);
            let frame = layers.premul_frame();
            assert!(frame.below.is_some(), "dpi {dpi}: missing below");
            assert!(frame.active.is_some(), "dpi {dpi}: missing active");
            assert!(frame.above.is_some(), "dpi {dpi}: missing above");

            // Composite premultiplied layers onto a transparent pixmap.
            let mut layered = vec![0u8; (pw * ph * 4) as usize];
            for layer in [frame.below, frame.active, frame.above]
                .into_iter()
                .flatten()
            {
                for dy in 0..layer.rect.height {
                    for dx in 0..layer.rect.width {
                        let tx = layer.rect.x + dx;
                        let ty = layer.rect.y + dy;
                        if tx >= pw || ty >= ph {
                            continue;
                        }
                        let si = ((dy * layer.rect.width + dx) * 4) as usize;
                        let di = ((ty * pw + tx) * 4) as usize;
                        let src = [
                            layer.pixels[si],
                            layer.pixels[si + 1],
                            layer.pixels[si + 2],
                            layer.pixels[si + 3],
                        ];
                        let dst = [
                            layered[di],
                            layered[di + 1],
                            layered[di + 2],
                            layered[di + 3],
                        ];
                        let out = premul_over(src, dst);
                        layered[di..di + 4].copy_from_slice(&out);
                    }
                }
            }

            // Full single-pass render at the exact same DPI View.
            let mut full = tiny_skia::Pixmap::new(pw, ph).unwrap();
            let all: Vec<&Annotation> = e.document.annotations.iter().collect();
            renderer.draw(
                &mut full,
                &e.document,
                all,
                View::new(dpi, 0.0, 0.0),
                &|a| e.step_radius(a),
            );

            let mut max_diff = 0u8;
            for (l, f) in layered.iter().zip(full.data().iter()) {
                max_diff = max_diff.max(l.abs_diff(*f));
            }
            assert!(
                max_diff <= 2,
                "dpi {dpi}: layered premul vs full draw max channel diff = {max_diff}"
            );
        }
    }

    #[test]
    fn live_preview_allows_shadow_drags_skips_gpu_highlight_and_covers_fallback() {
        let mut e = Editor::new(test_image(300, 200), EditorOptions::default());
        e.options.shadow = true;

        for tool in [
            EditorTool::Freehand,
            EditorTool::Rectangle,
            EditorTool::Ellipse,
            EditorTool::Line,
            EditorTool::Arrow,
            EditorTool::Step,
        ] {
            e.set_tool(tool);
            e.press(P::new(20.0, 20.0), Modifiers::default());
            e.drag(P::new(100.0, 80.0), Modifiers::default());
            let a = e.document.annotations.last().expect("active annotation");
            assert!(
                can_live_vector_preview(a, true),
                "{tool:?} must live-preview during drag even with shadow enabled"
            );
            assert!(should_live_vector_preview(a, true, true));
            assert!(should_live_vector_preview(a, false, false));
            e.release(P::new(100.0, 80.0), Modifiers::default());
        }

        // Highlight: skipped on GPU when unrotated (WGSL multiply handles it), shown on fallback
        // and when rotated.
        e.set_tool(EditorTool::Highlight);
        e.press(P::new(30.0, 30.0), Modifiers::default());
        e.drag(P::new(120.0, 90.0), Modifiers::default());
        let hl = e
            .document
            .annotations
            .last()
            .expect("active highlight")
            .clone();
        assert!(!should_live_vector_preview(&hl, true, true));
        assert!(should_live_vector_preview(&hl, true, false));
        assert!(should_live_vector_preview(&hl, false, false));
        let mut hl_rot = hl;
        hl_rot.rotation = 15.0;
        assert!(should_live_vector_preview(&hl_rot, true, true));
        e.release(P::new(120.0, 90.0), Modifiers::default());

        // Effect tools on software fallback still preview via overlay (zero ImageSrc churn).
        for tool in [
            EditorTool::Blur,
            EditorTool::Pixelate,
            EditorTool::Magnify,
            EditorTool::Spotlight,
        ] {
            e.set_tool(tool);
            e.press(P::new(40.0, 40.0), Modifiers::default());
            e.drag(P::new(110.0, 100.0), Modifiers::default());
            let eff = e.document.annotations.last().expect("active effect");
            assert!(should_live_vector_preview(eff, true, false));
            assert!(should_live_vector_preview(eff, false, false));
            assert!(!should_live_vector_preview(eff, true, true));
            e.release(P::new(110.0, 100.0), Modifiers::default());
        }
    }

    #[test]
    fn active_gpu_effect_outline_strokes_bounds_and_magnify_border_without_fill() {
        let mut e = Editor::new(test_image(300, 200), EditorOptions::default());
        let view = OverlayView {
            origin: (0.0, 0.0),
            zoom: 1.0,
            viewport: (300.0, 200.0),
        };

        e.set_tool(EditorTool::Blur);
        e.press(P::new(20.0, 20.0), Modifiers::default());
        e.drag(P::new(100.0, 80.0), Modifiers::default());
        let blur = e.document.annotations.last().unwrap();
        let d = paint_active_effect_outline(Painter::new(), blur, &e, view).finish();
        assert!(d.ops.iter().any(|op| matches!(op, CanvasOp::Stroke(_))));
        assert!(!d.ops.iter().any(|op| matches!(op, CanvasOp::Fill(_, _))));
        e.release(P::new(100.0, 80.0), Modifiers::default());

        // Default Magnify has transparent border (no stroke emitted).
        e.set_tool(EditorTool::Magnify);
        e.press(P::new(50.0, 50.0), Modifiers::default());
        e.drag(P::new(150.0, 140.0), Modifiers::default());
        let mag_t = e.document.annotations.last().unwrap();
        let dt = paint_active_effect_outline(Painter::new(), mag_t, &e, view).finish();
        assert!(!dt.ops.iter().any(|op| matches!(op, CanvasOp::Stroke(_))));
        e.release(P::new(150.0, 140.0), Modifiers::default());

        // Magnify with visible border color emits matching stroke and no fill.
        e.options.magnifier_border_color = Rgba8::rgb(0xFF0000);
        e.set_tool(EditorTool::Magnify);
        e.press(P::new(180.0, 50.0), Modifiers::default());
        e.drag(P::new(280.0, 140.0), Modifiers::default());
        let mag = e.document.annotations.last().unwrap();
        let dm = paint_active_effect_outline(Painter::new(), mag, &e, view).finish();
        assert!(dm.ops.iter().any(|op| matches!(op, CanvasOp::Stroke(_))));
        assert!(!dm.ops.iter().any(|op| matches!(op, CanvasOp::Fill(_, _))));
    }
}
