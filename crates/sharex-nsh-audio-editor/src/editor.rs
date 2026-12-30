//! The editor without its window: the project, the player, the selection and every command. The window sends the user's
//! input here and draws what it finds, so all of it can be tested without one.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sharex_audio_editor::edit::{Edge, Piece, Selection};
use sharex_audio_editor::export::ExportSettings;
use sharex_audio_editor::file;
use sharex_audio_editor::history::History;
use sharex_audio_editor::library::{Library, probe};
use sharex_audio_editor::model::{Clip, Id, Project, Source, Track};
use sharex_audio_editor::player::Player;
use sharex_audio_editor::recorder::SoundSources;
use sharex_audio_editor::ringtone::Found;
use sharex_audio_editor::time::{TICKS, Time};
use sharex_l10n::{audio_editor as a, photo_editor as ph, tr, video_editor as v};
use sharex_nsh_media_ui::export::{Export, Exported, Exports, FileActions};
use sharex_nsh_media_ui::transport::Loudness;
use sharex_nsh_media_ui::{Editor, Place, Requests, Waker, thread, with_extension};

use crate::AudioEditorServices;
use crate::deck::Meter;
use crate::recording::Recording;
use crate::ringtone::Search;
use crate::timeline::Timeline;

pub(crate) type Handle = sharex_nsh_media_ui::Handle<AudioEditor>;
pub(crate) type Dialog = sharex_nsh_media_ui::dialog::Dialog<After>;

/// How long a fade is that nothing else says the length of, and silence that is inserted.
pub(crate) const USUAL_LENGTH: Time = Time(TICKS);

thread_local! {
    /// What was last copied, also from a project that was closed since.
    static COPIED: RefCell<Option<Piece>> = const { RefCell::new(None) };
}

/// What the threads of the editor report to it.
pub(crate) enum Event {
    /// The decoder, the player or the recorder has something new.
    Woken,
    Imported {
        opened: u64,
        at: Option<(Option<Id>, Time)>,
        read: Vec<(anyhow::Result<(Source, u32)>, PathBuf)>,
    },
    Opened {
        closes: u64,
        before: Arc<Project>,
        path: PathBuf,
        read: anyhow::Result<Project>,
    },
    Exported {
        run: u64,
        result: Exported,
    },
    /// The search for a ringtone ended.
    Found {
        run: u64,
        found: Result<Found, String>,
    },
}

/// What to do once the changes are saved or given up.
#[derive(Clone)]
pub(crate) enum After {
    Nothing,
    New,
    Open(PathBuf),
    Replace(Box<Project>, PathBuf),
    Close,
}

/// A file dialog the window has to show; the answer goes to [`AudioEditor::answer`].
#[derive(Clone)]
pub(crate) enum Ask {
    Audio {
        folder: Option<PathBuf>,
    },
    Project,
    SaveProject {
        folder: PathBuf,
        name: String,
        then: After,
    },
    Export {
        folder: PathBuf,
        name: String,
        extension: &'static str,
    },
}

pub(crate) struct AudioEditor {
    pub services: AudioEditorServices,
    pub history: History<Project>,
    pub library: Arc<Library>,
    pub player: Player,
    events: async_channel::Receiver<Event>,
    pub send: async_channel::Sender<Event>,
    waker: Waker,
    /// The project's file, once it has one.
    pub path: Option<PathBuf>,
    pub selection: Selection,
    /// The track that something new goes on.
    pub track: Option<Id>,
    pub timeline: Timeline,
    pub meter: Meter,
    loudness: Loudness,
    /// The track being given a name.
    pub renaming: Option<Id>,
    /// The groups of properties that are folded.
    pub folded: HashSet<&'static str>,
    /// The effect whose settings are shown.
    pub open_effect: Option<Id>,
    pub export: Export,
    pub export_settings: ExportSettings,
    /// Whether only the selected range is exported, while there is one.
    pub export_selection: bool,
    pub recording: Option<Recording>,
    pub record_sources: SoundSources,
    pub play_along: bool,
    /// The window has to show the menu of what is recorded.
    pub record_menu: bool,
    pub ringtone: Search,
    /// How many files are being read.
    importing: usize,
    /// Goes up with every project opened: what was read for the one before is not for this one.
    opened: u64,
    /// Goes up with every time the window closes: what was asked for before is not for the window opened next.
    pub closes: u64,
    pub dialog: Option<Dialog>,
    pub asks: VecDeque<Ask>,
    /// The window may close.
    pub closing: bool,
    /// The panels have to be built again, not only drawn.
    pub rebuild: bool,
    /// When which band of which equalizer was pressed last, for its double click.
    pub band_press: Option<(std::time::Instant, Id, usize)>,
}

/// Makes a player that calls its last argument from its own thread.
pub(crate) type MakePlayer = fn(Arc<Project>, Arc<Library>, Box<dyn Fn() + Send + Sync>) -> Player;

impl AudioEditor {
    pub fn new(services: AudioEditorServices, player: MakePlayer) -> Self {
        let history = History::new(Project::default());
        let (send, events) = async_channel::unbounded::<Event>();
        // The decoder and the player work on threads of their own.
        let waker = Waker::default();
        let library = Arc::new(Library::new(waker.wakes(send.clone(), || Event::Woken)));
        let player = player(
            history.present().clone(),
            library.clone(),
            Box::new(waker.wakes(send.clone(), || Event::Woken)),
        );
        Self {
            services,
            history,
            library,
            player,
            events,
            send,
            waker,
            path: None,
            selection: Selection::None,
            track: None,
            timeline: Timeline::default(),
            meter: Meter::default(),
            loudness: Loudness::default(),
            renaming: None,
            folded: HashSet::new(),
            open_effect: None,
            export: Export::with_settings(),
            export_settings: ExportSettings::default(),
            export_selection: true,
            recording: None,
            record_sources: SoundSources {
                microphone: true,
                ..Default::default()
            },
            play_along: true,
            record_menu: false,
            ringtone: Search::default(),
            importing: 0,
            opened: 0,
            closes: 0,
            dialog: None,
            asks: VecDeque::new(),
            closing: false,
            rebuild: false,
            band_press: None,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        self.history.present()
    }

    /// Takes in what a thread reported.
    pub fn take(&mut self, event: Event) {
        match event {
            Event::Woken => {
                self.waker.taken();
                self.poll();
            }
            Event::Imported { opened, at, read } => self.imported(opened, at, read),
            // The window was closed meanwhile.
            Event::Opened { closes, .. } if closes != self.closes => {}
            Event::Opened {
                before, path, read, ..
            } => match read {
                Ok(project) if Arc::ptr_eq(&before, self.project()) => {
                    self.replace_project(project, Some(path))
                }
                // Something was changed meanwhile.
                Ok(project) => self.after_saving(After::Replace(Box::new(project), path)),
                Err(e) => self.show_error(describe_failure(&path, &e)),
            },
            Event::Exported { run, result } => self.exported(run, result),
            Event::Found { run, found } => self.found(run, found),
        }
    }

    /// Follows the recording and the level that is played.
    pub fn poll(&mut self) {
        self.poll_recording();
        self.update_meter();
    }

    /// Reads the files again that could not be read: the user may have put a missing one back meanwhile.
    pub fn retry_files(&mut self) {
        if self.library.retry() {
            self.player.forget_broken();
        }
    }

    /// Makes `change` one step to undo.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Project) -> R) -> R {
        let result = self.history.edit(change);
        self.rebuild = true;
        self.changed();
        result
    }

    /// Makes `change` part of the step `name`, a drag or a slider being moved ([`Self::finish_edit`] ends it).
    pub fn edit_open<R>(&mut self, name: &str, change: impl FnOnce(&mut Project) -> R) -> R {
        let tracks = self.project().tracks.len();
        let result = self.history.edit_open(name, change);
        // The slider that is held stays as it is.
        self.rebuild |= self.project().tracks.len() != tracks;
        self.changed();
        result
    }

    pub fn finish_edit(&mut self) {
        self.history.close();
        self.rebuild = true;
    }

    /// After the project changed: the player, the selection and the ringtones found follow.
    pub fn changed(&mut self) {
        let project = self.project().clone();
        self.selection.retain(&project);
        self.track = self
            .track
            .filter(|&t| project.track(t).is_some())
            .or(project.tracks.first().map(|t| t.id));
        self.player.set_project(project);
        self.sync_range();
        self.settle_ringtone();
    }

    pub fn undo(&mut self) {
        self.go_back(History::undo);
    }

    pub fn redo(&mut self) {
        self.go_back(History::redo);
    }

    fn go_back(&mut self, go: fn(&mut History<Project>) -> bool) {
        let before = self.project().ringtone;
        if go(&mut self.history) {
            self.rebuild = true;
            self.changed();
            if self.project().ringtone != before {
                self.select_ringtone();
            }
        }
    }

    // What is selected.

    pub fn select(&mut self, selection: Selection) {
        if self.selection != selection {
            // The panel shows the range as it is dragged; it need not be built again for each move.
            self.rebuild |= !(self.timeline.is_selecting()
                && self.selection.range().is_some()
                && selection.range().is_some());
            self.selection = selection;
        }
        self.sync_range();
    }

    /// The player plays the selected range. Not while it is being dragged, as every change begins it again.
    pub fn sync_range(&mut self) {
        if !self.timeline.is_selecting() {
            self.player.set_range(self.selection.range());
        }
    }

    pub fn select_all(&mut self) {
        let clips: Vec<Id> = self.project().clips().map(|c| c.id).collect();
        self.select(if clips.is_empty() {
            Selection::None
        } else {
            Selection::Clips(clips)
        });
    }

    // Commands on what is selected.

    pub fn delete(&mut self, close: bool) {
        let selection = std::mem::take(&mut self.selection);
        if selection.is_none() {
            return;
        }
        self.edit(|p| p.delete(&selection, close));
        if let Some((from, _)) = selection.range() {
            self.seek(from);
        }
    }

    /// Deletes as the Delete key does: a part of the time goes with its time, and a clip leaves its place empty. With
    /// Shift it is the other way round.
    pub fn delete_usual(&mut self, other: bool) {
        self.delete(self.selection.range().is_some() != other);
    }

    /// A range becomes silence, and clips are muted or heard again.
    pub fn silence(&mut self) {
        match self.selection.clone() {
            Selection::Clips(clips) => {
                let muted = clips
                    .iter()
                    .all(|&c| self.project().clip(c).is_some_and(|c| c.muted));
                self.edit(|p| {
                    clips
                        .iter()
                        .for_each(|&c| p.clip_mut(c).into_iter().for_each(|c| c.muted = !muted))
                });
            }
            range => self.edit(|p| p.delete(&range, false)),
        }
    }

    /// Takes everything away but the selected range.
    pub fn keep(&mut self) {
        let Selection::Range { from, to, tracks } = std::mem::take(&mut self.selection) else {
            return;
        };
        self.edit(|p| p.keep(from, to, &tracks));
        self.timeline.fit_next = true;
        self.seek(Time::ZERO);
    }

    pub fn copy(&mut self) {
        if let Some(piece) = self.project().copy(&self.selection) {
            COPIED.set(Some(piece));
        }
    }

    pub fn cut(&mut self) {
        self.copy();
        self.delete_usual(false);
    }

    pub fn can_paste(&self) -> bool {
        COPIED.with_borrow(Option::is_some)
    }

    /// Puts what was copied at the playhead, or in place of the selected range.
    pub fn paste(&mut self) {
        let Some(piece) = COPIED.with_borrow(Clone::clone) else {
            return;
        };
        let (replaced, at) = match &self.selection {
            Selection::Range { from, tracks, .. } => (
                self.selection.clone(),
                Some((tracks.first().copied(), *from)),
            ),
            _ => (Selection::None, None),
        };
        let (track, time) = at.unwrap_or((self.track, self.player.position()));
        let made = self.edit(|p| {
            p.delete(&replaced, true);
            p.paste(&piece, track, time)
        });
        self.select(Selection::Clips(made));
        self.seek(time);
    }

    pub fn duplicate(&mut self) {
        let made = match self.selection.clone() {
            Selection::None => return,
            Selection::Clips(clips) => self.edit(|p| p.duplicate(&clips)),
            Selection::Range { to, tracks, .. } => {
                let Some(piece) = self.project().copy(&self.selection) else {
                    return;
                };
                self.edit(|p| p.paste(&piece, tracks.first().copied(), to))
            }
        };
        self.select(Selection::Clips(made));
    }

    /// Whether there is something to split: a range, or a clip under the playhead.
    pub fn can_split(&self) -> bool {
        self.selection.range().is_some()
            || !self
                .project()
                .clips_across(self.player.position(), self.selection.clips())
                .is_empty()
    }

    /// Cuts a selected range out as clips of its own, and otherwise the clips at the playhead.
    pub fn split(&mut self) {
        if self.selection.range().is_some() {
            let range = self.selection.clone();
            let made = self.edit(|p| p.take_clips(&range));
            return self.select(if made.is_empty() {
                Selection::None
            } else {
                Selection::Clips(made)
            });
        }
        let (time, only) = (self.player.position(), self.selection.clips().to_vec());
        let only = if self.project().clips_across(time, &only).is_empty() {
            Vec::new()
        } else {
            only
        };
        let made = self.edit(|p| p.split(time, &only));
        if !only.is_empty() {
            self.select(Selection::Clips(made));
        }
    }

    pub fn can_trim(&self) -> bool {
        self.selection.range().is_none()
            && !self
                .project()
                .clips_across(self.player.position(), self.selection.clips())
                .is_empty()
    }

    /// Cuts off what is before or after the playhead of the selected clips, or of all under it.
    pub fn trim_to_playhead(&mut self, edge: Edge) {
        if self.can_trim() {
            let (time, only) = (self.player.position(), self.selection.clips().to_vec());
            self.edit(|p| p.trim_to(time, edge, &only));
        }
    }

    pub fn fade(&mut self, edge: Edge) {
        let selection = self.selection.clone();
        self.edit(|p| p.fade(&selection, edge, USUAL_LENGTH));
    }

    pub fn can_join(&self) -> bool {
        !self.project().joinable(self.selection.clips()).is_empty()
    }

    pub fn join(&mut self) {
        let clips = self.selection.clips().to_vec();
        self.edit(|p| p.join(&clips));
    }

    /// Makes room on every track, or on those of the selected range and as long as that.
    pub fn insert_silence(&mut self) {
        let (time, length, tracks) = match &self.selection {
            Selection::Range { from, to, tracks } => (*from, *to - *from, tracks.clone()),
            _ => (
                self.player.position(),
                USUAL_LENGTH,
                self.project().tracks.iter().map(|t| t.id).collect(),
            ),
        };
        self.edit(|p| p.insert_silence(time, length, &tracks));
    }

    /// Takes the pauses out of the selected clips, or of all when none is selected.
    pub fn remove_silences(&mut self) {
        let range = self.selection.clone();
        let library = self.library.clone();
        self.edit(|p| {
            let clips = if range.is_none() {
                p.clips().map(|c| c.id).collect()
            } else {
                p.take_clips(&range)
            };
            for id in clips {
                let Some(c) = p.clip(id) else { continue };
                let Some(sound) = p
                    .source(c.source)
                    .map(|s| library.get(s, p.rate))
                    .filter(|s| s.is_done())
                else {
                    continue;
                };
                let times: Vec<(Time, Time)> = sound
                    .pauses(
                        p.sample_at(c.offset),
                        p.sample_at(c.offset + c.span()),
                        p.rate,
                    )
                    .into_iter()
                    .map(|(a, b)| (p.time_of(a), p.time_of(b)))
                    .collect();
                p.take_out(id, &times);
            }
        });
        self.select(Selection::None);
    }

    pub fn add_marker(&mut self) {
        let time = self.player.position();
        self.edit(|p| p.add_marker(time));
    }

    // Tracks.

    pub fn add_track(&mut self) {
        let id = self.edit(|p| p.add_track(String::new()));
        self.track = Some(id);
    }

    pub fn change_track(&mut self, id: Id, change: impl FnOnce(&mut Track)) {
        self.edit(|p| p.track_mut(id).map(change));
    }

    /// The name of a track: the one it was given, or its number.
    pub fn track_name(&self, track: &Track) -> String {
        if track.name.is_empty() {
            self.track_number(track)
        } else {
            track.name.clone()
        }
    }

    fn track_number(&self, track: &Track) -> String {
        let number = self
            .project()
            .tracks
            .iter()
            .position(|t| t.id == track.id)
            .unwrap_or(0)
            + 1;
        tr(a::NewTrack).replace("{0}", &number.to_string())
    }

    /// The number and the name of a track, where it could be taken for a clip.
    pub fn numbered_name(&self, track: &Track) -> String {
        if track.name.is_empty() {
            self.track_number(track)
        } else {
            format!("{} · {}", self.track_number(track), track.name)
        }
    }

    pub fn clip_name(&self, clip: &Clip) -> String {
        self.project()
            .source(clip.source)
            .map(Source::name)
            .unwrap_or_default()
    }

    /// Opens a text box for a track's name, in place of it.
    pub fn rename_track(&mut self, id: Id) {
        self.renaming = self.project().track(id).map(|t| t.id);
        self.rebuild = true;
    }

    /// Ends the text box: `name` is the track's from now on, or it keeps the one it had.
    pub fn finish_rename(&mut self, name: Option<String>) {
        let Some(id) = self.renaming.take() else {
            return;
        };
        self.rebuild = true;
        let Some(name) = name.map(|n| n.trim().to_owned()) else {
            return;
        };
        if self
            .project()
            .track(id)
            .is_some_and(|t| self.track_name(t) != name)
        {
            self.change_track(id, |t| t.name = name);
        }
    }

    // Playing.

    pub fn seek(&mut self, time: Time) {
        self.player.seek(time.clamp(
            Time::ZERO,
            self.project().duration().max(self.player.position()),
        ));
    }

    pub fn seek_by(&mut self, seconds: f64) {
        self.seek(
            (self.player.position() + Time::from_seconds(seconds))
                .clamp(Time::ZERO, self.project().duration()),
        );
    }

    pub fn toggle_play(&mut self) {
        if self.recording.is_some() {
            return self.stop_recording();
        }
        self.player.toggle();
    }

    pub fn toggle_loop(&mut self) {
        self.player.set_looping(!self.player.is_looping());
    }

    // Files.

    /// Opens a project, or adds the sound of files to this one: at a place on a track, or each on a new track.
    pub fn open_files(&mut self, files: Vec<PathBuf>, at: Option<(Option<Id>, Time)>) {
        if let Some(project) = files.iter().find(|f| {
            f.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(file::EXTENSION))
        }) {
            if self.recording.is_none() {
                self.after_saving(After::Open(project.clone()));
            }
            return;
        }
        self.import(files, at);
    }

    pub fn import(&mut self, files: Vec<PathBuf>, at: Option<(Option<Id>, Time)>) {
        if files.is_empty() {
            return;
        }
        self.importing += 1;
        self.rebuild = true;
        let (opened, send) = (self.opened, self.send.clone());
        thread("audio-editor-import", move || {
            let read = files.into_iter().map(|f| (probe(&f), f)).collect();
            let _ = send.try_send(Event::Imported { opened, at, read });
        });
    }

    fn imported(
        &mut self,
        opened: u64,
        at: Option<(Option<Id>, Time)>,
        read: Vec<(anyhow::Result<(Source, u32)>, PathBuf)>,
    ) {
        self.importing -= 1;
        self.rebuild = true;
        if self.opened != opened {
            return;
        }
        let (mut good, mut failed) = (Vec::new(), Vec::new());
        for (source, path) in read {
            match source {
                Ok(source) => good.push(source),
                Err(e) => failed.push(describe_failure(&path, &e)),
            }
        }
        if !good.is_empty() {
            self.timeline.fit_next |= self.project().is_empty();
            let clips = self.edit(|p| add_sources(p, good, at));
            let track = clips
                .first()
                .and_then(|&c| self.project().find(c))
                .map(|(t, _)| self.project().tracks[t].id);
            self.track = track.or(self.track);
            if clips.len() == 1 {
                self.select(Selection::Clips(clips));
            }
        }
        if !failed.is_empty() {
            self.show_error(failed.join("\n"));
        }
    }

    pub fn is_importing(&self) -> bool {
        self.importing > 0
    }

    /// Where the import dialog starts: the folder last used, or the usual one when there is none any more.
    pub fn import_folder(&self) -> Option<PathBuf> {
        let last = self
            .services
            .import_folder
            .as_ref()
            .and_then(|f| f())
            .filter(|f| f.is_dir());
        last.or_else(|| self.services.default_folder.clone())
    }

    pub fn browse_audio(&mut self) {
        let folder = self.import_folder();
        self.asks.push_back(Ask::Audio { folder });
    }

    pub fn browse_project(&mut self) {
        if self.recording.is_none() {
            self.asks.push_back(Ask::Project);
        }
    }

    /// The user chose `paths` in the dialog of `ask`.
    pub fn answer(&mut self, ask: Ask, paths: Vec<PathBuf>) {
        let Some(first) = paths.first().cloned() else {
            return;
        };
        match ask {
            Ask::Audio { .. } => {
                if let (Some(save), Some(folder)) =
                    (self.services.save_import_folder.clone(), first.parent())
                {
                    save(folder.to_path_buf());
                }
                self.import(paths, None);
            }
            Ask::Project => self.after_saving(After::Open(first)),
            Ask::SaveProject { then, .. } => {
                self.write(with_extension(first, file::EXTENSION), then)
            }
            Ask::Export { extension, .. } => self.start_export(with_extension(first, extension)),
        }
    }

    /// Runs `then` once the changes are saved or given up; not at all when the user cancels.
    pub fn after_saving(&mut self, then: After) {
        if self.history.is_saved() {
            return self.go_on(then);
        }
        let question = tr(ph::PhotoEditorWindow_SaveChangesPrompt).replace("{0}", &self.name());
        self.show_dialog(Dialog::SaveChanges { question, then });
    }

    fn go_on(&mut self, then: After) {
        match then {
            After::Nothing => {}
            After::New => self.replace_project(Project::default(), None),
            After::Open(path) => {
                let (closes, before, send) =
                    (self.closes, self.project().clone(), self.send.clone());
                thread("audio-editor-open", move || {
                    let read = file::open(&path);
                    let _ = send.try_send(Event::Opened {
                        closes,
                        before,
                        path,
                        read,
                    });
                });
            }
            After::Replace(project, path) => self.replace_project(*project, Some(path)),
            After::Close => self.shut(),
        }
    }

    /// The answer to the question about unsaved changes, `None` for Cancel.
    pub fn answer_dialog(&mut self, save: Option<bool>) {
        self.rebuild = true;
        let Some(Dialog::SaveChanges { then, .. }) = self.dialog.take() else {
            return;
        };
        match save {
            Some(true) => self.save(false, then),
            Some(false) => self.go_on(then),
            None => {}
        }
    }

    /// The close button.
    pub fn close(&mut self) {
        // A second question would hide the first, and an export would be lost.
        if self.dialog.is_some() || self.export.is_running() {
            return;
        }
        if self.recording.is_some() {
            // What was recorded comes onto the timeline first, where it can be saved or given up.
            return self.stop_recording();
        }
        self.after_saving(After::Close);
    }

    /// Lets the window go. The editor stays for the next time it opens, so nothing of this time may be left in it.
    fn shut(&mut self) {
        self.replace_project(Project::default(), None);
        self.dialog = None;
        self.export.let_go();
        self.asks.clear();
        self.closes += 1;
        self.closing = true;
    }

    /// Shows another project, with nothing to undo.
    pub fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        self.player.pause();
        self.player.set_looping(false);
        self.opened += 1;
        self.history = History::new(project);
        self.path = path;
        self.selection = Selection::None;
        (self.recording, self.renaming, self.open_effect) = (None, None, None);
        self.timeline.let_go();
        self.timeline.fit_next = true;
        self.library.clear();
        self.forget_ringtones();
        self.rebuild = true;
        self.changed();
        self.player.seek(Time::ZERO);
    }

    pub fn new_project(&mut self) {
        if self.recording.is_none() {
            self.after_saving(After::New);
        }
    }

    /// The folder for a new file: the project's, or the usual one.
    pub fn folder(&self) -> PathBuf {
        self.path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(|| self.services.default_folder.clone())
            .unwrap_or_default()
    }

    /// Saves the project, asking where when it has no file yet or `elsewhere`; then does `then`.
    pub fn save(&mut self, elsewhere: bool, then: After) {
        if let Some(path) = self.path.clone().filter(|_| !elsewhere) {
            return self.write(path, then);
        }
        let name = format!("{}.{}", self.name(), file::EXTENSION);
        self.asks.push_back(Ask::SaveProject {
            folder: self.folder(),
            name,
            then,
        });
    }

    fn write(&mut self, path: PathBuf, then: After) {
        self.finish_edit();
        match file::save(self.project(), &path) {
            Ok(()) => {
                self.history.mark_saved();
                self.path = Some(path);
                self.go_on(then);
            }
            Err(e) => self.show_error(format!("{e:#}")),
        }
    }

    /// The project's name: its file's, or its first sound's.
    pub fn name(&self) -> String {
        let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned());
        let first = || self.project().sources.first().and_then(|s| stem(&s.path));
        self.path
            .as_deref()
            .and_then(stem)
            .or_else(first)
            .unwrap_or_else(|| tr(ph::NewDocumentDialog_Untitled).to_owned())
    }

    /// The name with a star for unsaved changes.
    pub fn marked_name(&self) -> String {
        format!(
            "{}{}",
            if self.history.is_saved() { "" } else { "*" },
            self.name()
        )
    }

    pub fn show_error(&mut self, text: String) {
        // The question about unsaved changes waits for an answer; what it guards must not be lost to a message.
        if matches!(self.dialog, Some(Dialog::SaveChanges { .. })) {
            log::error!("{text}");
            return;
        }
        self.show_dialog(Dialog::Error(text));
    }

    fn show_dialog(&mut self, dialog: Dialog) {
        self.dialog = Some(dialog);
        self.rebuild = true;
    }

    // Keys.

    /// Whether something over the editor takes the input.
    pub fn is_blocked(&self) -> bool {
        self.dialog.is_some() || self.export.is_open()
    }

    /// Does what a key is for in the editor. Whether it is for anything. `command` is Ctrl, and Cmd on macOS.
    pub fn shortcut(&mut self, key: &str, command: bool, shift: bool) -> bool {
        if self.is_blocked() {
            if key == "escape" {
                if self.dialog.is_some() {
                    self.answer_dialog(None);
                } else {
                    self.close_export();
                }
                return true;
            }
            return false;
        }
        match (command, shift, key) {
            (true, false, "z") => self.undo(),
            (true, true, "z") | (true, false, "y") => self.redo(),
            (true, false, "n") => self.new_project(),
            (true, false, "o") => self.browse_project(),
            (true, false, "s") => self.save(false, After::Nothing),
            (true, true, "s") => self.save(true, After::Nothing),
            (true, false, "i") => self.browse_audio(),
            (true, false, "e") => self.open_export(),
            (true, false, "x") => self.cut(),
            (true, false, "c") => self.copy(),
            (true, false, "v") => self.paste(),
            (true, false, "d") => self.duplicate(),
            (true, false, "a") => self.select_all(),
            (true, false, "l") => self.silence(),
            (true, false, "t") => self.keep(),
            (true, false, "j") => self.join(),
            (true, _, "=" | "plus") => self.zoom_timeline(1.25),
            (true, false, "-") => self.zoom_timeline(0.8),
            (true, false, "0") => self.fit_timeline(),
            (false, false, "z") => self.zoom_to_selection(),
            (false, false, "s") => self.split(),
            (false, false, "q") => self.trim_to_playhead(Edge::Start),
            (false, false, "w") => self.trim_to_playhead(Edge::End),
            (false, false, "m") => self.add_marker(),
            (false, false, "n") => self.toggle_snapping(),
            (false, false, "l") => self.toggle_loop(),
            (false, false, "r") => self.toggle_recording(),
            (false, shift, "delete" | "backspace") => self.delete_usual(shift),
            (false, false, "space") => self.toggle_play(),
            (false, false, "home") => self.seek(Time::ZERO),
            (false, false, "end") => self.seek(self.project().duration()),
            (false, shift, "left") => self.seek_by(if shift { -5.0 } else { -1.0 }),
            (false, shift, "right") => self.seek_by(if shift { 5.0 } else { 1.0 }),
            (false, false, "escape") => self.select(Selection::None),
            _ => return false,
        }
        true
    }
}

/// Why a file could not be opened, for the user.
fn describe_failure(path: &Path, e: &anyhow::Error) -> String {
    if e.is::<file::Newer>() {
        tr(v::NewerProject).to_owned()
    } else {
        sharex_nsh_media_ui::describe_failure(path, e, tr(a::LibrariesMissing))
    }
}

/// Adds files to a project, and a clip of each: at a place on a track one after another, or each at the start of a track of
/// its own. Gives the clips.
pub(crate) fn add_sources(
    p: &mut Project,
    sources: Vec<(Source, u32)>,
    at: Option<(Option<Id>, Time)>,
) -> Vec<Id> {
    let mut made = Vec::new();
    let mut place = at;
    for (source, rate) in sources {
        // A project with nothing in it takes the rate of its first file, so that one isn't converted.
        if p.sources.is_empty() {
            p.set_rate(Project::usual_rate(rate));
        }
        let name = source.name();
        let id = p.add_source(source);
        let track = match place {
            Some((Some(track), _)) => track,
            _ => p
                .tracks
                .iter()
                .find(|t| t.clips.is_empty() && at.is_none())
                .map(|t| t.id)
                .unwrap_or_else(|| p.add_track(String::new())),
        };
        if let Some(track) = p
            .track_mut(track)
            .filter(|t| t.clips.is_empty() && t.name.is_empty())
        {
            track.name = name;
        }
        let Some(clip) = p.new_clip(id) else { continue };
        let (clip_id, length) = (clip.id, clip.length);
        let start = p.insert(track, clip, place.map_or(Time::ZERO, |(_, time)| time));
        if place.is_some() {
            place = start.map(|s| (Some(track), s + length));
        }
        made.push(clip_id);
    }
    made
}
impl Editor for AudioEditor {
    type Ask = Ask;
    type Event = Event;

    fn take_requests(&mut self) -> Requests<Ask> {
        Requests {
            rebuild: std::mem::take(&mut self.rebuild),
            closing: std::mem::take(&mut self.closing),
            asks: std::mem::take(&mut self.asks),
        }
    }

    fn pick(h: Handle, ask: Ask) {
        crate::window::pick(h, ask);
    }

    fn events(&self) -> async_channel::Receiver<Event> {
        self.events.clone()
    }

    fn take(&mut self, event: Event) {
        self.take(event);
    }

    fn is_running(&self) -> bool {
        self.player.is_playing()
            || self.recording.is_some()
            || self.meter.is_falling()
            || self.export.is_running()
            || self.ringtone.is_running()
    }

    fn poll(&mut self) {
        self.poll();
    }

    fn rebuild(&mut self) {
        self.rebuild = true;
    }

    fn folded(&mut self) -> &mut HashSet<&'static str> {
        &mut self.folded
    }

    fn end_step(&mut self) {
        self.history.close();
    }

    fn position(&self) -> Time {
        self.player.position()
    }

    fn is_playing(&self) -> bool {
        self.player.is_playing()
    }

    fn apply_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    fn loudness(&mut self) -> &mut Loudness {
        &mut self.loudness
    }

    fn toggle_play(&mut self) {
        self.toggle_play();
    }

    fn closes(&self) -> u64 {
        self.closes
    }

    fn is_blocked(&self) -> bool {
        self.is_blocked()
    }

    fn shortcut(&mut self, key: &str, command: bool, shift: bool) -> bool {
        self.shortcut(key, command, shift)
    }

    fn open_files(&mut self, files: Vec<PathBuf>) {
        self.open_files(files, None);
    }

    fn drop_files(&mut self, files: Vec<PathBuf>, at: Option<Place>) {
        let origin = self.timeline.origin;
        let at = at.and_then(|(x, y)| self.drop_place((x - origin.0, y - origin.1)));
        self.open_files(files, at);
    }

    fn close(&mut self) {
        self.close();
    }
}

impl Exports for AudioEditor {
    fn export(&mut self) -> &mut Export {
        &mut self.export
    }

    fn file_actions(&self) -> FileActions {
        self.services.file_actions.clone()
    }
}
