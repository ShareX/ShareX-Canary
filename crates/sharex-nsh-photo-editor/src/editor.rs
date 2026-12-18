//! The editor without a window (`PhotoEditorWindow`'s state and behaviour): the open documents, the tools, the
//! colours, the settings, the modal dialogs and what the host application is asked to do. The NSH views draw it and
//! hand it pointer, key and menu input; tests drive it directly.

use std::any::{Any, TypeId};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::PhotoDocument;
use sharex_photo_editor::color::Color;
use sharex_photo_editor::resources::BrushPreset;

use crate::dialog::{Dialog, Done, FileKind, FileRequest, FormDialog, Values};
use crate::documents::{self, DocumentEntry};
use crate::host::ToolState;
use crate::layout::ScreenMode;
use crate::settings::EditorSettings;

/// The callbacks the host application gives the editor (`PhotoEditorServices`). Each feature that needs one is offered
/// only when it is given (the start screen's screenshot links, for one).
#[derive(Clone, Default)]
pub struct PhotoEditorServices {
    /// The preferences, shortcuts and workspace layout the window opens with; `None` gives the defaults.
    pub settings: Option<EditorSettings>,
    /// Keeps the settings when they change and when the window closes (`Settings.Save`).
    pub save_settings: Option<Rc<dyn Fn(&EditorSettings)>>,
    /// Uploads an image with the host's uploader.
    pub upload_image: Option<ImageAction>,
    /// Copies an image to the clipboard.
    pub copy_image: Option<ImageAction>,
    pub pin_image: Option<ImageAction>,
    pub print_image: Option<ImageAction>,
    /// Runs the host's after capture tasks for the image, with the file it came from.
    pub run_image_task: Option<Rc<dyn Fn(image::RgbaImage, Option<PathBuf>)>>,
    /// Lets the user capture a screen region; the callback gets the image, or `None` when cancelled.
    pub capture_region: Option<CaptureRequest>,
    /// Captures the full screen.
    pub capture_fullscreen: Option<CaptureRequest>,
    /// The host's screenshots folder, where the file dialogs start.
    pub default_folder: Option<PathBuf>,
}

/// Does something with an image of the editor (upload, copy, pin, print).
pub type ImageAction = Rc<dyn Fn(image::RgbaImage)>;
/// Asks for a screenshot and hands it back, or `None` when it was cancelled.
pub type CaptureRequest = Rc<dyn Fn(Box<dyn FnOnce(Option<image::RgbaImage>)>)>;
/// Called once when a task window closes: the flattened task document, or `None` when it couldn't be produced.
pub type TaskCallback = Box<dyn FnOnce(Option<image::RgbaImage>)>;

/// Where the canvas was last laid out, in window coordinates, and the window's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CanvasGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

/// What a save calls when it's done: whether the document was saved.
pub type Then = Box<dyn FnOnce(&mut PhotoEditor, bool)>;

pub struct PhotoEditor {
    pub services: PhotoEditorServices,
    pub settings: EditorSettings,
    pub screen_mode: ScreenMode,
    pub panels_hidden: bool,
    /// The foreground and background colours with their alpha (the settings keep their hex).
    pub foreground: Color,
    pub background: Color,
    /// The Color panel: whether it edits the background colour, and the hue it keeps where the colour is grey.
    pub color_panel: (bool, f32),
    /// The open documents (`_views`) and the active one (`_view`).
    pub docs: Vec<DocumentEntry>,
    pub active: Option<usize>,
    pub tools: ToolState,
    /// `BrushPresets`: the built-in presets and the ones New Brush Preset added.
    pub brush_presets: Vec<BrushPreset>,
    /// The modal dialogs, the one on top last.
    pub dialogs: Vec<Dialog>,
    /// System file dialogs waiting for the view to open them.
    pub file_requests: VecDeque<FileRequest>,
    /// A status message (`SetStatus`); the tool's hint shows when there is none.
    pub status_text: Option<String>,
    pub cursor_info: String,
    /// The pointer's document position (`LastDocPoint`).
    pub last_doc_point: (f64, f64),
    pub canvas: CanvasGeometry,
    /// The last pointer position over the canvas while panning with the middle button or Space (`_panLast`).
    pub pan_last: Option<(f32, f32)>,
    pub space_held: bool,
    /// The number of the last clipboard paste or New from Clipboard; an older one still reading is dropped.
    pub clipboard_request: u64,
    /// Set for a window opened by an after capture task (`TaskDocument`): closing it hands the image back.
    pub task: Option<TaskCallback>,
    pub task_result: Option<image::RgbaImage>,
    /// The panel groups of the dock.
    pub dock: DockLayout,
    /// The changed documents were asked about and closed: the window closes now (`_closingConfirmed`).
    pub closing_confirmed: bool,
    /// The window should close (File > Exit, the last confirmation done).
    pub close_requested: bool,
    /// Counts every change of the editor, for views to notice.
    pub revision: u64,
    /// The recent files the start screen lists (read when it is refreshed).
    pub recent: Vec<(PathBuf, String)>,
    ext: HashMap<TypeId, Box<dyn Any>>,
}

/// The dock's groups and their live width.
#[derive(Clone, Debug, Default)]
pub struct DockLayout {
    pub layout: Vec<crate::settings::PanelGroupLayout>,
    pub live_width: Option<f64>,
}

impl PhotoEditor {
    pub fn new(services: PhotoEditorServices) -> Self {
        let settings = services.settings.clone().unwrap_or_default().normalize();
        let foreground = Color::parse_hex(&settings.foreground).unwrap_or(Color::BLACK);
        let background = Color::parse_hex(&settings.background).unwrap_or(Color::WHITE);
        let layout = crate::dock::from_settings(&settings.panels);
        let mut ed = PhotoEditor {
            services,
            settings,
            screen_mode: ScreenMode::Standard,
            panels_hidden: false,
            foreground,
            background,
            color_panel: (false, 0.),
            docs: Vec::new(),
            active: None,
            tools: ToolState::default(),
            brush_presets: BrushPreset::defaults(),
            dialogs: Vec::new(),
            file_requests: VecDeque::new(),
            status_text: None,
            cursor_info: String::new(),
            last_doc_point: (0.0, 0.0),
            canvas: CanvasGeometry::default(),
            pan_last: None,
            space_held: false,
            clipboard_request: 0,
            task: None,
            task_result: None,
            dock: DockLayout { layout, live_width: None },
            closing_confirmed: false,
            close_requested: false,
            revision: 0,
            recent: Vec::new(),
            ext: HashMap::new(),
        };
        ed.refresh_start_screen();
        ed
    }

    /// State a module keeps with the editor (one value per type, made with `Default` on first use).
    pub fn ext<T: Default + 'static>(&mut self) -> &mut T {
        self.ext
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()))
            .downcast_mut::<T>()
            .expect("the type's own entry")
    }

    /// The same, when it exists already.
    pub fn ext_ref<T: 'static>(&self) -> Option<&T> {
        self.ext.get(&TypeId::of::<T>()).and_then(|b| b.downcast_ref::<T>())
    }

    /// A change of the editor's state the views should draw.
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn active_doc(&self) -> Option<&PhotoDocument> {
        self.active.map(|i| &self.docs[i].doc)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut PhotoDocument> {
        self.active.map(|i| &mut self.docs[i].doc)
    }

    /// The active document's entry, mutably.
    pub fn active_entry(&mut self) -> Option<&mut DocumentEntry> {
        self.active.map(|i| &mut self.docs[i])
    }

    pub fn active_doc_id(&self) -> Option<u64> {
        self.active.map(|i| self.docs[i].id)
    }

    /// The index of the document `id`, if it's still open.
    pub fn doc_index(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|e| e.id == id)
    }

    // ---- colours ----

    /// `Foreground = value`: the colour with its alpha, and `"#" + ColorMath.ToHex(value)` in the settings.
    pub fn set_foreground(&mut self, color: Color) {
        self.foreground = color;
        self.settings.foreground = setting_hex(color);
        self.touch();
    }

    /// `Background = value`.
    pub fn set_background(&mut self, color: Color) {
        self.background = color;
        self.settings.background = setting_hex(color);
        self.touch();
    }

    // ---- messages and status ----

    /// `ShowMessage`: `DialogBuilder.ShowMessageAsync`, titled with the editor's name.
    pub fn show_message(&mut self, text: impl Into<String>) {
        self.dialogs.push(Dialog::Message {
            title: tr(s::PhotoEditorWindow_PhotoEditor).to_string(),
            text: text.into(),
        });
        self.touch();
    }

    /// `SetStatus`.
    pub fn set_status(&mut self, text: Option<String>) {
        self.status_text = text;
        self.touch();
    }

    /// What the status bar shows: the message, else the active tool's hint.
    pub fn status_line(&self) -> String {
        self.status_text.clone().or_else(|| self.tool_hint()).unwrap_or_default()
    }

    /// Whether a dialog is open: the editor takes no input then.
    pub fn dialog_open(&self) -> bool {
        !self.dialogs.is_empty()
    }

    /// Opens a form.
    pub fn show_form(&mut self, mut form: FormDialog) {
        if let Some(f) = form.on_change.clone() {
            f(self, &mut form.values, "");
        }
        self.dialogs.push(Dialog::Form(Box::new(form)));
        self.touch();
    }

    /// `ConfirmAsync`.
    #[allow(clippy::too_many_arguments)]
    pub fn confirm(
        &mut self,
        title: String,
        text: String,
        yes: Option<String>,
        no: Option<String>,
        cancel: bool,
        done: impl FnOnce(&mut PhotoEditor, Option<bool>) + 'static,
    ) {
        self.dialogs.push(Dialog::Confirm {
            title,
            text,
            yes,
            no,
            cancel,
            done: Some(Box::new(done)),
        });
        self.touch();
    }

    /// `PromptAsync`.
    pub fn prompt(
        &mut self,
        title: String,
        label: String,
        value: String,
        multiline: bool,
        done: impl FnOnce(&mut PhotoEditor, Option<String>) + 'static,
    ) {
        self.dialogs.push(Dialog::Prompt {
            title,
            label,
            value,
            multiline,
            done: Some(Box::new(done)),
        });
        self.touch();
    }

    /// Asks the view for a system file dialog.
    pub fn request_files(
        &mut self,
        kind: FileKind,
        title: impl Into<String>,
        name: String,
        types: Vec<(String, Vec<String>)>,
        folder: Option<PathBuf>,
        done: Done<Vec<PathBuf>>,
    ) {
        self.file_requests.push_back(FileRequest {
            kind,
            title: title.into(),
            folder,
            name,
            types,
            done,
        });
        self.touch();
    }

    // ---- dialog input ----

    /// The top dialog's form, when it is one.
    pub fn form(&self) -> Option<&FormDialog> {
        match self.dialogs.last() {
            Some(Dialog::Form(f)) => Some(f),
            _ => None,
        }
    }

    /// An edit of a form row: runs the form's `on_change`.
    pub fn form_edit(&mut self, id: &str, edit: impl FnOnce(&mut Values)) {
        let Some(Dialog::Form(mut form)) = self.dialogs.pop() else { return };
        edit(&mut form.values);
        if let Some(f) = form.on_change.clone() {
            f(self, &mut form.values, id);
        }
        self.dialogs.push(Dialog::Form(form));
        self.touch();
    }

    /// An extra button of a form.
    pub fn form_button(&mut self, id: &str) {
        let Some(Dialog::Form(mut form)) = self.dialogs.pop() else { return };
        if let Some(f) = form.on_button.clone() {
            f(self, &mut form.values, id);
        }
        if let Some(f) = form.on_change.clone() {
            f(self, &mut form.values, "");
        }
        self.dialogs.push(Dialog::Form(form));
        self.touch();
    }

    /// OK (`ok == true`) or Cancel of the top form.
    pub fn form_close(&mut self, ok: bool) {
        let Some(Dialog::Form(form)) = self.dialogs.pop() else { return };
        let FormDialog {
            values, on_ok, on_cancel, ..
        } = *form;
        if ok {
            if let Some(f) = on_ok {
                f(self, values);
            }
        } else if let Some(f) = on_cancel {
            f(self, ());
        }
        self.touch();
    }

    /// The answer of the top Confirm dialog.
    pub fn confirm_answer(&mut self, answer: Option<bool>) {
        let Some(Dialog::Confirm { done, .. }) = self.dialogs.pop() else {
            return;
        };
        if let Some(done) = done {
            done(self, answer);
        }
        self.touch();
    }

    /// The answer of the top Prompt dialog.
    pub fn prompt_answer(&mut self, answer: Option<String>) {
        let Some(Dialog::Prompt { done, .. }) = self.dialogs.pop() else {
            return;
        };
        if let Some(done) = done {
            done(self, answer);
        }
        self.touch();
    }

    /// OK of the top message dialog.
    pub fn message_ok(&mut self) {
        if matches!(self.dialogs.last(), Some(Dialog::Message { .. })) {
            self.dialogs.pop();
            self.touch();
        }
    }

    /// Closes the top dialog the way Escape does: a form cancels, a confirm is cancelled, a prompt gives `None`.
    pub fn dialog_escape(&mut self) {
        match self.dialogs.last() {
            Some(Dialog::Form(_)) => self.form_close(false),
            Some(Dialog::Confirm { .. }) => self.confirm_answer(None),
            Some(Dialog::Prompt { .. }) => self.prompt_answer(None),
            Some(Dialog::Message { .. }) => self.message_ok(),
            None => {}
        }
    }

    /// The view opened the system file dialog `request` and the user picked `paths` (empty when cancelled).
    pub fn answer_file_request(&mut self, request: FileRequest, paths: Vec<PathBuf>) {
        let FileRequest { done, .. } = request;
        done(self, paths);
        self.touch();
    }

    pub fn take_file_request(&mut self) -> Option<FileRequest> {
        self.file_requests.pop_front()
    }

    // ---- documents ----

    /// `EditorCommands.OpenFile`: activates the document if the file is open, else opens it and adds it to the recent
    /// files; a failure is shown.
    pub fn open_file(&mut self, path: &Path) {
        if let Some(i) = documents::find_open(&self.docs, path) {
            self.activate(i);
            return;
        }
        match documents::open_path(path) {
            Ok(doc) => {
                self.settings.add_recent_file(&path.to_string_lossy());
                self.open_document(doc, None);
            }
            Err(message) => self.show_message(message),
        }
    }

    /// `EditorCommands.OpenBitmap` as `PhotoEditorIntegration.Show` calls it: titled "Screenshot" unless a title is
    /// given, keeping the title as the file path when it names a file.
    pub fn open_image(&mut self, image: image::RgbaImage, title: Option<String>) {
        let name = title.clone().unwrap_or_else(|| tr(s::EditorCommands_Screenshot).to_string());
        let file = title.as_deref().map(Path::new).filter(|p| p.is_file());
        let doc = documents::from_image(&image, &name, file);
        self.open_document(doc, None);
    }

    /// The image of a task window (`TaskDocument = Document`).
    pub fn open_task_image(&mut self, image: image::RgbaImage, title: Option<String>) {
        self.open_image(image, title);
        if let Some(entry) = self.docs.last_mut() {
            entry.task = true;
        }
    }

    /// `OpenDocument`.
    pub fn open_document(&mut self, doc: PhotoDocument, history_name: Option<&str>) {
        self.docs.push(DocumentEntry::new(doc, self.settings.history_states, history_name));
        let last = self.docs.len() - 1;
        self.activate(last);
    }

    /// `ActivateView`.
    pub fn activate(&mut self, index: usize) {
        // `if (IsTextEditing) EndTextEditing(true)`, first.
        self.finish_text_editing(true);
        if self.active == Some(index) || index >= self.docs.len() {
            return;
        }
        self.active = Some(index);
        self.apply_visibility();
        self.touch();
    }

    /// `CloseViewAsync` after its save prompt ([`Self::request_close`]): closes a document, taking the task
    /// document's image first, and activates its neighbour.
    pub fn close_view(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        if self.active == Some(index) {
            self.finish_text_editing(true);
        }
        let entry = self.docs.remove(index);
        if entry.task {
            self.task_result = Some(entry.flattened());
        }
        let was_active = self.active == Some(index);
        self.active = match self.active {
            Some(a) if a == index => documents::next_after_close(index, self.docs.len()),
            Some(a) if a > index => Some(a - 1),
            other => other,
        };
        if was_active {
            self.apply_visibility();
        }
        if self.active.is_none() {
            // `RefreshStatus` with no view: the tool's hint again, whatever message was showing.
            self.status_text = None;
            self.refresh_start_screen();
            self.canvas = CanvasGeometry::default();
        }
        self.touch();
    }

    /// `CloseViewAsync`: a changed document (not the task's, which goes back to ShareX) asks whether to save it first;
    /// Cancel, or a save that didn't happen, keeps it open. `then` hears whether it closed.
    pub fn request_close(&mut self, index: usize, then: Then) {
        // Nothing closes while a tool's slow work runs (the busy overlay is modal).
        if self.tools.busy {
            return then(self, false);
        }
        let Some(entry) = self.docs.get(index) else {
            return then(self, true);
        };
        if !entry.doc.is_dirty || entry.task {
            self.close_view(index);
            return then(self, true);
        }
        let (id, name) = (entry.id, entry.doc.display_name().trim_end_matches('*').to_string());
        self.activate(index);
        self.confirm(
            tr(s::PhotoEditorWindow_PhotoEditor).to_string(),
            tr(s::PhotoEditorWindow_SaveChangesPrompt).replacen("{0}", &name, 1),
            Some(tr(s::EditorCommands_Save).to_string()),
            Some(tr(s::PhotoEditorWindow_DontSave).to_string()),
            true,
            move |v, answer| match answer {
                None => then(v, false),
                Some(false) => {
                    if let Some(i) = v.doc_index(id) {
                        v.close_view(i);
                    }
                    then(v, true)
                }
                Some(true) => v.save_document_id(
                    id,
                    false,
                    Box::new(move |v, saved| {
                        if saved && let Some(i) = v.doc_index(id) {
                            v.close_view(i);
                        }
                        then(v, saved)
                    }),
                ),
            },
        );
    }

    /// `CloseAllAsync`: the documents from the first, each as [`Self::request_close`] does, stopping at one that
    /// stays open. `then` hears whether they all closed.
    pub fn close_all(&mut self, then: Then) {
        if self.docs.is_empty() {
            return then(self, true);
        }
        self.request_close(
            0,
            Box::new(move |v, closed| if closed { v.close_all(then) } else { then(v, false) }),
        );
    }

    /// File > Exit and the caption's close: every changed document is asked about, then the window closes (the
    /// settings saved) unless one stayed open.
    pub fn request_window_close(&mut self) {
        self.close_all(Box::new(|v, closed| {
            if closed {
                v.closing_confirmed = true;
                v.close_requested = true;
                v.save_settings();
                v.touch();
            }
        }));
    }

    /// `Settings.Save`: the settings and the workspace layout to the host.
    pub fn save_settings(&mut self) {
        self.settings.panels = self.dock.layout.clone();
        if let Some(f) = self.services.save_settings.clone() {
            f(&self.settings);
        }
    }

    /// `ApplyVisibility`'s dock column: back to the clamped setting, which only a save changes.
    pub fn apply_visibility(&mut self) {
        self.dock.live_width = None;
    }

    /// `TogglePanels` (Tab): the toolbar, options bar and dock hide and come back.
    pub fn toggle_panels(&mut self) {
        self.panels_hidden = !self.panels_hidden;
        self.touch();
    }

    /// `ClearRecentFiles`: the list emptied and saved, the start screen read again.
    pub fn clear_recent_files(&mut self) {
        self.settings.recent_files.clear();
        self.save_settings();
        self.refresh_start_screen();
        self.touch();
    }

    /// `Refresh` of the start screen: the first twelve recent files that exist, with their last write times.
    pub fn refresh_start_screen(&mut self) {
        self.recent = crate::start_screen::read_recent(&self.settings.recent_files);
    }

    /// `RefreshPanels`: the panels draw from the document each time, so only the revision moves.
    pub fn panels_refreshed(&mut self) {
        self.touch();
    }

    /// Takes the document's pending changes into its display and the canvas size into its view, as the window does
    /// before each frame; returns whether anything changed on screen.
    pub fn update_active(&mut self) -> bool {
        let g = self.canvas;
        let Some(i) = self.active else { return false };
        let entry = &mut self.docs[i];
        if g.width > 0.0 && g.height > 0.0 {
            entry.view.set_viewport(g.width as f64, g.height as f64, g.scale.max(1.0) as f64);
        }
        let changed = entry.take_changes();
        entry.update_display();
        drop(entry.display.take_stale());
        drop(entry.thumbs.take_stale());
        changed
    }

    /// The flattened active document, as a straight RGBA image.
    pub fn flattened(&self) -> Option<image::RgbaImage> {
        self.active.map(|i| self.docs[i].flattened())
    }

    /// The task document's result once its window closed (`TaskResult`), and the callback that wanted it.
    pub fn finish_task(&mut self) {
        if let Some(cb) = self.task.take() {
            let result = self
                .task_result
                .take()
                .or_else(|| self.docs.iter().find(|d| d.task).map(|d| d.flattened()));
            cb(result);
        }
    }
}

/// `"#" + ColorMath.ToHex(color)`, as the settings keep a colour.
pub fn setting_hex(color: Color) -> String {
    format!("#{}", sharex_photo_editor::imaging::color_math::to_hex(color, false))
}
