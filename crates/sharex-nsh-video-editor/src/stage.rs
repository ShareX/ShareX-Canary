//! The stage's logic: what the handles on the selected clip are and what dragging them does.

use sharex_video_editor::model::{Clip, Content, Id, Placement, ZOOMS};
use sharex_video_editor::scene;
use sharex_video_editor::time::Time;

use crate::editor::VideoEditor;

/// Half a handle's side, and how near the pointer must be to it.
pub(crate) const HANDLE: f32 = 5.0;
const REACH: f32 = 10.0;
/// How far above the clip its turning handle is, or below its upper edge where there is no room above.
const TURN_ARM: f32 = 26.0;
/// How near the middle or an edge of the canvas a moved clip must come to catch on it, in pixels.
const CATCH: f64 = 7.0;

/// The least and most a picture can be scaled on the stage.
pub const SCALES: (f64, f64) = (0.05, 8.0);
/// How far a picture's middle can be from the canvas's, in canvas widths and heights.
pub const FARTHEST: f64 = 2.0;
/// The least a zoom that does anything moves in.
pub const LEAST_ZOOM: f64 = 1.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grip {
    Move,
    /// A corner: the picture grows and shrinks around its middle.
    Scale,
    /// A corner of a box whose sides change one by one: the opposite corner stays.
    Corner { opposite: (f64, f64) },
    /// One end of a line; the other stays. True for the end it points to.
    End { other: (f64, f64), tip: bool },
    Turn,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct StageDrag {
    clip: Id,
    grip: Grip,
    /// Where it began, in pixels of the picture, and the clip's place then.
    from: (f64, f64),
    before: Staged,
}

#[derive(Default)]
pub(crate) struct Stage {
    /// The size the picture was last drawn at.
    pub area: (f64, f64),
    drag: Option<StageDrag>,
    /// Where the lines through the canvas's middle are that a moved clip caught on: x and y of the picture, 0 to 1.
    pub guides: (Option<f64>, Option<f64>),
}

/// What the handles of a clip change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Handles {
    /// Corners that scale, and a turn.
    Picture,
    /// Corners that change each side, and a turn.
    Box,
    /// The two ends of a line.
    Line,
    /// Corners that scale, for the frame of a zoom.
    Frame,
}

/// The selected clip on the stage, in pixels of the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Staged {
    pub clip: Id,
    pub handles: Handles,
    placement: Placement,
    center: (f64, f64),
    /// With the room its picture has around a shape.
    size: (f64, f64),
    rotation: f64,
    /// How much larger a zoom shows it.
    view: f64,
}

/// A clip's corners and turning handle, in pixels of the picture.
pub(crate) struct Outline {
    pub corners: [(f64, f64); 4],
    pub turn: Option<(f64, f64)>,
    pub middle: (f64, f64),
    /// The ends of a line, in place of the corners.
    pub ends: Option<[(f64, f64); 2]>,
}

/// The outline of a clip on a picture of `area` pixels.
pub(crate) fn outline(s: &Staged, area: (f64, f64)) -> Outline {
    let (sin, cos) = s.rotation.to_radians().sin_cos();
    let at = |dx: f64, dy: f64| (s.center.0 + dx * cos - dy * sin, s.center.1 + dx * sin + dy * cos);
    let (w, h) = (s.size.0 / 2.0, s.size.1 / 2.0);
    // The picture fills the stage: a handle beside it could not be reached.
    let (arm, reach) = (f64::from(TURN_ARM), f64::from(HANDLE));
    let above = at(0.0, -h - arm);
    let fits = (reach..=area.0 - reach).contains(&above.0) && (reach..=area.1 - reach).contains(&above.1);
    let turn = if fits { above } else { at(0.0, -h + arm.min(h * 0.6)) };
    Outline {
        corners: [at(-w, -h), at(w, -h), at(w, h), at(-w, h)],
        turn: matches!(s.handles, Handles::Picture | Handles::Box).then_some(turn),
        middle: s.center,
        ends: (s.handles == Handles::Line).then(|| [at(-w, 0.0), at(w, 0.0)]),
    }
}

/// The clip's place with its middle moved to (`x`, `y`) in canvas widths and heights, caught on the canvas's middle when
/// near. Gives whether it caught, across and down. `canvas` is the canvas's size in pixels, as a zoom shows it.
fn moved(before: &Placement, x: f64, y: f64, canvas: (f64, f64)) -> (Placement, (bool, bool)) {
    let catch = |v: f64, size: f64| if (v * size).abs() < CATCH { (0.0, true) } else { (v, false) };
    let ((x, across), (y, down)) = (catch(x, canvas.0), catch(y, canvas.1));
    (Placement { x: x.clamp(-FARTHEST, FARTHEST), y: y.clamp(-FARTHEST, FARTHEST), ..*before }, (across, down))
}

/// Degrees from -180 to 180, caught on the quarters when near.
fn caught(degrees: f64) -> f64 {
    let d = (degrees + 180.0).rem_euclid(360.0) - 180.0;
    let quarter = (d / 90.0).round() * 90.0;
    let d = if (d - quarter).abs() < 3.0 { quarter } else { d };
    if d == -180.0 { 180.0 } else { d }
}

/// [`caught`], in whole degrees.
fn turned(degrees: f64) -> f64 {
    let d = caught(degrees).round();
    if d == -180.0 { 180.0 } else { d }
}

/// The middle, length and turn of a line with one end dragged to `at`, `tip` when it is the end it points to. The `other`
/// end stays exactly where it is, also when the turn catches or the line can't get shorter.
fn stretched(other: (f64, f64), at: (f64, f64), tip: bool, shortest: f64) -> ((f64, f64), f64, f64) {
    let way = if tip { 1.0 } else { -1.0 };
    let (dx, dy) = ((at.0 - other.0) * way, (at.1 - other.1) * way);
    let (length, rotation) = (dx.hypot(dy).max(shortest), caught(dy.atan2(dx).to_degrees()));
    let (sin, cos) = rotation.to_radians().sin_cos();
    let half = length / 2.0 * way;
    ((other.0 + cos * half, other.1 + sin * half), length, rotation)
}

impl Stage {
    /// Forgets the pointer.
    pub fn let_go(&mut self) {
        (self.drag, self.guides) = (None, (None, None));
    }
}

impl VideoEditor {
    /// The time of the picture on the stage: the pointer's on the timeline, or the playhead's.
    pub(crate) fn shown_time(&self) -> Time {
        self.peeked().unwrap_or_else(|| self.player.position()).min(self.project().duration() - Time(1))
    }

    /// The zoom left out of the picture: the selected one, whose frame the stage shows instead.
    pub(crate) fn bypassed(&self) -> Option<Id> {
        let [id] = self.selection[..] else { return None };
        self.project().clip(id).filter(|c| matches!(c.content, Content::Zoom(_))).map(|c| c.id)
    }

    /// The selected clip on a picture of `area` pixels, when one that can be changed is shown now.
    pub(crate) fn staged(&self, area: (f64, f64)) -> Option<Staged> {
        let [id] = self.selection[..] else { return None };
        let p = self.project();
        let time = self.shown_time();
        let (t, c) = p.find(id)?;
        let clip = &p.tracks[t].clips[c];
        if p.tracks[t].locked || p.tracks[t].hidden || !clip.contains(time) {
            return None;
        }
        if let Content::Zoom(zoom) = &clip.content {
            // What it shows at its largest.
            let scale = zoom.amount.max(1.0);
            let keep = |v: f64| v.clamp(0.5 / scale, 1.0 - 0.5 / scale);
            let (x, y) = scene::zoom_center(p, t, zoom, time);
            let center = (keep(x) * area.0, keep(y) * area.1);
            return Some(Staged { clip: id, handles: Handles::Frame, placement: clip.placement, center, size: (area.0 / scale, area.1 / scale), rotation: 0.0, view: 1.0 });
        }
        let item = scene::items(p, time, area, None).into_iter().find(|i| i.clip.id == id)?;
        let handles = match &clip.content {
            Content::Shape(s) if s.kind.is_line() => Handles::Line,
            Content::Shape(_) | Content::Region(_) => Handles::Box,
            _ => Handles::Picture,
        };
        Some(Staged { clip: id, handles, placement: clip.placement, center: item.center, size: item.size, rotation: item.rotation, view: item.view })
    }

    pub(crate) fn stage_down(&mut self, at: (f64, f64), area: (f64, f64)) {
        let near = |p: (f64, f64)| (p.0 - at.0).hypot(p.1 - at.1) <= f64::from(REACH);
        if let Some(before) = self.staged(area) {
            let o = outline(&before, area);
            let grip = if o.turn.is_some_and(near) {
                Some(Grip::Turn)
            } else if let Some(ends) = o.ends {
                ends.iter().position(|&e| near(e)).map(|i| Grip::End { other: ends[1 - i], tip: i == 1 })
            } else {
                o.corners.iter().position(|&c| near(c)).map(|i| if before.handles == Handles::Box { Grip::Corner { opposite: o.corners[(i + 2) % 4] } } else { Grip::Scale })
            };
            // The frame of a zoom is moved from anywhere inside it.
            let inside = |c: &(f64, f64)| (at.0 - c.0).abs() <= before.size.0 / 2.0 && (at.1 - c.1).abs() <= before.size.1 / 2.0;
            let grip = grip.or_else(|| (before.handles == Handles::Frame && inside(&before.center)).then_some(Grip::Move));
            if let Some(grip) = grip {
                self.stage.drag = Some(StageDrag { clip: before.clip, grip, from: at, before });
                return;
            }
        }
        let bypass = self.bypassed().filter(|_| !self.player.is_playing());
        let found = scene::hit_test(self.project(), self.shown_time(), (at.0 / area.0, at.1 / area.1), bypass);
        self.select(found.into_iter().collect());
        if let Some(before) = self.staged(area) {
            self.stage.drag = Some(StageDrag { clip: before.clip, grip: Grip::Move, from: at, before });
        }
    }

    pub(crate) fn stage_drag(&mut self, at: (f64, f64), area: (f64, f64)) {
        let Some(StageDrag { clip, grip, from, before }) = self.stage.drag else { return };
        let b = before.placement;
        // Pixels of the picture to canvas widths and heights, as a zoom shows them.
        let (across, down) = (area.0 * before.view, area.1 * before.view);
        let reach = |p: (f64, f64)| (p.0 - before.center.0).hypot(p.1 - before.center.1).max(1.0);
        // The place with its middle at a point.
        let around = |middle: (f64, f64)| (b.x + (middle.0 - before.center.0) / across, b.y + (middle.1 - before.center.1) / down);
        let change: Box<dyn FnOnce(&mut Clip)> = match (grip, before.handles) {
            (Grip::Move, Handles::Frame) => {
                let (x, y) = ((before.center.0 + at.0 - from.0) / area.0, (before.center.1 + at.1 - from.1) / area.1);
                Box::new(move |c| {
                    if let Content::Zoom(z) = &mut c.content {
                        let edge = 0.5 / z.amount.max(1.0);
                        (z.x, z.y) = (x.clamp(edge, 1.0 - edge), y.clamp(edge, 1.0 - edge));
                        // It stays where it is put.
                        z.follow = false;
                    }
                })
            }
            (Grip::Scale, Handles::Frame) => {
                let amount = (area.0 / (before.size.0 * reach(at) / reach(from))).clamp(LEAST_ZOOM, ZOOMS.1);
                Box::new(move |c| {
                    if let Content::Zoom(z) = &mut c.content {
                        z.amount = (amount * 20.0).round() / 20.0;
                    }
                })
            }
            (Grip::Move, _) => {
                let (place, caught) = moved(&b, b.x + (at.0 - from.0) / across, b.y + (at.1 - from.1) / down, (across, down));
                let middle = ((before.center.0 - b.x * across) / area.0, (before.center.1 - b.y * down) / area.1);
                self.stage.guides = (caught.0.then_some(middle.0), caught.1.then_some(middle.1));
                Box::new(move |c| c.placement = place)
            }
            (Grip::Scale, _) => {
                let scale = (b.scale * reach(at) / reach(from)).clamp(SCALES.0, SCALES.1);
                // Whole percents, and the canvas's own size when near.
                let scale = if (scale - 1.0).abs() < 0.015 { 1.0 } else { (scale * 100.0).round() / 100.0 };
                Box::new(move |c| c.placement.scale = scale)
            }
            (Grip::Turn, _) => {
                let angle = |p: (f64, f64)| (p.1 - before.center.1).atan2(p.0 - before.center.0).to_degrees();
                let rotation = turned(b.rotation + angle(at) - angle(from));
                Box::new(move |c| c.placement.rotation = rotation)
            }
            (Grip::Corner { opposite }, _) => {
                let (sin, cos) = before.rotation.to_radians().sin_cos();
                let (dx, dy) = (at.0 - opposite.0, at.1 - opposite.1);
                let (w, h) = ((dx * cos + dy * sin).abs(), (dy * cos - dx * sin).abs());
                let (x, y) = around(((at.0 + opposite.0) / 2.0, (at.1 + opposite.1) / 2.0));
                let unit = down * b.scale;
                Box::new(move |c| {
                    (c.placement.x, c.placement.y) = (x, y);
                    match &mut c.content {
                        Content::Shape(s) => {
                            let room = scene::shape_room(s);
                            (s.width, s.height) = ((w / unit - room).max(0.02), (h / unit - room).max(0.02));
                        }
                        Content::Region(r) => (r.width, r.height) = ((w / unit).max(0.02), (h / unit).max(0.02)),
                        _ => {}
                    }
                })
            }
            (Grip::End { other, tip }, _) => {
                const SHORTEST: f64 = 0.02;
                let Some(Content::Shape(shape)) = self.project().clip(clip).map(|c| &c.content) else { return };
                let (room, unit) = (scene::shape_room(shape), down * b.scale);
                let (middle, length, rotation) = stretched(other, at, tip, (SHORTEST + room) * unit);
                let (x, y) = around(middle);
                Box::new(move |c| {
                    (c.placement.x, c.placement.y, c.placement.rotation) = (x, y, rotation);
                    if let Content::Shape(s) = &mut c.content {
                        s.width = (length / unit - room).max(SHORTEST);
                    }
                })
            }
        };
        self.edit_open("stage", |p| {
            if let Some(c) = p.clip_mut(clip) {
                change(c);
            }
        });
    }

    /// Whether something is dragged on the stage.
    pub(crate) fn is_stage_dragged(&self) -> bool {
        self.stage.drag.is_some()
    }

    pub(crate) fn stage_up(&mut self) {
        if self.stage.drag.take().is_some() {
            self.stage.guides = (None, None);
            self.finish_edit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_clip_catches_on_the_middle() {
        let b = Placement { x: 0.2, ..Default::default() };
        let (p, caught) = moved(&b, 0.005, 0.3, (1000.0, 500.0));
        assert_eq!((p.x, p.y, caught), (0.0, 0.3, (true, false)));
    }

    #[test]
    fn turning_catches_on_the_quarters() {
        assert_eq!(turned(2.0), 0.0);
        assert_eq!(turned(88.0), 90.0);
        assert_eq!(turned(200.4), -160.0);
        assert_eq!(turned(-181.0), 180.0);
        assert_eq!(turned(44.6), 45.0);
    }

    #[test]
    fn the_other_end_of_a_line_stays() {
        let other = (120.0, 80.0);
        for tip in [true, false] {
            // All the way round, also where the turn catches, and nearer than the line can be short.
            for (n, reach) in (0..720).flat_map(|n| [(n, 300.0), (n, 4.0)]) {
                let (sin, cos) = (f64::from(n) / 2.0).to_radians().sin_cos();
                let at = (other.0 + cos * reach, other.1 + sin * reach);
                let (center, length, rotation) = stretched(other, at, tip, 20.0);
                let s = Staged { clip: Id(1), handles: Handles::Line, placement: Placement::default(), center, size: (length, 10.0), rotation, view: 1.0 };
                let ends = outline(&s, (640.0, 360.0)).ends.unwrap();
                let (stays, follows) = if tip { (ends[0], ends[1]) } else { (ends[1], ends[0]) };
                assert!((stays.0 - other.0).hypot(stays.1 - other.1) < 1e-9, "{n}: {stays:?}");
                // The dragged end is under the pointer, but for the catch.
                let off = (follows.0 - at.0).hypot(follows.1 - at.1);
                assert!(reach < 20.0 || off < if rotation % 90.0 == 0.0 { 16.0 } else { 1e-9 }, "{n}: off by {off}");
            }
        }
    }

    #[test]
    fn the_turning_handle_stays_on_the_picture() {
        let area = (640.0, 360.0);
        let turn = |size: (f64, f64), center: (f64, f64), rotation: f64| {
            let s = Staged { clip: Id(1), handles: Handles::Picture, placement: Placement::default(), center, size, rotation, view: 1.0 };
            outline(&s, area).turn.unwrap()
        };
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        // Above a small clip, but inside one that fills the picture, at any turn on the same side of its middle.
        assert!(near(turn((100.0, 50.0), (320.0, 180.0), 0.0), (320.0, 155.0 - f64::from(TURN_ARM))));
        assert!(near(turn(area, (320.0, 180.0), 0.0), (320.0, f64::from(TURN_ARM))));
        assert!(near(turn((360.0, 640.0), (320.0, 180.0), 90.0), (640.0 - f64::from(TURN_ARM), 180.0)));
        // A flat clip at the top keeps it off its middle.
        assert!(near(turn((100.0, 20.0), (320.0, 10.0), 0.0), (320.0, 4.0 + 2.0)));
    }

    #[test]
    fn the_outline_turns_with_the_clip() {
        let s = Staged { clip: Id(1), handles: Handles::Picture, placement: Placement::default(), center: (200.0, 100.0), size: (200.0, 100.0), rotation: 90.0, view: 1.0 };
        let o = outline(&s, (400.0, 300.0));
        // 200 x 100 around (200, 100), a quarter turn: 100 x 200.
        assert!((o.corners[0].0 - 250.0).abs() < 1e-9 && o.corners[0].1.abs() < 1e-9);
        assert!((o.turn.unwrap().0 - (250.0 + f64::from(TURN_ARM))).abs() < 1e-9);
        // A line has its ends to drag, and no turn: dragging an end turns it.
        let o = outline(&Staged { handles: Handles::Line, ..s }, (400.0, 300.0));
        assert!(o.turn.is_none() && (o.ends.unwrap()[1].1 - 200.0).abs() < 1e-9);
    }
}
