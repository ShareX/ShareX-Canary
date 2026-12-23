//! What the pointer and the wheel do on the waveform.

use sharex_nsh_media_ui::Place;
use sharex_nsh_media_ui::timeline::{RULER_HEIGHT, View};
use sharex_video_editor::edit::Edge;
use sharex_video_editor::time::Time;

use crate::editor::AudioEditor;

/// The room beside the sound, where the handles have their place when all of it stays.
pub(crate) const PAD: f32 = 18.0;
/// The width of a handle, which stands outside the part it ends.
pub(crate) const HANDLE: f32 = 12.0;
/// The bar over the part to keep, by which it is moved.
pub(crate) const GRIP: f32 = 20.0;
/// Closer than the levels are known, a sound has nothing more to show.
pub(crate) const CLOSEST: f64 = 400.0;
/// How far beside a handle it can still be taken.
const NEAR: f32 = 5.0;
/// Pixels that a notch of the wheel scrolls.
const NOTCH: f64 = 90.0;

/// What a press takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hold {
    Playhead,
    /// An end of the part, and how far beside it the pointer took it.
    Edge(Edge, f32),
    /// All of the part, and where the pointer took it after its start.
    Part(Time),
}

#[derive(Default)]
pub(crate) struct Wave {
    pub view: View,
    /// The size of all of it, with the ruler and the room beside the sound.
    pub size: (f32, f32),
    pub hold: Option<Hold>,
    /// All of the sound is shown the next time it is drawn.
    fits: bool,
}

impl Wave {
    pub fn reset(&mut self) {
        (self.hold, self.fits) = (None, true);
    }

    /// How wide the sound is drawn.
    pub fn width(&self) -> f32 {
        (self.size.0 - 2.0 * PAD).max(1.0)
    }
}

impl AudioEditor {
    /// The view follows the playhead and stays within the sound.
    pub fn settle(&mut self) {
        let (duration, width) = (self.duration(), self.wave.width());
        if self.wave.fits && self.wave.size.0 > 0.0 && duration > Time::ZERO {
            self.wave.fits = false;
            self.wave.view = View { zoom: self.furthest(), ..View::default() };
        }
        if self.player.is_playing() && self.wave.hold.is_none() {
            self.wave.view.follow(self.player.position(), width);
        }
        let most = duration.seconds() * self.wave.view.zoom - f64::from(width);
        self.wave.view.scroll = self.wave.view.scroll.clamp(0.0, most.max(0.0));
    }

    /// The pixels a second at which all of the sound is shown.
    pub fn furthest(&self) -> f64 {
        (f64::from(self.wave.width()) / self.duration().seconds().max(0.01)).min(CLOSEST)
    }

    pub fn zoom(&mut self, factor: f64) {
        // Around the playhead when it can be seen, else around the middle.
        let (x, width) = (self.wave.view.x(self.player.position()), self.wave.width());
        self.zoom_at(factor, if (0.0..=width).contains(&x) { x } else { width / 2.0 });
    }

    fn zoom_at(&mut self, factor: f64, x: f32) {
        let zoom = (self.wave.view.zoom * factor).clamp(self.furthest(), CLOSEST);
        self.wave.view.zoom_at(zoom / self.wave.view.zoom, x);
    }

    pub fn fit(&mut self) {
        self.wave.fits = true;
    }

    pub fn wheel(&mut self, x: f32, (dx, dy): (f64, f64), command: bool) {
        if command {
            self.zoom_at(1.25f64.powf(dy), x - PAD);
        } else {
            self.wave.view.scroll -= (dx + dy) * NOTCH;
        }
    }

    /// What a press at a place would take.
    pub fn hold_at(&self, (x, y): Place) -> Hold {
        let x = x - PAD;
        let (start, end) = self.range();
        let (from, to) = (self.wave.view.x(start), self.wave.view.x(end));
        if y >= RULER_HEIGHT && self.has_sound() {
            // The nearer one, when they are close to each other.
            let (left, right) = (x - (from - HANDLE / 2.0), x - (to + HANDLE / 2.0));
            let (edge, beside) = if left.abs() <= right.abs() { (Edge::Start, x - from) } else { (Edge::End, x - to) };
            if left.abs().min(right.abs()) <= HANDLE / 2.0 + NEAR {
                return Hold::Edge(edge, beside);
            }
            if y < RULER_HEIGHT + GRIP && (from..to).contains(&x) && self.length() < self.duration() {
                return Hold::Part(self.wave.view.time(x) - start);
            }
        }
        Hold::Playhead
    }

    pub fn wave_down(&mut self, at: Place) {
        let hold = self.hold_at(at);
        self.wave.hold = Some(hold);
        if hold == Hold::Playhead {
            self.wave_drag(at);
        }
    }

    pub fn wave_drag(&mut self, (x, _): Place) {
        let Some(hold) = self.wave.hold else { return };
        let x = x - PAD;
        let time = |x: f32| self.wave.view.time(x.clamp(0.0, self.wave.width())).max(Time::ZERO);
        let (start, end) = self.range();
        match hold {
            Hold::Playhead => self.seek(time(x)),
            Hold::Edge(edge, beside) => {
                let time = time(x - beside);
                self.edit_open("range", |p| {
                    // Past the other end it stops there.
                    let least = sharex_video_editor::sound::SHORTEST_SOUND;
                    match edge {
                        Edge::Start => p.set_sound_range(time.min(end - least), end),
                        Edge::End => p.set_sound_range(start, time.max(start + least)),
                    };
                });
            }
            Hold::Part(from) => {
                let length = end - start;
                let to = (time(x) - from).clamp(Time::ZERO, (self.duration() - length).max(Time::ZERO));
                self.edit_open("range", |p| {
                    p.set_sound_range(to, to + length);
                });
            }
        }
    }

    pub fn wave_up(&mut self) {
        let Some(hold) = self.wave.hold.take() else { return };
        if hold == Hold::Playhead {
            return;
        }
        self.history.close();
        let ((start, end), now) = (self.range(), self.player.position());
        // Space plays the part from its new start.
        if !self.player.is_playing() && (matches!(hold, Hold::Edge(Edge::Start, _) | Hold::Part(_)) || now < start || now >= end) {
            self.seek(start);
        }
    }
}
