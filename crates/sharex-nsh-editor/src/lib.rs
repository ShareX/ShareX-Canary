//! Native Shell (NSH) Image Annotation Editor (`ShareX.ImageEditor`) backed by
//! `sharex-annotate`, `sharex-render`, `sharex-imaging`, and `sharex-l10n`.

pub mod annotation_layers;
pub mod background_panel;
pub mod canvas_size;
pub mod cursors;
pub mod effects_panel;
pub mod file_menu;
pub mod overlays;
pub mod pickers;
pub mod screen_pick;
pub mod start_screen;
pub mod toolbar;
pub mod toolbar_customize;
pub mod toolbar_customize_dialog;
pub mod toolbar_items;

mod drawn_cursors;
pub mod effect_search;
pub mod emoji;
pub mod tools;
pub mod window_state;

use annotation_layers::{
    AnnotationLayers, EffectTextures, LayerTarget, paint_handles, paint_tool_region,
};
use canvas_size::{CanvasResizeState, canvas_size_panel};
use effects_panel::{
    EffectPanelSession, apply_effect_to_editor, effect_browser_overlay, effect_parameter_sidebar,
    push_recent,
};
use file_menu::{HostAction, NewImageState, add_recent_file, build_file_menu_items, new_image_dialog_modal};
use image::RgbaImage;
use nsh_core::{
    desktop::WindowKind,
    element::{
        FileDropEvent, ImageSrc, KeyEvent, MouseButton, MouseEvent, PinchEvent, PressEvent,
        WheelEvent, canvas,
        desktop::{MenuItem, popup_menu, window as app_window},
        pick_paths, pick_save_path, set_timeout,
    },
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
    geometry::{Bounds, Points, point, px, size},
    prelude::*,
};
use overlays::{
    ExitAnswer, PendingInsertImage, ToastNotification, build_context_menu_items, confirm_exit_modal,
    crop_confirm_bar, inline_text_editor, toast_overlay,
};
use sharex_annotate::{
    Changes, Editor, EditorOptions, EditorTool, Kind, Modifiers,
    Point as AnnotPoint, PressResult, Rect, Rgba8, canvas_resize,
};
use sharex_icons::app as ia;
use sharex_imaging::effects::EffectDefinition;
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme, image_file_filter_label};
use sharex_render::{EngineMeasure, Renderer};
use start_screen::{FetchUrl, StartScreenState, is_web_url, start_screen_modal};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

fn next_session_id() -> u64 {
    NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed)
}
use std::time::Duration;
use toolbar::{
    Popup, ToolbarMetrics, ZOOM_LEVELS, bottom_toolbar, main_toolbar_with_leading, options_toolbar,
    top_toolbar_drag_handle,
};
use toolbar_customize_dialog::toolbar_customize_modal;
use toolbar_items::{ItemKind, ToolbarLayout};
use tools::ToolbarItem;

/// Hands the edited image to a host action (pin, print, upload, copy, or run tasks).
pub type ImageAction = Rc<dyn Fn(RgbaImage)>;

/// Asks the host for a screenshot; invokes the callback with the captured image or `None`.
pub type CaptureRequest = Rc<dyn Fn(Box<dyn FnOnce(Option<RgbaImage>)>)>;

/// Saves the edited image on behalf of the host.
pub type SaveRequest = Rc<dyn Fn(RgbaImage, Option<PathBuf>, Box<dyn FnOnce(Option<PathBuf>)>)>;

/// Receives updated editor options when options change or the editor closes.
pub type OptionsCallback = Rc<dyn Fn(&EditorOptions)>;

/// Host integration services matching `ImageEditorCallbacks`.
#[derive(Clone, Default)]
pub struct HostServices {
    pub pin: Option<ImageAction>,
    pub print: Option<ImageAction>,
    pub upload: Option<ImageAction>,
    pub capture_region: Option<CaptureRequest>,
    pub capture_fullscreen: Option<CaptureRequest>,
    pub copy: Option<ImageAction>,
    pub save: Option<SaveRequest>,
    pub save_as: Option<SaveRequest>,
}

/// Configuration for hosting the Image Editor window.
#[derive(Clone)]
pub struct EditorConfig {
    pub show_file_menu: bool,
    pub show_bottom_toolbar: bool,
    pub services: HostServices,
    pub on_options: Option<OptionsCallback>,
    pub show_start_screen: bool,
    pub fetch_url: Option<FetchUrl>,
    pub run_tasks: Option<ImageAction>,
    pub open_background_panel: bool,
    pub continue_workflow: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            show_file_menu: true,
            show_bottom_toolbar: true,
            services: HostServices::default(),
            on_options: None,
            show_start_screen: false,
            fetch_url: None,
            run_tasks: None,
            open_background_panel: false,
            continue_workflow: false,
        }
    }
}

/// Blank 800x600 backdrop used when opening the editor with the start screen (`blank_image`).
pub fn blank_image() -> RgbaImage {
    RgbaImage::from_pixel(800, 600, image::Rgba([0x27, 0x27, 0x27, 255]))
}

#[derive(Clone, Debug)]
enum DragMode {
    Editor,
    Handle,
    CropHandle,
    CanvasResize(canvas_resize::Edges, AnnotPoint, Rect),
}

/// Active annotation editing session holding `sharex_annotate::Editor`, `sharex_render::Renderer`,
/// cached layered annotation rendering state, host configuration, background framing, effect preview,
/// and resize/text state.
pub struct EditorSession {
    session_id: u64,
    pub editor: Editor,
    pub renderer: Renderer,
    pub layers: AnnotationLayers,
    pub effect_textures: EffectTextures,
    pub file_path: Option<PathBuf>,
    pub saved_edits: u64,
    pub config: EditorConfig,
    pub zoom: f32,
    pub background_open: bool,
    pub background_ratio: Option<(u32, u32)>,
    /// Whether the current image has a uniform border to smart pad, worked out once per image.
    smart_pad_cache: Option<(sharex_render::ImageKey, bool)>,
    pub effect_browser_open: bool,
    pub effect_panel: Option<EffectPanelSession>,
    pub canvas_resize: Option<CanvasResizeState>,
    pub text_editing: Option<(uuid::Uuid, String)>,
    pub toolbars_hidden: bool,
    pub toolbar_layout: ToolbarLayout,
    pub toolbar_offset: (f32, f32),
    drag_mode: Option<DragMode>,
    last_canvas_point: Option<AnnotPoint>,
    canvas_page_origin: (f32, f32),
    // The Start Screen session keeps an internal seed until the first image arrives.
    has_image: bool,
}

impl EditorSession {
    pub fn new(image: RgbaImage) -> Self {
        Self::with_options(image, None, EditorOptions::default(), EditorConfig::default())
    }

    pub fn with_options(
        image: RgbaImage,
        file_path: Option<PathBuf>,
        mut options: EditorOptions,
        config: EditorConfig,
    ) -> Self {
        if let Some(p) = &file_path {
            add_recent_file(&mut options, &p.to_string_lossy());
        }
        let initial_tool = window_state::initial_tool(&options);
        let toolbar_offset = (
            options.top_toolbar_offset_x as f32,
            options.top_toolbar_offset_y as f32,
        );
        let toolbar_layout = ToolbarLayout::from_options(&options.toolbar_items, &[]);
        let mut editor = Editor::new(image, options);
        editor.set_text_measure(Box::new(EngineMeasure));
        editor.set_cursor_images(Box::new(cursors::cursor_image));
        editor.set_tool(initial_tool);
        let saved_edits = editor.edit_count();
        let has_image = !config.show_start_screen || file_path.is_some();
        Self {
            session_id: next_session_id(),
            editor,
            renderer: Renderer::new(),
            layers: AnnotationLayers::default(),
            effect_textures: EffectTextures::default(),
            file_path,
            saved_edits,
            config,
            zoom: 1.0,
            background_open: false,
            background_ratio: None,
            smart_pad_cache: None,
            effect_browser_open: false,
            effect_panel: None,
            canvas_resize: None,
            text_editing: None,
            toolbars_hidden: false,
            toolbar_layout,
            toolbar_offset,
            drag_mode: None,
            last_canvas_point: None,
            canvas_page_origin: (0.0, 0.0),
            has_image,
        }
    }

    /// Unique monotonic id for this `EditorSession` instance so `editor_window` detects
    /// session replacement even while already open.
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    /// True if a canvas drag (annotation, handle, crop, or canvas resize) is currently active.
    pub fn is_dragging_canvas(&self) -> bool {
        self.drag_mode.is_some()
    }

    /// Maps a root-view pointer coordinate into image coordinates using the last recorded canvas
    /// origin and current zoom.
    pub fn root_to_image(&self, page_pos: (f32, f32)) -> AnnotPoint {
        let z = self.zoom.max(0.001);
        AnnotPoint::new(
            (page_pos.0 - self.canvas_page_origin.0) / z,
            (page_pos.1 - self.canvas_page_origin.1) / z,
        )
    }

    /// Updates cached annotation layers for the current editor state and zoom.
    /// Returns `true` if a background effect texture job was started or became ready.
    pub fn update_layers(&mut self) -> bool {
        let (w, h) = (self.editor.document.width(), self.editor.document.height());
        let target = LayerTarget::for_image(w, h, self.zoom);
        self.layers
            .update(&mut self.renderer, &self.editor, &mut self.effect_textures, &target)
    }

    /// Commits any active canvas drag cleanly (applying `final_pt` via `drag()` before
    /// `release()` so fast or intermediate-move-free drags still take effect), then clears
    /// `drag_mode`. Duplicate calls with no active drag return `Changes::NONE`.
    pub fn finish_active_drag(
        &mut self,
        final_pt: Option<AnnotPoint>,
        mods: Modifiers,
    ) -> (Changes, bool, bool) {
        let mode = self.drag_mode.take();
        let fallback_pt = self.last_canvas_point.take();
        let pt = final_pt.or(fallback_pt);
        match mode {
            Some(DragMode::CanvasResize(..)) => (Changes::SELECTION, false, false),
            Some(_) => self.commit_editor_interaction(pt, mods),
            None if self.editor.is_interacting() => self.commit_editor_interaction(pt, mods),
            None => (Changes::NONE, false, false),
        }
    }

    fn commit_editor_interaction(
        &mut self,
        pt: Option<AnnotPoint>,
        mods: Modifiers,
    ) -> (Changes, bool, bool) {
        let mut crop_done = false;
        let mut cut_out_done = false;
        let mut ch = Changes::NONE;
        if let Some(p) = pt {
            let prev_dim = self.editor.document.width() + self.editor.document.height();
            ch |= self.editor.drag(p, mods);
            ch |= self.editor.release(p, mods);
            if self.editor.tool == EditorTool::Crop
                && self.editor.options.quick_crop
                && self.editor.pending_crop.is_some()
            {
                ch |= self.editor.confirm_crop();
                crop_done = ch.image;
            }
            if self.editor.tool == EditorTool::CutOut
                && ch.image
                && (self.editor.document.width() + self.editor.document.height()) != prev_dim
            {
                cut_out_done = true;
            }
        } else {
            ch |= self.editor.cancel_interaction();
        }
        (ch, crop_done, cut_out_done)
    }

    /// Cancels an active canvas drag without committing it (explicit `Escape`).
    pub fn cancel_active_drag(&mut self) -> Changes {
        self.drag_mode = None;
        self.last_canvas_point = None;
        self.editor.cancel_interaction()
    }

    pub fn dirty(&self) -> bool {
        self.editor.edit_count() != self.saved_edits
    }

    pub fn shows_task_buttons(&self) -> bool {
        self.config.continue_workflow || self.config.run_tasks.is_some()
    }

    pub fn title(&self) -> String {
        let base = tr(s::MainViewModel_WindowTitle);
        if !self.has_image {
            return base.to_owned();
        }
        let w = self.editor.document.width();
        let h = self.editor.document.height();
        let name = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| format!(" - {}", n.to_string_lossy()))
            .unwrap_or_default();
        let dirty = if self.dirty() { " *" } else { "" };
        format!("{base} ({w}x{h}){name}{dirty}")
    }

    /// Whether smart padding can be used: the image has a uniform border (`CanUseBackgroundSmartPadding`).
    pub fn can_smart_pad(&mut self) -> bool {
        let key = sharex_render::ImageKey::of(&self.editor.document.image);
        if let Some((k, can)) = &self.smart_pad_cache {
            if *k == key {
                return *can;
            }
        }
        let can = sharex_render::background::smart_insets(&self.editor.document.image) != (0, 0, 0, 0);
        self.smart_pad_cache = Some((key, can));
        can
    }

    /// Flattens image + annotations, applying active Background framing if the Background panel is open
    /// or background padding/mode is configured with non-transparent background mode.
    pub fn flatten(&mut self) -> RgbaImage {
        let flat = {
            let editor = &self.editor;
            self.renderer
                .flatten(&editor.document, &|a| editor.step_radius(a))
        };
        if self.background_open {
            let settings = background_panel::build_background_settings(
                &self.editor.options,
                &self.editor.document.image,
                self.background_ratio,
            );
            sharex_render::background::compose(&flat, &self.editor.document.image, &settings)
        } else {
            flat
        }
    }

    /// Renders the preview source shown on the editor canvas (uses live effect preview image when
    /// an effect parameter panel is open).
    pub fn render_src(&mut self) -> (ImageSrc, u32, u32) {
        let img = if let Some(ep) = &self.effect_panel {
            (*ep.shown).clone()
        } else {
            self.flatten()
        };
        let w = img.width();
        let h = img.height();
        (ImageSrc::rgba(w, h, img.into_raw()), w, h)
    }

    pub fn load_image(&mut self, image: RgbaImage, path: Option<PathBuf>) {
        let mut opts = self.editor.options.clone();
        if let Some(p) = &path {
            add_recent_file(&mut opts, &p.to_string_lossy());
        }
        let tool = self.editor.tool;
        let mut ed = Editor::new(image, opts);
        ed.set_text_measure(Box::new(EngineMeasure));
        ed.set_cursor_images(Box::new(cursors::cursor_image));
        ed.set_tool(tool);
        self.editor = ed;
        self.layers.clear_all();
        self.effect_textures.clear();
        self.has_image = true;
        self.file_path = path;
        self.saved_edits = self.editor.edit_count();
        self.canvas_resize = None;
        self.effect_panel = None;
        self.text_editing = None;
        self.drag_mode = None;
        self.last_canvas_point = None;
    }

    pub fn hand_back_options(&self) {
        if let Some(cb) = &self.config.on_options {
            cb(&self.editor.options);
        }
    }
}

fn to_mods(m: nsh_core::keymap::Modifiers) -> Modifiers {
    Modifiers {
        shift: m.shift,
        control: m.ctrl || m.cmd,
        alt: m.alt,
    }
}

static HEADLESS_OVERRIDE: AtomicBool = AtomicBool::new(false);

/// Enables or disables headless mode for tests without mutating process environment variables.
pub fn set_headless_for_tests(enabled: bool) {
    HEADLESS_OVERRIDE.store(enabled, Ordering::Relaxed);
}

pub(crate) fn is_headless() -> bool {
    HEADLESS_OVERRIDE.load(Ordering::Relaxed)
        || std::env::var_os("SHAREX_NSH_HEADLESS").is_some()
}

/// Formats an open/save notification with the GPUI `"File path: {0}"` second line.
pub fn format_file_path_notification(headline: &str, path: &std::path::Path) -> String {
    let line = tr(s::MainViewModel_FilePathFormat).replace("{0}", &path.display().to_string());
    format!("{headline}\n{line}")
}

/// Gap between the top of the canvas area and the toolbar when it is not moved.
const TOOLBAR_TOP_MARGIN: f32 = 8.0;

/// Clamps a top toolbar offset `(dx, dy)` so the whole toolbar, measured as `(tw, th)`, stays inside a
/// `(vw, vh)` viewport. The toolbar is centred when `dx` is 0, so it may move `(vw - tw) / 2` either way.
/// Like GPUI's `TopToolbar::clamped`, it uses the measured size of the group, not a fixed guess.
pub fn clamp_toolbar_offset(offset: (f32, f32), viewport: (f32, f32), toolbar: (f32, f32)) -> (f32, f32) {
    let max_x = ((viewport.0 - toolbar.0) * 0.5).max(0.0);
    let max_y = (viewport.1 - toolbar.1 - TOOLBAR_TOP_MARGIN).max(0.0);
    let x = if offset.0.is_finite() {
        offset.0.clamp(-max_x, max_x)
    } else {
        0.0
    };
    let y = if offset.1.is_finite() {
        offset.1.clamp(0.0, max_y)
    } else {
        0.0
    };
    (x, y)
}

fn compute_effect_preview(def: &'static EffectDefinition, values: &sharex_imaging::effects::Values, src: &RgbaImage) -> RgbaImage {
    def.apply(src, values)
}

fn image_filters() -> Vec<FileFilter> {
    vec![FileFilter::new(
        image_file_filter_label(),
        ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff"],
    )]
}

/// Renders the full ShareX Image Editor NSH window.
pub fn editor_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    session: Stored<RefCell<Option<EditorSession>>>,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    active_tool: Signal<EditorTool>,
    on_save: impl Fn(RgbaImage) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let editor_ver = signal(0u64);
    let canvas_ver = signal(0u64);
    let options_ver = signal(0u64);
    let layout_ver = signal(0u64);
    let effect_ver = signal(0u64);
    let has_image_sig = signal(false);
    let canvas_dims = signal((1.0f32, 1.0f32));
    let zoom = signal(1.0f32);
    let popup = signal(Option::<Popup>::None);
    let viewport = signal((1040.0f32, 680.0f32));
    let toast = signal(Option::<ToastNotification>::None);
    let new_image_state = signal(NewImageState::default());
    let start_screen_state = signal(StartScreenState::default());
    let confirm_exit_open = signal(false);
    let pending_insert = signal(Option::<PendingInsertImage>::None);
    let customize_open = signal(false);
    let emoji_open = signal(false);
    let emoji_replace_id = signal(Option::<uuid::Uuid>::None);
    let bg_open = signal(false);
    let bg_ratio = signal(Option::<(u32, u32)>::None);
    let bg_color_picker = signal(Option::<background_panel::BgColorTarget>::None);
    let toolbar_offset = signal((0.0f32, 0.0f32));
    // The measured size of the toolbar group, so a wide toolbar keeps its left end on screen.
    let toolbar_size = signal((0.0f32, 0.0f32));
    // What is drawn: the saved offset kept inside the canvas area as it is now, so a restore or a resize cannot push
    // part of the toolbar off screen. The saved offset itself stays as it was.
    let shown_toolbar_offset = move || {
        clamp_toolbar_offset(toolbar_offset.get(), viewport.get(), toolbar_size.get())
    };
    let toolbar_drag = signal(Option::<(f32, f32, f32, f32)>::None);
    let effect_browser_open = signal(false);
    let canvas_resize_sig = signal(Option::<CanvasResizeState>::None);
    let layout_sig = signal(ToolbarLayout::from_options(&[], &[]));
    let text_edit_open = signal(false);
    let text_draft = signal(String::new());
    let effect_poll_active = signal(false);
    let effect_panel_store: Stored<RefCell<Option<EffectPanelSession>>> =
        stored(RefCell::new(None));
    let initialized_for_open = signal(false);
    let last_session_id = signal(0u64);

    let show_toast = move |icon_key: Option<&'static str>, msg: String| {
        toast.set(Some(ToastNotification {
            icon: icon_key,
            text: msg,
        }));
    };

    let poll_effect_textures: Stored<RefCell<Option<Rc<dyn Fn()>>>> = stored(RefCell::new(None));
    let schedule_effect_poll = move || {
        if effect_poll_active.get_untracked() {
            return;
        }
        let has_pending = session.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|st| st.effect_textures.has_pending())
        });
        if !has_pending {
            return;
        }
        effect_poll_active.set(true);
        let _ = set_timeout(Duration::from_millis(16), move || {
            effect_poll_active.set(false);
            let (newly_ready, still_pending) = session.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else {
                    return (false, false);
                };
                let ready = st
                    .effect_textures
                    .collect(&mut st.renderer, &st.editor);
                if ready {
                    let _ = st.update_layers();
                }
                (ready, st.effect_textures.has_pending())
            });
            if newly_ready {
                canvas_ver.update(|v| *v += 1);
            }
            if still_pending {
                poll_effect_textures.with(|cell| {
                    if let Some(f) = cell.borrow().as_ref() {
                        f();
                    }
                });
            }
        });
    };
    poll_effect_textures.with(|cell| {
        *cell.borrow_mut() = Some(Rc::new(schedule_effect_poll));
    });

    let repaint_canvas = move || {
        let needs_poll = session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return false;
            };
            if !st.has_image {
                return false;
            }
            let ev = st.update_layers();
            ev || st.effect_textures.has_pending()
        });
        canvas_ver.update(|v| *v += 1);
        if needs_poll {
            schedule_effect_poll();
        }
    };

    let refresh = move || {
        let mut next_tool = EditorTool::Rectangle;
        let mut next_zoom = 1.0f32;
        let mut next_bg = false;
        let mut next_eb = false;
        let mut next_cr = None;
        let mut next_layout = None;
        let mut next_has_image = false;
        let mut next_dims = (1.0f32, 1.0f32);
        let mut next_composite: Option<(ImageSrc, u32, u32)> = None;
        let mut needs_poll = false;
        let mut next_text_open = false;
        let mut next_text_draft = None;
        session.with(|cell| {
            let mut b = cell.borrow_mut();
            let Some(s_ref) = b.as_mut() else {
                return;
            };
            next_tool = s_ref.editor.tool;
            next_zoom = s_ref.zoom;
            next_bg = s_ref.background_open;
            next_eb = s_ref.effect_browser_open;
            next_cr = s_ref.canvas_resize.clone();
            next_layout = Some(s_ref.toolbar_layout.clone());
            next_has_image = s_ref.has_image;
            next_dims = (
                s_ref.editor.document.width().max(1) as f32,
                s_ref.editor.document.height().max(1) as f32,
            );
            next_text_open = s_ref.text_editing.is_some();
            if let Some((_, ref draft)) = s_ref.text_editing {
                next_text_draft = Some(draft.clone());
            }
            effect_panel_store.with(|ec| {
                *ec.borrow_mut() = s_ref.effect_panel.clone();
            });
            if s_ref.has_image {
                if s_ref.background_open || s_ref.effect_panel.is_some() {
                    let src = s_ref.render_src();
                    next_dims = (src.1.max(1) as f32, src.2.max(1) as f32);
                    next_composite = Some(src);
                } else {
                    needs_poll = s_ref.update_layers() || s_ref.effect_textures.has_pending();
                }
            }
        });
        if next_composite.is_some() {
            rendered.set(next_composite);
        }
        has_image_sig.set(next_has_image);
        canvas_dims.set(next_dims);
        active_tool.set(next_tool);
        zoom.set(next_zoom);
        bg_open.set(next_bg);
        effect_browser_open.set(next_eb);
        canvas_resize_sig.set(next_cr);
        if let Some(d) = next_text_draft
            && !text_edit_open.get_untracked()
        {
            text_draft.set(d);
        }
        text_edit_open.set(next_text_open);
        if let Some(l) = next_layout {
            layout_sig.set(l);
        }
        layout_ver.update(|v| *v += 1);
        editor_ver.update(|v| *v += 1);
        options_ver.update(|v| *v += 1);
        effect_ver.update(|v| *v += 1);
        canvas_ver.update(|v| *v += 1);
        if needs_poll {
            schedule_effect_poll();
        }
    };

    let sync_open = move || {
        let is_open = open.get();
        // Subscribe to external `rendered` updates so replacing the session while the window is
        // already open refreshes canvas dims, layers, and flags.
        rendered.with(|_| ());
        let cur_session_id =
            session.with(|c| c.borrow().as_ref().map_or(0, EditorSession::session_id));
        let needs_init = is_open
            && (!initialized_for_open.get_untracked()
                || (cur_session_id != 0 && cur_session_id != last_session_id.get_untracked()));
        if needs_init {
            initialized_for_open.set(true);
            last_session_id.set(cur_session_id);
            session.with(|c| {
                let mut b = c.borrow_mut();
                if let Some(st) = b.as_mut() {
                    let show_start = st.config.show_start_screen;
                    start_screen_state.update(|ss| {
                        *ss = StartScreenState {
                            open: show_start,
                            ..Default::default()
                        }
                    });
                    if st.config.open_background_panel {
                        st.background_open = true;
                    }
                    toolbar_offset.set(st.toolbar_offset);
                }
            });
            bg_color_picker.set(None);
            toolbar_drag.set(None);
            refresh();
        } else if !is_open && initialized_for_open.get_untracked() {
            initialized_for_open.set(false);
            last_session_id.set(0);
            bg_color_picker.set(None);
            toolbar_drag.set(None);
        }
    };

    let apply_changes = move |ch: Changes| {
        let mut new_tool = EditorTool::Rectangle;
        let mut opened_text_draft: Option<String> = None;
        let mut text_open_now = false;
        let mut next_cr = None;
        let mut image_changed = false;
        let mut dims_now = None;
        let mut needs_poll = false;
        let mut composite_now = None;
        session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return;
            };
            new_tool = st.editor.tool;
            window_state::remember_tool(&mut st.editor.options, new_tool);
            if ch.image && st.canvas_resize.is_some() {
                st.canvas_resize = None;
            }
            if ch.image
                && st
                    .effect_panel
                    .as_ref()
                    .is_some_and(|ep| *ep.original != *st.editor.document.image)
            {
                st.effect_panel = None;
            }
            next_cr = st.canvas_resize.clone();
            if let Some(edit_id) = st.editor.editing_text() {
                text_open_now = true;
                if st.text_editing.as_ref().map(|(id, _)| *id) != Some(edit_id) {
                    let initial = st
                        .editor
                        .document
                        .find(edit_id)
                        .and_then(|a| match &a.kind {
                            Kind::Text { text, .. } | Kind::SpeechBalloon { text, .. } => {
                                Some(text.clone())
                            }
                            _ => None,
                        })
                        .unwrap_or_default();
                    st.text_editing = Some((edit_id, initial.clone()));
                    opened_text_draft = Some(initial);
                }
            } else {
                st.text_editing = None;
            }
            image_changed = ch.image;
            if ch.image
                || ch.content
                || st.layers.is_split()
                || st.editor.editing_text().is_some()
            {
                if st.background_open || st.effect_panel.is_some() {
                    let src = st.render_src();
                    dims_now = Some((src.1.max(1) as f32, src.2.max(1) as f32));
                    composite_now = Some(src);
                } else {
                    dims_now = Some((
                        st.editor.document.width().max(1) as f32,
                        st.editor.document.height().max(1) as f32,
                    ));
                    needs_poll = st.update_layers() || st.effect_textures.has_pending();
                }
            }
        });
        active_tool.set(new_tool);
        canvas_resize_sig.set(next_cr);
        if let Some(d) = opened_text_draft {
            text_draft.set(d);
        }
        text_edit_open.set(text_open_now);
        if let Some(d) = dims_now {
            canvas_dims.set(d);
        }
        if composite_now.is_some() {
            rendered.set(composite_now);
        }
        if image_changed {
            refresh();
        } else {
            if ch.content || ch.selection {
                canvas_ver.update(|v| *v += 1);
            }
            if ch.selection || ch.image {
                editor_ver.update(|v| *v += 1);
                options_ver.update(|v| *v += 1);
            }
            if needs_poll {
                schedule_effect_poll();
            }
        }
    };

    let close_now = move || {
        session.with(|c| {
            let b = c.borrow();
            if let Some(st) = b.as_ref() {
                st.hand_back_options();
            }
        });
        popup.set(None);
        confirm_exit_open.set(false);
        new_image_state.update(|n| n.open = false);
        start_screen_state.update(|ss| ss.open = false);
        on_close();
    };

    let request_close = move || {
        let should_confirm = session.with(|c| {
            c.borrow().as_ref().is_some_and(|st| {
                st.dirty()
                    && st.editor.options.show_exit_confirmation
                    && !st.shows_task_buttons()
            })
        });
        if should_confirm {
            confirm_exit_open.set(true);
        } else {
            close_now();
        }
    };

    let set_zoom = move |z: f32| {
        let clamped = z.clamp(0.1, 8.0);
        session.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.zoom = clamped;
                if st.has_image && !st.background_open && st.effect_panel.is_none() {
                    let _ = st.update_layers();
                }
            }
        });
        zoom.set(clamped);
        canvas_ver.update(|v| *v += 1);
        editor_ver.update(|v| *v += 1);
    };

    let zoom_to_fit = move || {
        let (vp_w, vp_h) = viewport.get_untracked();
        let avail_w = (vp_w - 64.0).max(100.0);
        let avail_h = (vp_h - 140.0).max(100.0);
        let fit = session.with(|c| {
            c.borrow().as_ref().map_or(1.0, |st| {
                let w = st.editor.document.width().max(1) as f32;
                let h = st.editor.document.height().max(1) as f32;
                (avail_w / w).min(avail_h / h).min(1.0).max(0.1)
            })
        });
        set_zoom(fit);
    };

    let step_zoom = move |zoom_in: bool| {
        let cur = zoom.get_untracked();
        let next = if zoom_in {
            ZOOM_LEVELS
                .iter()
                .copied()
                .find(|z| *z > cur + 0.001)
                .unwrap_or((cur * 1.25).min(8.0))
        } else {
            ZOOM_LEVELS
                .iter()
                .rev()
                .copied()
                .find(|z| *z < cur - 0.001)
                .unwrap_or((cur / 1.25).max(0.1))
        };
        set_zoom(next);
    };

    let copy_image = move || {
        let (img, host_copy, auto_close) = session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut().filter(|st| st.has_image) else {
                return (None, None, false);
            };
            (
                Some(st.flatten()),
                st.config.services.copy.clone(),
                st.editor.options.auto_close_editor_on_task,
            )
        });
        let Some(img) = img else { return };
        if let Some(cb) = host_copy {
            cb(img);
        } else if !is_headless() {
            let _ = arboard::Clipboard::new().and_then(|mut cb| {
                cb.set_image(arboard::ImageData {
                    width: img.width() as usize,
                    height: img.height() as usize,
                    bytes: img.as_raw().as_slice().into(),
                })
            });
        }
        if !auto_close {
            show_toast(
                Some(ia::CLIPBOARD),
                tr(s::MainViewModel_ImageCopiedToClipboard).to_owned(),
            );
        } else {
            close_now();
        }
    };

    let save_image = move |save_as: bool| {
        let info = session.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut().filter(|st| st.has_image)?;
            let img = st.flatten();
            let path = st.file_path.clone();
            let svc = if save_as {
                st.config.services.save_as.clone()
            } else {
                st.config.services.save.clone()
            };
            let auto_close = st.editor.options.auto_close_editor_on_task;
            Some((img, path, svc, auto_close))
        });
        let Some((img, path, svc, auto_close)) = info else {
            return;
        };
        if let Some(host_save) = svc {
            let img_clone = img.clone();
            host_save(
                img_clone,
                path,
                Box::new(move |saved_path| {
                    if let Some(p) = saved_path {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.file_path = Some(p.clone());
                                st.saved_edits = st.editor.edit_count();
                                add_recent_file(&mut st.editor.options, &p.to_string_lossy());
                            }
                        });
                        if !auto_close {
                            show_toast(
                                Some(ia::SAVE),
                                format_file_path_notification(
                                    tr(s::MainViewModel_ImageSavedToFile),
                                    &p,
                                ),
                            );
                        }
                        if auto_close {
                            close_now();
                        }
                    }
                }),
            );
            return;
        }
        if !save_as && let Some(ref existing) = path {
            if let Err(e) = img.save(existing) {
                show_toast(Some(ia::CIRCLE_X), tr(s::EditorView_FailedToSaveImageFormat).replace("{0}", &e.to_string()));
                return;
            }
            session.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.saved_edits = st.editor.edit_count();
                }
            });
            if !auto_close {
                show_toast(
                    Some(ia::SAVE),
                    format_file_path_notification(
                        tr(s::MainViewModel_ImageSavedToFile),
                        existing,
                    ),
                );
            }
            if auto_close {
                close_now();
            }
            return;
        }
        if is_headless() {
            on_save(img);
            return;
        }
        let mut dlg = SaveDialog::new().file_name("image.png");
        for f in image_filters() {
            dlg = dlg.filter(f);
        }
        let picked = pick_save_path(dlg);
        spawn(async move {
            if let Ok(Some(dest)) = picked.await {
                if let Err(e) = img.save(&dest) {
                    show_toast(Some(ia::CIRCLE_X), tr(s::EditorView_FailedToSaveImageFormat).replace("{0}", &e.to_string()));
                } else {
                    session.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.file_path = Some(dest.clone());
                            st.saved_edits = st.editor.edit_count();
                            add_recent_file(&mut st.editor.options, &dest.to_string_lossy());
                        }
                    });
                    if !auto_close {
                        show_toast(
                            Some(ia::SAVE),
                            format_file_path_notification(
                                tr(s::MainViewModel_ImageSavedToFile),
                                &dest,
                            ),
                        );
                    }
                    if auto_close {
                        close_now();
                    }
                }
            }
        });
    };

    let open_image_file = move || {
        if is_headless() {
            return;
        }
        let mut dlg = OpenDialog::files().title(tr(s::EditorView_OpenImage));
        for f in image_filters() {
            dlg = dlg.filter(f);
        }
        let picked = pick_paths(dlg);
        spawn(async move {
            if let Ok(Some(paths)) = picked.await
                && let Some(p) = paths.into_iter().next()
            {
                match sharex_imaging::load_image(&p) {
                    Ok(img) => {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.load_image(img, Some(p.clone()));
                            }
                        });
                        refresh();
                        show_toast(
                            Some(ia::FOLDER_OPEN),
                            format_file_path_notification(
                                tr(s::MainViewModel_ImageOpened),
                                &p,
                            ),
                        );
                    }
                    Err(e) => show_toast(
                        Some(ia::CIRCLE_X),
                        tr(s::EditorView_FailedToLoadImageFileFormat).replace("{0}", &e.to_string()),
                    ),
                }
            }
        });
    };

    let open_recent_file = move |p: PathBuf| {
        if !p.exists() {
            let text_path = p.to_string_lossy().into_owned();
            session.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.editor.options.recent_image_files.retain(|x| x != &text_path);
                }
            });
            options_ver.update(|v| *v += 1);
            show_toast(
                Some(ia::CIRCLE_X),
                tr(s::EditorView_FileNoLongerExistsFormat).replace("{0}", &text_path),
            );
            return;
        }
        match sharex_imaging::load_image(&p) {
            Ok(img) => {
                session.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.load_image(img, Some(p.clone()));
                    }
                });
                refresh();
                show_toast(
                    Some(ia::FOLDER_OPEN),
                    format_file_path_notification(
                        tr(s::MainViewModel_ImageOpened),
                        &p,
                    ),
                );
            }
            Err(e) => show_toast(
                Some(ia::CIRCLE_X),
                tr(s::EditorView_FailedToLoadImageFileFormat).replace("{0}", &e.to_string()),
            ),
        }
    };

    let insert_image_with = move |img: RgbaImage, path: Option<PathBuf>, placement: overlays::InsertPlacement| {
        let ch = session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return Changes::NONE;
            };
            if !st.has_image {
                st.load_image(img, path);
                return Changes { image: true, ..Changes::NONE };
            }
            let path_str = path.map(|p| p.to_string_lossy().into_owned());
            let dw = st.editor.document.width() as f32;
            let dh = st.editor.document.height() as f32;
            let iw = img.width() as f32;
            let ih = img.height() as f32;
            match placement {
                overlays::InsertPlacement::Center => {
                    let tl = AnnotPoint::new(((dw - iw) * 0.5).max(0.0), ((dh - ih) * 0.5).max(0.0));
                    st.editor.insert_image(img, tl, EditorTool::Image, path_str)
                }
                overlays::InsertPlacement::CanvasExpandDown => {
                    let add_w = (iw - dw).max(0.0).round() as i64;
                    let fill = st.editor.options.canvas_fill_color;
                    let mut ch = st
                        .editor
                        .resize_canvas(0, 0, add_w, ih.round() as i64, fill);
                    ch |= st.editor.insert_image(
                        img,
                        AnnotPoint::new(0.0, dh),
                        EditorTool::Image,
                        path_str,
                    );
                    ch
                }
                overlays::InsertPlacement::CanvasExpandRight => {
                    let add_h = (ih - dh).max(0.0).round() as i64;
                    let fill = st.editor.options.canvas_fill_color;
                    let mut ch = st
                        .editor
                        .resize_canvas(0, 0, iw.round() as i64, add_h, fill);
                    ch |= st.editor.insert_image(
                        img,
                        AnnotPoint::new(dw, 0.0),
                        EditorTool::Image,
                        path_str,
                    );
                    ch
                }
            }
        });
        apply_changes(ch);
        show_toast(
            Some(ia::IMAGE_ADD),
            tr(s::MainViewModel_ImageInserted).to_owned(),
        );
    };

    let insert_image_from_file = move || {
        if is_headless() {
            return;
        }
        let mut dlg = OpenDialog::files().title(tr(s::EditorView_SelectImage));
        for f in image_filters() {
            dlg = dlg.filter(f);
        }
        let picked = pick_paths(dlg);
        spawn(async move {
            if let Ok(Some(paths)) = picked.await
                && let Some(p) = paths.into_iter().next()
                && let Ok(img) = sharex_imaging::load_image(&p)
            {
                let ask = session.with(|c| {
                    c.borrow()
                        .as_ref()
                        .is_some_and(|st| st.has_image && st.editor.options.show_insert_image_dialog)
                });
                if ask {
                    pending_insert.set(Some(PendingInsertImage {
                        image: img,
                        path: Some(p),
                    }));
                } else {
                    insert_image_with(img, Some(p), overlays::InsertPlacement::Center);
                }
            }
        });
    };

    let flatten_image = move || {
        let img = session.with(|c| c.borrow_mut().as_mut().map(EditorSession::flatten));
        if let Some(img) = img {
            let ch = session.with(|c| {
                c.borrow_mut()
                    .as_mut()
                    .map_or(Changes::NONE, |st| st.editor.flatten(img))
            });
            apply_changes(ch);
        }
    };

    let paste_from_clipboard = move || {
        let annot_changes = session.with(|c| {
            c.borrow_mut()
                .as_mut()
                .map_or(Changes::NONE, |st| st.editor.paste_annotation())
        });
        if annot_changes.any() {
            apply_changes(annot_changes);
            return;
        }
        if is_headless() {
            return;
        }
        if let Ok(mut cb) = arboard::Clipboard::new()
            && let Ok(data) = cb.get_image()
            && let Some(img) =
                RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned())
        {
            let ask = session.with(|c| {
                c.borrow()
                    .as_ref()
                    .is_some_and(|st| st.has_image && st.editor.options.show_insert_image_dialog)
            });
            if ask {
                pending_insert.set(Some(PendingInsertImage {
                    image: img,
                    path: None,
                }));
            } else {
                insert_image_with(img, None, overlays::InsertPlacement::Center);
            }
        }
    };

    let copy_annotation = move || {
        session.with(|c| {
            if let Some(st) = c.borrow_mut().as_mut() {
                st.editor.copy_selected();
            }
        });
    };

    let cut_annotation = move || {
        let ch = session.with(|c| {
            c.borrow_mut()
                .as_mut()
                .map_or(Changes::NONE, |st| st.editor.cut_selected())
        });
        apply_changes(ch);
    };

    let start_effect = move |def: &'static EffectDefinition| {
        let applied_directly = session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return false;
            };
            st.effect_browser_open = false;
            push_recent(&mut st.editor.options.recent_effects, def.id);
            if def.params.is_empty() {
                let (ch, note) = apply_effect_to_editor(&mut st.editor, def, &def.defaults(), None);
                st.effect_panel = None;
                if let Some((icon_k, msg)) = note {
                    show_toast(Some(icon_k), msg);
                }
                let _ = ch;
                true
            } else {
                let src = st.editor.document.image.clone();
                let mut ep = EffectPanelSession::start(def, src.clone());
                let preview = compute_effect_preview(def, &ep.values, &src);
                ep.shown = Arc::new(preview);
                st.effect_panel = Some(ep);
                false
            }
        });
        if applied_directly {
            show_toast(
                Some(ia::SPARKLES),
                tr(s::MainViewModel_ImageEffectApplied).to_owned(),
            );
        }
        refresh();
    };

    let hand_to_host = move |action: HostAction| {
        let info = session.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut().filter(|st| st.has_image)?;
            let svc = match action {
                HostAction::Pin => st.config.services.pin.clone(),
                HostAction::Print => st.config.services.print.clone(),
                HostAction::Upload => st.config.services.upload.clone(),
            }?;
            Some((
                svc,
                st.flatten(),
                st.editor.options.auto_close_editor_on_task,
            ))
        });
        let Some((svc, img, auto_close)) = info else {
            return;
        };
        svc(img);
        let (icon_k, msg) = match action {
            HostAction::Pin => (ia::PIN, tr(s::MainViewModel_ImagePinnedToScreen)),
            HostAction::Print => (ia::PRINTER, tr(s::MainViewModel_ImagePrinted)),
            HostAction::Upload => (ia::CLOUD_UPLOAD, tr(s::MainViewModel_ImageIsUploading)),
        };
        if auto_close {
            close_now();
        } else {
            show_toast(Some(icon_k), msg.to_owned());
        }
    };

    let capture_new_image = move |region: bool| {
        let cap = session.with(|c| {
            let b = c.borrow();
            let st = b.as_ref()?;
            if region {
                st.config.services.capture_region.clone()
            } else {
                st.config.services.capture_fullscreen.clone()
            }
        });
        let Some(cap) = cap else { return };
        cap(Box::new(move |maybe_img| {
            if let Some(img) = maybe_img {
                session.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.load_image(img, None);
                    }
                });
                start_screen_state.update(|ss| ss.open = false);
                refresh();
            }
        }));
    };

    let continue_task = move || {
        let info = session.with(|c| {
            let mut b = c.borrow_mut();
            let st = b.as_mut().filter(|st| st.has_image)?;
            let img = st.flatten();
            let run = st.config.run_tasks.clone();
            st.hand_back_options();
            Some((img, run))
        });
        if let Some((img, run)) = info {
            on_save(img.clone());
            if let Some(r) = run {
                r(img);
            }
            close_now();
        }
    };

    let commit_text_edit = move |new_text: &str| {
        let committed = new_text.to_owned();
        let ch = session.with(|c| {
            let mut b = c.borrow_mut();
            let Some(st) = b.as_mut() else {
                return Changes::NONE;
            };
            st.text_editing = None;
            st.editor.finish_text_edit(&committed, |a| {
                a.text_style().map_or((0.0, 0.0), |ts| {
                    sharex_render::text_natural_size(&committed, ts, a.stroke_width)
                })
            })
        });
        text_edit_open.set(false);
        // `finish_text_edit` returns `Changes::SELECTION`; include `CONTENT` when it handled an
        // active edit so composite mode (`background_open` / `effect_panel`) repaints too.
        apply_changes(if ch.any() { ch | Changes::CONTENT } else { ch });
    };

    let open_file_menu = move || -> Vec<MenuItem> {
        let (recent, cap_reg, cap_full) = session.with(|c| {
            let b = c.borrow();
            match b.as_ref() {
                Some(st) => (
                    st.editor.options.recent_image_files.clone(),
                    st.config.services.capture_region.is_some(),
                    st.config.services.capture_fullscreen.is_some(),
                ),
                None => (Vec::new(), false, false),
            }
        });
        build_file_menu_items(
            &recent,
            cap_reg,
            cap_full,
            move || {
                new_image_state.update(|n| {
                    *n = NewImageState {
                        open: true,
                        ..Default::default()
                    }
                });
            },
            open_image_file,
            open_recent_file,
            move || capture_new_image(true),
            move || capture_new_image(false),
            move || save_image(false),
            move || save_image(true),
            request_close,
        )
    };

    let run_toolbar_item = move |kind: ItemKind| match kind {
        ItemKind::Builtin(ToolbarItem::Tool(tool)) => {
            if tool == EditorTool::Image {
                let ch = session.with(|c| {
                    c.borrow_mut()
                        .as_mut()
                        .map_or(Changes::NONE, |st| st.editor.select(None))
                });
                apply_changes(ch);
                insert_image_from_file();
            } else if tool == EditorTool::Emoji {
                let ch = session.with(|c| {
                    c.borrow_mut()
                        .as_mut()
                        .map_or(Changes::NONE, |st| st.editor.select(None))
                });
                apply_changes(ch);
                emoji_replace_id.set(None);
                emoji_open.set(true);
            } else {
                let ch = session.with(|c| {
                    let mut b = c.borrow_mut();
                    let Some(st) = b.as_mut() else {
                        return Changes::NONE;
                    };
                    st.canvas_resize = None;
                    if st.editor.tool == tool && matches!(tool, EditorTool::Crop | EditorTool::CutOut)
                    {
                        return Changes::NONE;
                    }
                    st.editor.set_tool(tool) | st.editor.select(None)
                });
                apply_changes(ch);
            }
        }
        ItemKind::Builtin(ToolbarItem::CanvasSize) => {
            let mut msg = None;
            let ch = session.with(|c| {
                let mut b = c.borrow_mut();
                let Some(st) = b.as_mut() else {
                    return Changes::NONE;
                };
                if let Some(cr) = st.canvas_resize.take() {
                    let w = st.editor.document.width() as i64;
                    let h = st.editor.document.height() as i64;
                    let (left, top, right, bottom) = (
                        (-cr.rect.left).round() as i64,
                        (-cr.rect.top).round() as i64,
                        (cr.rect.left + cr.rect.width()).round() as i64 - w,
                        (cr.rect.top + cr.rect.height()).round() as i64 - h,
                    );
                    let fill = st.editor.options.canvas_fill_color;
                    let ch = st.editor.resize_canvas(left, top, right, bottom, fill);
                    if ch.image {
                        msg = Some(tr(s::MainViewModel_CanvasResized).to_owned());
                    }
                    ch
                } else {
                    st.canvas_resize = Some(CanvasResizeState::for_image(
                        st.editor.document.width(),
                        st.editor.document.height(),
                    ));
                    Changes::SELECTION
                }
            });
            apply_changes(ch);
            if let Some(m) = msg {
                show_toast(Some(ia::EXPAND), m);
            }
        }
        ItemKind::Builtin(ToolbarItem::Background) => {
            session.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.background_open = !st.background_open;
                    if st.background_open {
                        st.effect_panel = None;
                    }
                }
            });
            refresh();
        }
        ItemKind::Builtin(ToolbarItem::ImageEffects) => {
            session.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.effect_browser_open = !st.effect_browser_open;
                }
            });
            refresh();
        }
        _ => {}
    };

    app_window()
        .id("sharex-nsh-editor")
        .kind(WindowKind::Normal)
        .default_size(size(px(1120.0), px(740.0)))
        .title(move || {
            let _ = editor_ver.get();
            session.with(|c| {
                c.borrow()
                    .as_ref()
                    .map_or_else(|| tr(s::MainViewModel_WindowTitle).to_owned(), EditorSession::title)
            })
        })
        .open(move || {
            sync_open();
            open.get()
        })
        .on_open_change(move |change| {
            if !change.open {
                close_now();
            }
        })
        .content(move || {
            let canvas_area = view()
                .test_id("image-editor-workspace")
                .flex_1()
                .w_full()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .bg(move || theme.bg_main())
                .on_layout(move |b: &Bounds<Points>| viewport.set((b.size.width.0, b.size.height.0)))
                .on_wheel(move |e: &WheelEvent| {
                    if e.modifiers.ctrl || e.modifiers.cmd {
                        step_zoom(e.delta.xy().1 < 0.0);
                    }
                })
                .on_pinch(move |e: &PinchEvent| {
                    let cur = zoom.get_untracked();
                    let factor = (1.0 + e.delta.0).max(0.5);
                    set_zoom(cur * factor);
                })
                .on_file_drop(move |e: &FileDropEvent| {
                    for uri in &e.uris {
                        let p = PathBuf::from(uri.trim_start_matches("file://"));
                        if let Ok(img) = sharex_imaging::load_image(&p) {
                            let ask = session.with(|c| {
                                c.borrow()
                                    .as_ref()
                                    .is_some_and(|st| st.has_image && st.editor.options.show_insert_image_dialog)
                            });
                            if ask {
                                pending_insert.set(Some(PendingInsertImage {
                                    image: img,
                                    path: Some(p),
                                }));
                            } else {
                                insert_image_with(img, Some(p), overlays::InsertPlacement::Center);
                            }
                            break;
                        }
                    }
                })
                .child(when(
                    move || !has_image_sig.get(),
                    move || {
                        view()
                            .test_id("image-editor-empty-canvas")
                            .w(move || px((viewport.get().0 - 32.0).clamp(0.0, 320.0)))
                            .h(move || px((viewport.get().1 - 32.0).clamp(0.0, 200.0)))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(move || theme.border())
                            .bg(move || theme.bg_panel())
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(
                                view()
                                    .text_color(move || theme.text_secondary())
                                    .child(sharex_nsh_ui::icon(sharex_icons::app::IMAGE, 24.0)),
                            )
                            .child(
                                text(tr(s::MainViewModel_NoImage))
                                    .text_size(px(13.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                    },
                ))
                .child(when(
                    move || has_image_sig.get(),
                    move || {
                        let layer_paint = canvas(move || {
                            let _ = canvas_ver.get();
                            let z = zoom.get();
                            let (iw, ih) = canvas_dims.get();
                            let dw = (iw * z).max(1.0);
                            let dh = (ih * z).max(1.0);
                            let mut painter = Painter::new();

                            let (use_composite, frame, target, handles, crop_rect, tool_region, resize_rect) =
                                session.with(|c| {
                                    let b = c.borrow();
                                    let Some(st) = b.as_ref() else {
                                        return (false, annotation_layers::LayersFrame::default(), LayerTarget::for_image(1, 1, z), Vec::new(), None, None, None);
                                    };
                                    let use_comp = st.background_open || st.effect_panel.is_some();
                                    let (w, h) = (st.editor.document.width(), st.editor.document.height());
                                    (
                                        use_comp,
                                        st.layers.frame(),
                                        LayerTarget::for_image(w, h, z),
                                        st.editor.handles(),
                                        st.editor.pending_crop,
                                        st.editor.region_rect(),
                                        st.canvas_resize.as_ref().map(|r| r.rect),
                                    )
                                });

                            if use_composite {
                                if let Some((src, _, _)) = rendered.get() {
                                    painter = painter.draw_image_src(
                                        &src,
                                        Bounds::new(point(px(0.0), px(0.0)), size(px(dw), px(dh))),
                                    );
                                }
                            } else {
                                painter = frame.paint(painter, &target);
                            }

                            // Selection handles
                            painter = paint_handles(painter, &handles, z);

                            // Pending Crop rectangle
                            if let Some(cr) = crop_rect {
                                let rx = cr.left * z;
                                let ry = cr.top * z;
                                let rw = cr.width() * z;
                                let rh = cr.height() * z;
                                let shade = Rgba8::argb(0x70000000).to_hsla();
                                painter = painter.fill_color(shade);
                                if ry > 0.0 {
                                    painter = painter.fill_rect(0.0, 0.0, dw, ry);
                                }
                                if ry + rh < dh {
                                    painter = painter.fill_rect(0.0, ry + rh, dw, dh - (ry + rh));
                                }
                                if rx > 0.0 {
                                    painter = painter.fill_rect(0.0, ry, rx, rh);
                                }
                                if rx + rw < dw {
                                    painter = painter.fill_rect(rx + rw, ry, dw - (rx + rw), rh);
                                }
                                painter = painter
                                    .stroke_color(Rgba8::WHITE.to_hsla())
                                    .line_width(2.0)
                                    .stroke_rect(Bounds::new(point(px(rx), px(ry)), size(px(rw), px(rh))));
                            }

                            // Clone / Cut Out dashed drag preview
                            if let Some((tool, rr)) = tool_region {
                                let dest = Bounds::new(
                                    point(px(rr.left * z), px(rr.top * z)),
                                    size(px(rr.width() * z), px(rr.height() * z)),
                                );
                                painter = paint_tool_region(painter, tool, dest, 1.5);
                            }

                            // Canvas Size pending rectangle
                            if let Some(rr) = resize_rect {
                                let rx = rr.left * z;
                                let ry = rr.top * z;
                                let rw = rr.width() * z;
                                let rh = rr.height() * z;
                                painter = painter
                                    .stroke_color(Rgba8::rgb(0x09AAFF).to_hsla())
                                    .line_width(2.0)
                                    .stroke_rect(Bounds::new(point(px(rx), px(ry)), size(px(rw), px(rh))));
                            }
                            painter
                        })
                        .absolute()
                        .inset_0();

                        view()
                            .test_id("editor-canvas")
                            .w(move || px((canvas_dims.get().0 * zoom.get()).max(1.0)))
                            .h(move || px((canvas_dims.get().1 * zoom.get()).max(1.0)))
                            .relative()
                            .child(layer_paint)
                            .on_context_menu(move |e: &nsh_core::ContextMenuEvent| {
                                let z = zoom.get_untracked().max(0.001);
                                let pt = AnnotPoint::new(e.position.x.0 / z, e.position.y.0 / z);
                                let right_del = session.with(|c| {
                                    let mut b = c.borrow_mut();
                                    let Some(st) = b.as_mut() else {
                                        return (false, Changes::NONE);
                                    };
                                    if st.editor.options.right_click_deletes_shape {
                                        if let Some(id) = st.editor.hit_test(pt, None) {
                                            let c1 = st.editor.select(Some(id));
                                            let c2 = st.editor.delete_selected();
                                            return (true, c1 | c2);
                                        }
                                    }
                                    (false, Changes::NONE)
                                });
                                if right_del.0 {
                                    apply_changes(right_del.1);
                                    return;
                                }
                                if is_headless() {
                                    return;
                                }
                                let items = session.with(|c| {
                                    let b = c.borrow();
                                    let Some(st) = b.as_ref() else {
                                        return Vec::new();
                                    };
                                    build_context_menu_items(
                                        &st.editor,
                                        st.toolbars_hidden,
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.undo()));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.redo()));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.delete_selected()));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.clear_annotations()));
                                            apply_changes(ch);
                                        },
                                        flatten_image,
                                        cut_annotation,
                                        copy_annotation,
                                        paste_from_clipboard,
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.duplicate_selected()));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.reorder_selected(true, true)));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.reorder_selected(true, false)));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.reorder_selected(false, false)));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |s| s.editor.reorder_selected(false, true)));
                                            apply_changes(ch);
                                        },
                                        move || {
                                            session.with(|c| {
                                                if let Some(s) = c.borrow_mut().as_mut() {
                                                    s.toolbars_hidden = !s.toolbars_hidden;
                                                }
                                            });
                                            editor_ver.update(|v| *v += 1);
                                        },
                                    )
                                });
                                if !items.is_empty() {
                                    let _ = popup_menu(items);
                                }
                            })
                            .on_press_down(move |e: &PressEvent| {
                                popup.set(None);
                                let z = zoom.get_untracked().max(0.001);
                                let pt = AnnotPoint::new(e.position.x.0 / z, e.position.y.0 / z);
                                let origin = (
                                    e.page_position.x.0 - e.position.x.0,
                                    e.page_position.y.0 - e.position.y.0,
                                );
                                let mods = to_mods(e.modifiers);
                                let (prev_ch, ch, crop_done, cut_out_done) = session.with(|c| {
                                    let mut b = c.borrow_mut();
                                    let Some(st) = b.as_mut() else {
                                        return (Changes::NONE, Changes::NONE, false, false);
                                    };
                                    // If a previous drag/interaction never received its release, commit it first.
                                    let (prev_ch, prev_crop, prev_cut) = if st.drag_mode.is_some() || st.editor.is_interacting() {
                                        st.finish_active_drag(None, mods)
                                    } else {
                                        (Changes::NONE, false, false)
                                    };
                                    st.canvas_page_origin = origin;
                                    st.last_canvas_point = Some(pt);

                                    // Canvas Resize drag check
                                    if let Some(ref mut cr) = st.canvas_resize {
                                        let edges = canvas_resize::hit_test(cr.rect, pt);
                                        if !edges.is_none() {
                                            let start_rect = cr.rect;
                                            st.drag_mode = Some(DragMode::CanvasResize(edges, pt, start_rect));
                                            return (prev_ch, Changes::NONE, prev_crop, prev_cut);
                                        }
                                    }
                                    // Pending Crop handles
                                    if let Some((h, _)) = st.editor.crop_handles().into_iter().find(|(_, p)| ((p.x - pt.x).powi(2) + (p.y - pt.y).powi(2)).sqrt() * z <= 14.0) {
                                        st.editor.press_crop_handle(h, pt);
                                        st.drag_mode = Some(DragMode::CropHandle);
                                        return (prev_ch, Changes::SELECTION, prev_crop, prev_cut);
                                    }
                                    // Annotation handles
                                    if let Some((h, _)) = st.editor.handles().into_iter().find(|(_, p)| ((p.x - pt.x).powi(2) + (p.y - pt.y).powi(2)).sqrt() * z <= 10.0) {
                                        st.editor.press_handle(h, pt);
                                        st.drag_mode = Some(DragMode::Handle);
                                        return (prev_ch, Changes::SELECTION, prev_crop, prev_cut);
                                    }
                                    let next_ch = match st.editor.press(pt, mods) {
                                        PressResult::Drawing | PressResult::Moving | PressResult::Cropping => {
                                            st.drag_mode = Some(DragMode::Editor);
                                            if e.clicks >= 2
                                                && let Some(sel) = st.editor.selected().cloned()
                                            {
                                                if matches!(sel.kind, Kind::Text { .. } | Kind::SpeechBalloon { .. }) {
                                                    let ch = st.editor.begin_text_edit(sel.id);
                                                    st.drag_mode = None;
                                                    return (prev_ch, ch, prev_crop, prev_cut);
                                                } else if matches!(sel.kind, Kind::Emoji { .. }) {
                                                    emoji_replace_id.set(Some(sel.id));
                                                    emoji_open.set(true);
                                                    st.drag_mode = None;
                                                    return (prev_ch, Changes::SELECTION, prev_crop, prev_cut);
                                                }
                                            }
                                            if st.editor.editing_text().is_some() {
                                                st.drag_mode = None;
                                            }
                                            Changes::CONTENT | Changes::SELECTION
                                        }
                                        PressResult::None => {
                                            if st.editor.editing_text().is_some() {
                                                st.drag_mode = None;
                                                Changes::SELECTION
                                            } else {
                                                st.drag_mode = Some(DragMode::Editor);
                                                Changes::SELECTION
                                            }
                                        }
                                    };
                                    (prev_ch, next_ch, prev_crop, prev_cut)
                                });
                                let combined = prev_ch | ch;
                                apply_changes(combined);
                                if crop_done {
                                    show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                                }
                                if cut_out_done {
                                    show_toast(Some(sharex_icons::image_editor::CUT_OUT), tr(s::MainViewModel_ImageCutOut).to_owned());
                                }
                            })
                            .on_press(move |e: &PressEvent| {
                                // Only commits if root mouse-up has not already finished this gesture
                                // (for example synthetic press sequences in headless tests).
                                let has_open = session.with(|c| {
                                    c.borrow().as_ref().is_some_and(|st| {
                                        st.is_dragging_canvas() || st.editor.is_interacting()
                                    })
                                });
                                if !has_open {
                                    return;
                                }
                                let z = zoom.get_untracked().max(0.001);
                                let pt = AnnotPoint::new(e.position.x.0 / z, e.position.y.0 / z);
                                let mods = to_mods(e.modifiers);
                                let (ch, crop_done, cut_out_done) = session.with(|c| {
                                    c.borrow_mut().as_mut().map_or(
                                        (Changes::NONE, false, false),
                                        |st| st.finish_active_drag(Some(pt), mods),
                                    )
                                });
                                apply_changes(ch);
                                if crop_done {
                                    show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                                }
                                if cut_out_done {
                                    show_toast(Some(sharex_icons::image_editor::CUT_OUT), tr(s::MainViewModel_ImageCutOut).to_owned());
                                }
                            })
                    },
                ));

            let reset_toolbar_offset = move || {
                toolbar_drag.set(None);
                toolbar_offset.set((0.0, 0.0));
                session.with(|c| {
                    if let Some(st) = c.borrow_mut().as_mut() {
                        st.toolbar_offset = (0.0, 0.0);
                        st.editor.options.top_toolbar_offset_x = 0.0;
                        st.editor.options.top_toolbar_offset_y = 0.0;
                    }
                });
                editor_ver.update(|v| *v += 1);
            };

            let main_bar = when(
                move || {
                    let _ = editor_ver.get();
                    session.with(|c| c.borrow().as_ref().is_some_and(|st| !st.toolbars_hidden))
                },
                move || {
                    let show_file = session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .map_or(true, |st| st.config.show_file_menu)
                    });
                    let handle = top_toolbar_drag_handle(theme, move |ev: &PressEvent| {
                        let canvas_dragging = session.with(|c| {
                            c.borrow().as_ref().is_some_and(EditorSession::is_dragging_canvas)
                        });
                        if canvas_dragging {
                            return;
                        }
                        if ev.clicks >= 2 {
                            reset_toolbar_offset();
                            return;
                        }
                        let (ox, oy) = clamp_toolbar_offset(
                            toolbar_offset.get_untracked(),
                            viewport.get_untracked(),
                            toolbar_size.get_untracked(),
                        );
                        toolbar_drag.set(Some((
                            ev.page_position.x.0,
                            ev.page_position.y.0,
                            ox,
                            oy,
                        )));
                    });
                    view()
                        .items_center()
                        .gap_1()
                        .pointer_events(nsh_core::PointerEvents::BoxNone)
                        .child(main_toolbar_with_leading::<EditorSession>(
                        theme,
                        ToolbarMetrics::default(),
                        Some(handle),
                        layout_sig,
                        layout_ver,
                        popup,
                        show_file,
                        true,
                        move || {
                            let _ = editor_ver.get();
                            session.with(|c| {
                                c.borrow().as_ref().map(|st| {
                                    (
                                        st.editor.tool,
                                        st.canvas_resize.is_some(),
                                        st.background_open,
                                        st.effect_browser_open || st.effect_panel.is_some(),
                                    )
                                })
                            })
                        },
                        move || {
                            let _ = options_ver.get();
                            session.with(|c| {
                                c.borrow().as_ref().map_or_else(Vec::new, |st| {
                                    st.editor.options.favorite_effects.clone()
                                })
                            })
                        },
                        move |_| false,
                        open_file_menu,
                        run_toolbar_item,
                        move || customize_open.set(true),
                        start_effect,
                        reset_toolbar_offset,
                        std::marker::PhantomData,
                    ))
                    .child(options_toolbar(
                        theme,
                        ToolbarMetrics::default(),
                        session,
                        editor_ver,
                        popup,
                        |s| &s.editor,
                        |s| &mut s.editor,
                        apply_changes,
                    ))
                },
            );

            let do_undo = move || {
                let ch = session.with(|c| {
                    c.borrow_mut()
                        .as_mut()
                        .map_or(Changes::NONE, |st| st.editor.undo())
                });
                if ch.any() {
                    apply_changes(ch);
                }
            };
            let do_redo = move || {
                let ch = session.with(|c| {
                    c.borrow_mut()
                        .as_mut()
                        .map_or(Changes::NONE, |st| st.editor.redo())
                });
                if ch.any() {
                    apply_changes(ch);
                }
            };
            let modal_blocks_shortcuts = move || {
                confirm_exit_open.get_untracked()
                    || new_image_state.with(|n| n.open)
                    || start_screen_state.with(|ss| ss.open)
                    || customize_open.get_untracked()
                    || emoji_open.get_untracked()
                    || pending_insert.with(Option::is_some)
                    || session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .is_some_and(|st| st.text_editing.is_some())
                    })
            };
            nsh_core::element::on_key("mod+z", move |_| {
                if !modal_blocks_shortcuts() {
                    do_undo();
                }
            });
            nsh_core::element::on_key("mod+y", move |_| {
                if !modal_blocks_shortcuts() {
                    do_redo();
                }
            });
            nsh_core::element::on_key("shift+mod+z", move |_| {
                if !modal_blocks_shortcuts() {
                    do_redo();
                }
            });

            let bottom_bar = when(
                move || {
                    let _ = editor_ver.get();
                    session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .is_some_and(|st| st.config.show_bottom_toolbar && !st.toolbars_hidden)
                    })
                },
                move || {
                    let (shows_tasks, cont_wf, has_pin, has_print, has_upload) = session.with(|c| {
                        let b = c.borrow();
                        let Some(st) = b.as_ref() else {
                            return (false, false, false, false, false);
                        };
                        (
                            st.shows_task_buttons(),
                            st.config.continue_workflow,
                            st.config.services.pin.is_some(),
                            st.config.services.print.is_some(),
                            st.config.services.upload.is_some(),
                        )
                    });
                    view()
                        .w_full()
                        .items_center()
                        .pb_2()
                        .pointer_events(nsh_core::PointerEvents::BoxNone)
                        .child(bottom_toolbar(
                            theme,
                            zoom,
                            popup,
                            shows_tasks,
                            cont_wf,
                            has_pin,
                            has_print,
                            has_upload,
                            move || {
                                let _ = editor_ver.get();
                                session.with(|c| {
                                    c.borrow().as_ref().is_some_and(|st| st.editor.can_undo())
                                })
                            },
                            move || {
                                let _ = editor_ver.get();
                                session.with(|c| {
                                    c.borrow().as_ref().is_some_and(|st| st.editor.can_redo())
                                })
                            },
                            do_undo,
                            do_redo,
                            set_zoom,
                            zoom_to_fit,
                            continue_task,
                            request_close,
                            copy_image,
                            move || save_image(false),
                            move || save_image(true),
                            move || hand_to_host(HostAction::Pin),
                            move || hand_to_host(HostAction::Print),
                            move || hand_to_host(HostAction::Upload),
                        ))
                },
            );

            let left_bg_sidebar = background_panel::background_sidebar(
                theme,
                bg_open,
                bg_ratio,
                options_ver,
                bg_color_picker,
                move || {
                    session.with(|c| c.borrow_mut().as_mut().is_some_and(|st| st.can_smart_pad()))
                },
                move || {
                    session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .map_or_else(EditorOptions::default, |st| st.editor.options.clone())
                    })
                },
                move |f| {
                    session.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            f(&mut st.editor.options);
                        }
                    });
                    refresh();
                },
            );

            let bg_color_overlay = background_panel::background_color_picker_overlay(
                theme,
                bg_open,
                options_ver,
                bg_color_picker,
                move || {
                    session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .map_or_else(EditorOptions::default, |st| st.editor.options.clone())
                    })
                },
                move |f| {
                    session.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            f(&mut st.editor.options);
                        }
                    });
                    refresh();
                },
            );

            let right_effect_sidebar = effect_parameter_sidebar(
                theme,
                effect_panel_store,
                effect_ver,
                move || {
                    let preview = effect_panel_store.with(|ec| {
                        let mut b = ec.borrow_mut();
                        let ep = b.as_mut()?;
                        let img = compute_effect_preview(ep.def, &ep.values, &ep.original);
                        ep.shown = Arc::new(img.clone());
                        Some((ep.clone(), img))
                    });
                    if let Some((ep_clone, img)) = preview {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.effect_panel = Some(ep_clone);
                            }
                        });
                        let (iw, ih) = (img.width(), img.height());
                        canvas_dims.set((iw.max(1) as f32, ih.max(1) as f32));
                        rendered.set(Some((
                            ImageSrc::rgba(iw, ih, img.into_raw()),
                            iw,
                            ih,
                        )));
                        effect_ver.update(|v| *v += 1);
                    }
                },
                move || {
                    let note_msg = session.with(|c| {
                        let mut b = c.borrow_mut();
                        let st = b.as_mut()?;
                        let ep = st.effect_panel.take()?;
                        let (_ch, note) = apply_effect_to_editor(
                            &mut st.editor,
                            ep.def,
                            &ep.values,
                            Some((*ep.shown).clone()),
                        );
                        note
                    });
                    refresh();
                    if let Some((icon_k, msg)) = note_msg {
                        show_toast(Some(icon_k), msg);
                    } else {
                        show_toast(
                            Some(ia::SPARKLES),
                            tr(s::MainViewModel_ImageEffectApplied).to_owned(),
                        );
                    }
                },
                move || {
                    session.with(|c| {
                        if let Some(st) = c.borrow_mut().as_mut() {
                            st.effect_panel = None;
                        }
                    });
                    refresh();
                },
            );

            let (has_cap_reg, has_cap_full) = session.with(|c| {
                let b = c.borrow();
                match b.as_ref() {
                    Some(st) => (
                        st.config.services.capture_region.is_some(),
                        st.config.services.capture_fullscreen.is_some(),
                    ),
                    None => (false, false),
                }
            });

            view()
                .flex_1()
                .size_full()
                .relative()
                .bg(move || theme.bg_main())
                .on_mouse_move(move |e: &MouseEvent| {
                    if let Some((sx, sy, ox, oy)) = toolbar_drag.get_untracked() {
                        let next = clamp_toolbar_offset(
                            (ox + (e.page_position.x.0 - sx), oy + (e.page_position.y.0 - sy)),
                            viewport.get_untracked(),
                            toolbar_size.get_untracked(),
                        );
                        toolbar_offset.set(next);
                        return;
                    }
                    let has_canvas_drag = session.with(|c| {
                        c.borrow().as_ref().is_some_and(EditorSession::is_dragging_canvas)
                    });
                    if !has_canvas_drag {
                        return;
                    }
                    let mods = to_mods(e.modifiers);
                    // Button released outside window / lost release: commit cleanly at last valid point.
                    if e.pressed_button != Some(MouseButton::Left) {
                        let (ch, crop_done, cut_out_done) = session.with(|c| {
                            c.borrow_mut()
                                .as_mut()
                                .map_or((Changes::NONE, false, false), |st| st.finish_active_drag(None, mods))
                        });
                        if ch.any() {
                            apply_changes(ch);
                        }
                        if crop_done {
                            show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                        }
                        if cut_out_done {
                            show_toast(Some(sharex_icons::image_editor::CUT_OUT), tr(s::MainViewModel_ImageCutOut).to_owned());
                        }
                        return;
                    }
                    let page_pos = (e.page_position.x.0, e.page_position.y.0);
                    let (ch, next_cr) = session.with(|c| {
                        let mut b = c.borrow_mut();
                        let Some(st) = b.as_mut() else {
                            return (Changes::NONE, None);
                        };
                        let pt = st.root_to_image(page_pos);
                        st.last_canvas_point = Some(pt);
                        match st.drag_mode.clone() {
                            Some(DragMode::CanvasResize(edges, orig_pt, orig_rect)) => {
                                let next = canvas_resize::resize_frame(
                                    orig_rect,
                                    edges,
                                    pt.x - orig_pt.x,
                                    pt.y - orig_pt.y,
                                );
                                if let Some(ref mut cr) = st.canvas_resize {
                                    cr.rect = next;
                                }
                                (Changes::CONTENT, st.canvas_resize.clone())
                            }
                            Some(_) => {
                                let ch = st.editor.drag(pt, mods);
                                (ch, None)
                            }
                            None => (Changes::NONE, None),
                        }
                    });
                    if let Some(cr) = next_cr {
                        canvas_resize_sig.set(Some(cr));
                        canvas_ver.update(|v| *v += 1);
                    } else if ch.any() {
                        repaint_canvas();
                    }
                })
                .on_mouse_up(move |e: &MouseEvent| {
                    if toolbar_drag.get_untracked().is_some() {
                        toolbar_drag.set(None);
                        let (ox, oy) = toolbar_offset.get_untracked();
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.toolbar_offset = (ox, oy);
                                st.editor.options.top_toolbar_offset_x = f64::from(ox);
                                st.editor.options.top_toolbar_offset_y = f64::from(oy);
                            }
                        });
                        return;
                    }
                    if e.button.is_some() && e.button != Some(MouseButton::Left) {
                        return;
                    }
                    let has_canvas_drag = session.with(|c| {
                        c.borrow()
                            .as_ref()
                            .is_some_and(|st| st.is_dragging_canvas() || st.editor.is_interacting())
                    });
                    if !has_canvas_drag {
                        return;
                    }
                    let mods = to_mods(e.modifiers);
                    let page_pos = (e.page_position.x.0, e.page_position.y.0);
                    let (ch, crop_done, cut_out_done) = session.with(|c| {
                        let mut b = c.borrow_mut();
                        let Some(st) = b.as_mut() else {
                            return (Changes::NONE, false, false);
                        };
                        let pt = st.root_to_image(page_pos);
                        st.finish_active_drag(Some(pt), mods)
                    });
                    apply_changes(ch);
                    if crop_done {
                        show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                    }
                    if cut_out_done {
                        show_toast(Some(sharex_icons::image_editor::CUT_OUT), tr(s::MainViewModel_ImageCutOut).to_owned());
                    }
                })
                .on_mouse_leave(move |e: &MouseEvent| {
                    let has_canvas_drag = session.with(|c| {
                        c.borrow().as_ref().is_some_and(EditorSession::is_dragging_canvas)
                    });
                    if !has_canvas_drag {
                        return;
                    }
                    let mods = to_mods(e.modifiers);
                    let (ch, crop_done, cut_out_done) = session.with(|c| {
                        c.borrow_mut()
                            .as_mut()
                            .map_or((Changes::NONE, false, false), |st| st.finish_active_drag(None, mods))
                    });
                    if ch.any() {
                        apply_changes(ch);
                    }
                    if crop_done {
                        show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                    }
                    if cut_out_done {
                        show_toast(Some(sharex_icons::image_editor::CUT_OUT), tr(s::MainViewModel_ImageCutOut).to_owned());
                    }
                })
                .on_key_down(move |e: &KeyEvent| {
                    let key = e.key.to_ascii_lowercase();
                    let ctrl = e.modifiers.ctrl || e.modifiers.cmd;
                    let shift = e.modifiers.shift;

                    if confirm_exit_open.get_untracked() {
                        if key == "escape" {
                            confirm_exit_open.set(false);
                        } else if let Some(ans) = overlays::exit_answer_for_key(
                            &key,
                            None,
                            tr(s::ConfirmationDialogView_Yes),
                            tr(s::ConfirmationDialogView_No),
                        ) {
                            confirm_exit_open.set(false);
                            match ans {
                                ExitAnswer::Yes => {
                                    save_image(false);
                                    close_now();
                                }
                                ExitAnswer::No => close_now(),
                            }
                        }
                        return;
                    }
                    if new_image_state.with(|n| n.open)
                        || start_screen_state.with(|ss| ss.open)
                        || customize_open.get_untracked()
                        || emoji_open.get_untracked()
                        || pending_insert.with(Option::is_some)
                    {
                        if key == "escape" {
                            new_image_state.update(|n| n.open = false);
                            start_screen_state.update(|ss| ss.open = false);
                            customize_open.set(false);
                            emoji_open.set(false);
                            pending_insert.set(None);
                        }
                        return;
                    }
                    let editing_text = text_edit_open.get_untracked()
                        || session.with(|c| {
                            c.borrow()
                                .as_ref()
                                .is_some_and(|st| st.text_editing.is_some())
                        });
                    if editing_text {
                        if key == "escape" {
                            let cur = text_draft.get_untracked();
                            commit_text_edit(&cur);
                        }
                        return;
                    }

                    // Global hotkeys (Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z are bound window-wide via on_key)
                    let ch = match (ctrl, shift, key.as_str()) {
                        (false, false, "delete") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.delete_selected())),
                        (false, true, "delete") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.clear_annotations())),
                        (true, false, "d") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.duplicate_selected())),
                        (false, false, "home") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.reorder_selected(true, true))),
                        (false, false, "end") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.reorder_selected(false, true))),
                        (false, false, "pageup") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.reorder_selected(true, false))),
                        (false, false, "pagedown") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.reorder_selected(false, false))),
                        (true, false, "c") => {
                            copy_image();
                            Changes::NONE
                        }
                        (true, true, "c") => {
                            copy_annotation();
                            Changes::NONE
                        }
                        (true, false, "x") => session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.cut_selected())),
                        (true, false, "v") => {
                            paste_from_clipboard();
                            Changes::NONE
                        }
                        (true, true, "f") => {
                            flatten_image();
                            Changes::NONE
                        }
                        (true, false, "s") => {
                            save_image(false);
                            Changes::NONE
                        }
                        (true, true, "s") => {
                            save_image(true);
                            Changes::NONE
                        }
                        (true, false, "n") => {
                            new_image_state.update(|n| {
                                *n = NewImageState {
                                    open: true,
                                    ..Default::default()
                                }
                            });
                            Changes::NONE
                        }
                        (true, false, "o") => {
                            open_image_file();
                            Changes::NONE
                        }
                        (true, false, "p") => {
                            hand_to_host(HostAction::Pin);
                            Changes::NONE
                        }
                        (true, true, "p") => {
                            hand_to_host(HostAction::Print);
                            Changes::NONE
                        }
                        (true, false, "u") => {
                            hand_to_host(HostAction::Upload);
                            Changes::NONE
                        }
                        (true, false, "h") => {
                            session.with(|c| {
                                if let Some(st) = c.borrow_mut().as_mut() {
                                    st.toolbars_hidden = !st.toolbars_hidden;
                                }
                            });
                            editor_ver.update(|v| *v += 1);
                            Changes::NONE
                        }
                        (true, false, "0") => {
                            zoom_to_fit();
                            Changes::NONE
                        }
                        (true, false, "+") | (true, false, "=") => {
                            step_zoom(true);
                            Changes::NONE
                        }
                        (true, false, "-") => {
                            step_zoom(false);
                            Changes::NONE
                        }
                        (false, _, "arrowleft") => {
                            let step = if shift { 10.0 } else { 1.0 };
                            session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.nudge_selected(-step, 0.0)))
                        }
                        (false, _, "arrowright") => {
                            let step = if shift { 10.0 } else { 1.0 };
                            session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.nudge_selected(step, 0.0)))
                        }
                        (false, _, "arrowup") => {
                            let step = if shift { 10.0 } else { 1.0 };
                            session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.nudge_selected(0.0, -step)))
                        }
                        (false, _, "arrowdown") => {
                            let step = if shift { 10.0 } else { 1.0 };
                            session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.nudge_selected(0.0, step)))
                        }
                        (false, false, "enter") => {
                            let had_crop = session.with(|c| {
                                c.borrow()
                                    .as_ref()
                                    .is_some_and(|st| st.editor.pending_crop.is_some())
                            });
                            if had_crop {
                                let ch = session.with(|c| c.borrow_mut().as_mut().map_or(Changes::NONE, |st| st.editor.confirm_crop()));
                                show_toast(Some(sharex_icons::image_editor::CROP), tr(s::MainViewModel_ImageCropped).to_owned());
                                ch
                            } else {
                                let is_task = session.with(|c| {
                                    c.borrow().as_ref().is_some_and(EditorSession::shows_task_buttons)
                                });
                                if is_task {
                                    continue_task();
                                }
                                Changes::NONE
                            }
                        }
                        (false, false, "escape") => {
                            if bg_color_picker.get_untracked().is_some() {
                                bg_color_picker.set(None);
                                Changes::NONE
                            } else if popup.get_untracked().is_some() {
                                popup.set(None);
                                Changes::NONE
                            } else {
                                let (handled, ch) = session.with(|c| {
                                    c.borrow_mut().as_mut().map_or((false, Changes::NONE), |st| {
                                        if st.canvas_resize.take().is_some() {
                                            return (true, Changes::SELECTION);
                                        }
                                        if st.effect_panel.take().is_some() || st.effect_browser_open {
                                            st.effect_browser_open = false;
                                            return (true, Changes::SELECTION);
                                        }
                                        if st.is_dragging_canvas() {
                                            return (true, st.cancel_active_drag());
                                        }
                                        st.editor.escape()
                                    })
                                });
                                if !handled {
                                    request_close();
                                }
                                ch
                            }
                        }
                        _ => {
                            // Check configurable toolbar hotkeys
                            let matched = layout_sig.with(|l| {
                                l.item_for_nsh_key(&e.key, "", &e.modifiers)
                                    .map(|i| i.kind)
                            });
                            if let Some(kind) = matched {
                                run_toolbar_item(kind);
                            }
                            Changes::NONE
                        }
                    };
                    if ch.any() {
                        apply_changes(ch);
                    }
                })
                .child(
                    view()
                        .flex_1()
                        .w_full()
                        .flex_row()
                        .child(left_bg_sidebar)
                        .child(
                            view()
                                .flex_1()
                                .h_full()
                                .relative()
                                .child(canvas_area)
                                .child(
                                    view()
                                        .absolute()
                                        .top(move || px(TOOLBAR_TOP_MARGIN + shown_toolbar_offset().1))
                                        .left(move || px(shown_toolbar_offset().0))
                                        .right(move || px(-shown_toolbar_offset().0))
                                        .items_center()
                                        .pointer_events(nsh_core::PointerEvents::BoxNone)
                                        .child(
                                            view()
                                                .pointer_events(nsh_core::PointerEvents::BoxNone)
                                                .on_layout(move |b: &Bounds<Points>| {
                                                    toolbar_size.set((b.size.width.0, b.size.height.0));
                                                })
                                                .child(main_bar),
                                        ),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0()
                                        .pointer_events(nsh_core::PointerEvents::BoxNone)
                                        .child(bottom_bar),
                                ),
                        )
                        .child(right_effect_sidebar),
                )
                .child(toast_overlay(theme, toast))
                .child(crop_confirm_bar(
                    theme,
                    move || {
                        let _ = editor_ver.get();
                        session.with(|c| {
                            c.borrow()
                                .as_ref()
                                .and_then(|st| st.editor.pending_crop)
                        })
                    },
                    move || {
                        let ch = session.with(|c| {
                            c.borrow_mut()
                                .as_mut()
                                .map_or(Changes::NONE, |st| st.editor.confirm_crop())
                        });
                        apply_changes(ch);
                        show_toast(
                            Some(sharex_icons::image_editor::CROP),
                            tr(s::MainViewModel_ImageCropped).to_owned(),
                        );
                    },
                    move || {
                        let ch = session.with(|c| {
                            c.borrow_mut()
                                .as_mut()
                                .map_or(Changes::NONE, |st| st.editor.escape().1)
                        });
                        apply_changes(ch);
                    },
                ))
                .child(inline_text_editor(
                    theme,
                    move || text_edit_open.get(),
                    text_draft,
                    move |txt| {
                        let ch = session.with(|c| {
                            let mut b = c.borrow_mut();
                            let Some(st) = b.as_mut() else {
                                return Changes::NONE;
                            };
                            if let Some((_, ref mut cur)) = st.text_editing {
                                *cur = txt.to_owned();
                            }
                            let ch = st.editor.set_editing_text(txt);
                            if let Some(edit_id) = st.editor.editing_text()
                                && let Some(a) = st.editor.document.find(edit_id)
                                && matches!(a.kind, Kind::Text { .. })
                                && let Some(ts) = a.text_style()
                            {
                                let size = sharex_render::text_natural_size(txt, ts, a.stroke_width);
                                st.editor.size_editing_text(size);
                            }
                            ch
                        });
                        if ch.any() {
                            repaint_canvas();
                        }
                    },
                    commit_text_edit,
                    move || {
                        let cur = text_draft.get_untracked();
                        commit_text_edit(&cur);
                    },
                ))
                .child(canvas_size_panel(
                    theme,
                    canvas_resize_sig,
                    move || {
                        session.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map_or(Rgba8::TRANSPARENT, |st| st.editor.options.canvas_fill_color)
                        })
                    },
                    move |col| {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.editor.options.canvas_fill_color = col;
                            }
                        });
                        refresh();
                    },
                    move || run_toolbar_item(ItemKind::Builtin(ToolbarItem::CanvasSize)),
                    move || {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.canvas_resize = None;
                                st.drag_mode = None;
                                st.last_canvas_point = None;
                            }
                        });
                        canvas_resize_sig.set(None);
                        canvas_ver.update(|v| *v += 1);
                        editor_ver.update(|v| *v += 1);
                    },
                ))
                .child(bg_color_overlay)
                .child(effect_browser_overlay(
                    theme,
                    effect_browser_open,
                    options_ver,
                    move || {
                        session.with(|c| {
                            c.borrow()
                                .as_ref()
                                .map_or_else(EditorOptions::default, |st| st.editor.options.clone())
                        })
                    },
                    move |f| {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                f(&mut st.editor.options);
                            }
                        });
                        options_ver.update(|v| *v += 1);
                    },
                    start_effect,
                    move || {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.effect_browser_open = false;
                            }
                        });
                        effect_browser_open.set(false);
                    },
                ))
                .child(toolbar_customize_modal(
                    theme,
                    customize_open,
                    layout_sig,
                    ToolbarLayout::from_options(&[], &[]),
                    move |new_items| {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.editor.options.toolbar_items = new_items;
                                st.toolbar_layout = ToolbarLayout::from_options(
                                    &st.editor.options.toolbar_items,
                                    &[],
                                );
                            }
                        });
                        customize_open.set(false);
                        layout_ver.update(|v| *v += 1);
                        refresh();
                    },
                    move || customize_open.set(false),
                ))
                .child(overlays::insert_image_modal(
                    theme,
                    pending_insert,
                    move |p, placement| insert_image_with(p.image, p.path, placement),
                ))
                .child(new_image_dialog_modal(
                    theme,
                    new_image_state,
                    move |img| {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.load_image(img, None);
                            }
                        });
                        refresh();
                        show_toast(
                            Some(ia::FILE_ADD),
                            tr(s::MainViewModel_NewImageCreated).to_owned(),
                        );
                    },
                    move || {},
                ))
                .child(start_screen_modal(
                    theme,
                    start_screen_state,
                    move || {
                        let _ = options_ver.get();
                        session.with(|c| {
                            c.borrow().as_ref().map_or_else(Vec::new, |st| {
                                st.editor.options.recent_image_files.clone()
                            })
                        })
                    },
                    has_cap_reg,
                    has_cap_full,
                    move || {
                        new_image_state.update(|n| {
                            *n = NewImageState {
                                open: true,
                                ..Default::default()
                            }
                        });
                    },
                    open_image_file,
                    move || {
                        let clip = if is_headless() {
                            None
                        } else {
                            arboard::Clipboard::new()
                                .and_then(|mut c| c.get_image())
                                .ok()
                                .and_then(|i| {
                                    RgbaImage::from_raw(
                                        i.width as u32,
                                        i.height as u32,
                                        i.bytes.into_owned(),
                                    )
                                })
                        };
                        match clip {
                            Some(img) => {
                                session.with(|c| {
                                    if let Some(st) = c.borrow_mut().as_mut() {
                                        st.load_image(img, None);
                                    }
                                });
                                start_screen_state.update(|ss| ss.open = false);
                                refresh();
                            }
                            None => start_screen_state.update(|ss| {
                                ss.status = Some(
                                    tr(s::EditorView_ClipboardDoesNotContainImage).to_owned(),
                                );
                            }),
                        }
                    },
                    move |url| {
                        if !is_web_url(&url) {
                            start_screen_state.update(|ss| {
                                ss.status = Some(tr(s::StartScreenDialogView_InvalidURL).to_owned());
                            });
                            return;
                        }
                        let fetch = session.with(|c| {
                            c.borrow().as_ref().and_then(|st| st.config.fetch_url.clone())
                        });
                        let Some(fetch) = fetch else {
                            start_screen_state.update(|ss| {
                                ss.status = Some(
                                    tr(s::EditorView_FailedToDownloadImageFormat)
                                        .replace("{0}", "no downloader"),
                                );
                            });
                            return;
                        };
                        match fetch(&url) {
                            Ok(bytes) => match image::load_from_memory(&bytes) {
                                Ok(dyn_img) => {
                                    let rgba = dyn_img.to_rgba8();
                                    session.with(|c| {
                                        if let Some(st) = c.borrow_mut().as_mut() {
                                            st.load_image(rgba, None);
                                        }
                                    });
                                    start_screen_state.update(|ss| ss.open = false);
                                    refresh();
                                }
                                Err(_) => start_screen_state.update(|ss| {
                                    ss.status = Some(
                                        tr(s::EditorView_UrlDoesNotPointToValidImage).to_owned(),
                                    );
                                }),
                            },
                            Err(e) => start_screen_state.update(|ss| {
                                ss.status = Some(
                                    tr(s::EditorView_FailedToDownloadImageFormat)
                                        .replace("{0}", &e.to_string()),
                                );
                            }),
                        }
                    },
                    move || capture_new_image(true),
                    move || capture_new_image(false),
                    open_recent_file,
                    move |rem| {
                        session.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.editor.options.recent_image_files.retain(|x| x != &rem);
                            }
                        });
                        options_ver.update(|v| *v += 1);
                    },
                    request_close,
                ))
                .child(pickers::emoji_picker_modal(
                    theme,
                    emoji_open,
                    move |unicode, name| {
                        emoji_open.set(false);
                        let rep = emoji_replace_id.get_untracked();
                        let ch = session.with(|c| {
                            let mut b = c.borrow_mut();
                            let Some(st) = b.as_mut() else {
                                return Changes::NONE;
                            };
                            if let Some(id) = rep {
                                st.editor.replace_emoji(id, &unicode, &name)
                            } else {
                                let center = AnnotPoint::new(
                                    st.editor.document.width() as f32 * 0.5,
                                    st.editor.document.height() as f32 * 0.5,
                                );
                                st.editor.insert_emoji(&unicode, &name, center)
                            }
                        });
                        apply_changes(ch);
                    },
                    move || emoji_open.set(false),
                ))
                .child(confirm_exit_modal(
                    theme,
                    confirm_exit_open,
                    move |ans| match ans {
                        ExitAnswer::Yes => {
                            save_image(false);
                            close_now();
                        }
                        ExitAnswer::No => close_now(),
                    },
                    move || {},
                ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[component]
    fn EmptyEditorHost() -> impl IntoElement {
        let config = EditorConfig { show_start_screen: true, ..EditorConfig::default() };
        let mut editor = EditorSession::with_options(blank_image(), None, EditorOptions::default(), config);
        let initial = editor.render_src();
        editor_window(
            ShareXTheme::new(true),
            signal(true),
            stored(RefCell::new(Some(editor))),
            signal(Some(initial)),
            signal(EditorTool::Rectangle),
            |_| {},
            || {},
        )
    }

    #[test]
    fn dismissing_the_start_screen_shows_an_empty_canvas_until_an_image_is_dropped() {
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<EmptyEditorHost>());
        config.environment.os = nsh_core::platform::Os::Linux;
        config.viewport = size(px(1280.0), px(800.0));
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.settle();
        app.press_at("id:image-editor-start-screen-close", point(px(14.0), px(14.0))).unwrap();
        app.settle();
        let empty = "id:image-editor-empty-canvas";
        let placeholder = app.screen().layout(empty).unwrap().expect("empty canvas frame");
        assert!(!placeholder.clipped && placeholder.bounds.size.height.0 > 0.0);
        assert!(app.screen().layout("id:editor-canvas").unwrap().is_none());

        let path = std::env::temp_dir().join(format!("sharex-editor-{}.png", uuid::Uuid::new_v4()));
        RgbaImage::from_pixel(64, 48, Rgba([40, 80, 120, 255])).save(&path).unwrap();
        let dropped = app.drop_files("id:image-editor-workspace", vec![format!("file://{}", path.display())]);
        std::fs::remove_file(path).unwrap();
        dropped.unwrap();
        app.settle();
        assert!(app.screen().layout(empty).unwrap().is_none());
        assert!(app.screen().layout("id:editor-canvas").unwrap().is_some());
    }

    #[test]
    fn editor_session_draws_and_flattens_annotations() {
        let img = RgbaImage::from_pixel(200, 120, Rgba([20, 30, 40, 255]));
        let mut s = EditorSession::new(img);
        s.editor.set_tool(EditorTool::Rectangle);
        let _ = s
            .editor
            .press(AnnotPoint::new(20.0, 20.0), Modifiers::default());
        let _ = s
            .editor
            .drag(AnnotPoint::new(120.0, 90.0), Modifiers::default());
        let _ = s
            .editor
            .release(AnnotPoint::new(120.0, 90.0), Modifiers::default());
        assert!(!s.editor.document.annotations.is_empty());
        let (_, w, h) = s.render_src();
        assert_eq!((w, h), (200, 120));
    }

    #[test]
    fn editor_session_applies_background_framing_when_open() {
        let img = RgbaImage::from_pixel(100, 80, Rgba([200, 100, 50, 255]));
        let mut s = EditorSession::new(img);
        s.background_open = true;
        s.editor.options.background_margin = 20.0;
        s.editor.options.background_padding = 10.0;
        s.editor.options.background_type = "Color".to_owned();
        let framed = s.flatten();
        assert!(framed.width() > 100);
        assert!(framed.height() > 80);
    }

    #[test]
    fn editor_session_applies_image_effect_and_tracks_dirty() {
        let img = RgbaImage::from_pixel(64, 64, Rgba([40, 80, 120, 255]));
        let mut s = EditorSession::new(img);
        assert!(!s.dirty());
        let def = sharex_imaging::effects::find("grayscale").expect("grayscale effect exists");
        let (ch, _) = apply_effect_to_editor(&mut s.editor, def, &def.defaults(), None);
        assert!(ch.image);
        assert!(s.dirty());
        assert!(s.editor.can_undo());
    }
}
