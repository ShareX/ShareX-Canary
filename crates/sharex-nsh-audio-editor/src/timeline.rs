//! The tracks and what the mouse does on them. Places are in points from the corner of the tracks, under the ruler.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use nsh_core::element::ImageSrc;
use sharex_audio_editor::edit::{Edge, Selection};
use sharex_audio_editor::model::{Clip, Id};
use sharex_audio_editor::time::Time;
use sharex_audio_editor::waveform;
use sharex_nsh_media_ui::Place;
use sharex_theme::Rgba8;

use crate::editor::AudioEditor;
use crate::layout::{self, HEIGHTS, Hit, Part, RULER_HEIGHT, USUAL_HEIGHT, View};

/// The bar and the waveform of each colour a track can have.
const TRACK_COLORS: [(u32, u32); 8] = [
    (0x2F6FA8, 0x7CC4F5),
    (0x22807A, 0x63DCCF),
    (0x6A54AE, 0xB3A0F5),
    (0xA8602A, 0xF5B37C),
    (0x3F7F3C, 0x93DC8A),
    (0xA6457A, 0xF59AC8),
    (0x8F7A22, 0xE8D068),
    (0x56677A, 0xB4C4D6),
];
/// Where sound is too loud, and what is recorded.
pub const RED: Rgba8 = Rgba8::rgb(0xE5484D);

/// The colour of a track's bars.
pub fn track_color(color: u8) -> Rgba8 {
    Rgba8::rgb(TRACK_COLORS[usize::from(color) % TRACK_COLORS.len()].0)
}

/// The colour of a track's waveforms.
pub fn wave_color(color: u8) -> Rgba8 {
    Rgba8::rgb(TRACK_COLORS[usize::from(color) % TRACK_COLORS.len()].1)
}

/// `a` with `part` of `b` in it.
pub fn mix(a: Rgba8, b: Rgba8, part: f32) -> Rgba8 {
    let of = |a: u8, b: u8| (f32::from(a) * (1.0 - part) + f32::from(b) * part).round() as u8;
    Rgba8 {
        r: of(a.r, b.r),
        g: of(a.g, b.g),
        b: of(a.b, b.b),
        a: 255,
    }
}

/// The most that a track takes of the room there is by itself.
const LARGEST_HEIGHT: f32 = 200.0;
/// The longest between the two presses of a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What is dragged.
#[derive(Clone, Debug)]
pub enum Drag {
    Playhead,
    /// The window on the overview, held this far from its left end.
    Overview {
        hold: f32,
    },
    Marker(Id),
    /// A part of the time is selected, from `anchor` on. Until it moves it is a click, on `clip` if there is one.
    Range {
        anchor: Time,
        row: usize,
        from: Place,
        moving: bool,
        clip: Option<Id>,
    },
    /// The selected clips, held at `clip`.
    Clips {
        clip: Id,
        row: usize,
        from: Place,
        moving: bool,
    },
    Edge {
        clip: Id,
        edge: Edge,
        from: Place,
        moving: bool,
    },
    Fade {
        clip: Id,
        edge: Edge,
    },
}

/// A clip's waveform as it was last drawn, and what it was drawn from.
pub struct Wave {
    pub clip: Clip,
    pub view: waveform::View,
    pub color: u8,
    pub frames: i64,
    pub image: ImageSrc,
}

pub struct Timeline {
    pub view: View,
    /// How high a track is.
    pub height: f32,
    /// The user said how high.
    sized: bool,
    pub snapping: bool,
    /// The room the tracks have.
    pub size: (f32, f32),
    /// Where the tracks are in the window, below their ruler.
    pub origin: Place,
    /// How many pixels a point has.
    pub scale: f32,
    /// Shows all of the project as soon as the width is known.
    pub fit_next: bool,
    pub drag: Option<Drag>,
    /// What the pointer is over.
    pub hover: Option<Hit>,
    /// The time a dragged edge caught on.
    pub caught: Option<Time>,
    pub waves: RefCell<HashMap<Id, Wave>>,
    /// When and where the button was last pressed.
    pressed: Option<(Instant, Place)>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            view: View {
                most: layout::NEAREST,
                ..View::default()
            },
            height: USUAL_HEIGHT,
            sized: false,
            snapping: true,
            size: (0.0, 0.0),
            origin: (
                layout::HEAD_WIDTH,
                sharex_theme::photo_editor::metrics::MENU_HEADER_HEIGHT + layout::RULER_HEIGHT,
            ),
            scale: 1.0,
            fit_next: true,
            drag: None,
            hover: None,
            caught: None,
            waves: RefCell::default(),
            pressed: None,
        }
    }
}

impl Timeline {
    /// Whether a part of the time is being selected.
    pub fn is_selecting(&self) -> bool {
        matches!(self.drag, Some(Drag::Range { .. }))
    }

    /// Ends what is held, for another project.
    pub fn let_go(&mut self) {
        (self.drag, self.hover, self.caught, self.pressed) = (None, None, None, None);
        self.waves.borrow_mut().clear();
    }

    /// Notes a press at `at`, and whether it is the second of a double click there.
    fn is_second_press(&mut self, at: Place) -> bool {
        let now = Instant::now();
        let last = self.pressed.replace((now, at));
        let twice = last.is_some_and(|(then, from)| {
            now.duration_since(then) < DOUBLE_CLICK
                && layout::is_click(at.0 - from.0, at.1 - from.1)
        });
        if twice {
            // A third press begins anew.
            self.pressed = None;
        }
        twice
    }
}

impl AudioEditor {
    // The view.

    /// How long what is shown is: the project, and a recording that goes on past it.
    pub fn shown_duration(&self) -> Time {
        self.project().duration().max(self.recording_end())
    }

    pub fn width(&self) -> f32 {
        self.timeline.size.0
    }

    /// Zooms around the playhead when it can be seen, else around the middle.
    pub fn zoom_timeline(&mut self, factor: f64) {
        let (x, width) = (self.timeline.view.x(self.player.position()), self.width());
        self.timeline.view.zoom_at(
            factor,
            if (0.0..=width).contains(&x) {
                x
            } else {
                width / 2.0
            },
        );
    }

    pub fn fit_timeline(&mut self) {
        let (duration, width) = (self.shown_duration(), self.width());
        self.timeline.view.fit(duration, width.max(100.0));
    }

    /// The time that is selected: the range, or from the first of the selected clips to the last.
    fn selected_time(&self) -> Option<(Time, Time)> {
        let clips = || {
            self.selection
                .clips()
                .iter()
                .filter_map(|&c| self.project().clip(c))
        };
        self.selection.range().or_else(|| {
            Some((
                clips().map(|c| c.start).min()?,
                clips().map(Clip::end).max()?,
            ))
        })
    }

    pub fn zoom_to_selection(&mut self) {
        let Some((from, to)) = self.selected_time() else {
            return;
        };
        let width = self.width().max(100.0);
        self.timeline.view.fit(to - from, width);
        // Shorter than a second, which is as far as fitting goes.
        let seconds = (to - from).seconds().max(1e-5);
        self.timeline.view.zoom = (f64::from(width - 40.0) / seconds).min(layout::NEAREST);
        self.timeline.view.scroll = (from.seconds() * self.timeline.view.zoom - 20.0).max(0.0);
    }

    pub fn toggle_snapping(&mut self) {
        self.timeline.snapping = !self.timeline.snapping;
    }

    pub fn scale_tracks(&mut self, factor: f32) {
        self.timeline.sized = true;
        self.timeline.height = (self.timeline.height * factor)
            .round()
            .clamp(HEIGHTS.0, HEIGHTS.1);
    }

    /// Puts the view where it can be.
    pub fn settle_view(&mut self) {
        let rows = self.project().tracks.len() + usize::from(self.recording.is_some());
        let room = self.timeline.size.1;
        if !self.timeline.sized && rows > 0 && room > 0.0 && self.timeline.drag.is_none() {
            // A few tracks share the room there is: a larger waveform says more.
            self.timeline.height = ((room - layout::top(0, 0.0)) / rows as f32 - layout::GAP)
                .floor()
                .clamp(USUAL_HEIGHT, LARGEST_HEIGHT);
        }
        let (duration, content) = (
            self.shown_duration(),
            layout::content_height(rows, self.timeline.height),
        );
        let now = if self.recording.is_some() {
            Some(self.recording_end())
        } else {
            self.player.is_playing().then(|| self.player.position())
        };
        let timeline = &mut self.timeline;
        let (width, height) = timeline.size;
        if timeline.fit_next && width > 0.0 && duration > Time::ZERO {
            timeline.fit_next = false;
            timeline.view.fit(duration, width);
        }
        if let Some(now) = now.filter(|_| timeline.drag.is_none()) {
            timeline.view.follow(now, width);
        }
        timeline.view.clamp(duration, (width, height), content);
    }

    // The mouse.

    pub fn hit(&self, x: f32, y: f32) -> Hit {
        layout::hit(
            self.project(),
            &self.timeline.view,
            self.timeline.height,
            x,
            y,
        )
    }

    /// The time at `x`, caught on what is near it when that is wanted.
    fn time_at(&mut self, x: f32, playhead: bool, except: &[Id]) -> Time {
        let time = self.timeline.view.time(x).max(Time::ZERO);
        let playhead = playhead.then(|| self.player.position());
        let caught = if self.timeline.snapping {
            layout::snap(
                self.project(),
                &self.timeline.view,
                playhead,
                except,
                &[time],
            )
        } else {
            None
        };
        self.timeline.caught = caught.map(|(_, to)| to);
        self.project().snap(self.timeline.caught.unwrap_or(time))
    }

    /// The marker whose flag is at `x` of the ruler.
    pub fn marker_at(&self, x: f32) -> Option<Id> {
        self.project()
            .markers
            .iter()
            .rev()
            .find(|m| (-5.0..14.0).contains(&(x - self.timeline.view.x(m.time))))
            .map(|m| m.id)
    }

    /// A press at `at`, from the corner of the tracks under the ruler. `toggle` with Ctrl, or Cmd on macOS.
    pub fn timeline_down(&mut self, at: Place, toggle: bool, shift: bool) {
        let twice = self.timeline.is_second_press(at);
        let (x, y) = at;
        if y < 0.0 {
            let marker = self.marker_at(x).filter(|_| y > -RULER_HEIGHT);
            self.timeline.drag = Some(marker.map_or(Drag::Playhead, Drag::Marker));
            return self.timeline_move(at);
        }
        let hit = self.hit(x, y);
        let row = layout::nearest_track(
            y + self.timeline.view.scroll_y,
            self.timeline.height,
            self.project().tracks.len(),
        );
        if let Hit::Track(t) | Hit::Clip { track: t, .. } = hit {
            self.track = Some(self.project().tracks[t].id);
        }
        self.timeline.drag = match hit {
            // Only the selection changes.
            Hit::Clip { clip, .. } if toggle => {
                let mut clips = self.selection.clips().to_vec();
                match clips.iter().position(|&c| c == clip) {
                    Some(i) => drop(clips.remove(i)),
                    None => clips.push(clip),
                }
                self.select(if clips.is_empty() {
                    Selection::None
                } else {
                    Selection::Clips(clips)
                });
                None
            }
            Hit::Clip { clip, part, .. } if !matches!(part, Part::Body) => {
                if !self.selection.clips().contains(&clip) {
                    self.select(Selection::Clips(vec![clip]));
                }
                Some(match part {
                    Part::Edge(edge) => Drag::Edge {
                        clip,
                        edge,
                        from: at,
                        moving: false,
                    },
                    Part::Fade(edge) => Drag::Fade { clip, edge },
                    _ => Drag::Clips {
                        clip,
                        row,
                        from: at,
                        moving: false,
                    },
                })
            }
            // Twice on a waveform selects all of its time.
            Hit::Clip { clip, track, .. } if twice => {
                if let Some(c) = self.project().clip(clip) {
                    let range = Selection::Range {
                        from: c.start,
                        to: c.end(),
                        tracks: vec![self.project().tracks[track].id],
                    };
                    self.select(range);
                }
                None
            }
            _ if self.project().tracks.is_empty() => Some(Drag::Playhead),
            _ => {
                // With Shift, or at an end of the selected range, that is what changes.
                let anchor = match self.selection.range() {
                    Some((from, to)) => {
                        let far = |t: Time| (self.timeline.view.x(t) - x).abs();
                        let nearer = if far(from) < far(to) {
                            (from, to)
                        } else {
                            (to, from)
                        };
                        (shift || far(nearer.0) < 5.0).then_some(nearer.1)
                    }
                    None => shift.then(|| self.player.position()),
                };
                let clip = if let Hit::Clip { clip, .. } = hit {
                    Some(clip)
                } else {
                    None
                };
                let extends = anchor.is_some();
                let row = match (&self.selection, extends) {
                    (Selection::Range { tracks, .. }, true) => self
                        .project()
                        .tracks
                        .iter()
                        .position(|t| tracks.contains(&t.id))
                        .unwrap_or(row),
                    _ => row,
                };
                let anchor = anchor.unwrap_or_else(|| self.time_at(x, true, &[]));
                self.timeline.caught = None;
                Some(Drag::Range {
                    anchor,
                    row,
                    from: at,
                    moving: extends,
                    clip,
                })
            }
        };
        if matches!(self.timeline.drag, Some(Drag::Range { moving: true, .. })) {
            self.timeline_move(at);
        }
    }

    pub fn timeline_move(&mut self, at: Place) {
        let (x, y) = at;
        let still = |from: Place| layout::is_click(at.0 - from.0, at.1 - from.1);
        let row = layout::nearest_track(
            y + self.timeline.view.scroll_y,
            self.timeline.height,
            self.project().tracks.len(),
        );
        // A drag to the side goes on past it.
        let width = self.width();
        if !matches!(self.timeline.drag, None | Some(Drag::Overview { .. }))
            && width > 0.0
            && (x < 0.0 || x > width)
        {
            self.timeline.view.scroll = (self.timeline.view.scroll
                + f64::from(if x < 0.0 { x } else { x - width }) * 0.5)
                .max(0.0);
        }
        match self.timeline.drag.clone() {
            None => {}
            Some(Drag::Playhead) => {
                let time = self.time_at(x, false, &[]);
                self.seek(time);
            }
            Some(Drag::Overview { hold }) => {
                let part = f64::from((x - hold) / width.max(1.0));
                self.timeline.view.scroll =
                    part * self.overview_seconds() * self.timeline.view.zoom;
            }
            Some(Drag::Marker(id)) => {
                let time = self.time_at(x, true, &[id]);
                self.edit_open("marker", |p| p.move_marker(id, time));
            }
            Some(Drag::Range {
                anchor,
                row: first,
                from,
                moving,
                clip,
            }) => {
                if !moving && still(from) {
                    return;
                }
                self.timeline.drag = Some(Drag::Range {
                    anchor,
                    row: first,
                    from,
                    moving: true,
                    clip,
                });
                let time = self.time_at(x, true, &[]);
                let tracks = self.project().tracks[first.min(row)..=first.max(row)]
                    .iter()
                    .map(|t| t.id)
                    .collect();
                let range = Selection::Range {
                    from: anchor.min(time),
                    to: anchor.max(time),
                    tracks,
                };
                self.select(if anchor == time {
                    Selection::None
                } else {
                    range
                });
            }
            Some(Drag::Clips {
                clip,
                row: first,
                from,
                moving,
            }) => {
                if !moving && still(from) {
                    return;
                }
                self.timeline.drag = Some(Drag::Clips {
                    clip,
                    row: first,
                    from,
                    moving: true,
                });
                self.move_dragged(at, from, first);
            }
            Some(Drag::Edge {
                clip,
                edge,
                from,
                moving,
            }) => {
                if !moving && still(from) {
                    return;
                }
                self.timeline.drag = Some(Drag::Edge {
                    clip,
                    edge,
                    from,
                    moving: true,
                });
                let time = self.time_at(x, true, &[clip]);
                // Every move starts over from the project before the drag, so it can go back and forth.
                let before = self.history.before_open("trim").clone();
                self.edit_open("trim", |p| {
                    *p = (*before).clone();
                    p.trim(clip, edge, time);
                });
            }
            Some(Drag::Fade { clip, edge }) => {
                let time = self.time_at(x, true, &[]);
                self.edit_open("fade", |p| {
                    let Some(c) = p.clip_mut(clip) else { return };
                    // The two fades share the clip.
                    match edge {
                        Edge::Start => {
                            c.fade_in = (time - c.start).clamp(Time::ZERO, c.length - c.fade_out)
                        }
                        Edge::End => {
                            c.fade_out = (c.end() - time).clamp(Time::ZERO, c.length - c.fade_in)
                        }
                    }
                });
            }
        }
    }

    fn move_dragged(&mut self, at: Place, from: Place, row: usize) {
        let before = self.history.before_open("move").clone();
        let clips = self.selection.clips().to_vec();
        let mut by = Time::from_seconds(f64::from(at.0 - from.0) / self.timeline.view.zoom);
        let edges: Vec<Time> = clips
            .iter()
            .filter_map(|&c| before.clip(c))
            .flat_map(|c| [c.start + by, c.end() + by])
            .collect();
        let caught = if self.timeline.snapping {
            layout::snap(
                &before,
                &self.timeline.view,
                Some(self.player.position()),
                &clips,
                &edges,
            )
        } else {
            None
        };
        self.timeline.caught = caught.map(|(_, to)| to);
        by += caught.map_or(Time::ZERO, |(by, _)| by);
        // One below the last track is a new one.
        let y = at.1 + self.timeline.view.scroll_y;
        let to = layout::nearest_track(y, self.timeline.height, before.tracks.len() + 1);
        self.edit_open("move", |p| {
            *p = (*before).clone();
            p.move_clips(&clips, by, to as isize - row as isize);
        });
    }

    pub fn timeline_up(&mut self) {
        let Some(drag) = self.timeline.drag.take() else {
            return;
        };
        self.timeline.caught = None;
        self.rebuild = true;
        match drag {
            // A click: the playhead goes there, and what is there is selected.
            Drag::Range {
                moving: false,
                from,
                clip,
                ..
            } => {
                let (x, _) = from;
                self.select(clip.map_or(Selection::None, |c| Selection::Clips(vec![c])));
                let time = self.time_at(x, false, &[]);
                self.timeline.caught = None;
                self.seek(time);
            }
            Drag::Range { .. } => {
                self.sync_range();
                if let Some((from, _)) = self.selection.range()
                    && !self.player.is_playing()
                {
                    self.seek(from);
                }
            }
            Drag::Clips {
                moving: false,
                clip,
                ..
            }
            | Drag::Edge {
                moving: false,
                clip,
                ..
            } => self.select(Selection::Clips(vec![clip])),
            Drag::Clips { .. } | Drag::Edge { .. } | Drag::Fade { .. } | Drag::Marker(_) => {
                self.finish_edit()
            }
            Drag::Playhead | Drag::Overview { .. } => {}
        }
    }

    /// The wheel over the tracks, or over their `heads`, turned by so many notches.
    pub fn timeline_wheel(
        &mut self,
        x: f32,
        heads: bool,
        (dx, dy): (f64, f64),
        command: bool,
        shift: bool,
        alt: bool,
    ) {
        if command {
            self.timeline.view.zoom_at(1.25f64.powf(dy), x.max(0.0));
        } else if alt {
            self.scale_tracks(1.15f32.powf(dy as f32));
        } else if shift || heads {
            self.timeline.view.scroll_y -= (dx + dy) as f32 * 60.0;
        } else {
            self.timeline.view.scroll -= (dx + dy) * 90.0;
        }
    }

    /// The pointer is at `at` with no button held, or left. Whether that is something else than before.
    pub fn timeline_hover(&mut self, at: Option<Place>) -> bool {
        let hover = at.filter(|at| at.1 >= 0.0).map(|(x, y)| self.hit(x, y));
        std::mem::replace(&mut self.timeline.hover, hover) != hover
    }

    /// The seconds the overview spans: the project with a little room.
    pub fn overview_seconds(&self) -> f64 {
        (self.shown_duration().seconds() * 1.03).max(1.0)
    }

    /// The left end and the width of the part of the overview that the tracks show.
    pub fn overview_window(&self) -> (f32, f32) {
        let (seconds, width, view) = (
            self.overview_seconds(),
            f64::from(self.width()),
            &self.timeline.view,
        );
        let from = view.scroll / view.zoom;
        let to = (from + width / view.zoom).min(seconds);
        (
            (from / seconds * width) as f32,
            ((to - from) / seconds * width) as f32,
        )
    }

    /// A press on the overview. Beside the frame it puts the frame's middle there.
    pub fn overview_down(&mut self, x: f32) {
        let (left, wide) = self.overview_window();
        let hold = if (left..left + wide).contains(&x) {
            x - left
        } else {
            wide / 2.0
        };
        self.timeline.drag = Some(Drag::Overview { hold });
        self.timeline_move((x, 0.0));
    }

    /// Where files let go at `at` go: on the track there, or on a new one below them.
    pub fn drop_place(&self, at: Place) -> Option<(Option<Id>, Time)> {
        if self.project().is_empty() || at.1 < 0.0 {
            return None;
        }
        let track = match self.hit(at.0, at.1) {
            Hit::Track(t) | Hit::Clip { track: t, .. } => Some(self.project().tracks[t].id),
            Hit::Below => None,
        };
        Some((track, self.timeline.view.time(at.0).max(Time::ZERO)))
    }
}
