//! The canvas size tool's frame (`EditorView.CanvasResize`): a rectangle around the image whose edges are dragged
//! outward to add room or inward to crop. Coordinates are image pixels unless noted.

use crate::geometry::{Point, Rect};

/// The smallest and largest canvas the frame allows (`CanvasResizeMinSize`, `CanvasResizeMaxSize`).
pub const MIN_SIZE: f32 = 1.0;
pub const MAX_SIZE: f32 = 30000.0;
/// How far from an edge, in screen pixels, a press grabs it (`CanvasResizeHitTolerance`).
pub const HIT_TOLERANCE: f32 = 10.0;

/// The frame edges a drag moves (`CanvasResizeEdges`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edges {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Edges {
    pub const NONE: Edges = Edges {
        left: false,
        top: false,
        right: false,
        bottom: false,
    };
    const fn new(left: bool, top: bool, right: bool, bottom: bool) -> Edges {
        Edges {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The eight handles in `CanvasResizeHandleKinds` order.
    pub const HANDLES: [Edges; 8] = [
        Edges::new(true, true, false, false),
        Edges::new(false, true, false, false),
        Edges::new(false, true, true, false),
        Edges::new(false, false, true, false),
        Edges::new(false, false, true, true),
        Edges::new(false, false, false, true),
        Edges::new(true, false, false, true),
        Edges::new(true, false, false, false),
    ];

    pub fn is_none(self) -> bool {
        self == Edges::NONE
    }

    pub fn horizontal(self) -> bool {
        self.left || self.right
    }

    pub fn vertical(self) -> bool {
        self.top || self.bottom
    }

    /// Where this handle sits on `frame`.
    pub fn handle_position(self, frame: Rect) -> Point {
        let x = if self.left {
            frame.left
        } else if self.right {
            frame.right
        } else {
            (frame.left + frame.right) / 2.0
        };
        let y = if self.top {
            frame.top
        } else if self.bottom {
            frame.bottom
        } else {
            (frame.top + frame.bottom) / 2.0
        };
        Point::new(x, y)
    }
}

/// The frame after dragging `edges` by (`dx`, `dy`) from `start` (`ResizeCanvasFrame`): moved edges land on whole
/// pixels and the frame stays between [`MIN_SIZE`] and [`MAX_SIZE`].
pub fn resize_frame(start: Rect, edges: Edges, dx: f32, dy: f32) -> Rect {
    let (mut left, mut top, mut right, mut bottom) =
        (start.left, start.top, start.right, start.bottom);
    if edges.left {
        left = (start.left + dx)
            .round()
            .clamp(right - MAX_SIZE, right - MIN_SIZE);
    } else if edges.right {
        right = (start.right + dx)
            .round()
            .clamp(left + MIN_SIZE, left + MAX_SIZE);
    }
    if edges.top {
        top = (start.top + dy)
            .round()
            .clamp(bottom - MAX_SIZE, bottom - MIN_SIZE);
    } else if edges.bottom {
        bottom = (start.bottom + dy)
            .round()
            .clamp(top + MIN_SIZE, top + MAX_SIZE);
    }
    Rect::new(left, top, right, bottom)
}

/// The frame edges under `p`, with the frame and `p` in screen pixels (`HitTestCanvasResizeFrame`): within
/// [`HIT_TOLERANCE`] of an edge and along it; the nearer of two opposite edges wins.
pub fn hit_test(frame: Rect, p: Point) -> Edges {
    let t = HIT_TOLERANCE;
    let within_x = p.x >= frame.left - t && p.x <= frame.right + t;
    let within_y = p.y >= frame.top - t && p.y <= frame.bottom + t;
    let mut e = Edges::NONE;
    if within_y {
        let (to_left, to_right) = ((p.x - frame.left).abs(), (p.x - frame.right).abs());
        if to_left <= t || to_right <= t {
            if to_right <= to_left {
                e.right = true;
            } else {
                e.left = true;
            }
        }
    }
    if within_x {
        let (to_top, to_bottom) = ((p.y - frame.top).abs(), (p.y - frame.bottom).abs());
        if to_top <= t || to_bottom <= t {
            if to_bottom <= to_top {
                e.bottom = true;
            } else {
                e.top = true;
            }
        }
    }
    e
}

/// The parts of `a` outside `b`, as up to four rectangles (`SubtractRect`).
pub fn subtract(a: Rect, b: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(4);
    if a.width() <= 0.0 || a.height() <= 0.0 {
        return out;
    }
    let (left, top, right, bottom) = (
        a.left.max(b.left),
        a.top.max(b.top),
        a.right.min(b.right),
        a.bottom.min(b.bottom),
    );
    if right <= left || bottom <= top {
        out.push(a);
        return out;
    }
    if top > a.top {
        out.push(Rect::new(a.left, a.top, a.right, top));
    }
    if bottom < a.bottom {
        out.push(Rect::new(a.left, bottom, a.right, a.bottom));
    }
    if left > a.left {
        out.push(Rect::new(a.left, top, left, bottom));
    }
    if right < a.right {
        out.push(Rect::new(right, top, a.right, bottom));
    }
    out
}

/// Pixels to add on the left, top, right and bottom of a `width` x `height` image for `frame` (negative crops)
/// (`TryConfirmCanvasResize`).
pub fn amounts(frame: Rect, width: u32, height: u32) -> (i64, i64, i64, i64) {
    let (l, t, r, b) = (
        frame.left.round() as i64,
        frame.top.round() as i64,
        frame.right.round() as i64,
        frame.bottom.round() as i64,
    );
    (-l, -t, r - width as i64, b - height as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: Rect = Rect {
        left: 0.0,
        top: 0.0,
        right: 800.0,
        bottom: 600.0,
    };

    #[test]
    fn edges_move_by_whole_pixels_within_limits() {
        let top_left = Edges::HANDLES[0];
        assert_eq!(
            resize_frame(IMAGE, top_left, -20.4, -10.6),
            Rect::new(-20.0, -11.0, 800.0, 600.0)
        );
        assert_eq!(
            resize_frame(IMAGE, Edges::HANDLES[3], 900.0, 999.0),
            Rect::new(0.0, 0.0, 1700.0, 600.0)
        );
        // Never smaller than 1 x 1.
        assert_eq!(
            resize_frame(IMAGE, Edges::HANDLES[5], 0.0, -2000.0),
            Rect::new(0.0, 0.0, 800.0, 1.0)
        );
        assert_eq!(
            resize_frame(IMAGE, Edges::HANDLES[7], 5000.0, 0.0),
            Rect::new(799.0, 0.0, 800.0, 600.0)
        );
    }

    #[test]
    fn hit_test_picks_the_edges_near_the_point() {
        let f = Rect::new(100.0, 100.0, 300.0, 200.0);
        assert_eq!(
            hit_test(f, Point::new(105.0, 150.0)),
            Edges {
                left: true,
                ..Edges::NONE
            }
        );
        assert_eq!(
            hit_test(f, Point::new(295.0, 195.0)),
            Edges {
                right: true,
                bottom: true,
                ..Edges::NONE
            }
        );
        assert_eq!(hit_test(f, Point::new(200.0, 150.0)), Edges::NONE);
        assert_eq!(hit_test(f, Point::new(200.0, 89.0)), Edges::NONE);
        assert_eq!(
            hit_test(f, Point::new(200.0, 92.0)),
            Edges {
                top: true,
                ..Edges::NONE
            }
        );
    }

    #[test]
    fn subtract_splits_into_bands() {
        let parts = subtract(
            Rect::new(-10.0, -10.0, 110.0, 110.0),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        );
        assert_eq!(parts.len(), 4);
        let area: f32 = parts.iter().map(|r| r.width() * r.height()).sum();
        assert_eq!(area, 120.0 * 120.0 - 100.0 * 100.0);
        assert!(
            subtract(
                Rect::new(0.0, 0.0, 10.0, 10.0),
                Rect::new(0.0, 0.0, 10.0, 10.0)
            )
            .is_empty()
        );
        assert_eq!(
            subtract(
                Rect::new(0.0, 0.0, 10.0, 10.0),
                Rect::new(20.0, 20.0, 30.0, 30.0)
            ),
            vec![Rect::new(0.0, 0.0, 10.0, 10.0)]
        );
    }

    #[test]
    fn amounts_grow_and_crop() {
        assert_eq!(
            amounts(Rect::new(-20.0, 10.0, 850.0, 590.0), 800, 600),
            (20, -10, 50, -10)
        );
        assert_eq!(amounts(IMAGE, 800, 600), (0, 0, 0, 0));
    }
}
