//! Finding a part of the project that makes a good ringtone, and the panel for it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nsh_core::element::View;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_audio_editor::edit::Selection;
use sharex_audio_editor::export::Format;
use sharex_audio_editor::model::{Id, Project};
use sharex_audio_editor::ringtone::{self, Found, LIMITS, Part, longest};
use sharex_audio_editor::time::Time;
use sharex_icons::app as i;
use sharex_l10n::{audio_editor as a, photo_editor as ph, tr, video_editor as v};
use sharex_nsh_media_ui::controls::{choice, label, row, section, text_button};
use sharex_nsh_media_ui::dialog::message;
use sharex_nsh_media_ui::thread;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::editor::{AudioEditor, Event, Handle};

/// The sign before what to look out for.
pub(crate) const WARNING: Rgba8 = Rgba8::rgb(0xE2C044);

struct Running {
    cancel: Arc<AtomicBool>,
    /// The part that is done, as the bits of a number from 0 to 1.
    progress: Arc<AtomicU64>,
}

impl Drop for Running {
    /// A search nobody waits for stops.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Why there is nothing to choose from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Note {
    Silent,
    TooShort,
    Failed(String),
}

/// The search for a ringtone and what it found.
pub(crate) struct Search {
    /// How many seconds a ringtone may have.
    pub limit: u32,
    /// Goes up with every search: only the last one counts.
    run: u64,
    running: Option<Running>,
    pub found: Vec<Part>,
    pub chosen: usize,
    pub note: Option<Note>,
    /// What was selected before a part was, for undoing it.
    before: Selection,
    /// The project that was searched, without the ringtone in it. Once it is another one, what was found is not for it.
    known: Vec<Project>,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            limit: LIMITS[0],
            run: 0,
            running: None,
            found: Vec::new(),
            chosen: 0,
            note: None,
            before: Selection::None,
            known: Vec::new(),
        }
    }
}

impl Search {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    fn progress(&self) -> f64 {
        self.running
            .as_ref()
            .map_or(0.0, |r| f64::from_bits(r.progress.load(Ordering::Relaxed)))
    }

    /// Stops the search and forgets what was found; the limit stays.
    fn reset(&mut self) {
        *self = Self {
            limit: self.limit,
            run: self.run + 1,
            ..Self::default()
        };
    }
}

fn bare(project: &Project) -> Project {
    let mut project = project.clone();
    project.forget_ringtone();
    project
}

impl AudioEditor {
    pub fn can_find_ringtone(&self) -> bool {
        !self.project().is_empty()
            && !self.is_importing()
            && self.recording.is_none()
            && !self.ringtone.is_running()
    }

    /// Looks for the best part on a thread of its own.
    pub fn find_ringtone(&mut self) {
        if !self.can_find_ringtone() {
            return;
        }
        self.ringtone.reset();
        let searched = bare(self.project());
        self.ringtone.known = vec![searched.clone()];
        let (cancel, progress) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
        );
        self.ringtone.running = Some(Running {
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        self.rebuild = true;
        let (project, library, measures, send) = (
            Arc::new(searched),
            self.library.clone(),
            self.player.measures().clone(),
            self.send.clone(),
        );
        let (run, most) = (self.ringtone.run, longest(self.ringtone.limit));
        thread("audio-editor-ringtone", move || {
            let find = || {
                ringtone::find(&project, &library, &measures, most, &cancel, |done| {
                    progress.store(done.to_bits(), Ordering::Relaxed)
                })
            };
            // The panel must not stay busy for good when something goes badly wrong.
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(find))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the search stopped unexpectedly")));
            let _ = send.try_send(Event::Found {
                run,
                found: found.map_err(|e| format!("{e:#}")),
            });
        });
    }

    /// Stops the search that goes on, if there is one.
    pub fn cancel_ringtone(&mut self) {
        if self.ringtone.is_running() {
            self.ringtone.reset();
            self.rebuild = true;
        }
    }

    /// A search ended. One that was cancelled, or that was for another project, no longer counts.
    pub fn found(&mut self, run: u64, found: Result<Found, String>) {
        if run != self.ringtone.run || !self.ringtone.is_running() {
            return;
        }
        self.ringtone.running = None;
        self.rebuild = true;
        match found {
            Ok(Found::Parts(parts)) if !parts.is_empty() => {
                self.ringtone.found = parts;
                self.ringtone.before = self.selection.clone();
                self.use_ringtone(0);
            }
            Ok(Found::Cancelled) => self.ringtone.reset(),
            Ok(Found::TooShort) => self.ringtone.note = Some(Note::TooShort),
            Ok(Found::Silent | Found::Parts(_)) => self.ringtone.note = Some(Note::Silent),
            Err(e) => self.ringtone.note = Some(Note::Failed(e)),
        }
    }

    /// Selects a part that was found, with the fades it needs, as one step to undo.
    pub fn use_ringtone(&mut self, n: usize) {
        let Some(part) = self.ringtone.found.get(n).cloned() else {
            return;
        };
        self.ringtone.chosen = n;
        self.history.edit(|p| p.use_ringtone(&part));
        let now = bare(self.project());
        if !self.ringtone.known.contains(&now) {
            self.ringtone.known.push(now);
        }
        self.rebuild = true;
        self.changed();
        self.select_ringtone();
    }

    fn all_tracks(&self) -> Vec<Id> {
        self.project().tracks.iter().map(|t| t.id).collect()
    }

    /// Selects the ringtone the project has, or what was selected before there was one.
    pub fn select_ringtone(&mut self) {
        let Some((from, to)) = self.project().ringtone.as_ref().map(|r| (r.from, r.to)) else {
            let mut before = self.ringtone.before.clone();
            before.retain(self.project());
            return self.select(before);
        };
        if let Some(n) = self
            .ringtone
            .found
            .iter()
            .position(|p| (p.from, p.to) == (from, to))
        {
            self.ringtone.chosen = n;
        }
        self.select(Selection::Range {
            from,
            to,
            tracks: self.all_tracks(),
        });
        self.seek(from);
    }

    /// After the project changed: what was found is forgotten when it was found in something else.
    pub fn settle_ringtone(&mut self) {
        if !self.ringtone.known.is_empty() && !self.ringtone.known.contains(&bare(self.project())) {
            self.ringtone.reset();
            self.rebuild = true;
        }
    }

    pub fn forget_ringtones(&mut self) {
        self.ringtone.reset();
    }

    pub fn set_ringtone_limit(&mut self, limit: u32) {
        if self.ringtone.limit != limit {
            // What was found is for the other limit.
            self.ringtone.limit = limit;
            self.ringtone.reset();
            self.rebuild = true;
        }
    }

    fn range_length(&self) -> Option<Time> {
        self.selection.range().map(|(from, to)| to - from)
    }

    /// Moves the end of the range so that it fits.
    pub fn shorten_ringtone(&mut self) {
        let most = longest(self.ringtone.limit);
        if let Selection::Range { from, to, tracks } = self.selection.clone()
            && to - from > most
        {
            self.select(Selection::Range {
                from,
                to: from + most,
                tracks,
            });
            self.rebuild = true;
        }
    }

    /// Plays the range over and over, from its start.
    pub fn play_ringtone(&mut self) {
        let Some((from, _)) = self.selection.range() else {
            return;
        };
        self.player.set_looping(true);
        self.sync_range();
        self.seek(from);
        self.player.play();
    }

    pub fn save_ringtone(&mut self) {
        self.export_settings.format = Format::M4r;
        self.export_settings.rate = None;
        self.export_selection = true;
        self.open_export();
    }
}

fn hint(text: impl Into<SharedString>) -> View {
    view().child(label(text.into(), c::TEXT_DIM).text_size(px(11.0)))
}

/// The panel. It is there for every project, because a ringtone can be made from any of them.
pub(crate) fn ringtone_section(h: Handle) -> View {
    let palette = h.t.palette();
    let (running, found, chosen, note, limit, has_range) = h.edit(|e| {
        (
            e.ringtone.is_running(),
            e.ringtone.found.clone(),
            e.ringtone.chosen,
            e.ringtone.note.clone(),
            e.ringtone.limit,
            e.selection.range().is_some(),
        )
    });
    let limits = LIMITS
        .iter()
        .map(|s| tr(v::SecondsShort).replace("{0}", &s.to_string()))
        .collect();
    let mut body = vec![row(
        tr(a::RingtoneLongest),
        choice(
            h,
            tr(a::RingtoneLongest),
            limits,
            |e| {
                LIMITS
                    .iter()
                    .position(|&l| l == e.ringtone.limit)
                    .unwrap_or(0)
            },
            |e, n| e.set_ringtone_limit(LIMITS[n]),
        ),
    )];
    if running {
        let done = h.memo(|e| (e.ringtone.progress() * 100.0).round() as i32);
        body.push(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(label(
                    move || {
                        SharedString::from(
                            tr(a::RingtoneFinding).replace("{0}", &done.get().to_string()),
                        )
                    },
                    c::TEXT,
                ))
                .child(text_button(
                    h,
                    tr(ph::DialogBuilder_Cancel),
                    false,
                    |_| true,
                    AudioEditor::cancel_ringtone,
                )),
        );
    } else {
        body.push(text_button(
            h,
            tr(a::RingtoneFind),
            !has_range,
            |e| e.can_find_ringtone(),
            AudioEditor::find_ringtone,
        ));
    }
    if found.len() > 1 {
        let mut parts = view().flex_row().items_center().gap(px(6.0));
        for n in 0..found.len() {
            parts = parts.child(text_button(
                h,
                tr(a::RingtonePart).replace("{0}", &(n + 1).to_string()),
                n == chosen,
                |e| e.recording.is_none(),
                move |e| e.use_ringtone(n),
            ));
        }
        body.push(parts);
    }
    if found.get(chosen).is_some_and(|p| !p.loops) {
        body.push(message(
            i::WARNING,
            WARNING,
            tr(a::RingtoneNoLoop).to_owned(),
        ));
    }
    match note {
        Some(Note::Silent) => body.push(message(
            i::WARNING,
            WARNING,
            tr(a::RingtoneSilent).to_owned(),
        )),
        Some(Note::TooShort) => body.push(message(
            i::WARNING,
            WARNING,
            tr(a::RingtoneTooShort).to_owned(),
        )),
        Some(Note::Failed(why)) => body.push(message(i::CIRCLE_X, palette.status_error, why)),
        None => {}
    }
    if has_range {
        // Follows the range while it is dragged.
        let long = h.memo(|e| {
            let length = e.range_length().unwrap_or_default();
            (
                length > longest(e.ringtone.limit),
                length > Time::from_seconds(f64::from(e.ringtone.limit)),
            )
        });
        body.push(view().child(h.region(move |h| match long.get() {
            (false, _) => hint(tr(a::RingtoneFits)),
            (true, over) => {
                let shorten = text_button(
                    h,
                    tr(a::ShortenTo).replace("{0}", &(limit - 1).to_string()),
                    false,
                    |_| true,
                    AudioEditor::shorten_ringtone,
                );
                let all = view().flex_col().gap(px(6.0));
                let all = if over {
                    all.child(message(
                        i::WARNING,
                        WARNING,
                        tr(a::RingtoneTooLong).replace("{0}", &limit.to_string()),
                    ))
                } else {
                    all
                };
                all.child(shorten)
            }
        })));
        body.push(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(text_button(
                    h,
                    tr(a::RingtonePlay),
                    false,
                    |e| e.recording.is_none(),
                    AudioEditor::play_ringtone,
                ))
                .child(text_button(
                    h,
                    tr(a::RingtoneSave),
                    true,
                    |e| e.recording.is_none(),
                    AudioEditor::save_ringtone,
                )),
        );
    }
    section(h, "audio-ringtone", tr(a::Ringtone), None, body)
}
