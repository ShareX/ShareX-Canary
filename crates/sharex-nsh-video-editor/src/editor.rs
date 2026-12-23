//! The editor without its window: the project, the player, the selection and every command. The window sends the user's
//! input here and draws what it finds, so all of it can be tested without one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use nsh_core::element::ImageSrc;
use sharex_l10n::{photo_editor as ph, tr, video_editor as v};
use sharex_video_editor::edit::Edge;
use sharex_video_editor::export::ExportSettings;
use sharex_video_editor::file;
use sharex_video_editor::history::History;
use sharex_video_editor::model::{Id, Media, MediaKind, Project, TrackKind};
use sharex_video_editor::player::Player;
use sharex_video_editor::previews::{Preview, Previews};
use sharex_video_editor::time::Time;

use crate::VideoEditorServices;
use crate::export_dialog::ExportDialog;
use crate::layout::{self, View};
use crate::panels::Panels;
use crate::stage::Stage;
use crate::timeline::Timeline;

/// The engine's pictures are BGRA.
pub(crate) fn picture_source(width: u32, height: u32, mut bgra: Vec<u8>) -> ImageSrc {
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    ImageSrc::rgba(width, height, bgra)
}

/// The pictures of a media file, `step` apart, each with its width for a height of 1.
pub(crate) struct Strip {
    pub step: Time,
    pub pictures: Vec<Option<(ImageSrc, f32)>>,
}

impl Strip {
    /// The picture nearest to `time` that is there.
    pub fn at(&self, time: Time) -> Option<&(ImageSrc, f32)> {
        let index = usize::try_from((time.0 + self.step.0 / 2) / self.step.0.max(1)).unwrap_or(0).min(self.pictures.len().saturating_sub(1));
        let before = self.pictures.get(..=index)?.iter().rev().find_map(Option::as_ref);
        before.or_else(|| self.pictures[index..].iter().find_map(Option::as_ref))
    }
}

/// What the threads of the editor report to it.
pub(crate) enum Event {
    /// The player has something new to show.
    Woken,
    Preview(Preview),
    Imported { opened: u64, place: bool, read: Vec<(anyhow::Result<Media>, PathBuf)> },
    Opened { closes: u64, before: Arc<Project>, path: PathBuf, read: anyhow::Result<Project> },
    Exported { run: u64, result: Result<sharex_video_editor::export::Outcome, String> },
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

/// How long the window waits for the picture of what is being dragged. Most take a few milliseconds.
const DRAG_WAIT: Duration = Duration::from_millis(12);

/// A question or message over the window.
#[derive(Clone)]
pub(crate) enum Dialog {
    Error(String),
    SaveChanges { question: String, then: After },
}

/// A file dialog the window has to show; the answer goes to [`VideoEditor::answer`].
#[derive(Clone)]
pub(crate) enum Ask {
    Media { folder: Option<PathBuf> },
    Backdrop { folder: Option<PathBuf> },
    Project,
    SaveProject { folder: PathBuf, name: String, then: After },
    Export { folder: PathBuf, name: String, extension: &'static str },
}

pub(crate) struct VideoEditor {
    pub services: VideoEditorServices,
    pub history: History,
    pub player: Player,
    previews: Previews,
    pub events: async_channel::Receiver<Event>,
    pub send: async_channel::Sender<Event>,
    woken: Arc<AtomicBool>,
    pub strips: HashMap<PathBuf, Strip>,
    pub levels: HashMap<PathBuf, Arc<Vec<u8>>>,
    /// Files whose previews were asked for.
    asked: HashSet<PathBuf>,
    /// The project's file, once it has one.
    pub path: Option<PathBuf>,
    pub selection: Vec<Id>,
    /// The picture on the stage and its size.
    pub picture: Option<(ImageSrc, (u32, u32))>,
    pub stage: Stage,
    pub timeline: Timeline,
    pub panels: Panels,
    /// The groups of properties that are folded.
    pub folded: HashSet<&'static str>,
    /// The colour whose picker is open.
    pub picking: Option<String>,
    pub export: Option<ExportDialog>,
    pub export_settings: ExportSettings,
    pub export_runs: u64,
    /// How many files are being read.
    importing: usize,
    /// Goes up with every project opened: what was read for the one before is not for this one.
    opened: u64,
    /// Goes up with every time the window closes: what was asked for before is not for the window opened next.
    pub closes: u64,
    volume: f32,
    muted: bool,
    pub dialog: Option<Dialog>,
    pub asks: VecDeque<Ask>,
    /// The window may close.
    pub closing: bool,
    /// The panels have to be built again, not only drawn.
    pub rebuild: bool,
}

/// Reading files and exporting need more stack than a thread gets.
pub(crate) fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).stack_size(8 << 20).spawn(work) {
        log::error!("the thread {name} could not be started: {e}");
    }
}

impl VideoEditor {
    pub fn new(services: VideoEditorServices) -> Self {
        let history = History::new(Project::default());
        let (send, events) = async_channel::unbounded::<Event>();
        // The player and the previews work on threads of their own; this wakes the window, once for all that is new.
        let woken = Arc::new(AtomicBool::new(false));
        let (wake, is_woken) = (send.clone(), woken.clone());
        let player = Player::new(history.project().clone(), move || {
            if !is_woken.swap(true, Ordering::AcqRel) {
                let _ = wake.try_send(Event::Woken);
            }
        });
        let deliver = send.clone();
        let previews = Previews::new(move |p| {
            let _ = deliver.try_send(Event::Preview(p));
        });
        Self {
            services,
            history,
            player,
            previews,
            events,
            send,
            woken,
            strips: HashMap::new(),
            levels: HashMap::new(),
            asked: HashSet::new(),
            path: None,
            selection: Vec::new(),
            picture: None,
            stage: Stage::default(),
            timeline: Timeline::default(),
            panels: Panels::default(),
            folded: HashSet::new(),
            picking: None,
            export: None,
            export_settings: ExportSettings::default(),
            export_runs: 0,
            importing: 0,
            opened: 0,
            closes: 0,
            volume: 1.0,
            muted: false,
            dialog: None,
            asks: VecDeque::new(),
            closing: false,
            rebuild: false,
        }
    }

    pub fn project(&self) -> &Arc<Project> {
        self.history.project()
    }

    /// Takes in what a thread reported.
    pub fn take(&mut self, event: Event) {
        match event {
            Event::Woken => {
                self.woken.store(false, Ordering::Release);
                self.poll();
            }
            Event::Preview(preview) => self.take_preview(preview),
            Event::Imported { opened, place, read } => self.imported(opened, place, read),
            // The window was closed meanwhile.
            Event::Opened { closes, .. } if closes != self.closes => {}
            Event::Opened { before, path, read, .. } => match read {
                Ok(project) if Arc::ptr_eq(&before, self.project()) => self.replace_project(project, Some(path)),
                // Something was changed meanwhile.
                Ok(project) => self.after_saving(After::Replace(Box::new(project), path)),
                Err(e) => self.show_error(describe_failure(&path, &e)),
            },
            Event::Exported { run, result } => self.exported(run, result),
        }
    }

    /// Takes in what the player drew.
    pub fn poll(&mut self) {
        // The handles are drawn where the clip is now: during a drag its picture is worth a short wait, so both move as one.
        let wait = if self.is_stage_dragged() { DRAG_WAIT } else { Duration::ZERO };
        if let Some(picture) = self.player.take_picture_within(wait) {
            let size = (picture.width, picture.height);
            // The stage says something else without a picture.
            self.rebuild |= self.picture.is_none();
            self.picture = Some((picture_source(size.0, size.1, picture.bgra), size));
        }
    }

    fn take_preview(&mut self, preview: Preview) {
        match preview {
            Preview::Picture { path, step, index, image } => {
                // The file may have been taken out of the project meanwhile.
                if !self.asked.contains(&path) {
                    return;
                }
                let aspect = image.width as f32 / image.height.max(1) as f32;
                let strip = self.strips.entry(path).or_insert(Strip { step, pictures: Vec::new() });
                if strip.pictures.len() <= index {
                    strip.pictures.resize(index + 1, None);
                }
                // The shelf shows the first one there is.
                self.rebuild |= strip.pictures.iter().all(Option::is_none);
                strip.pictures[index] = Some((picture_source(image.width, image.height, image.bgra), aspect));
            }
            Preview::Levels { path, levels } => {
                if self.asked.contains(&path) {
                    self.levels.insert(path, levels);
                }
            }
        }
    }

    /// Asks for the previews of files new to the project, and lets go of those of files that left it. An undo that brings
    /// one back asks again.
    fn sync_previews(&mut self, project: &Project) {
        let used: HashSet<&PathBuf> = project.media.iter().map(|m| &m.path).collect();
        self.asked.retain(|path| used.contains(path));
        self.levels.retain(|path, _| used.contains(path));
        self.strips.retain(|path, _| used.contains(path));
        for media in &project.media {
            if self.asked.insert(media.path.clone()) {
                self.previews.request(media);
            }
        }
    }

    /// Tries the files again that could not be read: the user may have put a missing one back.
    pub fn retry_files(&mut self) {
        let broken = self.player.broken();
        if broken.is_empty() {
            return;
        }
        self.player.retry();
        // Their previews failed as well, unless they were made before.
        for media in self.history.project().media.iter().filter(|m| broken.contains_key(&m.path)) {
            if !self.strips.contains_key(&media.path) && !self.levels.contains_key(&media.path) {
                self.previews.request(media);
            }
        }
        self.rebuild = true;
    }

    /// Whether a file could not be read.
    pub fn is_broken(&self, path: &Path) -> bool {
        self.player.broken().contains_key(path)
    }

    /// The first picture of a file, once it was made.
    pub fn first_picture(&self, path: &Path) -> Option<ImageSrc> {
        Some(self.strips.get(path)?.at(Time::ZERO)?.0.clone())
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
        let result = self.history.edit_open(name, change);
        self.changed();
        result
    }

    pub fn finish_edit(&mut self) {
        self.history.close();
        self.rebuild = true;
    }

    /// After the project changed: the player, the previews and the selection follow.
    fn changed(&mut self) {
        let project = self.history.project().clone();
        self.selection.retain(|&id| project.clip(id).is_some());
        self.sync_previews(&project);
        self.player.set_project(project);
    }

    pub fn undo(&mut self) {
        if self.history.undo() {
            self.rebuild = true;
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if self.history.redo() {
            self.rebuild = true;
            self.changed();
        }
    }

    // Commands on the clips.

    pub fn select(&mut self, clips: Vec<Id>) {
        if self.selection != clips {
            self.selection = clips;
            self.picking = None;
            self.history.close();
            self.rebuild = true;
        }
    }

    pub fn split(&mut self) {
        let time = self.player.position();
        let project = self.project();
        // The selected clips under the playhead, or else everything there.
        let only: Vec<Id> = self.selection.iter().copied().filter(|&id| project.clip(id).is_some_and(|c| c.contains(time))).collect();
        let made = self.edit(|p| p.split(time, &only));
        if !only.is_empty() && !made.is_empty() {
            self.select(made);
        }
    }

    /// Whether a selected clip can be changed: not one on a locked track.
    pub fn has_editable(&self) -> bool {
        self.selection.iter().any(|&id| self.project().is_editable(id))
    }

    pub fn delete(&mut self, close_gap: bool) {
        let clips = std::mem::take(&mut self.selection);
        self.edit(|p| if close_gap { p.ripple_delete(&clips) } else { p.delete(&clips) });
    }

    /// Whether the playhead is inside a clip that can be split.
    pub fn can_split(&self) -> bool {
        !self.project().clips_across(self.player.position(), &[]).is_empty()
    }

    /// Whether the playhead is inside a clip that can be trimmed: a selected one, or any when none is.
    pub fn can_trim(&self) -> bool {
        !self.project().clips_across(self.player.position(), &self.selection).is_empty()
    }

    /// Cuts off what is before or after the playhead of the selected clips, or of all under it. The same picture stays shown.
    pub fn trim_to_playhead(&mut self, edge: Edge) {
        if !self.can_trim() {
            return;
        }
        self.player.pause();
        let (time, only) = (self.player.position(), self.selection.clone());
        if let Some(now) = self.edit(|p| p.trim_to(time, edge, &only)) {
            self.seek(now);
        }
    }

    pub fn duplicate(&mut self) {
        let clips = self.selection.clone();
        let made = self.edit(|p| p.duplicate(&clips));
        if !made.is_empty() {
            self.select(made);
        }
    }

    pub fn detach_sound(&mut self) {
        let clips = self.selection.clone();
        self.edit(|p| clips.iter().filter_map(|&c| p.detach_sound(c)).count());
    }

    pub fn select_all(&mut self) {
        let all = self.project().tracks.iter().filter(|t| !t.locked).flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
        self.select(all);
    }

    /// Whether a selected clip is a video that still has its sound.
    pub fn can_detach(&self) -> bool {
        self.selection.iter().any(|&id| self.project().can_detach(id))
    }

    // The playhead.

    pub fn seek(&mut self, time: Time) {
        self.end_hover();
        self.player.seek(time);
    }

    /// Goes `frames` pictures on, or back.
    pub fn step(&mut self, frames: i64) {
        self.player.pause();
        let rate = self.project().canvas.rate;
        let n = rate.frame_at(self.player.position()) + frames;
        self.seek(rate.time_of(n.max(0)));
    }

    pub fn toggle_play(&mut self) {
        self.end_hover();
        self.player.toggle();
    }

    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        (self.volume, self.muted) = (volume, muted);
        self.player.set_volume(if muted { 0.0 } else { volume });
    }

    /// Mutes the preview, or gives it the volume back that it had.
    pub fn toggle_mute(&mut self) {
        let on = self.volume() > 0.0;
        let volume = if self.volume > 0.0 { self.volume } else { 1.0 };
        self.set_volume(volume, on);
    }

    pub fn volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }

    // Files.

    /// Opens a project, or adds media files to this one and to the timeline.
    pub fn open_files(&mut self, files: Vec<PathBuf>) {
        if let Some(project) = files.iter().find(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(file::EXTENSION))) {
            return self.after_saving(After::Open(project.clone()));
        }
        self.import(files, true);
    }

    /// Reads media files and adds them to the project, on the timeline too when `place`.
    pub fn import(&mut self, files: Vec<PathBuf>, place: bool) {
        if files.is_empty() {
            return;
        }
        self.importing += 1;
        self.rebuild = true;
        let (opened, pointers, send) = (self.opened, self.services.pointer_folder.clone(), self.send.clone());
        thread("video-editor-import", move || {
            let read = |f: &Path| {
                let mut media = sharex_video_editor::probe::probe(f)?;
                attach_pointer(&mut media, pointers.as_deref());
                Ok(media)
            };
            let read = files.into_iter().map(|f| (read(&f), f)).collect();
            let _ = send.try_send(Event::Imported { opened, place, read });
        });
    }

    fn imported(&mut self, opened: u64, place: bool, read: Vec<(anyhow::Result<Media>, PathBuf)>) {
        self.importing -= 1;
        self.rebuild = true;
        if self.opened != opened {
            return;
        }
        let mut failed = Vec::new();
        let mut good = Vec::new();
        for (media, path) in read {
            match media {
                Ok(media) => good.push(media),
                Err(e) => failed.push(describe_failure(&path, &e)),
            }
        }
        if !good.is_empty() {
            self.edit(|p| {
                for media in good {
                    add_media(p, media, place);
                }
            });
        }
        if !failed.is_empty() {
            self.show_error(failed.join("\n"));
        }
    }

    pub fn is_importing(&self) -> bool {
        self.importing > 0
    }

    /// Where the import dialog starts: the folder last used, or the screenshots folder when there is none any more.
    pub fn import_folder(&self) -> Option<PathBuf> {
        let last = self.services.import_folder.as_ref().and_then(|f| f()).filter(|f| f.is_dir());
        last.or_else(|| self.services.default_folder.clone())
    }

    pub fn browse_media(&mut self) {
        let folder = self.import_folder();
        self.asks.push_back(Ask::Media { folder });
    }

    pub fn browse_project(&mut self) {
        self.asks.push_back(Ask::Project);
    }

    /// The user chose `paths` in the dialog of `ask`.
    pub fn answer(&mut self, ask: Ask, paths: Vec<PathBuf>) {
        let Some(first) = paths.first().cloned() else { return };
        match ask {
            Ask::Media { .. } => {
                if let (Some(save), Some(folder)) = (self.services.save_import_folder.clone(), first.parent()) {
                    save(folder.to_path_buf());
                }
                let place = self.project().is_empty();
                self.import(paths, place);
            }
            Ask::Backdrop { .. } => self.backdrop_image(first),
            Ask::Project => self.after_saving(After::Open(first)),
            Ask::SaveProject { then, .. } => self.write(with_extension(first, file::EXTENSION), then),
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
            After::Open(path) => self.read_project(path),
            After::Replace(project, path) => self.replace_project(*project, Some(path)),
            After::Close => self.shut(),
        }
    }

    /// The answer to the question about unsaved changes, `None` for Cancel.
    pub fn answer_dialog(&mut self, save: Option<bool>) {
        self.rebuild = true;
        let Some(Dialog::SaveChanges { then, .. }) = self.dialog.take() else { return };
        match save {
            Some(true) => self.save(false, then),
            Some(false) => self.go_on(then),
            None => {}
        }
    }

    /// The close button.
    pub fn close(&mut self) {
        // A second question would hide the first, and an export would be lost.
        if self.dialog.is_none() && !self.is_exporting() {
            self.after_saving(After::Close);
        }
    }

    /// Lets the window go. The editor stays for the next time it opens, so nothing of this time may be left in it.
    fn shut(&mut self) {
        self.replace_project(Project::default(), None);
        (self.dialog, self.export, self.picture, self.picking) = (None, None, None, None);
        self.asks.clear();
        self.stage.let_go();
        self.timeline.let_go();
        self.closes += 1;
        self.closing = true;
    }

    /// Shows another project, with nothing to undo.
    pub(crate) fn replace_project(&mut self, project: Project, path: Option<PathBuf>) {
        self.player.pause();
        self.opened += 1;
        self.history = History::new(project);
        self.path = path;
        self.selection.clear();
        self.timeline.fit_next = true;
        self.rebuild = true;
        self.changed();
        self.seek(Time::ZERO);
    }

    pub fn new_project(&mut self) {
        self.after_saving(After::New);
    }

    fn read_project(&mut self, path: PathBuf) {
        let (closes, before, pointers, send) = (self.closes, self.project().clone(), self.services.pointer_folder.clone(), self.send.clone());
        thread("video-editor-open", move || {
            let read = file::open(&path).map(|mut project| {
                project.media.iter_mut().for_each(|m| attach_pointer(m, pointers.as_deref()));
                project
            });
            let _ = send.try_send(Event::Opened { closes, before, path, read });
        });
    }

    /// Saves the project, asking where when it has no file yet or `elsewhere`; then does `then`.
    pub fn save(&mut self, elsewhere: bool, then: After) {
        if let Some(path) = self.path.clone().filter(|_| !elsewhere) {
            return self.write(path, then);
        }
        let folder = self.path.as_deref().and_then(Path::parent).map(Path::to_path_buf).or_else(|| self.services.default_folder.clone()).unwrap_or_default();
        let name = format!("{}.{}", self.name(), file::EXTENSION);
        self.asks.push_back(Ask::SaveProject { folder, name, then });
    }

    fn write(&mut self, path: PathBuf, then: After) {
        self.history.close();
        self.rebuild = true;
        match file::save(self.project(), &path) {
            Ok(()) => {
                self.history.mark_saved();
                self.path = Some(path);
                self.go_on(then);
            }
            Err(e) => self.show_error(format!("{e:#}")),
        }
    }

    /// The project's name: its file's, or its first clip's file's.
    pub fn name(&self) -> String {
        let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned());
        let first = || self.project().media.first().and_then(|m| stem(&m.path));
        self.path.as_deref().and_then(stem).or_else(first).unwrap_or_else(|| tr(ph::NewDocumentDialog_Untitled).to_owned())
    }

    /// The name with a star for unsaved changes.
    pub fn marked_name(&self) -> String {
        format!("{}{}", if self.history.is_saved() { "" } else { "*" }, self.name())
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

    // The timeline's view.

    pub fn zoom_timeline(&mut self, factor: f64) {
        let width = self.timeline.size.0;
        // Around the playhead when it can be seen, else around the middle.
        let x = self.timeline.view.x(self.player.position());
        let x = if (0.0..=width).contains(&x) { x } else { width / 2.0 };
        self.timeline.view.zoom_at(factor, x);
    }

    pub fn fit_timeline(&mut self) {
        let width = self.timeline.size.0;
        let duration = self.project().duration();
        self.timeline.view = View { scroll_y: self.timeline.view.scroll_y, ..View::default() };
        self.timeline.view.fit(duration, width.max(layout::HEADER_WIDTH));
    }

    pub fn toggle_snapping(&mut self) {
        self.timeline.snapping = !self.timeline.snapping;
        self.rebuild = true;
    }

    /// Whether something over the editor takes the input.
    pub fn is_blocked(&self) -> bool {
        self.dialog.is_some() || self.export.is_some()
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
            (true, false, "i") => self.browse_media(),
            (true, false, "e") => self.open_export(),
            (true, false, "d") => self.duplicate(),
            (true, false, "a") => self.select_all(),
            (true, _, "=" | "plus") => self.zoom_timeline(1.25),
            (true, false, "-") => self.zoom_timeline(0.8),
            (true, false, "0") => self.fit_timeline(),
            (false, false, "space") => self.toggle_play(),
            (false, false, "s") => self.split(),
            (false, false, "q") => self.trim_to_playhead(Edge::Start),
            (false, false, "w") => self.trim_to_playhead(Edge::End),
            (false, false, "n") => self.toggle_snapping(),
            (false, false, "delete" | "backspace") => self.delete(false),
            (false, true, "delete" | "backspace") => self.delete(true),
            (false, false, "left") => self.step(-1),
            (false, false, "right") => self.step(1),
            (false, true, "left") => self.seek((self.player.position() - Time::from_seconds(1.0)).max(Time::ZERO)),
            (false, true, "right") => self.seek(self.player.position() + Time::from_seconds(1.0)),
            (false, false, "home") => self.seek(Time::ZERO),
            (false, false, "end") => self.seek(self.project().duration()),
            (false, false, "escape") => self.select(Vec::new()),
            _ => return false,
        }
        // What a key does, it does at the playhead.
        self.end_hover();
        true
    }
}

/// The dialogs of some desktops give the name as typed.
fn with_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    name.into()
}

/// Finds the mouse pointer the recorder noted for a video.
fn attach_pointer(media: &mut Media, folder: Option<&Path>) {
    if let Some(folder) = folder.filter(|_| media.kind == MediaKind::Video) {
        media.pointer = sharex_video_editor::pointer::load(folder, &media.path);
    }
}

/// Adds a file to the project, and its clip at the end of the main track, or on a sound track.
pub(crate) fn add_media(p: &mut Project, media: Media, place: bool) {
    if place {
        p.adopt_canvas(&media);
    }
    let id = p.add_media(media);
    if place {
        place_media(p, id, None);
    }
}

/// Puts a clip of `media` on the timeline: at `time` on a track that has room, or at the end.
pub(crate) fn place_media(p: &mut Project, media: Id, at: Option<(Id, Time)>) -> Option<Id> {
    let clip = p.new_clip(media)?;
    let id = clip.id;
    if let Some((track, time)) = at {
        return p.insert(track, clip, time).map(|_| id);
    }
    let kind = if p.fits(&clip, TrackKind::Visual) { TrackKind::Visual } else { TrackKind::Sound };
    let found = match kind {
        TrackKind::Visual => p.main_track().filter(|&t| p.track(t).is_some_and(|t| !t.locked)),
        TrackKind::Sound => p.tracks.iter().find(|t| t.kind == kind && !t.locked).map(|t| t.id),
    };
    let track = found.unwrap_or_else(|| p.add_track(kind));
    p.insert(track, clip, Time::MAX).map(|_| id)
}

/// Why a file could not be opened, for the user.
fn describe_failure(path: &Path, e: &anyhow::Error) -> String {
    let missing = e.chain().any(|c| c.downcast_ref::<sharex_ffmpeg::Error>().is_some_and(sharex_ffmpeg::Error::is_missing_library));
    if missing {
        return tr(v::LibrariesMissing).replace("{0}", &format!("{e:#}"));
    }
    if e.is::<file::Newer>() {
        return tr(v::NewerProject).to_owned();
    }
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    tr(v::CannotOpen).replace("{0}", &name).replace("{1}", &format!("{e:#}"))
}

/// A callback the app gives the editor.
pub type Callback<T, R = ()> = Rc<dyn Fn(T) -> R>;
