//! Speech balloon geometry: the tail triangle, its hit test and how the tail follows the body
//! (`SpeechBalloonAnnotation`, `TailGeometryHelper`, `SpeechBalloonAnnotation.TextFit`).

use crate::geometry::{Point, Rect, distance_to_segment};
use crate::model::{Annotation, Kind};

/// How far below the body a tail that was never placed points (`DefaultTailOffset`).
pub const DEFAULT_TAIL_OFFSET: f32 = 30.0;
/// The tail's base width as a share of the body's average side (`TailWidthMultiplier`).
pub const TAIL_WIDTH_MULTIPLIER: f32 = 0.3;
/// Space between the body and its text, for drawing, the text box and auto size (`TextPadding`).
pub const TEXT_PADDING: f32 = 12.0;
/// The body is drawn at least this big (`SpeechBalloonControl.Render`), and resized no smaller.
pub const MIN_BODY_SIZE: f32 = 20.0;
const EPSILON: f32 = 0.001;

/// The tail point of a balloon whose tail was never set: under the middle of the body (`GetDefaultTailPoint`).
pub fn default_tail(body: Rect) -> Point {
    Point::new(body.center().x, body.bottom + DEFAULT_TAIL_OFFSET)
}

/// `SKRect.Contains`: the right and bottom edges are outside.
fn body_contains(body: Rect, p: Point) -> bool {
    p.x >= body.left && p.x < body.right && p.y >= body.top && p.y < body.bottom
}

/// The tail triangle `[base start, tip, base end]` (`TryGetTailPolygon`): a base as wide as
/// [`TAIL_WIDTH_MULTIPLIER`] of the body's average side, across the body center and perpendicular to the tip, cut
/// where its sides leave the body. `None` when the tip is inside the body.
pub fn tail_polygon(body: Rect, tip: Point) -> Option<[Point; 3]> {
    let [base_start, tip, base_end] = tail_from_center(body, tip)?;
    Some([
        segment_exit_point(body, base_start, tip)?,
        tip,
        segment_exit_point(body, base_end, tip)?,
    ])
}

/// The tail triangle before it is cut at the body's edges: its base across the body center. The body joined with it
/// is the body joined with [`tail_polygon`].
pub fn tail_from_center(body: Rect, tip: Point) -> Option<[Point; 3]> {
    if body.width() <= 0.0 || body.height() <= 0.0 || body_contains(body, tip) {
        return None;
    }
    let center = body.center();
    let d = tip - center;
    let len = d.length();
    if len <= EPSILON {
        return None;
    }
    let n = d * (1.0 / len);
    let tail_width = (TAIL_WIDTH_MULTIPLIER * (body.width() + body.height()) / 2.0)
        .min(body.width().min(body.height()));
    if tail_width <= EPSILON {
        return None;
    }
    let perpendicular = Point::new(-n.y, n.x) * (tail_width / 2.0);
    Some([center + perpendicular, tip, center - perpendicular])
}

/// Where the segment from `start` to `end` first meets the body's edges (`TryGetSegmentExitPoint`).
fn segment_exit_point(body: Rect, start: Point, end: Point) -> Option<Point> {
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let mut best: Option<(f32, Point)> = None;
    let mut consider = |t: f32| {
        if t < -EPSILON || t > 1.0 + EPSILON || best.is_some_and(|(b, _)| t >= b) {
            return;
        }
        let (x, y) = (start.x + dx * t, start.y + dy * t);
        if x < body.left - EPSILON
            || x > body.right + EPSILON
            || y < body.top - EPSILON
            || y > body.bottom + EPSILON
        {
            return;
        }
        best = Some((
            t.clamp(0.0, 1.0),
            Point::new(
                x.clamp(body.left, body.right),
                y.clamp(body.top, body.bottom),
            ),
        ));
    };
    if dx.abs() > EPSILON {
        consider((body.left - start.x) / dx);
        consider((body.right - start.x) / dx);
    }
    if dy.abs() > EPSILON {
        consider((body.top - start.y) / dy);
        consider((body.bottom - start.y) / dy);
    }
    best.map(|(_, p)| p)
}

/// Whether `p` is on the tail triangle or within `tolerance` of its sides (`TailGeometryHelper.HitTest`).
pub fn tail_hit_test(p: Point, [a, b, c]: [Point; 3], tolerance: f32) -> bool {
    let sign = |p1: Point, p2: Point, p3: Point| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let (d1, d2, d3) = (sign(p, a, b), sign(p, b, c), sign(p, c, a));
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
        || distance_to_segment(p, a, b) <= tolerance
        || distance_to_segment(p, b, c) <= tolerance
        || distance_to_segment(p, c, a) <= tolerance
}

/// The body size that fits text measuring `text_width` by `text_height`, with [`TEXT_PADDING`] on every side
/// (`MeasureTextFitSize`; one spare pixel so rounding never wraps the last word).
pub fn text_fit_size(text_width: f32, text_height: f32, stroke_width: f32) -> (f32, f32) {
    (
        (text_width + TEXT_PADDING * 2.0 + stroke_width + 1.0).ceil(),
        (text_height + TEXT_PADDING * 2.0 + stroke_width).ceil(),
    )
}

/// The text measured for auto size: a space for empty text (one line high, no width) and after a trailing line break,
/// which gets no height of its own. Returns the text and whether its width counts.
pub fn text_to_measure(text: &str) -> (String, bool) {
    if text.is_empty() {
        return (" ".into(), false);
    }
    let mut t = text.to_string();
    if t.ends_with('\n') || t.ends_with('\r') {
        t.push(' ');
    }
    (t, true)
}

impl Annotation {
    /// The tail point of a balloon, set or default (`GetEffectiveTailPoint`), in the body's unrotated frame.
    pub fn balloon_tail(&self) -> Option<Point> {
        match &self.kind {
            Kind::SpeechBalloon { tail, .. } => {
                Some(tail.unwrap_or_else(|| default_tail(self.rect())))
            }
            _ => None,
        }
    }

    /// The tail triangle of a balloon whose tail is shown and outside the body, unrotated.
    pub fn balloon_tail_polygon(&self) -> Option<[Point; 3]> {
        match &self.kind {
            Kind::SpeechBalloon {
                tail_enabled: true, ..
            } => tail_polygon(self.rect(), self.balloon_tail()?),
            _ => None,
        }
    }

    /// The tail point on the canvas, turned with the body (`GetWorldTailPoint`, the tail handle's position).
    pub fn balloon_world_tail(&self) -> Point {
        let tail = self.balloon_tail().unwrap_or(Point::ZERO);
        tail.rotate_around(self.rect().center(), self.rotation)
    }

    /// Places the tail at a canvas point (`SetTailPointFromWorld`); it then stays there while the body moves.
    pub fn set_balloon_tail_from_world(&mut self, world: Point) {
        let local = world.rotate_around(self.rect().center(), -self.rotation);
        if let Kind::SpeechBalloon {
            tail, tail_placed, ..
        } = &mut self.kind
        {
            *tail = Some(local);
            *tail_placed = true;
        }
    }

    /// Fixes a tail that was never set at its default point (`EnsureTailPointInitialized`).
    pub fn ensure_balloon_tail(&mut self) {
        let default = default_tail(self.rect());
        if let Kind::SpeechBalloon {
            tail: tail @ None, ..
        } = &mut self.kind
        {
            *tail = Some(default);
        }
    }

    /// Moves the tail after the body was resized from `previous` (`ResizeTail`): a tail on its default point stays
    /// under the body, one an image transform moved scales with the body, and a placed one stays on the canvas.
    pub fn resize_balloon_tail(&mut self, previous: Rect) {
        let new = self.rect();
        let rotation = self.rotation;
        let Kind::SpeechBalloon {
            tail, tail_placed, ..
        } = &mut self.kind
        else {
            return;
        };
        if !*tail_placed {
            let Some(t) = *tail else { return };
            if t.distance(default_tail(previous)) < EPSILON
                || previous.width() <= 0.0
                || previous.height() <= 0.0
            {
                *tail = Some(default_tail(new));
            } else {
                let (sx, sy) = (
                    new.width() / previous.width(),
                    new.height() / previous.height(),
                );
                *tail = Some(Point::new(
                    new.left + (t.x - previous.left) * sx,
                    new.top + (t.y - previous.top) * sy,
                ));
            }
            return;
        }
        if rotation == 0.0 {
            return;
        }
        let world = tail
            .unwrap_or_else(|| default_tail(previous))
            .rotate_around(previous.center(), rotation);
        self.set_balloon_tail_from_world(world);
    }

    /// Sizes the body to `size`, keeping its top-left corner where it is on screen, rotated or not (`FitToText`). The
    /// tail moves as for a resize: one the user never placed stays under the body, a placed one stays on the canvas.
    pub fn fit_balloon_to_text(&mut self, (w, h): (f32, f32)) {
        let b = self.rect();
        let (mut left, mut top) = (b.left, b.top);
        if self.rotation != 0.0 {
            // The body turns around its center, so the center moves by the turned half of the size change.
            let (hx, hy) = ((w - b.width()) / 2.0, (h - b.height()) / 2.0);
            let (sin, cos) = self.rotation.to_radians().sin_cos();
            let c = b.center();
            left = c.x + hx * cos - hy * sin - w / 2.0;
            top = c.y + hx * sin + hy * cos - h / 2.0;
        }
        self.start = Point::new(left, top);
        self.end = Point::new(left + w, top + h);
        self.resize_balloon_tail(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EditorTool, TextAlignment, TextStyle};

    fn balloon(tail: Option<Point>, placed: bool) -> Annotation {
        let style = TextStyle {
            color: crate::Rgba8::BLACK,
            font_family: "Segoe UI".into(),
            font_size: 20.0,
            bold: false,
            italic: false,
            alignment: TextAlignment::Center,
        };
        let kind = Kind::SpeechBalloon {
            text: String::new(),
            style,
            corner_radius: 10.0,
            tail,
            tail_placed: placed,
            tail_enabled: true,
        };
        let mut a = Annotation::new(EditorTool::SpeechBalloon, kind, Point::new(0.0, 0.0));
        a.end = Point::new(100.0, 60.0);
        a
    }

    #[test]
    fn default_tail_points_below_the_body() {
        let a = balloon(None, false);
        assert_eq!(a.balloon_tail(), Some(Point::new(50.0, 90.0)));
        let [s, tip, e] = a.balloon_tail_polygon().unwrap();
        assert_eq!(tip, Point::new(50.0, 90.0));
        // A base 0.3 * avg(100, 60) = 24 wide across the center, cut at the bottom edge halfway to the tip.
        assert!((s.y - 60.0).abs() < 0.01 && (e.y - 60.0).abs() < 0.01);
        assert!(((s.x - e.x).abs() - 12.0).abs() < 0.01);
    }

    #[test]
    fn no_tail_inside_the_body() {
        assert!(
            balloon(Some(Point::new(50.0, 30.0)), true)
                .balloon_tail_polygon()
                .is_none()
        );
    }

    #[test]
    fn hit_test_covers_body_and_tail() {
        let a = balloon(None, false);
        assert!(a.hit_test(Point::new(50.0, 80.0), 0.0, |_| 0.0));
        assert!(a.hit_test(Point::new(10.0, 10.0), 0.0, |_| 0.0));
        assert!(!a.hit_test(Point::new(10.0, 85.0), 2.0, |_| 0.0));
    }

    #[test]
    fn placed_tail_stays_when_the_body_moves() {
        let mut a = balloon(Some(Point::new(150.0, 150.0)), true);
        a.move_by(10.0, 0.0);
        assert_eq!(a.balloon_tail(), Some(Point::new(150.0, 150.0)));
        let mut b = balloon(Some(Point::new(150.0, 150.0)), false);
        b.move_by(10.0, 0.0);
        assert_eq!(b.balloon_tail(), Some(Point::new(160.0, 150.0)));
        // Paste and duplicate move a placed tail too.
        a.translate(5.0, 5.0);
        assert_eq!(a.balloon_tail(), Some(Point::new(155.0, 155.0)));
    }

    #[test]
    fn default_tail_follows_a_resize() {
        let mut a = balloon(None, false);
        a.ensure_balloon_tail();
        let before = a.rect();
        a.end = Point::new(200.0, 100.0);
        a.resize_balloon_tail(before);
        assert_eq!(a.balloon_tail(), Some(Point::new(100.0, 130.0)));
    }

    #[test]
    fn fit_keeps_the_top_left_and_moves_the_tail_as_a_resize_does() {
        let mut a = balloon(None, false);
        a.fit_balloon_to_text(text_fit_size(50.0, 26.6, 2.0));
        assert_eq!(a.rect(), Rect::new(0.0, 0.0, 77.0, 53.0));
        // A tail the user never placed stays under the middle of the body.
        assert_eq!(a.balloon_tail(), Some(Point::new(38.5, 83.0)));
        // A placed one stays where it points.
        let mut b = balloon(Some(Point::new(150.0, 150.0)), true);
        b.fit_balloon_to_text((300.0, 40.0));
        assert_eq!(b.balloon_tail(), Some(Point::new(150.0, 150.0)));
    }
}
