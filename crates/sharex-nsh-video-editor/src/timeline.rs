//! What the pointer does on the timeline. Places are counted from the tracks' corner under the ruler, so the ruler is
//! above 0.

use crate::timeline_view::overview_seconds;
use sharex_video_editor::edit::Edge;
use sharex_video_editor::model::{Clip, Content, Id, MediaKind, Project, Track, TrackKind};
use sharex_video_editor::time::Time;

use crate::editor::{VideoEditor, place_media};
use crate::layout::{self, Hit, View};

pub(crate) type Place = (f32, f32);
/// How wide the scroll bar's place at the tracks' right end is.
pub(crate) const SCROLL_BAR: f32 = 10.0;

#[derive(Clone, Copy, Debug)]
enum Drag {
    Playhead,
    /// A clip, held this far from its start.
    Clip { clip: Id, hold: Time, from: Place, moving: bool },
    /// An end of a clip, to go to `to`. What that cuts off stays on its track until the drag ends, `cut` long.
    Edge { clip: Id, edge: Edge, from: Place, moving: bool, to: Time, cut: Time },
    /// The window on the overview, held this far from its left end.
    Overview { hold: f32 },
    /// The scroll bar, held this far from its top.
    Scroll { hold: f32 },
}

/// The pointer over the tracks or the ruler, with nothing pressed.
#[derive(Clone, Copy, Debug)]
struct Hover {
    /// Its distance from the tracks' left end.
    x: f32,
    /// Whether the stage shows the picture there: not when it moved while the project played.
    picture: bool,
}

pub(crate) struct Timeline {
    pub view: View,
    pub snapping: bool,
    /// The size of the tracks as last laid out, without the ruler.
    pub size: (f32, f32),
    /// Shows all of the project as soon as the width is known.
    pub fit_next: bool,
    drag: Option<Drag>,
    hover: Option<Hover>,
    /// Where the pointer was last seen: the system also reports a pointer that hasn't moved.
    pointer: Option<Place>,
    /// The time a dragged edge caught on.
    pub caught: Option<Time>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { view: View::default(), snapping: true, size: (0.0, 0.0), fit_next: true, drag: None, hover: None, pointer: None, caught: None }
    }
}

/// What a clip is, for its colour and icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipKind {
    Media(MediaKind),
    /// Text and shapes.
    Drawn,
    /// Regions and zooms.
    Effect,
}

pub(crate) fn clip_kind(project: &Project, track: &Track, clip: &Clip) -> ClipKind {
    match &clip.content {
        // Sound taken from a video looks like sound.
        _ if track.kind == TrackKind::Sound => ClipKind::Media(MediaKind::Audio),
        Content::Media(_) => ClipKind::Media(project.media_of(clip).map_or(MediaKind::Video, |m| m.kind)),
        Content::Text(_) | Content::Shape(_) => ClipKind::Drawn,
        Content::Region(_) | Content::Zoom(_) => ClipKind::Effect,
    }
}

impl Timeline {
    /// Forgets the pointer.
    pub fn let_go(&mut self) {
        (self.drag, self.hover, self.pointer, self.caught) = (None, None, None, None);
    }
}

impl VideoEditor {
    /// Fits the view to what there is and to its place. Call before drawing.
    pub fn settle_timeline(&mut self) {
        let (width, height) = self.timeline.size;
        let duration = self.project().duration();
        if self.timeline.fit_next && width > 0.0 && duration > Time::ZERO {
            self.timeline.fit_next = false;
            self.timeline.view.fit(duration, width);
        }
        if self.player.is_playing() && self.timeline.drag.is_none() {
            self.timeline.view.follow(self.player.position(), width);
        }
        let content = layout::content_height(self.project());
        self.timeline.view.clamp(duration, (width, height), content);
    }

    /// The tracks' scroll bar, its top and height, when they don't all fit.
    pub fn scroll_bar(&self) -> Option<(f32, f32)> {
        let (content, height) = (layout::content_height(self.project()), self.timeline.size.1);
        let most = content - height;
        (most > 0.5 && height > 0.0).then(|| {
            let bar = (height * height / content).max(24.0).min(height);
            (self.timeline.view.scroll_y / most * (height - bar), bar)
        })
    }

    /// The pointer is pressed on the tracks or the ruler. `toggle` adds to the selection, or takes away.
    pub fn timeline_down(&mut self, at: Place, toggle: bool) {
        self.timeline.hover = None;
        let (x, y) = at;
        if y < 0.0 {
            self.timeline.drag = Some(Drag::Playhead);
            return self.timeline_drag(at);
        }
        if x >= self.timeline.size.0 - SCROLL_BAR
            && let Some((top, height)) = self.scroll_bar()
        {
            // A press beside the bar brings its middle there.
            let hold = if (top..top + height).contains(&y) { y - top } else { height / 2.0 };
            self.timeline.drag = Some(Drag::Scroll { hold });
            return self.timeline_drag(at);
        }
        match layout::hit(self.project(), &self.timeline.view, x, y) {
            Hit::Clip { clip, edge } => {
                if toggle {
                    let mut clips = self.selection.clone();
                    match clips.iter().position(|&c| c == clip) {
                        Some(i) => drop(clips.remove(i)),
                        None => clips.push(clip),
                    }
                    // Only the selection changes.
                    return self.select(clips);
                }
                if !self.selection.contains(&clip) {
                    self.select(vec![clip]);
                }
                if !self.project().is_editable(clip) {
                    // A locked clip can't be dragged, so the press is for the playhead.
                    self.timeline.drag = Some(Drag::Playhead);
                    return self.timeline_drag(at);
                }
                let start = self.project().clip(clip).map_or(Time::ZERO, |c| c.start);
                let hold = self.timeline.view.time(x) - start;
                self.timeline.drag = Some(match edge {
                    Some(edge) => Drag::Edge { clip, edge, from: at, moving: false, to: Time::ZERO, cut: Time::ZERO },
                    None => Drag::Clip { clip, hold, from: at, moving: false },
                });
            }
            _ => {
                if !toggle {
                    self.select(Vec::new());
                }
                self.timeline.drag = Some(Drag::Playhead);
                self.timeline_drag(at);
            }
        }
    }

    pub fn is_dragging_timeline(&self) -> bool {
        self.timeline.drag.is_some()
    }

    /// The pointer moved with the button held.
    pub fn timeline_drag(&mut self, at: Place) {
        let (x, y) = at;
        let view = self.timeline.view;
        let snapping = self.timeline.snapping;
        let playhead = self.player.position();
        // A press that moves a little is a click.
        let still = |from: Place| (x - from.0).abs().max((y - from.1).abs()) < 4.0;
        match self.timeline.drag {
            Some(Drag::Playhead) => self.playhead_to(x),
            Some(Drag::Edge { clip, edge, from, moving, .. }) => {
                if !moving && still(from) {
                    return;
                }
                let time = view.time(x);
                // Every move starts over from the project before the drag, so it can go back and forth.
                let before = self.history.before_open("trim").clone();
                let caught = if snapping { layout::snap(&before, &view, playhead, &[clip], &[time]) } else { None };
                self.timeline.caught = caught.map(|(_, to)| to);
                let to = caught.map_or(time, |(_, to)| to);
                let mut after = (*before).clone();
                after.trim(clip, edge, to);
                let length = |p: &Project| p.clip(clip).map_or(Time::ZERO, |c| c.length);
                let cut = (length(&before) - length(&after)).max(Time::ZERO);
                self.timeline.drag = Some(Drag::Edge { clip, edge, from, moving: true, to, cut });
                // On a packed track the clips would close up under the pointer, so a cut is only shown until the drag ends.
                self.edit_open("trim", |p| *p = if cut > Time::ZERO { (*before).clone() } else { after });
            }
            Some(Drag::Clip { clip, hold, from, moving }) => {
                if !moving && still(from) {
                    return;
                }
                self.timeline.drag = Some(Drag::Clip { clip, hold, from, moving: true });
                self.move_dragged(clip, view.time(x) - hold, x, y);
            }
            Some(Drag::Scroll { hold }) => {
                let height = self.timeline.size.1;
                if let Some((_, bar)) = self.scroll_bar() {
                    let most = layout::content_height(self.project()) - height;
                    self.timeline.view.scroll_y = (y - hold) / (height - bar).max(1.0) * most;
                    self.settle_timeline();
                }
            }
            Some(Drag::Overview { hold }) => {
                let part = f64::from((x - hold) / self.timeline.size.0.max(1.0));
                self.timeline.view.scroll = part * overview_seconds(self.project()) * view.zoom;
            }
            None => {}
        }
    }

    /// The time a click at a place on the tracks is for. It catches on cuts, as cuts catch on the playhead.
    fn time_at(&self, x: f32) -> Time {
        let view = self.timeline.view;
        let time = view.time(x).max(Time::ZERO);
        let caught = if self.timeline.snapping { layout::snap(self.project(), &view, Time::ZERO, &[], &[time]) } else { None };
        self.project().canvas.rate.snap(caught.map_or(time, |(_, to)| to))
    }

    fn playhead_to(&mut self, x: f32) {
        let time = self.time_at(x);
        self.seek(time);
    }

    /// The pointer moved over the tracks or the ruler with nothing pressed.
    pub fn timeline_hover(&mut self, at: Place) {
        if self.timeline.pointer.replace(at) == Some(at) {
            return;
        }
        let free = !self.is_blocked();
        self.timeline.hover = free.then(|| Hover { x: at.0, picture: !self.player.is_playing() });
        self.player.peek(self.peeked());
    }

    /// Shows the playhead's picture again, until the pointer moves over the timeline.
    pub fn end_hover(&mut self) {
        if self.timeline.hover.take().is_some() {
            self.player.peek(None);
        }
    }

    pub fn pointer_left_timeline(&mut self) {
        self.timeline.pointer = None;
        self.end_hover();
    }

    /// The time under the pointer, while there is something of the project there.
    pub fn hover_time(&self) -> Option<Time> {
        let time = self.time_at(self.timeline.hover?.x);
        (!self.project().is_empty() && time <= self.project().duration()).then_some(time)
    }

    /// The time under the pointer when the stage shows its picture instead of the playhead's.
    pub fn peeked(&self) -> Option<Time> {
        self.timeline.hover.filter(|h| h.picture)?;
        self.hover_time().filter(|_| !self.player.is_playing())
    }

    /// Whether the pointer is on, or drags, the end of a clip.
    pub fn is_on_edge(&self, (x, y): Place) -> bool {
        match self.timeline.drag {
            Some(drag) => matches!(drag, Drag::Edge { .. }),
            None => y >= 0.0 && matches!(layout::hit(self.project(), &self.timeline.view, x, y), Hit::Clip { edge: Some(_), .. }),
        }
    }

    /// How much the drag going on cuts off `clip`, and at which end.
    pub fn cut_of(&self, clip: Id) -> Option<(Edge, Time)> {
        match self.timeline.drag {
            Some(Drag::Edge { clip: dragged, edge, cut, .. }) if dragged == clip && cut > Time::ZERO => Some((edge, cut)),
            _ => None,
        }
    }

    fn move_dragged(&mut self, clip: Id, start: Time, x: f32, y: f32) {
        let (view, snapping, playhead) = (self.timeline.view, self.timeline.snapping, self.player.position());
        let before = self.history.before_open("move").clone();
        let Some(moving) = before.clip(clip).cloned() else { return };
        let kind = before.find(clip).map(|(t, _)| before.tracks[t].kind);
        let track = match layout::hit(&before, &view, x, y) {
            Hit::Track(t) => Some(before.tracks[t].id),
            Hit::Clip { clip, .. } => before.find(clip).map(|(t, _)| before.tracks[t].id),
            Hit::Above | Hit::Below => None,
        };
        // Among the clips of a packed track there is nothing to catch on: they make room.
        let packed = track.and_then(|t| before.track(t)).is_some_and(|t| t.packed);
        let caught = if snapping && !packed { layout::snap(&before, &view, playhead, &[clip], &[start, start + moving.length]) } else { None };
        self.timeline.caught = caught.map(|(_, to)| to);
        let start = caught.map_or(start, |(by, _)| start + by);
        self.edit_open("move", |p| {
            *p = (*before).clone();
            let target = track.unwrap_or_else(|| p.add_track(kind.unwrap_or(TrackKind::Visual)));
            p.move_clip(clip, target, start);
        });
        // A clip above or below the tracks makes one, whose head has to show.
        self.rebuild |= self.project().tracks.len() != before.tracks.len();
    }

    pub fn timeline_up(&mut self) {
        let Some(drag) = self.timeline.drag.take() else { return };
        self.timeline.caught = None;
        if matches!(drag, Drag::Playhead | Drag::Overview { .. } | Drag::Scroll { .. }) {
            // The project is as it was, and so are the panels.
            return self.history.close();
        }
        // A click on a clip moves the playhead there, and on one of several selected clips selects it alone.
        if let Drag::Clip { clip, from, moving: false, .. } | Drag::Edge { clip, from, moving: false, .. } = drag {
            self.select(vec![clip]);
            self.playhead_to(from.0);
        }
        if let Drag::Edge { clip, edge, to, cut, .. } = drag
            && cut > Time::ZERO
        {
            self.edit_open("trim", |p| p.trim(clip, edge, to));
        }
        self.finish_edit();
    }

    /// The wheel, in notches. `heads` when it is over the tracks' heads, where it goes through the tracks.
    pub fn timeline_wheel(&mut self, x: f32, heads: bool, (dx, dy): (f64, f64), command: bool, shift: bool) {
        let on_bar = x >= self.timeline.size.0 - SCROLL_BAR && self.scroll_bar().is_some();
        if command {
            self.timeline.view.zoom_at(1.25f64.powf(dy), if heads { 0.0 } else { x.max(0.0) });
        } else if shift || heads || on_bar {
            // Some systems turn the wheel sideways while Shift is held.
            self.timeline.view.scroll_y -= (if dy == 0.0 { dx } else { dy }) as f32 * 60.0;
        } else {
            self.timeline.view.scroll -= (dx + dy) * 90.0;
        }
        self.settle_timeline();
    }

    /// The press that opens the clips' menu. Whether it was on a clip.
    pub fn select_for_menu(&mut self, (x, y): Place) -> bool {
        // What the menu does, it does at the playhead.
        self.end_hover();
        let Hit::Clip { clip, .. } = layout::hit(self.project(), &self.timeline.view, x, y) else { return false };
        if !self.selection.contains(&clip) {
            self.select(vec![clip]);
        }
        true
    }

    /// A media file from the shelf let go over the tracks.
    pub fn drop_media(&mut self, media: Id, (x, y): Place) {
        let view = self.timeline.view;
        let time = view.time(x).max(Time::ZERO);
        let placed = self.edit(|p| {
            let item = p.media_item(media).cloned()?;
            p.adopt_canvas(&item);
            let kind = if item.is_visual() { TrackKind::Visual } else { TrackKind::Sound };
            let track = match layout::hit(p, &view, x, y) {
                Hit::Track(t) => Some(p.tracks[t].id),
                Hit::Clip { clip, .. } => p.find(clip).map(|(t, _)| p.tracks[t].id),
                Hit::Above | Hit::Below => None,
            };
            // On a track of the other kind, or none, it gets a new one; the first picture goes on the main track.
            let good = |t: &Id| p.track(*t).is_some_and(|t| t.kind == kind && !t.locked);
            let empty = |t: &Id| p.track(*t).is_some_and(|t| t.clips.is_empty());
            let track = track.filter(good).or_else(|| p.main_track().filter(|t| empty(t) && good(t)));
            let track = track.unwrap_or_else(|| p.add_track(kind));
            place_media(p, media, Some((track, time)))
        });
        self.select(placed.into_iter().collect());
    }

    /// Changes a track, such as hiding or locking it.
    pub fn change_track(&mut self, id: Id, set: impl FnOnce(&mut Track)) {
        self.edit(|p| {
            if let Some(t) = p.tracks.iter_mut().find(|t| t.id == id) {
                set(t);
            }
        });
    }

    /// The window on the overview, its left end and width.
    pub fn overview_window(&self) -> (f32, f32) {
        let (width, view) = (self.timeline.size.0, self.timeline.view);
        let seconds = overview_seconds(self.project()) * view.zoom;
        let part = |v: f64| (v / seconds * f64::from(width)) as f32;
        (part(view.scroll), part(f64::from(width)).min(width))
    }

    pub fn overview_down(&mut self, x: f32) {
        let (left, wide) = self.overview_window();
        // A press beside the window brings its middle there.
        let hold = if (left..left + wide).contains(&x) { x - left } else { wide / 2.0 };
        self.timeline.hover = None;
        self.timeline.drag = Some(Drag::Overview { hold });
        self.overview_drag(x);
    }

    pub fn overview_drag(&mut self, x: f32) {
        if matches!(self.timeline.drag, Some(Drag::Overview { .. })) {
            self.timeline_drag((x, 0.0));
            self.settle_timeline();
        }
    }
}
