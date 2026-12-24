//! The editor without its window: the sound, the part of it to keep, the player and every command. The window sends the
//! user's input here and draws what it finds, so all of it can be tested without one.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sharex_l10n::{audio_editor as a, photo_editor as ph, tr};
use sharex_nsh_media_ui::export::{Export, Exported, Exports, FileActions};
use sharex_nsh_media_ui::transport::Loudness;
use sharex_nsh_media_ui::{Editor, Requests, Waker, describe_failure, thread, with_extension};
use sharex_video_editor::export::{Quality, SoundFormat, export_sound};
use sharex_video_editor::history::History;
use sharex_video_editor::model::{Clip, Media, Project};
use sharex_video_editor::player::Player;
use sharex_video_editor::previews::{Preview, Previews};
use sharex_video_editor::probe::probe;
use sharex_video_editor::time::Time;

use crate::AudioEditorServices;
use crate::wave::Wave;

pub(crate) type Handle = sharex_nsh_media_ui::Handle<AudioEditor>;

/// iOS takes no longer ringtone, in seconds.
pub(crate) const RINGTONE_LIMIT: i64 = 30;
/// What a sound is shortened to for a ringtone: the end of an AAC file can be a little later than what is in it.
pub(crate) const RINGTONE_LENGTH: i64 = 29;

/// What the threads of the editor report to it.
pub(crate) enum Event {
    /// The player has something new.
    Woken,
    Preview(Preview),
    /// `opened` says for which file it was read.
    Opened { opened: u64, before: Arc<Project>, path: PathBuf, read: anyhow::Result<Media> },
    Exported { run: u64, result: Exported },
}

/// What to do once the changes are saved or given up.
#[derive(Clone)]
pub(crate) enum After {
    Nothing,
    Open(PathBuf),
    Show(Arc<Project>),
    Close,
}

/// A file dialog the window has to show; the answer goes to [`AudioEditor::answer`].
#[derive(Clone)]
pub(crate) enum Ask {
    Sound { folder: Option<PathBuf> },
    Save { opened: u64, folder: PathBuf, name: String, format: SoundFormat, then: After },
}

pub(crate) type Dialog = sharex_nsh_media_ui::dialog::Dialog<After>;

pub(crate) struct AudioEditor {
    pub services: AudioEditorServices,
    pub history: History,
    pub player: Player,
    /// What the player has is the part to keep, as it is saved. Else it is the whole file, to look for that part.
    hears_part: bool,
    previews: Previews,
    events: async_channel::Receiver<Event>,
    send: async_channel::Sender<Event>,
    waker: Waker,
    /// How loud the file is all along, once that is known, and longer with time.
    pub levels: Option<Arc<Vec<u8>>>,
    pub wave: Wave,
    pub format: SoundFormat,
    pub quality: Quality,
    folded: HashSet<&'static str>,
    export: Export,
    /// What waits for the file that is being saved.
    then: After,
    /// Goes up with every file opened: what was read for the one before is not for this one.
    opened: u64,
    closes: u64,
    loudness: Loudness,
    pub dialog: Option<Dialog>,
    pub asks: VecDeque<Ask>,
    closing: bool,
    rebuild: bool,
    /// What the window was drawn with.
    was_broken: bool,
}

impl AudioEditor {
    pub fn new(services: AudioEditorServices) -> Self {
        let history = History::new(Project::default());
        let (send, events) = async_channel::unbounded::<Event>();
        // The player and the previews work on threads of their own.
        let waker = Waker::default();
        let player = Player::sound_only(history.present().clone(), waker.wakes(send.clone(), || Event::Woken));
        let deliver = send.clone();
        let previews = Previews::new(move |p| {
            let _ = deliver.try_send(Event::Preview(p));
        });
        Self {
            services,
            history,
            player,
            hears_part: false,
            previews,
            events,
            send,
            waker,
            levels: None,
            wave: Wave::default(),
            format: SoundFormat::default(),
            quality: Quality::High,
            folded: HashSet::new(),
            export: Export::default(),
            then: After::Nothing,
            opened: 0,
            closes: 0,
            loudness: Loudness::default(),
            dialog: None,
            asks: VecDeque::new(),
            closing: false,
            rebuild: false,
            was_broken: false,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        self.history.present()
    }

    /// The part to keep, unless nothing is open.
    pub fn clip(&self) -> Option<&Clip> {
        self.project().sound_clip()
    }

    pub fn has_sound(&self) -> bool {
        self.clip().is_some()
    }

    /// Where the part to keep starts and ends.
    pub fn range(&self) -> (Time, Time) {
        self.clip().map_or((Time::ZERO, Time::ZERO), |c| (c.start, c.end()))
    }

    pub fn length(&self) -> Time {
        let (start, end) = self.range();
        end - start
    }

    /// How long the file is.
    pub fn duration(&self) -> Time {
        self.project().media.first().map_or(Time::ZERO, |m| m.duration)
    }

    /// Whether the file can't be read: it may have been moved since it was opened.
    pub fn is_broken(&self) -> bool {
        self.project().media.first().is_some_and(|m| self.player.broken().contains_key(&m.path))
    }

    /// Tries it again: the user may have put it back.
    pub fn retry_file(&mut self) {
        if self.is_broken() {
            self.player.retry();
            self.was_broken = false;
            self.ask_levels();
            self.rebuild = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn opened(&self) -> u64 {
        self.opened
    }

    /// Whether the part is too long for the ringtone it would be saved as.
    pub fn is_too_long(&self) -> bool {
        self.format == SoundFormat::M4r && self.length() > seconds(RINGTONE_LIMIT)
    }

    // Changes.

    /// Makes `change` one step to undo.
    fn edit(&mut self, change: impl FnOnce(&mut Project)) {
        self.history.edit(change);
        self.changed();
    }

    /// Makes `change` part of the step `name`, a drag or a slider being moved.
    pub fn edit_open(&mut self, name: &str, change: impl FnOnce(&mut Project)) {
        self.history.edit_open(name, change);
        self.changed();
    }

    pub fn change_clip(&mut self, name: &str, change: impl FnOnce(&mut Clip)) {
        self.edit_open(name, |p| {
            if let Some(id) = p.sound_clip().map(|c| c.id)
                && let Some(clip) = p.clip_mut(id)
            {
                change(clip);
            }
        });
    }

    /// The player follows the sound.
    fn changed(&mut self) {
        self.hears_part &= self.player.is_playing();
        self.player.set_project(if self.hears_part { self.project().clone() } else { Arc::new(self.project().sound_whole()) });
    }

    pub fn undo(&mut self) {
        if self.history.undo() {
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if self.history.redo() {
            self.changed();
        }
    }

    pub fn set_range(&mut self, start: Time, end: Time) {
        self.edit(|p| {
            p.set_sound_range(start, end);
        });
    }

    /// Starts the part at `time`. One after its end takes all that follows.
    pub fn set_start(&mut self, time: Time) {
        let end = self.range().1;
        self.set_range(time, if time < end { end } else { Time::MAX });
    }

    /// Ends the part at `time`. One before its start takes all until there.
    pub fn set_end(&mut self, time: Time) {
        let start = self.range().0;
        self.set_range(if time > start { start } else { Time::ZERO }, time);
    }

    pub fn start_here(&mut self) {
        self.set_start(self.player.position());
    }

    pub fn end_here(&mut self) {
        self.set_end(self.player.position());
        // The next Space plays what is kept.
        if !self.player.is_playing() {
            self.seek(self.range().0);
        }
    }

    pub fn shorten(&mut self) {
        let start = self.range().0;
        self.set_range(start, start + seconds(RINGTONE_LENGTH));
    }

    // The playhead.

    /// Moves the playhead. In the part to keep the player goes on with that, and elsewhere with the file.
    pub fn seek(&mut self, time: Time) {
        let (start, end) = self.range();
        self.hear(self.player.is_playing() && time >= start && time < end);
        self.player.seek(time);
    }

    fn hear(&mut self, part: bool) {
        if self.hears_part != part {
            self.hears_part = part;
            self.player.set_project(if part { self.project().clone() } else { Arc::new(self.project().sound_whole()) });
        }
    }

    /// Plays the part to keep as it will be saved when the playhead is in it, or at its end, and else the file.
    pub fn toggle_play(&mut self) {
        if self.player.is_playing() {
            return self.player.pause();
        }
        if !self.has_sound() {
            return;
        }
        let (start, end) = self.range();
        let now = self.player.position();
        let frame = self.project().canvas.rate.frame();
        // At the end of the part, or of the file, it starts over.
        let over = (now >= end - frame && now <= end + frame) || now >= self.duration() - frame;
        let from = if over { start } else { now };
        self.hear(from >= start && from < end);
        self.player.seek(from);
        self.player.play();
    }

    fn step(&mut self, by: f64) {
        self.seek((self.player.position() + Time::from_seconds(by)).max(Time::ZERO));
    }

    pub fn go_to_start(&mut self) {
        self.seek(self.range().0);
    }

    pub fn go_to_end(&mut self) {
        self.seek(self.range().1);
    }

    // Files.

    pub fn open_files(&mut self, files: Vec<PathBuf>) {
        if self.is_blocked() {
            return;
        }
        // One sound at a time.
        if let Some(first) = files.iter().find(|f| crate::opens(f)).or(files.first()) {
            self.after_saving(After::Open(first.clone()));
        }
    }

    fn read(&mut self, path: PathBuf) {
        self.opened += 1;
        let (opened, before, send) = (self.opened, self.project().clone(), self.send.clone());
        thread("audio-editor-open", move || {
            let read = probe(&path);
            let _ = send.try_send(Event::Opened { opened, before, path, read });
        });
    }

    fn take_file(&mut self, before: &Arc<Project>, path: &Path, read: anyhow::Result<Media>) {
        if self.is_blocked() {
            return;
        }
        let project = match read {
            Ok(media) => Project::of_sound(media),
            Err(e) => return self.show_error(describe_failure(path, &e, tr(a::LibrariesMissing))),
        };
        let Some(project) = project.map(Arc::new) else {
            let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
            return self.show_error(tr(a::NoSound).replace("{0}", &name));
        };
        if Arc::ptr_eq(before, self.project()) {
            self.show(project);
        } else {
            // Something was changed meanwhile.
            self.after_saving(After::Show(project));
        }
    }

    /// Shows another sound, or none, with nothing to undo.
    pub(crate) fn show(&mut self, project: Arc<Project>) {
        self.player.pause();
        self.player.retry();
        self.opened += 1;
        self.history = History::new(Arc::unwrap_or_clone(project));
        self.levels = None;
        self.wave.reset();
        self.was_broken = false;
        self.rebuild = true;
        self.changed();
        self.ask_levels();
        self.seek(Time::ZERO);
    }

    fn ask_levels(&mut self) {
        if let Some(media) = self.history.present().media.first() {
            self.previews.request(media);
        }
    }

    pub fn browse(&mut self) {
        if self.is_blocked() {
            return;
        }
        let last = self.services.import_folder.as_ref().and_then(|f| f()).filter(|f| f.is_dir());
        let folder = last.or_else(|| self.services.default_folder.clone());
        self.asks.push_back(Ask::Sound { folder });
    }

    /// Asks where to save the part to keep; then does `then`.
    pub fn save(&mut self, then: After) {
        if self.is_blocked() {
            return;
        }
        let Some(source) = self.project().media.first().map(|m| m.path.clone()) else { return };
        let beside = source.parent().filter(|f| f.is_dir()).map(Path::to_path_buf);
        let folder = beside.or_else(|| self.services.default_folder.clone()).unwrap_or_default();
        // A phone shows a ringtone by this name.
        let name = free_name(&folder.join(format!("{}.{}", self.name(), self.format.extension())));
        let name = name.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.asks.push_back(Ask::Save { opened: self.opened, folder, name, format: self.format, then });
    }

    pub fn save_as(&mut self) {
        self.save(After::Nothing);
    }

    /// The user chose `paths` in the dialog of `ask`.
    pub fn answer(&mut self, ask: Ask, paths: Vec<PathBuf>) {
        let Some(first) = paths.into_iter().next() else { return };
        if self.is_blocked() {
            return;
        }
        match ask {
            Ask::Sound { .. } => {
                if let (Some(save), Some(folder)) = (self.services.save_import_folder.clone(), first.parent()) {
                    save(folder.to_path_buf());
                }
                self.after_saving(After::Open(first));
            }
            Ask::Save { opened, format, then, .. } => {
                if opened != self.opened {
                    return;
                }
                let path = with_extension(first.clone(), format.extension());
                // The dialog asked only about the name it knew.
                let path = if path == first { path } else { free_name(&path) };
                self.write(path, then);
            }
        }
    }

    fn write(&mut self, path: PathBuf, then: After) {
        if self.export.is_running() {
            return;
        }
        self.player.pause();
        self.history.close();
        self.opened += 1;
        let (project, quality, send) = (self.project().sound_alone(), self.quality, self.send.clone());
        self.then = then;
        self.rebuild = true;
        self.export.start("audio-editor-save", path, move |path, cancel, progress| export_sound(&project, quality, path, cancel, progress), move |run, result| {
            let _ = send.try_send(Event::Exported { run, result });
        });
    }

    fn exported(&mut self, run: u64, result: Exported) {
        self.rebuild = true;
        let Some(path) = self.export.finish(run, result) else {
            if !self.export.is_running() {
                self.then = After::Nothing;
            }
            return;
        };
        self.history.mark_saved();
        if let Some(tell) = self.services.on_exported.clone() {
            tell(path);
        }
        match std::mem::replace(&mut self.then, After::Nothing) {
            After::Nothing => {}
            then => {
                self.export.close();
                self.go_on(then);
            }
        }
    }

    /// Runs `then` once the changes are saved or given up; not at all when the user cancels.
    pub fn after_saving(&mut self, then: After) {
        if self.dialog.is_some() || self.export.is_running() {
            return;
        }
        if self.history.is_saved() {
            return self.go_on(then);
        }
        self.opened += 1;
        let question = tr(ph::PhotoEditorWindow_SaveChangesPrompt).replace("{0}", &self.name());
        self.show_dialog(Dialog::SaveChanges { question, then });
    }

    fn go_on(&mut self, then: After) {
        match then {
            After::Nothing => {}
            After::Open(path) => self.read(path),
            After::Show(project) => self.show(project),
            After::Close => self.shut(),
        }
    }

    /// The answer to the question about unsaved changes, `None` for Cancel.
    pub fn answer_dialog(&mut self, save: Option<bool>) {
        self.rebuild = true;
        let Some(Dialog::SaveChanges { then, .. }) = self.dialog.take() else { return };
        match save {
            Some(true) => self.save(then),
            Some(false) => self.go_on(then),
            None => {}
        }
    }

    /// The close button.
    pub fn close(&mut self) {
        // A second question would hide the first, and a file being saved would be lost.
        if self.dialog.is_none() && !self.export.is_running() {
            if self.export.is_open() {
                self.export.close();
                self.rebuild = true;
            }
            self.after_saving(After::Close);
        }
    }

    /// Lets the window go. The editor stays for the next time it opens, so nothing of this time may be left in it.
    fn shut(&mut self) {
        self.show(Arc::default());
        self.dialog = None;
        self.then = After::Nothing;
        self.export.let_go();
        self.asks.clear();
        self.closes += 1;
        self.closing = true;
    }

    /// The name of the file without its extension.
    pub fn name(&self) -> String {
        let stem = self.project().media.first().and_then(|m| m.path.file_stem());
        stem.map_or_else(|| tr(ph::NewDocumentDialog_Untitled).to_owned(), |s| s.to_string_lossy().into_owned())
    }

    /// What the window is named after: the file, with a star for changes that were not saved. Nothing without a file.
    pub fn marked_name(&self) -> String {
        let Some(media) = self.project().media.first() else { return String::new() };
        format!("{}{}", if self.history.is_saved() { "" } else { "*" }, media.name())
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
}

pub(crate) fn seconds(s: i64) -> Time {
    Time::from_seconds(s as f64)
}

/// `path`, or with a number after its name when there is such a file.
fn free_name(path: &Path) -> PathBuf {
    let name = |n: u32| {
        let (stem, extension) = (path.file_stem().unwrap_or_default().to_string_lossy(), path.extension().unwrap_or_default().to_string_lossy());
        path.with_file_name(format!("{stem} ({n}).{extension}"))
    };
    std::iter::once(path.to_path_buf()).chain((2..1000).map(name)).find(|p| !p.exists()).unwrap_or_else(|| path.to_path_buf())
}

impl Editor for AudioEditor {
    type Ask = Ask;
    type Event = Event;

    fn take_requests(&mut self) -> Requests<Ask> {
        Requests { rebuild: std::mem::take(&mut self.rebuild), closing: std::mem::take(&mut self.closing), asks: std::mem::take(&mut self.asks) }
    }

    fn pick(h: Handle, ask: Ask) {
        crate::window::pick(h, ask);
    }

    fn events(&self) -> async_channel::Receiver<Event> {
        self.events.clone()
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Woken => {
                self.waker.taken();
                // It may have found that the file can't be read.
                let broken = self.is_broken();
                self.rebuild |= std::mem::replace(&mut self.was_broken, broken) != broken;
            }
            Event::Preview(Preview::Levels { path, levels }) if self.project().media.first().is_some_and(|m| m.path == path) => self.levels = Some(levels),
            Event::Preview(_) => {}
            // Another file was opened meanwhile, or the window was closed.
            Event::Opened { opened, .. } if opened != self.opened => {}
            Event::Opened { before, path, read, .. } => self.take_file(&before, &path, read),
            Event::Exported { run, result } => self.exported(run, result),
        }
    }

    fn is_running(&self) -> bool {
        self.player.is_playing() || self.export.is_running()
    }

    fn rebuild(&mut self) {
        self.rebuild = true;
    }

    fn folded(&mut self) -> &mut HashSet<&'static str> {
        &mut self.folded
    }

    fn history(&mut self) -> &mut History {
        &mut self.history
    }

    fn player(&self) -> &Player {
        &self.player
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
        self.dialog.is_some() || self.export.is_open()
    }

    fn shortcut(&mut self, key: &str, command: bool, shift: bool) -> bool {
        if self.is_blocked() {
            if key != "escape" {
                return false;
            }
            if self.dialog.is_some() {
                self.answer_dialog(None);
            } else {
                self.close_export();
            }
            return true;
        }
        match (command, shift, key) {
            (true, false, "o") => self.browse(),
            _ if !self.has_sound() => return false,
            (true, false, "z") => self.undo(),
            (true, true, "z") | (true, false, "y") => self.redo(),
            (true, _, "s") => self.save_as(),
            (true, _, "=" | "plus") => self.zoom(1.25),
            (true, false, "-") => self.zoom(0.8),
            (true, false, "0") => self.fit(),
            (false, false, "space") => self.toggle_play(),
            (false, false, "q") => self.start_here(),
            (false, false, "w") => self.end_here(),
            (false, false, "left") => self.step(-0.1),
            (false, false, "right") => self.step(0.1),
            (false, true, "left") => self.step(-1.0),
            (false, true, "right") => self.step(1.0),
            (false, false, "home") => self.go_to_start(),
            (false, false, "end") => self.go_to_end(),
            _ => return false,
        }
        true
    }

    fn open_files(&mut self, files: Vec<PathBuf>) {
        self.open_files(files);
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
