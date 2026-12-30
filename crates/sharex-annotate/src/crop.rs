//! The pending crop's handles (`CropAnnotation.Interaction`): eight resize handles around the rectangle and moving
//! the whole rectangle, kept inside the image and at least [`MIN_CROP_SIZE`] pixels.

use crate::geometry::{Point, Rect};

/// The smallest crop a handle drag leaves (`MinCropSize`).
pub const MIN_CROP_SIZE: f32 = 16.0;

/// A crop handle, or the inside of the crop rectangle, which moves it (`Crop_TopLeft` ... `Crop_Move`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CropHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Move,
}

impl CropHandle {
    /// The eight resize handles in `ShowCropHandles` order.
    pub const RESIZE: [CropHandle; 8] = [
        CropHandle::TopLeft,
        CropHandle::Top,
        CropHandle::TopRight,
        CropHandle::Right,
        CropHandle::BottomRight,
        CropHandle::Bottom,
        CropHandle::BottomLeft,
        CropHandle::Left,
    ];

    pub fn is_corner(self) -> bool {
        matches!(
            self,
            CropHandle::TopLeft
                | CropHandle::TopRight
                | CropHandle::BottomRight
                | CropHandle::BottomLeft
        )
    }

    /// Where the handle sits on `r`.
    pub fn position(self, r: Rect) -> Point {
        let (cx, cy) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
        match self {
            CropHandle::TopLeft => Point::new(r.left, r.top),
            CropHandle::Top => Point::new(cx, r.top),
            CropHandle::TopRight => Point::new(r.right, r.top),
            CropHandle::Right => Point::new(r.right, cy),
            CropHandle::BottomRight => Point::new(r.right, r.bottom),
            CropHandle::Bottom => Point::new(cx, r.bottom),
            CropHandle::BottomLeft => Point::new(r.left, r.bottom),
            CropHandle::Left => Point::new(r.left, cy),
            CropHandle::Move => Point::new(cx, cy),
        }
    }
}

fn clamp_safe(v: f32, min: f32, max: f32) -> f32 {
    if max < min { min } else { v.clamp(min, max) }
}

/// The crop rectangle after dragging `handle` from `start` to `current`, starting from `original`, in an image of
/// `width` x `height` (`CropAnnotation.ResizeBounds`).
pub fn resize_bounds(
    handle: CropHandle,
    start: Point,
    current: Point,
    original: Rect,
    width: f32,
    height: f32,
) -> Rect {
    let (mut left, mut top, mut right, mut bottom) =
        (original.left, original.top, original.right, original.bottom);
    let cx = clamp_safe(current.x, 0.0, width);
    let cy = clamp_safe(current.y, 0.0, height);
    match handle {
        CropHandle::TopLeft => {
            left = clamp_safe(cx, 0.0, right - MIN_CROP_SIZE);
            top = clamp_safe(cy, 0.0, bottom - MIN_CROP_SIZE);
        }
        CropHandle::Top => top = clamp_safe(cy, 0.0, bottom - MIN_CROP_SIZE),
        CropHandle::TopRight => {
            right = clamp_safe(cx, left + MIN_CROP_SIZE, width);
            top = clamp_safe(cy, 0.0, bottom - MIN_CROP_SIZE);
        }
        CropHandle::Right => right = clamp_safe(cx, left + MIN_CROP_SIZE, width),
        CropHandle::BottomRight => {
            right = clamp_safe(cx, left + MIN_CROP_SIZE, width);
            bottom = clamp_safe(cy, top + MIN_CROP_SIZE, height);
        }
        CropHandle::Bottom => bottom = clamp_safe(cy, top + MIN_CROP_SIZE, height),
        CropHandle::BottomLeft => {
            left = clamp_safe(cx, 0.0, right - MIN_CROP_SIZE);
            bottom = clamp_safe(cy, top + MIN_CROP_SIZE, height);
        }
        CropHandle::Left => left = clamp_safe(cx, 0.0, right - MIN_CROP_SIZE),
        CropHandle::Move => {
            let (w, h) = (original.width(), original.height());
            let new_left = clamp_safe(
                original.left + current.x - start.x,
                0.0,
                (width - w).max(0.0),
            );
            let new_top = clamp_safe(
                original.top + current.y - start.y,
                0.0,
                (height - h).max(0.0),
            );
            return Rect::new(new_left, new_top, new_left + w, new_top + h);
        }
    }
    left = clamp_safe(left, 0.0, width - MIN_CROP_SIZE);
    top = clamp_safe(top, 0.0, height - MIN_CROP_SIZE);
    right = clamp_safe(right, left + MIN_CROP_SIZE, width);
    bottom = clamp_safe(bottom, top + MIN_CROP_SIZE, height);
    Rect::new(
        left,
        top,
        left + (right - left).max(MIN_CROP_SIZE),
        top + (bottom - top).max(MIN_CROP_SIZE),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = Rect {
        left: 100.0,
        top: 100.0,
        right: 300.0,
        bottom: 200.0,
    };

    #[test]
    fn corners_and_edges_move_their_sides() {
        let s = Point::new(0.0, 0.0);
        assert_eq!(
            resize_bounds(
                CropHandle::TopLeft,
                s,
                Point::new(50.0, 60.0),
                R,
                800.0,
                600.0
            ),
            Rect::new(50.0, 60.0, 300.0, 200.0)
        );
        assert_eq!(
            resize_bounds(
                CropHandle::Right,
                s,
                Point::new(350.0, 999.0),
                R,
                800.0,
                600.0
            ),
            Rect::new(100.0, 100.0, 350.0, 200.0)
        );
        assert_eq!(
            resize_bounds(
                CropHandle::Bottom,
                s,
                Point::new(0.0, 250.0),
                R,
                800.0,
                600.0
            ),
            Rect::new(100.0, 100.0, 300.0, 250.0)
        );
    }

    #[test]
    fn sides_stay_in_the_image_and_keep_the_minimum_size() {
        let s = Point::new(0.0, 0.0);
        // Past the opposite side: stops 16px short of it.
        assert_eq!(
            resize_bounds(CropHandle::Left, s, Point::new(400.0, 0.0), R, 800.0, 600.0),
            Rect::new(284.0, 100.0, 300.0, 200.0)
        );
        // Outside the image: clamped to it.
        assert_eq!(
            resize_bounds(
                CropHandle::BottomRight,
                s,
                Point::new(900.0, 700.0),
                R,
                800.0,
                600.0
            ),
            Rect::new(100.0, 100.0, 800.0, 600.0)
        );
        assert_eq!(
            resize_bounds(
                CropHandle::TopLeft,
                s,
                Point::new(-50.0, -50.0),
                R,
                800.0,
                600.0
            ),
            Rect::new(0.0, 0.0, 300.0, 200.0)
        );
    }

    #[test]
    fn move_keeps_the_size_inside_the_image() {
        let r = resize_bounds(
            CropHandle::Move,
            Point::new(150.0, 150.0),
            Point::new(1000.0, 120.0),
            R,
            800.0,
            600.0,
        );
        assert_eq!(r, Rect::new(600.0, 70.0, 800.0, 170.0));
        let r = resize_bounds(
            CropHandle::Move,
            Point::new(150.0, 150.0),
            Point::new(0.0, -500.0),
            R,
            800.0,
            600.0,
        );
        assert_eq!(r, Rect::new(0.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn handle_positions() {
        assert_eq!(CropHandle::Top.position(R), Point::new(200.0, 100.0));
        assert_eq!(CropHandle::BottomLeft.position(R), Point::new(100.0, 200.0));
        assert!(CropHandle::TopRight.is_corner() && !CropHandle::Left.is_corner());
    }
}
