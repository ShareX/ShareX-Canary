//! Region Capture's selection model, without any UI: region shapes (`CaptureRegion`), pixel rectangles
//! (`RegionSelectionOverlay.CreatePixelRectangle`), resize nodes (`SelectionResizeNode`), the parts of the screen left
//! to dim (`GetUncoveredRectangles`), the magnifier's wheel actions and the custom info text.

use sharex_capture::PixelRect;

/// `RegionCaptureOptions.MinimumSize`.
pub const MINIMUM_SIZE: f64 = 5.0;
/// How far the pointer moves from the press on a hovered window before a new region is drawn instead.
pub const PENDING_HOVER_DISTANCE: f64 = 4.0;

pub const MAGNIFIER_SIZE_MINIMUM: u32 = 50;
pub const MAGNIFIER_SIZE_MAXIMUM: u32 = 500;
pub const MAGNIFIER_PIXEL_COUNT_MINIMUM: u32 = 3;
pub const MAGNIFIER_PIXEL_COUNT_MAXIMUM: u32 = 35;
pub const MAGNIFIER_PIXEL_SIZE_MINIMUM: u32 = 3;
pub const MOVE_SPEED_MINIMUM: i32 = 1;
pub const MOVE_SPEED_MAXIMUM: i32 = 10;

/// A point in image pixels (of the composed virtual screen).
pub type PointD = (f64, f64);

/// An `Avalonia.Rect` in image pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectD {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RectD {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    pub fn from_pixel(r: PixelRect) -> Self {
        Self::new(r.x as f64, r.y as f64, r.width as f64, r.height as f64)
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn center(&self) -> PointD {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// `IsValid`: a positive area.
    pub fn is_valid(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    /// `Rect.Contains`: right and bottom edges included, as Avalonia does.
    pub fn contains(&self, (x, y): PointD) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    /// `RegionSelectionOverlay.Intersect`: empty when they do not overlap.
    pub fn intersect(&self, other: &RectD) -> RectD {
        let l = self.x.max(other.x);
        let t = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        if r > l && b > t {
            RectD::new(l, t, r - l, b - t)
        } else {
            RectD::default()
        }
    }

    pub fn union(&self, other: &RectD) -> RectD {
        let l = self.x.min(other.x);
        let t = self.y.min(other.y);
        RectD::new(l, t, self.right().max(other.right()) - l, self.bottom().max(other.bottom()) - t)
    }

    pub fn offset(&self, dx: f64, dy: f64) -> RectD {
        RectD::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    /// The whole pixels the rectangle covers, inside an image of `size` (`Complete`: floor the left and top, ceil
    /// the right and bottom, at least one pixel).
    pub fn to_pixels(&self, (w, h): (i32, i32)) -> PixelRect {
        let left = (self.x.floor() as i32).clamp(0, w - 1);
        let top = (self.y.floor() as i32).clamp(0, h - 1);
        let right = (self.right().ceil() as i32).clamp(left + 1, w);
        let bottom = (self.bottom().ceil() as i32).clamp(top + 1, h);
        PixelRect { x: left, y: top, width: (right - left) as u32, height: (bottom - top) as u32 }
    }
}

/// The shape that a region capture tool selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegionShape {
    #[default]
    Rectangle,
    Ellipse,
    Freehand,
}

/// A selected region in image pixels. `bounds` is what is captured; an ellipse is inscribed in it and a freehand
/// region is the polygon through `points` (`CaptureRegion`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CaptureRegion {
    pub shape: RegionShape,
    pub bounds: RectD,
    pub points: Vec<PointD>,
}

impl CaptureRegion {
    pub fn new(shape: RegionShape, bounds: RectD) -> Self {
        Self { shape, bounds, points: Vec::new() }
    }

    pub fn rectangle(bounds: RectD) -> Self {
        Self::new(RegionShape::Rectangle, bounds)
    }

    pub fn freehand(points: Vec<PointD>) -> Self {
        Self { shape: RegionShape::Freehand, bounds: bounds_of(&points), points }
    }

    pub fn is_rectangle(&self) -> bool {
        self.shape == RegionShape::Rectangle
    }

    /// `HasValidSelection`: at least the minimum size, and a freehand region needs three points.
    pub fn is_valid_selection(&self) -> bool {
        self.bounds.width >= MINIMUM_SIZE
            && self.bounds.height >= MINIMUM_SIZE
            && (self.shape != RegionShape::Freehand || self.points.len() >= 3)
    }

    pub fn contains(&self, p: PointD) -> bool {
        if !self.bounds.contains(p) {
            return false;
        }
        match self.shape {
            RegionShape::Ellipse => {
                let (cx, cy) = self.bounds.center();
                let dx = (p.0 - cx) / (self.bounds.width / 2.0);
                let dy = (p.1 - cy) / (self.bounds.height / 2.0);
                dx * dx + dy * dy <= 1.0
            }
            RegionShape::Freehand => self.points.len() >= 3 && polygon_contains(&self.points, p),
            RegionShape::Rectangle => true,
        }
    }

    /// The region moved by the offset; a freehand region moves its points with its bounds.
    pub fn offset(&self, dx: f64, dy: f64) -> CaptureRegion {
        CaptureRegion { shape: self.shape, bounds: self.bounds.offset(dx, dy), points: self.points.iter().map(|(x, y)| (x + dx, y + dy)).collect() }
    }

    /// The region with `bounds` in place of its own. It does not clip: `RegionCapture::set_selection` does
    /// (`SetSelection`).
    pub fn with_bounds(&self, bounds: RectD) -> CaptureRegion {
        CaptureRegion { shape: self.shape, bounds, points: self.points.clone() }
    }
}

/// `CaptureRegion.GetBounds`.
pub fn bounds_of(points: &[PointD]) -> RectD {
    if points.is_empty() {
        return RectD::default();
    }
    let (mut l, mut t, mut r, mut b) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in points {
        l = l.min(x);
        t = t.min(y);
        r = r.max(x);
        b = b.max(y);
    }
    RectD::new(l, t, r - l, b - t)
}

/// Even-odd rule, matching the fill of the outline and of the captured image.
fn polygon_contains(points: &[PointD], (px, py): PointD) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (ax, ay) = points[i];
        let (bx, by) = points[j];
        if (ay > py) != (by > py) && px < (bx - ax) * (py - ay) / (by - ay) + ax {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// `GetPixel`: pointer positions are whole physical pixels with floating point noise from the DPI transform, so they
/// are rounded, not floored.
fn pixel(position: f64, size: f64) -> f64 {
    position.round().clamp(0.0, (size - 1.0).max(0.0))
}

/// `CreatePixelRectangle`: both corner pixels are part of the result, so the first to the last pixel of a 1920x1080
/// surface is 1920x1080.
pub fn pixel_rect(first: PointD, second: PointD, (w, h): (f64, f64)) -> RectD {
    let (fx, fy) = (pixel(first.0, w), pixel(first.1, h));
    let (sx, sy) = (pixel(second.0, w), pixel(second.1, h));
    RectD::new(fx.min(sx), fy.min(sy), (sx - fx).abs() + 1.0, (sy - fy).abs() + 1.0)
}

/// `CreateSelectionRectangle`: with `square`, the largest square towards the pointer that stays on the image.
pub fn selection_rect(first: PointD, second: PointD, size: (f64, f64), square: bool) -> RectD {
    if !square {
        return pixel_rect(first, second, size);
    }
    let dx = second.0 - first.0;
    let dy = second.1 - first.1;
    let side = dx.abs().max(dy.abs());
    let available_w = if dx < 0.0 { first.0 } else { size.0 - 1.0 - first.0 };
    let available_h = if dy < 0.0 { first.1 } else { size.1 - 1.0 - first.1 };
    let side = side.min(available_w.min(available_h)).max(0.0);
    let constrained = (first.0 + if dx < 0.0 { -side } else { side }, first.1 + if dy < 0.0 { -side } else { side });
    pixel_rect(first, constrained, size)
}

/// `SelectionResizeNodeKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeNode {
    TopLeft,
    TopCenter,
    TopRight,
    RightCenter,
    BottomRight,
    BottomCenter,
    BottomLeft,
    LeftCenter,
}

impl ResizeNode {
    pub const ALL: [ResizeNode; 8] = [
        ResizeNode::TopLeft,
        ResizeNode::TopCenter,
        ResizeNode::TopRight,
        ResizeNode::RightCenter,
        ResizeNode::BottomRight,
        ResizeNode::BottomCenter,
        ResizeNode::BottomLeft,
        ResizeNode::LeftCenter,
    ];

    /// `GetPosition`.
    pub fn position(self, r: &RectD) -> PointD {
        let (cx, cy) = r.center();
        match self {
            ResizeNode::TopLeft => (r.x, r.y),
            ResizeNode::TopCenter => (cx, r.y),
            ResizeNode::TopRight => (r.right(), r.y),
            ResizeNode::RightCenter => (r.right(), cy),
            ResizeNode::BottomRight => (r.right(), r.bottom()),
            ResizeNode::BottomCenter => (cx, r.bottom()),
            ResizeNode::BottomLeft => (r.x, r.bottom()),
            ResizeNode::LeftCenter => (r.x, cy),
        }
    }

    fn direction(self) -> (i32, i32) {
        match self {
            ResizeNode::TopLeft => (-1, -1),
            ResizeNode::TopCenter => (0, -1),
            ResizeNode::TopRight => (1, -1),
            ResizeNode::RightCenter => (1, 0),
            ResizeNode::BottomRight => (1, 1),
            ResizeNode::BottomCenter => (0, 1),
            ResizeNode::BottomLeft => (-1, 1),
            ResizeNode::LeftCenter => (-1, 0),
        }
    }

    /// `SelectionResizeNode.Resize` with a minimum size of one pixel: the opposite edge stays put.
    pub fn resize(self, r: &RectD, (dx, dy): PointD) -> RectD {
        let (h, v) = self.direction();
        let (mut left, mut top, mut width, mut height) = (r.x, r.y, r.width, r.height);
        if h > 0 {
            width = (width + dx).max(1.0);
        } else if h < 0 {
            let change = (width - 1.0).min(dx);
            left += change;
            width -= change;
        }
        if v > 0 {
            height = (height + dy).max(1.0);
        } else if v < 0 {
            let change = (height - 1.0).min(dy);
            top += change;
            height -= change;
        }
        RectD::new(left, top, width, height)
    }
}

/// The regions of `clear` that reach into `area` (the box of the ellipse and freehand regions), rectangles cut to it,
/// to cut out of the dim over `area` as one even-odd path; `None` when two of them overlap, as the overlap would
/// be dimmed again.
pub fn dim_holes(clear: &[CaptureRegion], area: RectD) -> Option<Vec<CaptureRegion>> {
    let holes: Vec<CaptureRegion> = clear
        .iter()
        .filter_map(|r| {
            let b = if r.is_rectangle() { r.bounds.intersect(&area) } else { r.bounds };
            (b.is_valid() && b.intersect(&area).is_valid()).then(|| r.with_bounds(b))
        })
        .collect();
    let overlap = holes.iter().enumerate().any(|(i, a)| holes[i + 1..].iter().any(|b| a.bounds.intersect(&b.bounds).is_valid()));
    (!overlap).then_some(holes)
}

/// `GetUncoveredRectangles`: the part of `surface` that none of `covered` overlap, as rectangles, so overlapping
/// regions are never dimmed twice or left with dimmed seams.
pub fn uncovered_rects(surface: RectD, covered: &[RectD]) -> Vec<RectD> {
    let regions: Vec<RectD> = covered.iter().map(|r| r.intersect(&surface)).filter(RectD::is_valid).collect();
    if regions.is_empty() {
        return vec![surface];
    }
    let mut columns: Vec<f64> = vec![surface.x, surface.right()];
    for r in &regions {
        columns.push(r.x);
        columns.push(r.right());
    }
    columns.sort_by(f64::total_cmp);
    columns.dedup();
    let mut result = Vec::new();
    for pair in columns.windows(2) {
        let (left, right) = (pair[0], pair[1]);
        if right <= left {
            continue;
        }
        let mut spans: Vec<(f64, f64)> = regions.iter().filter(|r| r.x <= left && r.right() >= right).map(|r| (r.y, r.bottom())).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut y = surface.y;
        for (top, bottom) in spans {
            if top > y {
                result.push(RectD::new(left, y, right - left, top - y));
            }
            y = y.max(bottom);
        }
        if surface.bottom() > y {
            result.push(RectD::new(left, y, right - left, surface.bottom() - y));
        }
    }
    result
}

/// `NormalizeMagnifierPixelCount`: odd, within the limits, and leaving at least three physical pixels per cell.
pub fn normalize_magnifier_pixel_count(requested: i32, magnifier_size: u32, scale: f32) -> u32 {
    let size = magnifier_size.clamp(MAGNIFIER_SIZE_MINIMUM, MAGNIFIER_SIZE_MAXIMUM) as f32;
    let size_limited = (size * scale.max(1.0) / MAGNIFIER_PIXEL_SIZE_MINIMUM as f32).floor() as i32;
    let mut maximum = size_limited.clamp(MAGNIFIER_PIXEL_COUNT_MINIMUM as i32, MAGNIFIER_PIXEL_COUNT_MAXIMUM as i32);
    if maximum % 2 == 0 {
        maximum -= 1;
    }
    let mut count = requested.clamp(MAGNIFIER_PIXEL_COUNT_MINIMUM as i32, maximum);
    if count % 2 == 0 {
        count = if count < maximum { count + 1 } else { count - 1 };
    }
    count as u32
}

/// What the mouse wheel did to the magnifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagnifierChange {
    /// The new size and pixel count.
    Set { size: u32, pixel_count: u32 },
    /// Shrinking past the smallest size hides the magnifier for this capture.
    Hide,
    Unchanged,
}

/// `ResizeMagnifier`: keeps each magnified pixel the same size and grows or shrinks the magnifier around more or fewer
/// pixels.
pub fn resize_magnifier(size: u32, pixel_count: u32, grow: bool) -> MagnifierChange {
    let current_size = size.clamp(MAGNIFIER_SIZE_MINIMUM, MAGNIFIER_SIZE_MAXIMUM) as i32;
    let current_count = pixel_count.max(1) as i32;
    let count = current_count + if grow { 2 } else { -2 };
    let new_size = (current_size as f64 / current_count as f64 * count as f64).round() as i32;
    if new_size < MAGNIFIER_SIZE_MINIMUM as i32 && current_size == MAGNIFIER_SIZE_MINIMUM as i32 {
        return MagnifierChange::Hide;
    }
    let new_size = new_size.clamp(MAGNIFIER_SIZE_MINIMUM as i32, MAGNIFIER_SIZE_MAXIMUM as i32);
    if new_size == current_size {
        return MagnifierChange::Unchanged;
    }
    // Past the pixel count limits the frame still resizes, and the pixels scale with it.
    let pixel_count = count.clamp(MAGNIFIER_PIXEL_COUNT_MINIMUM as i32, MAGNIFIER_PIXEL_COUNT_MAXIMUM as i32) as u32;
    MagnifierChange::Set { size: new_size as u32, pixel_count }
}

/// `ZoomMagnifier`: keeps the magnifier the same size and shows fewer (zoom in) or more pixels.
pub fn zoom_magnifier(size: u32, pixel_count: u32, zoom_in: bool, scale: f32) -> u32 {
    let current = normalize_magnifier_pixel_count(pixel_count as i32, size, scale) as i32;
    normalize_magnifier_pixel_count(current + if zoom_in { -2 } else { 2 }, size, scale)
}

/// `ClassicRulerOverlayControl.DrawTicks`: 1px ruler ticks along every edge of the selection, 5px long every 10px
/// and 15px long every 100px. A tick size is skipped when the selection is smaller than it.
pub fn ruler_ticks(r: RectD) -> Vec<RectD> {
    let mut ticks = Vec::new();
    for (size, step) in [(5.0, 10.0), (15.0, 100.0)] {
        if r.width < size || r.height < size {
            continue;
        }
        let mut i = 1.0;
        while i * step < r.width {
            let x = r.x + i * step;
            ticks.push(RectD::new(x, r.y, 1.0, size));
            ticks.push(RectD::new(x, r.bottom() - size, 1.0, size));
            i += 1.0;
        }
        let mut i = 1.0;
        while i * step < r.height {
            let y = r.y + i * step;
            ticks.push(RectD::new(r.x, y, size, 1.0));
            ticks.push(RectD::new(r.right() - size, y, size, 1.0));
            i += 1.0;
        }
    }
    ticks
}

/// `ClassicRulerOverlayControl.HandleKeyDown` with a selection: the arrow keys move it, with Ctrl they resize it
/// from the bottom-right corner and with Alt from the top-left corner. It stays on the image and at least 1px.
pub fn ruler_key_rect(r: RectD, (dx, dy): PointD, control: bool, alt: bool, (w, h): (f64, f64)) -> RectD {
    let clamp = |l: f64, t: f64, right: f64, bottom: f64| {
        let l = l.clamp(0.0, (w - 1.0).max(0.0));
        let t = t.clamp(0.0, (h - 1.0).max(0.0));
        let right = right.clamp(l + 1.0, w.max(l + 1.0));
        let bottom = bottom.clamp(t + 1.0, h.max(t + 1.0));
        RectD::new(l, t, right - l, bottom - t)
    };
    if control {
        clamp(r.x, r.y, r.x + (r.width + dx).max(1.0), r.y + (r.height + dy).max(1.0))
    } else if alt {
        clamp((r.x + dx).min(r.right() - 1.0), (r.y + dy).min(r.bottom() - 1.0), r.right(), r.bottom())
    } else {
        let (rw, rh) = (r.width.min(w), r.height.min(h));
        RectD::new((r.x + dx).clamp(0.0, w - rw), (r.y + dy).clamp(0.0, h - rh), rw, rh)
    }
}

/// `ClassicRulerOverlayControl.GetSelectionText` for a rectangle in desktop pixels: its corners, size, area,
/// perimeter, and the length and angle of its diagonal.
pub fn ruler_text(r: PixelRect) -> String {
    use sharex_l10n::{tools as t, tr};
    let (x, y) = (r.x as i64, r.y as i64);
    let (width, height) = (r.width as i64, r.height as i64);
    let (right, bottom) = (x + width - 1, y + height - 1);
    let (dx, dy) = ((right - x) as f64, (bottom - y) as f64);
    let distance = (dx * dx + dy * dy).sqrt();
    let angle = dy.atan2(dx).to_degrees();
    let line = |key, args: &[String]| net_format(tr(key), args);
    [
        line(t::ClassicRulerOverlayControl_Position, &[x.to_string(), y.to_string(), right.to_string(), bottom.to_string()]),
        line(t::ClassicRulerOverlayControl_Size, &[width.to_string(), height.to_string(), (width * height).to_string(), (2 * (width + height)).to_string()]),
        line(t::ClassicRulerOverlayControl_Distance, &[format!("{distance:.2}"), format!("{angle:.2}")]),
    ]
    .join("\n")
}

/// `string.Format` for the ruler's strings: `{n}` and `{n:format}` become `args[n]`, already formatted.
fn net_format(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let index = after.find('}').and_then(|end| {
            let spec = &after[..end];
            let digits = spec.split(':').next().unwrap_or("");
            digits.parse::<usize>().ok().filter(|i| *i < args.len()).map(|i| (i, end))
        });
        match index {
            Some((i, end)) => {
                out.push_str(&args[i]);
                rest = &after[end + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dim_holes_cut_rectangles_to_the_area_and_refuse_overlaps() {
        let left = CaptureRegion::new(RegionShape::Ellipse, RectD::new(100.0, 100.0, 200.0, 120.0));
        let right = CaptureRegion::new(RegionShape::Ellipse, RectD::new(320.0, 100.0, 60.0, 60.0));
        let area = left.bounds.union(&right.bounds);
        // A rectangle reaching into the gap between the ellipses from above is cut to the area; one only touching the
        // area's edge, or outside it, is left out.
        let reaching = CaptureRegion::rectangle(RectD::new(305.0, 50.0, 10.0, 100.0));
        let touching = CaptureRegion::rectangle(RectD::new(380.0, 100.0, 50.0, 50.0));
        let outside = CaptureRegion::rectangle(RectD::new(500.0, 400.0, 10.0, 10.0));
        let holes = dim_holes(&[reaching, touching, outside, left.clone(), right.clone()], area).unwrap();
        assert_eq!(holes.iter().map(|h| (h.shape, h.bounds)).collect::<Vec<_>>(), vec![
            (RegionShape::Rectangle, RectD::new(305.0, 100.0, 10.0, 50.0)),
            (RegionShape::Ellipse, left.bounds),
            (RegionShape::Ellipse, right.bounds),
        ]);
        // A rectangle in an ellipse's box, or two ellipses whose boxes overlap, can't share one even-odd path.
        let inside = CaptureRegion::rectangle(RectD::new(150.0, 150.0, 20.0, 20.0));
        assert!(dim_holes(&[left.clone(), inside], left.bounds).is_none());
        let crossing = CaptureRegion::new(RegionShape::Ellipse, RectD::new(250.0, 180.0, 100.0, 100.0));
        assert!(dim_holes(&[left.clone(), crossing.clone()], left.bounds.union(&crossing.bounds)).is_none());
    }

    #[test]
    fn ruler_ticks_every_10_and_100_pixels() {
        let ticks = ruler_ticks(RectD::new(10.0, 20.0, 205.0, 30.0));
        let short: Vec<_> = ticks.iter().filter(|t| t.width == 1.0 && t.height == 5.0).collect();
        // x = 20, 30, ..., 210 on the top and bottom edges.
        assert_eq!(short.len(), 20 * 2);
        assert_eq!(*short[0], RectD::new(20.0, 20.0, 1.0, 5.0));
        assert_eq!(*short[1], RectD::new(20.0, 45.0, 1.0, 5.0));
        let long: Vec<_> = ticks.iter().filter(|t| t.width == 1.0 && t.height == 15.0).collect();
        assert_eq!(long.iter().map(|t| t.x).collect::<Vec<_>>(), vec![110.0, 110.0, 210.0, 210.0]);
        // The left and right edges: y = 30, 40 (50 is the bottom edge), no long ones.
        assert_eq!(ticks.iter().filter(|t| t.height == 1.0).count(), 2 * 2);
        // Smaller than a tick: no ticks of that size.
        assert!(ruler_ticks(RectD::new(0.0, 0.0, 200.0, 4.0)).is_empty());
        assert!(ruler_ticks(RectD::new(0.0, 0.0, 200.0, 10.0)).iter().all(|t| t.width == 1.0 && t.height == 5.0 || t.height == 1.0));
    }

    #[test]
    fn ruler_keys_move_and_resize_on_the_image() {
        let r = RectD::new(10.0, 10.0, 50.0, 40.0);
        let size = (100.0, 100.0);
        assert_eq!(ruler_key_rect(r, (10.0, -1.0), false, false, size), RectD::new(20.0, 9.0, 50.0, 40.0));
        assert_eq!(ruler_key_rect(r, (100.0, 100.0), false, false, size), RectD::new(50.0, 60.0, 50.0, 40.0));
        // Ctrl: the bottom-right corner, never below 1px or past the image.
        assert_eq!(ruler_key_rect(r, (1.0, -10.0), true, false, size), RectD::new(10.0, 10.0, 51.0, 30.0));
        assert_eq!(ruler_key_rect(r, (-100.0, 100.0), true, false, size), RectD::new(10.0, 10.0, 1.0, 90.0));
        // Alt: the top-left corner, stopping 1px before the right and bottom edges.
        assert_eq!(ruler_key_rect(r, (-1.0, 10.0), false, true, size), RectD::new(9.0, 20.0, 51.0, 30.0));
        assert_eq!(ruler_key_rect(r, (100.0, -100.0), false, true, size), RectD::new(59.0, 0.0, 1.0, 50.0));
    }

    #[test]
    fn ruler_text_measures_the_rectangle() {
        let text = ruler_text(PixelRect { x: -10, y: 20, width: 4, height: 5 });
        assert_eq!(
            text,
            "X: -10 | Y: 20 | Right: -7 | Bottom: 24\nWidth: 4 px | Height: 5 px | Area: 20 px | Perimeter: 18 px\nDistance: 5.00 px | Angle: 53.13°"
        );
    }

    #[test]
    fn net_format_fills_indexed_placeholders() {
        let args = ["a".to_string(), "b".to_string()];
        assert_eq!(net_format("{1} {0:0.00} {0}", &args), "b a a");
        assert_eq!(net_format("{2} {x} {", &args), "{2} {x} {");
    }

    #[test]
    fn pixel_rectangles_include_both_corners_and_clamp() {
        assert_eq!(pixel_rect((0.0, 0.0), (1919.0, 1079.0), (1920.0, 1080.0)), RectD::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(pixel_rect((10.4, 10.6), (5.0, 2000.0), (100.0, 100.0)), RectD::new(5.0, 11.0, 6.0, 89.0));
    }

    #[test]
    fn square_selection_stays_on_the_image() {
        let r = selection_rect((90.0, 10.0), (200.0, 30.0), (100.0, 100.0), true);
        assert_eq!(r, RectD::new(90.0, 10.0, 10.0, 10.0));
        let r = selection_rect((50.0, 50.0), (40.0, 20.0), (100.0, 100.0), true);
        assert_eq!(r, RectD::new(20.0, 20.0, 31.0, 31.0));
    }

    #[test]
    fn shapes_contain_points() {
        let e = CaptureRegion::new(RegionShape::Ellipse, RectD::new(0.0, 0.0, 100.0, 50.0));
        assert!(e.contains((50.0, 25.0)));
        assert!(!e.contains((2.0, 2.0)));
        let f = CaptureRegion::freehand(vec![(0.0, 0.0), (100.0, 0.0), (0.0, 100.0)]);
        assert_eq!(f.bounds, RectD::new(0.0, 0.0, 100.0, 100.0));
        assert!(f.contains((10.0, 10.0)));
        assert!(!f.contains((90.0, 90.0)));
        let moved = f.offset(5.0, 5.0);
        assert_eq!(moved.points[1], (105.0, 5.0));
        assert_eq!(moved.bounds.x, 5.0);
        assert!(!CaptureRegion::freehand(vec![(0.0, 0.0), (10.0, 10.0)]).is_valid_selection());
        assert!(!CaptureRegion::rectangle(RectD::new(0.0, 0.0, 4.0, 10.0)).is_valid_selection());
    }

    #[test]
    fn resize_nodes_keep_the_opposite_edge() {
        let r = RectD::new(10.0, 10.0, 100.0, 50.0);
        assert_eq!(ResizeNode::BottomRight.position(&r), (110.0, 60.0));
        assert_eq!(ResizeNode::TopCenter.position(&r), (60.0, 10.0));
        assert_eq!(ResizeNode::TopLeft.resize(&r, (20.0, 5.0)), RectD::new(30.0, 15.0, 80.0, 45.0));
        // Past the opposite edge it stops at one pixel.
        assert_eq!(ResizeNode::LeftCenter.resize(&r, (500.0, 0.0)), RectD::new(109.0, 10.0, 1.0, 50.0));
        assert_eq!(ResizeNode::BottomCenter.resize(&r, (99.0, -100.0)), RectD::new(10.0, 10.0, 100.0, 1.0));
    }

    #[test]
    fn uncovered_rectangles_tile_the_rest_of_the_surface() {
        let surface = RectD::new(0.0, 0.0, 100.0, 100.0);
        let covered = [RectD::new(10.0, 10.0, 30.0, 30.0), RectD::new(20.0, 20.0, 30.0, 30.0)];
        let rest = uncovered_rects(surface, &covered);
        let area: f64 = rest.iter().map(|r| r.width * r.height).sum();
        // 10000 - (900 + 900 - 400 overlap).
        assert_eq!(area, 10000.0 - 1400.0);
        for r in &rest {
            for c in &covered {
                assert!(!r.intersect(c).is_valid());
            }
        }
        assert_eq!(uncovered_rects(surface, &[]), vec![surface]);
    }

    #[test]
    fn to_pixels_floors_and_ceils_within_the_image() {
        assert_eq!(RectD::new(1.5, 2.5, 3.2, 1.0).to_pixels((100, 100)), PixelRect { x: 1, y: 2, width: 4, height: 2 });
        assert_eq!(RectD::new(98.0, 98.0, 10.0, 10.0).to_pixels((100, 100)), PixelRect { x: 98, y: 98, width: 2, height: 2 });
    }

    #[test]
    fn magnifier_wheel_actions() {
        assert_eq!(normalize_magnifier_pixel_count(15, 150, 1.0), 15);
        assert_eq!(normalize_magnifier_pixel_count(16, 150, 1.0), 17);
        // 50 logical pixels at 100% leave room for 16 cells of 3 pixels: 15 is the odd maximum.
        assert_eq!(normalize_magnifier_pixel_count(35, 50, 1.0), 15);
        assert_eq!(resize_magnifier(150, 15, true), MagnifierChange::Set { size: 170, pixel_count: 17 });
        assert_eq!(resize_magnifier(150, 15, false), MagnifierChange::Set { size: 130, pixel_count: 13 });
        assert_eq!(resize_magnifier(50, 5, false), MagnifierChange::Hide);
        assert_eq!(resize_magnifier(500, 35, true), MagnifierChange::Unchanged);
        assert_eq!(zoom_magnifier(150, 15, true, 1.0), 13);
        assert_eq!(zoom_magnifier(150, 15, false, 1.0), 17);
    }
}
