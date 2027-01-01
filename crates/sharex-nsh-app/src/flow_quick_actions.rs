//! Quick task menu & editor, Actions toolbar & editor, Pin to screen & options,
//! Print options dialog, Migration report, and Icon pack prompt (#2009).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    desktop::{WindowAttributes, WindowKind, WindowLevel, WindowPosition},
    element::{
        ImageSrc,
        desktop::{MenuItem, popup_menu, popup_menu_at, window as app_window},
        image as nsh_image, scroll,
    },
    
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    AfterCaptureTasks, AfterUploadTasks, ContentAlignment, HotkeyCategory, HotkeyType,
    drawing::{DColor, DSize},
    settings::{QuickTaskInfo, TaskSettings, task::PinToScreenOptions},
    text::{
        after_capture_task_description, after_upload_task_description,
        hotkey_type_description,
    },
};
use sharex_icons::{IconPack, app as i};
use sharex_l10n::{helpers as h, main as m, tools as t_l10n, tr};
use sharex_nsh_ui::{ActionVariant, card, check_item, icon, section_heading};
use sharex_theme::Rgba8;
use sharex_uploaders::MigrationReport;

use crate::{
    flow_capture_upload::{flow_action_button, flow_header},
    main_start_screen::{icon_pack, set_icon_pack},
    store::AppStore,
    store_settings::{LocalSlot, headless, load_app_config, update_app_config},
};

fn category_name(c: HotkeyCategory) -> &'static str {
    match c {
        HotkeyCategory::Upload => tr(h::HotkeyType_Category_Upload),
        HotkeyCategory::ScreenCapture => tr(h::HotkeyType_Category_ScreenCapture),
        HotkeyCategory::ScreenRecord => tr(h::HotkeyType_Category_ScreenRecord),
        HotkeyCategory::Tools => tr(h::HotkeyType_Category_Tools),
        HotkeyCategory::Other => tr(h::HotkeyType_Category_Other),
        HotkeyCategory::None => "",
    }
}

pub fn hotkey_icon(job: HotkeyType) -> &'static str {
    use HotkeyType::*;
    match job {
        None => i::CIRCLE_DASHED,
        FileUpload => i::FILE_UPLOAD,
        FolderUpload => i::FOLDER_UPLOAD,
        ClipboardUpload => i::UPLOAD_CLIPBOARD,
        ClipboardUploadWithContentViewer => i::CLIPBOARD_VIEWER,
        UploadText => i::FILE_TEXT,
        UploadURL => i::LINK,
        DragDropUpload => i::DRAG_DROP_UPLOAD,
        ShortenURL => i::SHORT_LINK,
        StopUploads => i::CIRCLE_STOP,
        PrintScreen => i::FULLSCREEN,
        ActiveWindow => i::WINDOW,
        CustomWindow => i::WINDOW,
        ActiveMonitor => i::MONITOR,
        RectangleRegion => i::REGION,
        RectangleTransparent => i::REGION_TRANSPARENT,
        CustomRegion => i::CROP,
        LastRegion => i::LAST_REGION,
        ScrollingCapture => i::SCROLLING_CAPTURE,
        AutoCapture => i::AUTO_CAPTURE,
        StartAutoCapture => i::CIRCLE_PLAY,
        StopAutoCapture => i::TIMER_OFF,
        ScreenRecorder => i::SCREEN_RECORDING,
        ScreenRecorderActiveWindow => i::WINDOW,
        ScreenRecorderCustomRegion => i::CROP,
        StartScreenRecorder => i::CIRCLE_PLAY,
        ScreenRecorderGIF => i::FILM,
        ScreenRecorderGIFActiveWindow => i::FILM,
        ScreenRecorderGIFCustomRegion => i::CROP,
        StartScreenRecorderGIF => i::CIRCLE_PLAY,
        StopScreenRecording => i::CIRCLE_STOP,
        PauseScreenRecording => i::CIRCLE_PAUSE,
        AbortScreenRecording => i::CIRCLE_X,
        ColorPicker => i::PALETTE,
        ScreenColorPicker => i::SCREEN_COLOR_PICKER,
        Ruler => i::MEASURE,
        ClassicRuler => i::RULER,
        MouseHighlighter => i::MOUSE_HIGHLIGHTER,
        PinToScreen => i::PIN,
        PinToScreenFromScreen => i::PICTURE_IN_PICTURE,
        PinToScreenFromClipboard => i::CLIPBOARD,
        PinToScreenFromFile => i::FILE_IMAGE,
        PinToScreenCloseAll => i::UNPIN,
        ImageEditor => i::IMAGE_EDITOR,
        PhotoEditor => i::LAYERS,
        PixelEditor => i::PIXEL_EDITOR,
        ImageBeautifier => i::IMAGE_BEAUTIFIER,
        ImageEffects => i::MAGIC_WAND,
        ImageViewer => i::EYE,
        BackgroundRemover => i::BACKGROUND_REMOVER,
        ImageComparer => i::IMAGE_COMPARER,
        IconConverter => i::ICON_CONVERTER,
        ImageCombiner => i::COMBINE,
        ImageSplitter => i::SPLIT,
        ImageResizer => i::RESIZE,
        ImageConverter => i::IMAGE_CONVERTER,
        ImageWatermark => i::STAMP,
        ImageThumbnailer => i::IMAGE_THUMBNAILER,
        VideoConverter => i::VIDEO_CONVERTER,
        VideoEditor => i::FILM,
        AudioEditor => i::AUDIO,
        VideoTrimmer => i::SCISSORS,
        AnimatedGifTrimmer => i::SCISSORS_FRAME,
        VideoThumbnailer => i::CLAPPERBOARD,
        AnalyzeImage => i::ROBOT,
        OCR => i::TEXT_RECOGNITION,
        QRCode => i::QR_CODE,
        QRCodeDecodeFromScreen => i::SCAN_EYE,
        QRCodeScanRegion => i::QR_SCAN,
        HashCheck => i::HASH,
        Metadata => i::TAG,
        StripMetadata => i::FILE_DELETE,
        IndexFolder => i::FOLDER_TREE,
        ClipboardViewer => i::CLIPBOARD_VIEWER,
        BorderlessWindow => i::BORDERLESS_WINDOW,
        ActiveWindowBorderless => i::BORDERLESS_WINDOW,
        ActiveWindowTopMost => i::PIN,
        InspectWindow => i::INSPECT_WINDOW,
        NetworkMonitor => i::ACTIVITY,
        MonitorTest => i::MONITOR_TEST,
        DisableHotkeys => i::KEYBOARD_OFF,
        OpenMainWindow => i::WINDOW,
        OpenScreenshotsFolder => i::SCREENSHOTS_FOLDER,
        OpenHistory => i::HISTORY,
        OpenImageHistory => i::IMAGE_HISTORY,
        ToggleActionsToolbar => i::TOOLBAR,
        ToggleTrayMenu => i::MENU,
        ExitShareX => i::EXIT,
    }
}

/// Shared reactive state container for Slice 3 quick menus, toolbars, pinning, print & modals.
#[derive(Clone, Copy)]
pub struct QuickHub {
    pub quick_menu_open: Signal<bool>,
    pub quick_menu_rev: Signal<u64>,
    pub quick_menu_slot: LocalSlot<Option<PendingQuickCapture>>,

    pub quick_editor_open: Signal<bool>,
    pub quick_editor_rev: Signal<u64>,
    pub quick_editor_slot: LocalSlot<QuickEditorState>,
    pub quick_editor_name_input: Signal<String>,

    pub toolbar_open: Signal<bool>,
    pub toolbar_rev: Signal<u64>,
    pub toolbar_hover: Signal<bool>,

    pub toolbar_editor_open: Signal<bool>,
    pub toolbar_editor_rev: Signal<u64>,
    pub toolbar_editor_selected: Signal<Option<usize>>,

    pub pin_startup_open: Signal<bool>,
    pub pin_startup_status: Signal<String>,

    pub pin_next_id: Signal<u64>,
    pub pin_ids: Signal<Vec<u64>>,
    pub pin_rev: Signal<u64>,
    pub pin_sessions: LocalSlot<Vec<PinSession>>,
    pub pin_defaults: LocalSlot<PinToScreenOptions>,

    pub pin_options_open: Signal<bool>,
    pub pin_options_rev: Signal<u64>,
    pub pin_options_target: Signal<Option<u64>>,
    pub pin_options_slot: LocalSlot<PinOptionsDraft>,

    pub print_open: Signal<bool>,
    pub print_rev: Signal<u64>,
    pub print_slot: LocalSlot<Option<PrintSession>>,

    pub migration_open: Signal<bool>,
    pub migration_rev: Signal<u64>,
    pub migration_slot: LocalSlot<Option<MigrationReport>>,

    pub icon_pack_open: Signal<bool>,
    pub icon_pack_rev: Signal<u64>,

    pub debug_log_open: Signal<bool>,
    pub debug_log_rev: Signal<u64>,
    pub debug_log_confirm_upload: Signal<bool>,
    pub debug_log_text: Signal<String>,

    pub share_logs_open: Signal<bool>,
    pub share_logs_rev: Signal<u64>,
}

impl QuickHub {
    pub fn new() -> Self {
        let cfg = load_app_config();
        let toolbar_startup = !headless() && cfg.actions_toolbar_run_at_startup;
        let pin_defaults = cfg.default_task_settings.tools().pin_to_screen_options;
        Self {
            quick_menu_open: signal(false),
            quick_menu_rev: signal(0),
            quick_menu_slot: LocalSlot::new(None),

            quick_editor_open: signal(false),
            quick_editor_rev: signal(0),
            quick_editor_slot: LocalSlot::new(QuickEditorState::default()),
            quick_editor_name_input: signal(String::new()),

            toolbar_open: signal(toolbar_startup),
            toolbar_rev: signal(0),
            toolbar_hover: signal(false),

            toolbar_editor_open: signal(false),
            toolbar_editor_rev: signal(0),
            toolbar_editor_selected: signal(None),

            pin_startup_open: signal(false),
            pin_startup_status: signal(String::new()),

            pin_next_id: signal(1),
            pin_ids: signal(Vec::new()),
            pin_rev: signal(0),
            pin_sessions: LocalSlot::new(Vec::new()),
            pin_defaults: LocalSlot::new(pin_defaults.clone()),

            pin_options_open: signal(false),
            pin_options_rev: signal(0),
            pin_options_target: signal(None),
            pin_options_slot: LocalSlot::new(PinOptionsDraft::from_options(&pin_defaults)),

            print_open: signal(false),
            print_rev: signal(0),
            print_slot: LocalSlot::new(None),

            migration_open: signal(false),
            migration_rev: signal(0),
            migration_slot: LocalSlot::new(None),

            icon_pack_open: signal(false),
            icon_pack_rev: signal(0),

            debug_log_open: signal(false),
            debug_log_rev: signal(0),
            debug_log_confirm_upload: signal(false),
            debug_log_text: signal(String::new()),

            share_logs_open: signal(false),
            share_logs_rev: signal(0),
        }
    }

    /// Close a single pinned screenshot window by its session ID.
    pub fn close_pin(&self, id: u64) {
        self.pin_sessions.update(|list| list.retain(|s| s.id != id));
        self.pin_ids.update(|ids| ids.retain(|&x| x != id));
        self.pin_rev.update(|n| *n += 1);
    }

    /// Close all open pinned screenshot windows (`PinToScreenCloseAll`).
    pub fn close_all_pins(&self) {
        self.pin_sessions.update(Vec::clear);
        self.pin_ids.set(Vec::new());
        self.pin_rev.update(|n| *n += 1);
    }

    /// Number of currently open pinned screenshot windows.
    pub fn open_pin_count(&self) -> usize {
        self.pin_ids.with(|ids| ids.len())
    }

    /// Open Pin Options targeting a specific live pinned window, loading its own options.
    pub fn open_pin_options(&self, pin_id: u64) {
        let opts = self
            .pin_sessions
            .with(|list| list.iter().find(|s| s.id == pin_id).map(|s| s.options.clone()))
            .unwrap_or_else(|| self.pin_defaults.get_untracked());
        self.pin_options_target.set(Some(pin_id));
        self.pin_options_slot
            .set(PinOptionsDraft::from_options(&opts));
        self.pin_options_rev.update(|n| *n += 1);
        self.pin_options_open.set(true);
    }

    /// Save Pin Options into default config and update only the originating live pin (if still open).
    /// If the originating pin was closed before Save, close the dialog without changing defaults or other pins.
    pub fn save_pin_options(&self) {
        let target_id = self.pin_options_target.get_untracked();
        let d = self.pin_options_slot.get_untracked();
        let base = match target_id {
            Some(tid) => {
                let Some(opts) = self
                    .pin_sessions
                    .with(|list| list.iter().find(|s| s.id == tid).map(|s| s.options.clone()))
                else {
                    self.close_pin_options();
                    return;
                };
                opts
            }
            None => self.pin_defaults.get_untracked(),
        };
        let next = d.to_options(&base);
        self.pin_defaults.set(next.clone());
        let next_for_cfg = next.clone();
        update_app_config(move |c| {
            c.default_task_settings
                .set_pin_to_screen_options(&next_for_cfg);
        });
        if let Some(tid) = target_id {
            let mut updated = false;
            self.pin_sessions.update(|list| {
                if let Some(s) = list.iter_mut().find(|s| s.id == tid) {
                    s.options = next;
                    updated = true;
                }
            });
            if updated {
                self.pin_rev.update(|n| *n += 1);
            }
        }
        self.close_pin_options();
    }

    /// Close Pin Options without applying changes.
    pub fn close_pin_options(&self) {
        self.pin_options_target.set(None);
        self.pin_options_open.set(false);
    }
}

pub fn toolbar_remove_at<T>(list: &mut Vec<T>, index: usize) -> Option<usize> {
    if index >= list.len() {
        return None;
    }
    list.remove(index);
    (!list.is_empty()).then(|| index.min(list.len() - 1))
}

pub fn toolbar_move_item<T>(list: &mut [T], index: usize, offset: isize) -> Option<usize> {
    let target = index.checked_add_signed(offset)?;
    if index >= list.len() || target >= list.len() {
        return None;
    }
    list.swap(index, target);
    Some(target)
}

// =============================================================================
// 1. Quick task menu + editor
// =============================================================================

#[derive(Clone)]
pub struct PendingQuickCapture {
    pub img: Arc<RgbaImage>,
    pub prefix: String,
    pub task: TaskSettings,
    pub allow_annotate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickMenuRow {
    Continue,
    Preset(usize),
    Separator,
    Edit,
    Cancel,
}

pub fn quick_is_upload_preset(preset: &QuickTaskInfo) -> bool {
    preset
        .after_capture_tasks
        .contains(AfterCaptureTasks::UploadImageToHost)
        || preset
            .after_capture_tasks
            .contains(AfterCaptureTasks::ShowBeforeUploadWindow)
}

pub fn quick_menu_rows(presets: &[QuickTaskInfo], hide_uploads: bool) -> Vec<QuickMenuRow> {
    let mut rows = vec![QuickMenuRow::Continue, QuickMenuRow::Separator];
    if !hide_uploads {
        if !presets.is_empty() {
            rows.extend(presets.iter().enumerate().map(|(index, p)| {
                if p.is_valid() {
                    QuickMenuRow::Preset(index)
                } else {
                    QuickMenuRow::Separator
                }
            }));
            rows.push(QuickMenuRow::Separator);
        }
    } else {
        let mut preset_rows = Vec::new();
        for (index, preset) in presets.iter().enumerate() {
            if preset.is_valid() {
                if !quick_is_upload_preset(preset) {
                    preset_rows.push(QuickMenuRow::Preset(index));
                }
            } else if preset_rows
                .last()
                .is_some_and(|r| matches!(r, QuickMenuRow::Preset(_)))
            {
                preset_rows.push(QuickMenuRow::Separator);
            }
        }
        if preset_rows.last() == Some(&QuickMenuRow::Separator) {
            preset_rows.pop();
        }
        if !preset_rows.is_empty() {
            rows.extend(preset_rows);
            rows.push(QuickMenuRow::Separator);
        }
    }
    rows.extend([
        QuickMenuRow::Edit,
        QuickMenuRow::Separator,
        QuickMenuRow::Cancel,
    ]);
    rows
}

pub fn open_quick_task_menu(
    store: AppStore,
    img: RgbaImage,
    prefix: &str,
    task: TaskSettings,
    allow_annotate: bool,
) {
    store.quick.quick_menu_slot.set(Some(PendingQuickCapture {
        img: Arc::new(img),
        prefix: prefix.to_owned(),
        task,
        allow_annotate,
    }));
    store.quick.quick_menu_rev.update(|n| *n += 1);
    store.quick.quick_menu_open.set(true);
    store.status_line.set("Quick task menu open.".to_owned());
}

fn finish_quick_task_choice(store: AppStore, chosen: Option<TaskSettings>) {
    let Some(pending) = store.quick.quick_menu_slot.get_untracked() else {
        return;
    };
    store.quick.quick_menu_open.set(false);
    store.quick.quick_menu_slot.set(None);
    let Some(mut next_task) = chosen else {
        store.status_line.set("Quick task cancelled.".to_owned());
        return;
    };
    next_task
        .after_capture_job
        .set(AfterCaptureTasks::ShowQuickTaskMenu, false);
    if next_task
        .after_capture_job
        .contains(AfterCaptureTasks::ShowAfterCaptureWindow)
    {
        crate::flow_capture_upload::open_after_capture_window(
            store,
            (*pending.img).clone(),
            &pending.prefix,
            next_task,
        );
    } else {
        store.finish_captured_image_with_task(
            (*pending.img).clone(),
            &pending.prefix,
            next_task,
            pending.allow_annotate,
            None,
        );
    }
}

pub fn quick_task_menu_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("quick-task-menu")
        .kind(WindowKind::Popup)
        .title(move || { let _ = store.theme.language.get(); tr(m::AfterCaptureWindow_Title) })
        .default_size(size(px(320.0), px(380.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.quick_menu_open.get())
        .on_close_press(move |_| finish_quick_task_choice(store, None))
        .content(move || {
            let _ = q.quick_menu_rev.get();
            let Some(pending) = q.quick_menu_slot.get_untracked() else {
                return view().flex_1();
            };
            let presets = load_app_config().quick_task_presets;
            let hide_uploads = store.disable_upload.get();
            let rows = quick_menu_rows(&presets, hide_uploads);

            let mut col = view().gap(px(4.0));
            for row in rows {
                match row {
                    QuickMenuRow::Continue => {
                        let task_c = pending.task.clone();
                        col = col.child(
                            button()
                                .on_press(move || finish_quick_task_choice(store, Some(task_c.clone())))
                                .w_full()
                                .h(px(32.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(move || t.accent())
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .text_color(move || t.accent_fg())
                                        .child(icon(i::PLAY, 14.0)),
                                )
                                .child(
                                    text(tr(m::QuickTaskMenu_ShowMenu_Continue))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.accent_fg()),
                                ),
                        );
                    }
                    QuickMenuRow::Preset(idx) => {
                        let Some(preset) = presets.get(idx).cloned() else {
                            continue;
                        };
                        let mut next_task = pending.task.clone();
                        next_task.after_capture_job = preset.after_capture_tasks;
                        next_task.after_upload_job = preset.after_upload_tasks;
                        let label = preset.label();
                        col = col.child(
                            button()
                                .on_press(move || {
                                    finish_quick_task_choice(store, Some(next_task.clone()))
                                })
                                .w_full()
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(label)
                                        .text_size(px(13.0))
                                        .text_color(move || t.text()),
                                ),
                        );
                    }
                    QuickMenuRow::Separator => {
                        col = col.child(view().w_full().h(px(1.0)).my_1().bg(move || t.separator()));
                    }
                    QuickMenuRow::Edit => {
                        col = col.child(
                            button()
                                .on_press(move || {
                                    finish_quick_task_choice(store, None);
                                    open_quick_task_menu_editor(store);
                                })
                                .w_full()
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(Hsla::transparent_black())
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .text_color(move || t.text_secondary())
                                        .child(icon(i::EDIT, 14.0)),
                                )
                                .child(
                                    text(tr(m::QuickTaskMenu_ShowMenu_Edit_this_menu___))
                                        .text_size(px(13.0))
                                        .text_color(move || t.text()),
                                ),
                        );
                    }
                    QuickMenuRow::Cancel => {
                        col = col.child(
                            button()
                                .on_press(move || finish_quick_task_choice(store, None))
                                .w_full()
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(4.0))
                                .bg(Hsla::transparent_black())
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .text_color(move || t.text_secondary())
                                        .child(icon(i::CLOSE, 14.0)),
                                )
                                .child(
                                    text(tr(m::QuickTaskMenu_ShowMenu_Cancel))
                                        .text_size(px(13.0))
                                        .text_color(move || t.text()),
                                ),
                        );
                    }
                }
            }

            view()
                .flex_1()
                .p(px(10.0))
                .bg(move || t.bg_popup())
                .border_1()
                .border_color(move || t.border())
                .child(scroll().flex_1().child(col))
        })
}

#[derive(Clone, Default)]
pub struct QuickItemDraft {
    pub editing_index: Option<usize>,
    pub capture: AfterCaptureTasks,
    pub upload: AfterUploadTasks,
}

#[derive(Clone, Default)]
pub struct QuickEditorState {
    pub items: Vec<QuickTaskInfo>,
    pub selected: Option<usize>,
    pub item_draft: Option<QuickItemDraft>,
    pub confirm_reset: bool,
}

pub fn quick_task_title(task: &QuickTaskInfo) -> String {
    if task.is_valid() {
        task.label()
    } else {
        tr(m::QuickTaskMenuEditorWindow_Separator).to_owned()
    }
}

pub fn quick_task_summary(task: &QuickTaskInfo) -> String {
    if !task.is_valid() {
        return String::new();
    }
    let capture = AfterCaptureTasks::ALL
        .iter()
        .filter(|(f, _)| task.after_capture_tasks.contains(*f))
        .map(|(f, _)| after_capture_task_description(*f))
        .collect::<Vec<_>>()
        .join(", ");
    let upload = AfterUploadTasks::ALL
        .iter()
        .filter(|(f, _)| task.after_upload_tasks.contains(*f))
        .map(|(f, _)| after_upload_task_description(*f))
        .collect::<Vec<_>>()
        .join(", ");
    if upload.is_empty() {
        capture
    } else {
        tr(m::QuickTaskMenuEditorWindow_AfterUploadSummary)
            .replace("{0}", &capture)
            .replace("{1}", &upload)
    }
}

pub fn quick_task_name_placeholder(capture: AfterCaptureTasks, upload: AfterUploadTasks) -> String {
    let generated = QuickTaskInfo {
        name: None,
        after_capture_tasks: capture,
        after_upload_tasks: upload,
    }
    .label();
    if generated.is_empty() {
        tr(m::QuickTaskMenuEditorWindow_Separator).to_owned()
    } else {
        generated
    }
}

pub fn open_quick_task_menu_editor(store: AppStore) {
    let items = load_app_config().quick_task_presets;
    let selected = (!items.is_empty()).then_some(0);
    store.quick.quick_editor_slot.set(QuickEditorState {
        items,
        selected,
        item_draft: None,
        confirm_reset: false,
    });
    store.quick.quick_editor_rev.update(|n| *n += 1);
    store.quick.quick_editor_open.set(true);
    store
        .status_line
        .set("Quick task menu editor open.".to_owned());
}

fn persist_quick_presets(items: &[QuickTaskInfo]) {
    let copy = items.to_vec();
    update_app_config(|c| c.quick_task_presets = copy);
}

pub fn quick_task_menu_editor_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(540.0), px(460.0))));
    app_window()
        .id("quick-task-menu-editor")
        .title(move || { let _ = store.theme.language.get(); tr(m::QuickTaskMenuEditorWindow_Title) })
        .default_size(size(px(760.0), px(620.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.quick_editor_open.get())
        .on_close_press(move |_| q.quick_editor_open.set(false))
        .content(move || {
            let _ = q.quick_editor_rev.get();
            let state = q.quick_editor_slot.get_untracked();
            let count = state.items.len();
            let sel = state.selected.filter(|idx| *idx < count);
            let can_edit = sel.is_some();
            let can_up = sel.is_some_and(|idx| idx > 0);
            let can_down = sel.is_some_and(|idx| idx + 1 < count);

            let top_bar = view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_Add),
                    ActionVariant::Primary,
                    true,
                    move || {
                        q.quick_editor_name_input.set(String::new());
                        q.quick_editor_slot.update(|s| {
                            s.item_draft = Some(QuickItemDraft {
                                editing_index: None,
                                capture: AfterCaptureTasks::CopyImageToClipboard,
                                upload: AfterUploadTasks::None,
                            });
                        });
                        q.quick_editor_rev.update(|n| *n += 1);
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_Edit),
                    ActionVariant::Secondary,
                    can_edit,
                    move || {
                        if let Some(idx) = sel {
                            let existing = q
                                .quick_editor_slot
                                .with_untracked(|s| s.items.get(idx).cloned());
                            if let Some(item) = existing {
                                q.quick_editor_name_input
                                    .set(item.name.clone().unwrap_or_default());
                                q.quick_editor_slot.update(|s| {
                                    s.item_draft = Some(QuickItemDraft {
                                        editing_index: Some(idx),
                                        capture: item.after_capture_tasks,
                                        upload: item.after_upload_tasks,
                                    });
                                });
                                q.quick_editor_rev.update(|n| *n += 1);
                            }
                        }
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_Remove),
                    ActionVariant::Secondary,
                    can_edit,
                    move || {
                        if let Some(idx) = sel {
                            q.quick_editor_slot.update(|s| {
                                s.selected = toolbar_remove_at(&mut s.items, idx);
                                persist_quick_presets(&s.items);
                            });
                            q.quick_editor_rev.update(|n| *n += 1);
                        }
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_MoveUp),
                    ActionVariant::Secondary,
                    can_up,
                    move || {
                        if let Some(idx) = sel {
                            q.quick_editor_slot.update(|s| {
                                if let Some(next) = toolbar_move_item(&mut s.items, idx, -1) {
                                    s.selected = Some(next);
                                    persist_quick_presets(&s.items);
                                }
                            });
                            q.quick_editor_rev.update(|n| *n += 1);
                        }
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_MoveDown),
                    ActionVariant::Secondary,
                    can_down,
                    move || {
                        if let Some(idx) = sel {
                            q.quick_editor_slot.update(|s| {
                                if let Some(next) = toolbar_move_item(&mut s.items, idx, 1) {
                                    s.selected = Some(next);
                                    persist_quick_presets(&s.items);
                                }
                            });
                            q.quick_editor_rev.update(|n| *n += 1);
                        }
                    },
                ))
                .child(view().flex_1())
                .child(flow_action_button(
                    t,
                    tr(m::QuickTaskMenuEditorWindow_Reset),
                    ActionVariant::Secondary,
                    true,
                    move || {
                        q.quick_editor_slot.update(|s| s.confirm_reset = true);
                        q.quick_editor_rev.update(|n| *n += 1);
                    },
                ));

            let mut list_rows = view().gap(px(4.0));
            for (idx, item) in state.items.iter().enumerate() {
                let is_sel = sel == Some(idx);
                let title_str = quick_task_title(item);
                let summary_str = quick_task_summary(item);
                let has_sum = !summary_str.is_empty();
                list_rows = list_rows.child(
                    button()
                        .on_press(move || {
                            q.quick_editor_slot.update(|s| s.selected = Some(idx));
                            q.quick_editor_rev.update(|n| *n += 1);
                        })
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(5.0))
                        .bg(move || if is_sel { t.accent() } else { t.control_bg() })
                        .border_1()
                        .border_color(move || {
                            if is_sel {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .gap(px(2.0))
                        .child(
                            text(title_str)
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || if is_sel { t.accent_fg() } else { t.text() }),
                        )
                        .child(when(
                            move || has_sum,
                            move || {
                                text(summary_str.clone()).text_size(px(11.0)).text_color(move || {
                                    if is_sel {
                                        t.accent_fg()
                                    } else {
                                        t.text_secondary()
                                    }
                                })
                            },
                        )),
                );
            }

            if let Some(draft) = state.item_draft.clone() {
                let is_editing = draft.editing_index.is_some();
                let heading = if is_editing {
                    tr(m::QuickTaskMenuEditorWindow_EditQuickTask)
                } else {
                    tr(m::QuickTaskMenuEditorWindow_AddQuickTask)
                };
                let placeholder = quick_task_name_placeholder(draft.capture, draft.upload);
                let mut cap_col = view().gap(px(2.0));
                for (flag, _) in AfterCaptureTasks::ALL {
                    if *flag == AfterCaptureTasks::ShowQuickTaskMenu {
                        continue;
                    }
                    let flag_v = *flag;
                    let checked = draft.capture.contains(flag_v);
                    cap_col = cap_col.child(check_item(
                        t,
                        after_capture_task_description(flag_v),
                        move || checked,
                        move || {
                            q.quick_editor_slot.update(|s| {
                                if let Some(ref mut d) = s.item_draft {
                                    d.capture.set(flag_v, !d.capture.contains(flag_v));
                                }
                            });
                            q.quick_editor_rev.update(|n| *n += 1);
                        },
                    ));
                }
                let mut up_col = view().gap(px(2.0));
                for (flag, _) in AfterUploadTasks::ALL {
                    let flag_v = *flag;
                    let checked = draft.upload.contains(flag_v);
                    up_col = up_col.child(check_item(
                        t,
                        after_upload_task_description(flag_v),
                        move || checked,
                        move || {
                            q.quick_editor_slot.update(|s| {
                                if let Some(ref mut d) = s.item_draft {
                                    d.upload.set(flag_v, !d.upload.contains(flag_v));
                                }
                            });
                            q.quick_editor_rev.update(|n| *n += 1);
                        },
                    ));
                }

                return view()
                    .flex_1()
                    .bg(move || t.bg_main())
                    .text_color(move || t.text())
                    .child(flow_header(
                        t,
                        i::WORKFLOWS,
                        heading,
                        Some(SharedString::from(tr(
                            m::QuickTaskMenuEditorWindow_ChooseActions,
                        ))),
                        None,
                    ))
                    .child(
                        view()
                            .flex_1()
                            .min_h(px(0.0))
                            .p(px(16.0))
                            .gap(px(10.0))
                            .child(
                                card(t)
                                    .gap(px(6.0))
                                    .child(section_heading(
                                        t,
                                        tr(m::QuickTaskMenuEditorWindow_MenuText),
                                    ))
                                    .child(
                                        input()
                                            .placeholder(placeholder)
                                            .value(move || q.quick_editor_name_input.get())
                                            .on_change(move |v: &str| {
                                                q.quick_editor_name_input.set(v.to_owned());
                                            })
                                            .h(px(32.0))
                                            .px(px(10.0))
                                            .rounded(px(4.0))
                                            .bg(move || t.control_bg())
                                            .border_1()
                                            .border_color(move || t.control_border())
                                            .text_color(move || t.text()),
                                    )
                                    .child(
                                        text(tr(m::QuickTaskMenuEditorWindow_MenuTextHint))
                                            .text_size(px(11.0))
                                            .text_color(move || t.text_secondary()),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .flex_row()
                                    .gap(px(12.0))
                                    .child(
                                        card(t)
                                            .flex_1()
                                            .h_full()
                                            .gap(px(6.0))
                                            .child(section_heading(
                                                t,
                                                tr(m::QuickTaskMenuEditorWindow_AfterCaptureTasks),
                                            ))
                                            .child(scroll().flex_1().child(cap_col)),
                                    )
                                    .child(
                                        card(t)
                                            .flex_1()
                                            .h_full()
                                            .gap(px(6.0))
                                            .child(section_heading(
                                                t,
                                                tr(m::QuickTaskMenuEditorWindow_AfterUploadTasks),
                                            ))
                                            .child(scroll().flex_1().child(up_col)),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(flow_action_button(
                                        t,
                                        tr(m::QuickTaskMenuEditorWindow_Cancel),
                                        ActionVariant::Secondary,
                                        true,
                                        move || {
                                            q.quick_editor_slot.update(|s| s.item_draft = None);
                                            q.quick_editor_rev.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(flow_action_button(
                                        t,
                                        tr(m::QuickTaskMenuEditorWindow_Save),
                                        ActionVariant::Primary,
                                        true,
                                        move || {
                                            let name = q.quick_editor_name_input.get_untracked();
                                            q.quick_editor_slot.update(|s| {
                                                if let Some(d) = s.item_draft.take() {
                                                    let new_item = QuickTaskInfo {
                                                        name: if name.trim().is_empty() {
                                                            None
                                                        } else {
                                                            Some(name)
                                                        },
                                                        after_capture_tasks: d.capture,
                                                        after_upload_tasks: d.upload,
                                                    };
                                                    match d.editing_index {
                                                        Some(idx) if idx < s.items.len() => {
                                                            s.items[idx] = new_item;
                                                            s.selected = Some(idx);
                                                        }
                                                        _ => {
                                                            s.items.push(new_item);
                                                            s.selected = Some(s.items.len() - 1);
                                                        }
                                                    }
                                                    persist_quick_presets(&s.items);
                                                }
                                            });
                                            q.quick_editor_rev.update(|n| *n += 1);
                                        },
                                    )),
                            ),
                    )
                    .into_element();
            }

            if state.confirm_reset {
                return view()
                    .flex_1()
                    .p(px(18.0))
                    .gap(px(14.0))
                    .bg(move || t.bg_main())
                    .text_color(move || t.text())
                    .child(
                        card(t)
                            .gap(px(8.0))
                            .child(section_heading(
                                t,
                                tr(m::QuickTaskMenuEditorWindow_ResetPrompt),
                            ))
                            .child(
                                text(tr(m::QuickTaskMenuEditorWindow_ResetConfirmation))
                                    .text_size(px(13.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .child(flow_action_button(
                                t,
                                tr(m::QuickTaskMenuEditorWindow_Cancel),
                                ActionVariant::Secondary,
                                true,
                                move || {
                                    q.quick_editor_slot.update(|s| s.confirm_reset = false);
                                    q.quick_editor_rev.update(|n| *n += 1);
                                },
                            ))
                            .child(flow_action_button(
                                t,
                                tr(m::QuickTaskMenuEditorWindow_ResetAction),
                                ActionVariant::Primary,
                                true,
                                move || {
                                    q.quick_editor_slot.update(|s| {
                                        s.items = QuickTaskInfo::default_presets();
                                        s.selected = (!s.items.is_empty()).then_some(0);
                                        s.confirm_reset = false;
                                        persist_quick_presets(&s.items);
                                    });
                                    q.quick_editor_rev.update(|n| *n += 1);
                                },
                            )),
                    )
                    .into_element();
            }

            view()
                .flex_1()
                .p(px(16.0))
                .gap(px(10.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(top_bar)
                .child(card(t).flex_1().child(scroll().flex_1().child(list_rows)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(tr(m::QuickTaskMenuEditorWindow_SeparatorHint))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(flow_action_button(
                            t,
                            tr(m::QuickTaskMenuEditorWindow_Close),
                            ActionVariant::Primary,
                            true,
                            move || q.quick_editor_open.set(false),
                        )),
                )
                .into_element()
        })
}

// =============================================================================
// 2. Actions toolbar + editor
// =============================================================================

pub fn toggle_actions_toolbar(store: AppStore) {
    let next = !store.quick.toolbar_open.get_untracked();
    store.quick.toolbar_open.set(next);
    store.status_line.set(if next {
        "Actions toolbar opened.".to_owned()
    } else {
        "Actions toolbar closed.".to_owned()
    });
}

pub fn actions_toolbar_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("actions-toolbar")
        .kind(WindowKind::Popup)
        .title(move || { let _ = store.theme.language.get(); tr(m::ActionsToolbarWindow_Title) })
        .default_size(size(px(460.0), px(46.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.toolbar_open.get())
        .on_close_press(move |_| q.toolbar_open.set(false))
        .content(move || {
            let _ = q.toolbar_rev.get();
            let cfg = load_app_config();
            let list = cfg.actions_toolbar_list;
            let locked = cfg.actions_toolbar_lock_position;
            let stay_top = cfg.actions_toolbar_stay_top_most;
            let run_startup = cfg.actions_toolbar_run_at_startup;

            let mut row = view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .px(px(4.0))
                .py(px(3.0))
                .rounded(px(6.0))
                .bg(move || t.bg_toolbar())
                .border_1()
                .border_color(move || t.border())
                .window_drag(!locked)
                .on_mouse_enter(move |_: &MouseEvent| q.toolbar_hover.set(true))
                .on_mouse_leave(move |_: &MouseEvent| q.toolbar_hover.set(false))
                .on_file_drop(move |ev: &FileDropEvent| {
                    let paths: Vec<PathBuf> = ev
                        .uris
                        .iter()
                        .map(|u| PathBuf::from(u.strip_prefix("file://").unwrap_or(u.as_str())))
                        .collect();
                    let task = store.default_task_settings();
                    store.upload_files_batch(paths, task.clone());
                    for link in &ev.links {
                        store.shorten_url_value(link.clone(), task.clone());
                    }
                })
                .on_context_menu(move |e: &ContextMenuEvent| {
                    let items = vec![
                        MenuItem::new(tr(m::ActionsToolbarWindow_LockPosition))
                            .checked(locked)
                            .on_select(move || {
                                update_app_config(|c| c.actions_toolbar_lock_position = !locked);
                                q.toolbar_rev.update(|n| *n += 1);
                            }),
                        MenuItem::new(tr(m::ActionsToolbarWindow_StayOnTop))
                            .checked(stay_top)
                            .on_select(move || {
                                update_app_config(|c| c.actions_toolbar_stay_top_most = !stay_top);
                                q.toolbar_rev.update(|n| *n += 1);
                            }),
                        MenuItem::new(tr(m::ActionsToolbarWindow_OpenAtStartup))
                            .checked(run_startup)
                            .on_select(move || {
                                update_app_config(|c| c.actions_toolbar_run_at_startup = !run_startup);
                                q.toolbar_rev.update(|n| *n += 1);
                            }),
                        MenuItem::separator(),
                        MenuItem::new(tr(m::ActionsToolbarWindow_Edit)).on_select(move || {
                            q.toolbar_editor_open.set(true);
                            q.toolbar_editor_rev.update(|n| *n += 1);
                        }),
                        MenuItem::separator(),
                        MenuItem::new(tr(m::ActionsToolbarWindow_Close))
                            .on_select(move || q.toolbar_open.set(false)),
                    ];
                    let _ = popup_menu_at(items, e.page_position);
                })
                .child(
                    view()
                        .px(px(8.0))
                        .h(px(34.0))
                        .items_center()
                        .justify_center()
                        .child(
                            text("ShareX")
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        ),
                );

            for job in list {
                if job == HotkeyType::None {
                    row = row.child(
                        view()
                            .w(px(1.0))
                            .h(px(22.0))
                            .mx(px(3.0))
                            .bg(move || t.separator()),
                    );
                } else {
                    let icon_key = hotkey_icon(job);
                    row = row.child(
                        button()
                            .on_press(move || store.run_hotkey_job_with_settings(job, None))
                            .size(px(34.0))
                            .rounded(px(4.0))
                            .bg(Hsla::transparent_black())
                            .items_center()
                            .justify_center()
                            .child(view().text_color(move || t.text()).child(icon(icon_key, 17.0))),
                    );
                }
            }

            row.child(
                view()
                    .px(px(6.0))
                    .child(
                        text(tr(m::ActionsToolbarWindow_DropToUpload))
                            .text_size(px(11.0))
                            .text_color(move || t.text_secondary()),
                    ),
            )
            .child(when(
                move || q.toolbar_hover.get(),
                move || {
                    view().px(px(6.0)).child(
                        text(tr(m::ActionsToolbarWindow_Tip))
                            .text_size(px(11.0))
                            .text_color(move || t.text_secondary()),
                    )
                },
            ))
        })
}

pub fn toolbar_menu_categories() -> Vec<HotkeyCategory> {
    let mut categories = Vec::new();
    for job in HotkeyType::ALL {
        let c = job.category();
        if c != HotkeyCategory::None && !categories.contains(&c) {
            categories.push(c);
        }
    }
    categories
}

pub fn actions_toolbar_editor_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(520.0), px(430.0))));
    app_window()
        .id("actions-toolbar-editor")
        .title(move || { let _ = store.theme.language.get(); tr(m::ActionsToolbarEditorWindow_Title) })
        .default_size(size(px(620.0), px(570.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.toolbar_editor_open.get())
        .on_close_press(move |_| q.toolbar_editor_open.set(false))
        .content(move || {
            let _ = q.toolbar_editor_rev.get();
            let list = load_app_config().actions_toolbar_list;
            let count = list.len();
            let sel = q.toolbar_editor_selected.get().filter(|idx| *idx < count);
            let can_remove = sel.is_some();
            let can_up = sel.is_some_and(|idx| idx > 0);
            let can_down = sel.is_some_and(|idx| idx + 1 < count);

            let top_bar = view()
                .flex_row()
                .gap(px(6.0))
                .child(flow_action_button(
                    t,
                    tr(m::ActionsToolbarEditorWindow_Add),
                    ActionVariant::Primary,
                    true,
                    move || {
                        let mut items = vec![
                            MenuItem::new(tr(m::ActionsToolbarEditorWindow_Separator)).on_select(
                                move || {
                                    update_app_config(|c| {
                                        c.actions_toolbar_list.push(HotkeyType::None);
                                    });
                                    q.toolbar_editor_selected.set(Some(count));
                                    q.toolbar_editor_rev.update(|n| *n += 1);
                                    q.toolbar_rev.update(|n| *n += 1);
                                },
                            ),
                            MenuItem::separator(),
                        ];
                        for cat in toolbar_menu_categories() {
                            let sub: Vec<MenuItem> = HotkeyType::ALL
                                .iter()
                                .copied()
                                .filter(|j| j.category() == cat)
                                .map(|job| {
                                    MenuItem::new(hotkey_type_description(job)).on_select(
                                        move || {
                                            update_app_config(|c| {
                                                c.actions_toolbar_list.push(job);
                                            });
                                            q.toolbar_editor_selected.set(Some(count));
                                            q.toolbar_editor_rev.update(|n| *n += 1);
                                            q.toolbar_rev.update(|n| *n += 1);
                                        },
                                    )
                                })
                                .collect();
                            items.push(MenuItem::submenu(
                                category_name(cat),
                                sub,
                            ));
                        }
                        let _ = popup_menu(items);
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::ActionsToolbarEditorWindow_Remove),
                    ActionVariant::Secondary,
                    can_remove,
                    move || {
                        if let Some(idx) = sel {
                            let mut next_sel = None;
                            update_app_config(|c| {
                                next_sel = toolbar_remove_at(&mut c.actions_toolbar_list, idx);
                            });
                            q.toolbar_editor_selected.set(next_sel);
                            q.toolbar_editor_rev.update(|n| *n += 1);
                            q.toolbar_rev.update(|n| *n += 1);
                        }
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::ActionsToolbarEditorWindow_MoveUp),
                    ActionVariant::Secondary,
                    can_up,
                    move || {
                        if let Some(idx) = sel {
                            let mut next_sel = Some(idx);
                            update_app_config(|c| {
                                if let Some(n) =
                                    toolbar_move_item(&mut c.actions_toolbar_list, idx, -1)
                                {
                                    next_sel = Some(n);
                                }
                            });
                            q.toolbar_editor_selected.set(next_sel);
                            q.toolbar_editor_rev.update(|n| *n += 1);
                            q.toolbar_rev.update(|n| *n += 1);
                        }
                    },
                ))
                .child(flow_action_button(
                    t,
                    tr(m::ActionsToolbarEditorWindow_MoveDown),
                    ActionVariant::Secondary,
                    can_down,
                    move || {
                        if let Some(idx) = sel {
                            let mut next_sel = Some(idx);
                            update_app_config(|c| {
                                if let Some(n) =
                                    toolbar_move_item(&mut c.actions_toolbar_list, idx, 1)
                                {
                                    next_sel = Some(n);
                                }
                            });
                            q.toolbar_editor_selected.set(next_sel);
                            q.toolbar_editor_rev.update(|n| *n += 1);
                            q.toolbar_rev.update(|n| *n += 1);
                        }
                    },
                ));

            let mut list_col = view().gap(px(4.0));
            for (idx, job) in list.iter().enumerate() {
                let is_sel = sel == Some(idx);
                let label = if *job == HotkeyType::None {
                    tr(m::ActionsToolbarEditorWindow_Separator).to_owned()
                } else {
                    hotkey_type_description(*job).to_owned()
                };
                list_col = list_col.child(
                    button()
                        .on_press(move || {
                            q.toolbar_editor_selected.set(Some(idx));
                            q.toolbar_editor_rev.update(|n| *n += 1);
                        })
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(4.0))
                        .bg(move || if is_sel { t.accent() } else { t.control_bg() })
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text(label)
                                .text_size(px(13.0))
                                .text_color(move || if is_sel { t.accent_fg() } else { t.text() }),
                        ),
                );
            }

            view()
                .flex_1()
                .p(px(16.0))
                .gap(px(10.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(top_bar)
                .child(card(t).flex_1().child(scroll().flex_1().child(list_col)))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .child(flow_action_button(
                            t,
                            tr(m::ActionsToolbarEditorWindow_Close),
                            ActionVariant::Primary,
                            true,
                            move || q.toolbar_editor_open.set(false),
                        )),
                )
        })
}

// =============================================================================
// 3. Pin to screen + startup + options
// =============================================================================

#[derive(Clone)]
pub struct PinSession {
    pub id: u64,
    pub rgba: Arc<RgbaImage>,
    pub preview: ImageSrc,
    pub scale_pct: i32,
    pub opacity_pct: i32,
    pub minimized: bool,
    pub options: PinToScreenOptions,
}

#[derive(Clone)]
pub struct PinOptionsDraft {
    pub initial_scale: String,
    pub scale_step: String,
    pub initial_opacity: String,
    pub opacity_step: String,
    pub placement_offset: String,
    pub border_size: String,
    pub minimize_width: String,
    pub minimize_height: String,
    pub border_color: String,
    pub background_color: String,
    pub placement: ContentAlignment,
    pub high_quality_scale: bool,
    pub keep_center_location: bool,
    pub top_most: bool,
    pub shadow: bool,
    pub border: bool,
}

impl PinOptionsDraft {
    pub fn from_options(opts: &PinToScreenOptions) -> Self {
        Self {
            initial_scale: opts.initial_scale.to_string(),
            scale_step: opts.scale_step.to_string(),
            initial_opacity: opts.initial_opacity.to_string(),
            opacity_step: opts.opacity_step.to_string(),
            placement_offset: opts.placement_offset.to_string(),
            border_size: opts.border_size.to_string(),
            minimize_width: opts.minimize_size.width.to_string(),
            minimize_height: opts.minimize_size.height.to_string(),
            border_color: format!(
                "#{:02X}{:02X}{:02X}",
                opts.border_color.0.r, opts.border_color.0.g, opts.border_color.0.b
            ),
            background_color: format!(
                "#{:02X}{:02X}{:02X}",
                opts.background_color.0.r, opts.background_color.0.g, opts.background_color.0.b
            ),
            placement: opts.placement,
            high_quality_scale: opts.high_quality_scale,
            keep_center_location: opts.keep_center_location,
            top_most: opts.top_most,
            shadow: opts.shadow,
            border: opts.border,
        }
    }

    pub fn to_options(&self, fallback: &PinToScreenOptions) -> PinToScreenOptions {
        let mut out = fallback.clone();
        out.initial_scale = self
            .initial_scale
            .trim()
            .parse::<i32>()
            .unwrap_or(out.initial_scale)
            .clamp(20, 500);
        out.scale_step = self
            .scale_step
            .trim()
            .parse::<i32>()
            .unwrap_or(out.scale_step)
            .clamp(1, 100);
        out.initial_opacity = self
            .initial_opacity
            .trim()
            .parse::<i32>()
            .unwrap_or(out.initial_opacity)
            .clamp(10, 100);
        out.opacity_step = self
            .opacity_step
            .trim()
            .parse::<i32>()
            .unwrap_or(out.opacity_step)
            .clamp(1, 90);
        out.placement_offset = self
            .placement_offset
            .trim()
            .parse::<i32>()
            .unwrap_or(out.placement_offset)
            .clamp(0, 300);
        out.border_size = self
            .border_size
            .trim()
            .parse::<i32>()
            .unwrap_or(out.border_size)
            .clamp(1, 30);
        out.minimize_size = DSize {
            width: self
                .minimize_width
                .trim()
                .parse::<i32>()
                .unwrap_or(out.minimize_size.width)
                .clamp(1, 1000),
            height: self
                .minimize_height
                .trim()
                .parse::<i32>()
                .unwrap_or(out.minimize_size.height)
                .clamp(1, 1000),
        };
        if let Some(c) = Rgba8::parse(&self.border_color) {
            out.border_color = DColor(sharex_annotate::Rgba8 {
                r: c.r,
                g: c.g,
                b: c.b,
                a: 255,
            });
        }
        if let Some(c) = Rgba8::parse(&self.background_color) {
            out.background_color = DColor(sharex_annotate::Rgba8 {
                r: c.r,
                g: c.g,
                b: c.b,
                a: 255,
            });
        }
        out.placement = self.placement;
        out.high_quality_scale = self.high_quality_scale;
        out.keep_center_location = self.keep_center_location;
        out.top_most = self.top_most;
        out.shadow = self.shadow;
        out.border = self.border;
        out
    }
}

pub fn pin_image(store: AppStore, img: RgbaImage) {
    let w = img.width();
    let h = img.height();
    let preview = ImageSrc::rgba(w, h, img.as_raw().clone());
    let opts = store.quick.pin_defaults.get_untracked();
    let id = store.quick.pin_next_id.get_untracked();
    store.quick.pin_next_id.set(id + 1);
    store.quick.pin_sessions.update(|list| {
        list.push(PinSession {
            id,
            rgba: Arc::new(img),
            preview,
            scale_pct: opts.initial_scale.clamp(20, 500),
            opacity_pct: opts.initial_opacity.clamp(10, 100),
            minimized: false,
            options: opts,
        });
    });
    store.quick.pin_ids.update(|ids| ids.push(id));
    store.quick.pin_startup_open.set(false);
    store.quick.pin_rev.update(|n| *n += 1);
    store
        .status_line
        .set(tr(t_l10n::PinToScreenWindow_Pinned_image).to_owned());
}

pub fn pin_file(store: AppStore, path: &std::path::Path) {
    match image::open(path) {
        Ok(img) => pin_image(store, img.to_rgba8()),
        Err(err) => {
            let msg = tr(t_l10n::PinToScreenStartupViewModel_Unable_load_image)
                .replace("{0}", &err.to_string());
            store.quick.pin_startup_status.set(msg.clone());
            store.status_line.set(msg);
        }
    }
}

pub fn pin_from_clipboard(store: AppStore) {
    if headless() {
        store
            .quick
            .pin_startup_status
            .set(tr(t_l10n::PinToScreenStartupViewModel_Clipboard_no_image).to_owned());
        return;
    }
    if let Ok(mut cb) = arboard::Clipboard::new()
        && let Ok(img) = cb.get_image()
        && let Some(rgba) =
            RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
    {
        pin_image(store, rgba);
        return;
    }
    let msg = tr(t_l10n::PinToScreenStartupViewModel_Clipboard_no_image).to_owned();
    store.quick.pin_startup_status.set(msg.clone());
    store.status_line.set(msg);
}

pub fn pin_from_file_dialog(store: AppStore) {
    store.active_flyout.set(None);
    if headless() {
        let msg = tr(t_l10n::PinToScreenStartupViewModel_No_image_selected).to_owned();
        store.quick.pin_startup_status.set(msg.clone());
        store.status_line.set(msg);
        return;
    }
    let picked = pick_paths(
        OpenDialog::files()
            .filter(pin_image_filter())
            .title(tr(t_l10n::PinToScreenStartupWindow_Select_image)),
    );
    store.spawn_on_app_owner(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(p) = paths.into_iter().next()
        {
            pin_file(store, &p);
        }
    });
}

pub fn open_pin_startup(store: AppStore) {
    store.active_flyout.set(None);
    store.quick.pin_startup_status.set(String::new());
    store.quick.pin_startup_open.set(true);
}

pub fn pin_startup_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("pin-to-screen-startup")
        .title(move || { let _ = store.theme.language.get(); tr(t_l10n::PinToScreenStartupWindow_ShareX_Pin_to_Screen) })
        .default_size(size(px(480.0), px(280.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.pin_startup_open.get())
        .on_close_press(move |_| q.pin_startup_open.set(false))
        .content(move || {
            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::PIN,
                    tr(t_l10n::PinToScreenStartupWindow_Choose_an_image),
                    Some(SharedString::from(tr(
                        t_l10n::PinToScreenStartupWindow_Pin_an_image_above_your_other_windows_for_quick_reference,
                    ))),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .gap(px(10.0))
                        .child(flow_action_button(
                            t,
                            tr(t_l10n::PinToScreenStartupWindow_Select_region),
                            ActionVariant::Primary,
                            true,
                            move || {
                                q.pin_startup_open.set(false);
                                if headless() {
                                    q.pin_startup_status.set(
                                        tr(t_l10n::PinToScreenStartupViewModel_No_region_selected)
                                            .to_owned(),
                                    );
                                    store.status_line.set(
                                        tr(t_l10n::PinToScreenStartupViewModel_No_region_selected)
                                            .to_owned(),
                                    );
                                } else {
                                    let mut task = store.default_task_settings();
                                    task.after_capture_job = AfterCaptureTasks::PinToScreen;
                                    store.open_region_capture_with_task(task);
                                }
                            },
                        ))
                        .child(flow_action_button(
                            t,
                            tr(t_l10n::PinToScreenStartupWindow_From_clipboard),
                            ActionVariant::Secondary,
                            true,
                            move || pin_from_clipboard(store),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(t_l10n::PinToScreenStartupWindow_Select_image),
                            ActionVariant::Secondary,
                            true,
                            move || {
                                if headless() {
                                    q.pin_startup_status.set(
                                        tr(t_l10n::PinToScreenStartupViewModel_No_image_selected)
                                            .to_owned(),
                                    );
                                    return;
                                }
                                let picked = pick_paths(
                                    OpenDialog::files()
                                        .filter(pin_image_filter())
                                        .title(tr(t_l10n::PinToScreenStartupWindow_Select_image)),
                                );
                                store.spawn_on_app_owner(async move {
                                    if let Ok(Some(paths)) = picked.await
                                        && let Some(p) = paths.into_iter().next()
                                    {
                                        pin_file(store, &p);
                                    }
                                });
                            },
                        ))
                        .child(when(
                            move || !q.pin_startup_status.get().is_empty(),
                            move || {
                                text(move || q.pin_startup_status.get())
                                    .text_size(px(12.0))
                                    .text_color(move || t.text_secondary())
                            },
                        )),
                )
        })
}

pub fn pin_to_screen_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    each(
        move || q.pin_ids.get(),
        |id| *id,
        move |id_sig, _| {
            let id = id_sig.get_untracked();
            let top_most = q
                .pin_sessions
                .get_untracked()
                .into_iter()
                .find(|s| s.id == id)
                .map(|s| s.options.top_most)
                .unwrap_or(true);
            let mut attrs = WindowAttributes::default();
            attrs.level = Some(if top_most {
                WindowLevel::Floating
            } else {
                WindowLevel::Normal
            });
            app_window()
                .id(format!("pin-to-screen-{id}"))
                .kind(WindowKind::Popup)
                .title(move || {
                    let _ = store.theme.language.get();
                    tr(t_l10n::PinToScreenWindow_Pinned_image)
                })
                .default_size(size(px(420.0), px(320.0)))
                .default_position(WindowPosition::Center)
                .attributes(attrs)
                .open(move || q.pin_ids.with(|ids| ids.contains(&id)))
                .on_close_press(move |_| q.close_pin(id))
                .content(move || {
                    let _ = q.pin_rev.get();
                    let Some(sess) = q
                        .pin_sessions
                        .get_untracked()
                        .into_iter()
                        .find(|s| s.id == id)
                    else {
                        return view().flex_1();
                    };
                    let w = if sess.minimized {
                        sess.options.minimize_size.width as f32
                    } else {
                        sess.rgba.width() as f32 * (sess.scale_pct as f32 / 100.0)
                    }
                    .clamp(48.0, 1280.0);
                    let h = if sess.minimized {
                        sess.options.minimize_size.height as f32
                    } else {
                        sess.rgba.height() as f32 * (sess.scale_pct as f32 / 100.0)
                    }
                    .clamp(48.0, 900.0);
                    let opacity = (sess.opacity_pct as f32 / 100.0).clamp(0.1, 1.0);
                    let rgba_copy = sess.rgba.clone();

                    view()
                        .flex_1()
                        .window_drag(true)
                        .opacity(opacity)
                        .bg(move || t.bg_panel())
                        .border_1()
                        .border_color(move || t.accent_border())
                        .on_context_menu(move |e: &ContextMenuEvent| {
                            let rgba_for_menu = rgba_copy.clone();
                            let items = vec![
                                MenuItem::new(tr(t_l10n::PinToScreenWindow_Copy_image)).on_select(
                                    move || {
                                        if !headless() {
                                            let _ =
                                                sharex_core::clipboard::copy_image(&rgba_for_menu);
                                        }
                                    },
                                ),
                                MenuItem::new(tr(
                                    t_l10n::PinToScreenWindow_Reset_scale_and_opacity,
                                ))
                                .on_select(move || {
                                    q.pin_sessions.update(|list| {
                                        if let Some(s) = list.iter_mut().find(|s| s.id == id) {
                                            s.scale_pct = s.options.initial_scale;
                                            s.opacity_pct = s.options.initial_opacity;
                                            s.minimized = false;
                                        }
                                    });
                                    q.pin_rev.update(|n| *n += 1);
                                }),
                                MenuItem::new(tr(t_l10n::PinToScreenWindow_Options)).on_select(
                                    move || q.open_pin_options(id),
                                ),
                                MenuItem::separator(),
                                MenuItem::new(tr(t_l10n::PinToScreenWindow_Close))
                                    .on_select(move || q.close_pin(id)),
                            ];
                            let _ = popup_menu_at(items, e.page_position);
                        })
                        .child(nsh_image(sess.preview).w(px(w)).h(px(h)))
                })
        },
    )
}

fn placement_label(p: ContentAlignment) -> &'static str {
    tr(match p {
        ContentAlignment::TopLeft => t_l10n::PinToScreenOptionsViewModel_Top_left,
        ContentAlignment::TopCenter => t_l10n::PinToScreenOptionsViewModel_Top_center,
        ContentAlignment::TopRight => t_l10n::PinToScreenOptionsViewModel_Top_right,
        ContentAlignment::MiddleLeft => t_l10n::PinToScreenOptionsViewModel_Middle_left,
        ContentAlignment::MiddleCenter => t_l10n::PinToScreenOptionsViewModel_Center,
        ContentAlignment::MiddleRight => t_l10n::PinToScreenOptionsViewModel_Middle_right,
        ContentAlignment::BottomLeft => t_l10n::PinToScreenOptionsViewModel_Bottom_left,
        ContentAlignment::BottomCenter => t_l10n::PinToScreenOptionsViewModel_Bottom_center,
        ContentAlignment::BottomRight => t_l10n::PinToScreenOptionsViewModel_Bottom_right,
    })
}

pub fn pin_to_screen_options_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(520.0), px(460.0))));
    app_window()
        .id("pin-to-screen-options")
        .title(move || { let _ = store.theme.language.get(); tr(
            t_l10n::PinToScreenOptionsWindow_ShareX_Pin_to_Screen_options,
        ) })
        .default_size(size(px(620.0), px(620.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.pin_options_open.get())
        .on_close_press(move |_| q.close_pin_options())
        .content(move || {
            let _ = q.pin_options_rev.get();
            let draft = q.pin_options_slot.get_untracked();
            let num_row = |label: &'static str,
                           val: String,
                           set_fn: fn(&mut PinOptionsDraft, String)| {
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
                    .child(
                        input()
                            .value(move || val.clone())
                            .on_change(move |v: &str| {
                                q.pin_options_slot.update(|d| set_fn(d, v.to_owned()));
                            })
                            .w(px(110.0))
                            .h(px(30.0))
                            .px(px(8.0))
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_color(move || t.text()),
                    )
            };

            let all_placements = [
                ContentAlignment::TopLeft,
                ContentAlignment::TopCenter,
                ContentAlignment::TopRight,
                ContentAlignment::MiddleLeft,
                ContentAlignment::MiddleCenter,
                ContentAlignment::MiddleRight,
                ContentAlignment::BottomLeft,
                ContentAlignment::BottomCenter,
                ContentAlignment::BottomRight,
            ];
            let current_pl = placement_label(draft.placement);

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(
                    scroll().flex_1().child(
                        view()
                            .p(px(16.0))
                            .gap(px(12.0))
                            .child(
                                card(t)
                                    .gap(px(8.0))
                                    .child(section_heading(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Size_and_opacity),
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Initial_scale),
                                        draft.initial_scale.clone(),
                                        |d, v| d.initial_scale = v,
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Scale_step),
                                        draft.scale_step.clone(),
                                        |d, v| d.scale_step = v,
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Initial_opacity),
                                        draft.initial_opacity.clone(),
                                        |d, v| d.initial_opacity = v,
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Opacity_step),
                                        draft.opacity_step.clone(),
                                        |d, v| d.opacity_step = v,
                                    ))
                                    .child(check_item(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_High_quality_scaling),
                                        move || draft.high_quality_scale,
                                        move || {
                                            q.pin_options_slot.update(|d| {
                                                d.high_quality_scale = !d.high_quality_scale
                                            });
                                            q.pin_options_rev.update(|n| *n += 1);
                                        },
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap(px(8.0))
                                    .child(section_heading(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Placement),
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                text(tr(
                                                    t_l10n::PinToScreenOptionsWindow_Default_position,
                                                ))
                                                .text_size(px(13.0))
                                                .text_color(move || t.text()),
                                            )
                                            .child(
                                                button()
                                                    .on_press(move || {
                                                        let items: Vec<MenuItem> = all_placements
                                                            .iter()
                                                            .map(|&pl| {
                                                                MenuItem::new(placement_label(pl))
                                                                    .checked(draft.placement == pl)
                                                                    .on_select(move || {
                                                                        q.pin_options_slot
                                                                            .update(|d| {
                                                                                d.placement = pl
                                                                            });
                                                                        q.pin_options_rev
                                                                            .update(|n| *n += 1);
                                                                    })
                                                            })
                                                            .collect();
                                                        let _ = popup_menu(items);
                                                    })
                                                    .h(px(30.0))
                                                    .px(px(10.0))
                                                    .rounded(px(4.0))
                                                    .bg(move || t.control_bg())
                                                    .border_1()
                                                    .border_color(move || t.control_border())
                                                    .child(
                                                        text(current_pl)
                                                            .text_size(px(12.0))
                                                            .text_color(move || t.text()),
                                                    ),
                                            ),
                                    )
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Screen_edge_offset),
                                        draft.placement_offset.clone(),
                                        |d, v| d.placement_offset = v,
                                    ))
                                    .child(check_item(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Keep_center_while_resizing),
                                        move || draft.keep_center_location,
                                        move || {
                                            q.pin_options_slot.update(|d| {
                                                d.keep_center_location = !d.keep_center_location
                                            });
                                            q.pin_options_rev.update(|n| *n += 1);
                                        },
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap(px(8.0))
                                    .child(section_heading(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Appearance),
                                    ))
                                    .child(check_item(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Always_on_top),
                                        move || draft.top_most,
                                        move || {
                                            q.pin_options_slot
                                                .update(|d| d.top_most = !d.top_most);
                                            q.pin_options_rev.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(check_item(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Window_shadow),
                                        move || draft.shadow,
                                        move || {
                                            q.pin_options_slot.update(|d| d.shadow = !d.shadow);
                                            q.pin_options_rev.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(check_item(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Image_border),
                                        move || draft.border,
                                        move || {
                                            q.pin_options_slot.update(|d| d.border = !d.border);
                                            q.pin_options_rev.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Border_size),
                                        draft.border_size.clone(),
                                        |d, v| d.border_size = v,
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Border_color),
                                        draft.border_color.clone(),
                                        |d, v| d.border_color = v,
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Background_color),
                                        draft.background_color.clone(),
                                        |d, v| d.background_color = v,
                                    ))
                                    .child(section_heading(
                                        t,
                                        tr(t_l10n::PinToScreenOptionsWindow_Minimized_preview),
                                    ))
                                    .child(num_row(
                                        tr(t_l10n::PinToScreenOptionsWindow_Preview_size),
                                        format!("{}x{}", draft.minimize_width, draft.minimize_height),
                                        |d, v| {
                                            if let Some((w, h)) = v.split_once('x') {
                                                d.minimize_width = w.trim().to_owned();
                                                d.minimize_height = h.trim().to_owned();
                                            }
                                        },
                                    )),
                            )
                            .child(
                                text(tr(
                                    t_l10n::PinToScreenOptionsWindow_Mouse_wheel_changes_scale_Ctrl_mouse_wheel_changes_opacity,
                                ))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                            ),
                    ),
                )
                .child(
                    view()
                        .px(px(16.0))
                        .pb(px(16.0))
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            tr(t_l10n::PinToScreenOptionsWindow_Cancel),
                            ActionVariant::Secondary,
                            true,
                            move || q.close_pin_options(),
                        ))
                        .child(flow_action_button(
                            t,
                            tr(t_l10n::PinToScreenOptionsWindow_Save),
                            ActionVariant::Primary,
                            true,
                            move || q.save_pin_options(),
                        )),
                )
        })
}

// =============================================================================
// 4. Print options dialog
// =============================================================================

#[derive(Clone)]
pub struct PrintSession {
    pub rgba: Arc<RgbaImage>,
    pub preview: ImageSrc,
    pub margin: String,
    pub auto_rotate: bool,
    pub auto_scale: bool,
    pub allow_enlarge: bool,
    pub center_image: bool,
    pub preview_only: bool,
}

/// Whether a print job skips the print settings dialog and prints with the
/// saved settings. `DontShowPrintSettingsDialog` is shown in Application
/// settings, Print; the settings page itself (`preview_only`) always opens.
fn print_settings_dialog_skipped(
    cfg: &sharex_core::settings::ApplicationConfig,
    preview_only: bool,
) -> bool {
    !preview_only && cfg.other_bool("DontShowPrintSettingsDialog", false)
}

pub fn open_print_window(store: AppStore, img: RgbaImage, preview_only: bool) {
    let cfg = load_app_config();
    if print_settings_dialog_skipped(&cfg, preview_only) {
        execute_system_print(store, Arc::new(img));
        return;
    }
    let w = img.width();
    let h = img.height();
    let preview = ImageSrc::rgba(w, h, img.as_raw().clone());
    store.quick.print_slot.set(Some(PrintSession {
        rgba: Arc::new(img),
        preview,
        margin: cfg.other_i64("PrintSettings.Margin", 5).to_string(),
        auto_rotate: cfg.other_bool("PrintSettings.AutoRotateImage", true),
        auto_scale: cfg.other_bool("PrintSettings.AutoScaleImage", true),
        allow_enlarge: cfg.other_bool("PrintSettings.AllowEnlargeImage", false),
        center_image: cfg.other_bool("PrintSettings.CenterImage", false),
        preview_only,
    }));
    store.quick.print_rev.update(|n| *n += 1);
    store.quick.print_open.set(true);
}

pub fn open_print_settings_dialog(store: AppStore) {
    let mut img = RgbaImage::new(320, 200);
    for (x, y, px_val) in img.enumerate_pixels_mut() {
        let r = ((x as f32 / 320.0) * 180.0 + 40.0) as u8;
        let g = ((y as f32 / 200.0) * 160.0 + 60.0) as u8;
        *px_val = image::Rgba([r, g, 210, 255]);
    }
    open_print_window(store, img, true);
}

fn save_print_session_settings(sess: &PrintSession) {
    let margin = sess.margin.trim().parse::<i32>().unwrap_or(5).clamp(0, 1000);
    let auto_rotate = sess.auto_rotate;
    let auto_scale = sess.auto_scale;
    let allow_enlarge = sess.allow_enlarge;
    let center_image = sess.center_image;
    update_app_config(move |cfg| {
        cfg.set_other("PrintSettings.Margin", serde_json::Value::from(margin));
        cfg.set_other("PrintSettings.AutoRotateImage", serde_json::Value::Bool(auto_rotate));
        cfg.set_other("PrintSettings.AutoScaleImage", serde_json::Value::Bool(auto_scale));
        cfg.set_other("PrintSettings.AllowEnlargeImage", serde_json::Value::Bool(allow_enlarge));
        cfg.set_other("PrintSettings.CenterImage", serde_json::Value::Bool(center_image));
    });
}

/// Prints with the saved print settings. Writing the image and starting the print command run in the
/// background: the after capture tasks call this on the UI thread.
fn execute_system_print(store: AppStore, rgba: Arc<RgbaImage>) {
    let cfg = load_app_config();
    let show_dialog = cfg.other_bool("PrintSettings.ShowPrintDialog", true);
    let override_printer = cfg.other_str("PrintSettings.DefaultPrinterOverride").trim().to_owned();
    let printer = (!show_dialog && !override_printer.is_empty()).then_some(override_printer);
    if headless() {
        store.status_line.set(match printer {
            Some(printer) => invalid_printer_message(&printer),
            None => "Printed image (headless).".to_owned(),
        });
        return;
    }
    let job = blocking(move || print_image(&rgba, printer));
    store.spawn_on_app_owner(async move {
        let status = job.await.unwrap_or_else(|err| format!("Print failed: {err}"));
        store.status_line.set(status);
    });
}

fn invalid_printer_message(printer: &str) -> String {
    format!(
        "{}: {}",
        tr(h::PrintHelper_Invalid_printer_name),
        tr(h::PrintHelper_Invalid_printer_message).replace("{0}", printer)
    )
}

/// Blocking. Returns the text for the status line.
fn print_image(img: &RgbaImage, printer: Option<String>) -> String {
    let tmp = std::env::temp_dir().join(format!(
        "sharex_print_{}.png",
        chrono::Local::now().format("%Y%m%d_%H%M%S_%3f")
    ));
    if let Err(err) = img.save(&tmp) {
        return format!("Print encode failed: {err}");
    }
    #[cfg(target_os = "linux")]
    {
        let mut lpr = std::process::Command::new("lpr");
        let mut sent = "Sent image to printer.".to_owned();
        if let Some(printer) = printer {
            let exists = std::process::Command::new("lpstat")
                .args(["-p", &printer])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if exists {
                lpr.args(["-P", &printer]);
            } else {
                // As in C#, the image still goes to the default printer.
                sent = invalid_printer_message(&printer);
            }
        }
        if spool_and_delete(lpr, &tmp) {
            return sent;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = printer;
    sharex_core::shell::open_path(&tmp);
    "Opened image for printing.".to_owned()
}

/// Blocking. Runs `lpr` on `png` and deletes the file once it is spooled: `lpr` copies it before it exits.
/// False, with the file kept, when it could not be sent.
#[cfg(target_os = "linux")]
fn spool_and_delete(mut lpr: std::process::Command, png: &std::path::Path) -> bool {
    let sent = lpr.arg(png).status().is_ok_and(|status| status.success());
    if sent && let Err(err) = std::fs::remove_file(png) {
        log::warn!("cannot delete {}: {err}", png.display());
    }
    sent
}

pub fn print_options_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    app_window()
        .id("print-options")
        .title(move || { let _ = store.theme.language.get(); tr(h::PrintWindow_Title) })
        .default_size(size(px(640.0), px(500.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.print_open.get())
        .on_close_press(move |_| {
            q.print_open.set(false);
            q.print_slot.set(None);
        })
        .content(move || {
            let _ = q.print_rev.get();
            let Some(sess) = q.print_slot.get_untracked() else {
                return view().flex_1();
            };
            let margin_str = sess.margin.clone();
            let preview_only = sess.preview_only;
            let sess_print = sess.clone();

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::PRINTER,
                    tr(h::PrintWindow_Heading),
                    Some(SharedString::from(tr(h::PrintWindow_Description))),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .p(px(16.0))
                        .flex_row()
                        .gap(px(16.0))
                        .child(
                            card(t)
                                .w(px(280.0))
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text(tr(h::PrintWindow_Margin))
                                                .text_size(px(13.0))
                                                .text_color(move || t.text()),
                                        )
                                        .child(
                                            input()
                                                .value(move || margin_str.clone())
                                                .on_change(move |v: &str| {
                                                    q.print_slot.update(|slot| {
                                                        if let Some(s) = slot {
                                                            s.margin = v.to_owned();
                                                        }
                                                    });
                                                })
                                                .w(px(72.0))
                                                .h(px(30.0))
                                                .px(px(8.0))
                                                .rounded(px(4.0))
                                                .bg(move || t.control_bg())
                                                .border_1()
                                                .border_color(move || t.control_border())
                                                .text_color(move || t.text()),
                                        )
                                        .child(
                                            text(tr(h::PrintWindow_Pixels))
                                                .text_size(px(12.0))
                                                .text_color(move || t.text_secondary()),
                                        ),
                                )
                                .child(check_item(
                                    t,
                                    tr(h::PrintWindow_Auto_rotate_image),
                                    move || sess.auto_rotate,
                                    move || {
                                        q.print_slot.update(|slot| {
                                            if let Some(s) = slot {
                                                s.auto_rotate = !s.auto_rotate;
                                            }
                                        });
                                        q.print_rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(check_item(
                                    t,
                                    tr(h::PrintWindow_Auto_scale_image),
                                    move || sess.auto_scale,
                                    move || {
                                        q.print_slot.update(|slot| {
                                            if let Some(s) = slot {
                                                s.auto_scale = !s.auto_scale;
                                            }
                                        });
                                        q.print_rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(check_item(
                                    t,
                                    tr(h::PrintWindow_Allow_image_to_enlarge),
                                    move || sess.allow_enlarge,
                                    move || {
                                        q.print_slot.update(|slot| {
                                            if let Some(s) = slot {
                                                s.allow_enlarge = !s.allow_enlarge;
                                            }
                                        });
                                        q.print_rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(check_item(
                                    t,
                                    tr(h::PrintWindow_Center_image_position),
                                    move || sess.center_image,
                                    move || {
                                        q.print_slot.update(|slot| {
                                            if let Some(s) = slot {
                                                s.center_image = !s.center_image;
                                            }
                                        });
                                        q.print_rev.update(|n| *n += 1);
                                    },
                                )),
                        )
                        .child(
                            card(t)
                                .flex_1()
                                .gap(px(8.0))
                                .child(section_heading(t, tr(h::PrintWindow_Preview)))
                                .child(
                                    view()
                                        .flex_1()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            nsh_image(sess.preview)
                                                .max_w(px(280.0))
                                                .max_h(px(260.0))
                                                .rounded(px(4.0)),
                                        ),
                                ),
                        ),
                )
                .child(
                    view()
                        .px(px(16.0))
                        .pb(px(16.0))
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            tr(if preview_only {
                                h::OutputBoxWindow_Close
                            } else {
                                h::MyMessageBox_MyMessageBox_Cancel
                            }),
                            ActionVariant::Secondary,
                            true,
                            move || {
                                if preview_only
                                    && let Some(cur) = q.print_slot.get_untracked()
                                {
                                    save_print_session_settings(&cur);
                                }
                                q.print_open.set(false);
                                q.print_slot.set(None);
                            },
                        ))
                        .child(when(
                            move || !preview_only,
                            move || {
                                let sess_ok = sess_print.clone();
                                flow_action_button(
                                    t,
                                    tr(h::PrintForm_LoadSettings_Print),
                                    ActionVariant::Primary,
                                    true,
                                    move || {
                                        q.print_open.set(false);
                                        q.print_slot.set(None);
                                        save_print_session_settings(&sess_ok);
                                        execute_system_print(store, sess_ok.rgba.clone());
                                    },
                                )
                            },
                        )),
                )
        })
}

// =============================================================================
// 5. Migration report & Icon pack prompt
// =============================================================================

#[allow(dead_code)]
pub fn open_migration_report(store: AppStore, report: MigrationReport) {
    store.quick.migration_slot.set(Some(report));
    store.quick.migration_rev.update(|n| *n += 1);
    store.quick.migration_open.set(true);
}

pub fn migration_report_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(420.0), px(240.0))));
    app_window()
        .id("migration-report")
        .title(move || { let _ = store.theme.language.get(); format!("ShareX - {}", tr(m::MigrationReportWindow_Title)) })
        .default_size(size(px(640.0), px(440.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.migration_open.get())
        .on_close_press(move |_| {
            q.migration_open.set(false);
            q.migration_slot.set(None);
        })
        .content(move || {
            let _ = q.migration_rev.get();
            let report = q.migration_slot.get_untracked().unwrap_or_default();
            let is_empty = report.created_instances.is_empty()
                && report.created_routes.is_empty()
                && report.hotkey_overrides.is_empty()
                && report.unmapped.is_empty();

            let mut body = view().gap(px(10.0));
            if is_empty {
                body = body.child(
                    card(t).child(
                        text(tr(m::MigrationReportWindow_Empty))
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary()),
                    ),
                );
            } else {
                let add_sec = |key: sharex_l10n::Key, rows: &[String]| {
                    let mut c = card(t)
                        .gap(px(4.0))
                        .child(section_heading(t, tr(key).replace("{0}", &rows.len().to_string())));
                    for r in rows {
                        c = c.child(text(r.clone()).text_size(px(12.0)).text_color(move || t.text()));
                    }
                    c
                };
                body = body.child(add_sec(
                    m::MigrationReportWindow_InstancesCreated,
                    &report.created_instances,
                ));
                body = body.child(add_sec(
                    m::MigrationReportWindow_RoutesCreated,
                    &report.created_routes,
                ));
                if !report.hotkey_overrides.is_empty() {
                    body = body.child(add_sec(
                        m::MigrationReportWindow_HotkeyRouteOverrides,
                        &report.hotkey_overrides,
                    ));
                }
                if !report.unmapped.is_empty() {
                    body = body.child(add_sec(
                        m::MigrationReportWindow_NeedsAttention,
                        &report.unmapped,
                    ));
                }
            }

            view()
                .flex_1()
                .p(px(16.0))
                .gap(px(12.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::DESTINATIONS,
                    tr(m::MigrationReportWindow_Title),
                    None,
                    None,
                ))
                .child(scroll().flex_1().child(body))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .child(flow_action_button(
                            t,
                            tr(sharex_l10n::helpers::OutputBoxWindow_Close),
                            ActionVariant::Primary,
                            true,
                            move || {
                                q.migration_open.set(false);
                                q.migration_slot.set(None);
                            },
                        )),
                )
        })
}

pub const ICON_PACK_PREVIEW_ICONS: [&str; 8] = [
    i::REGION,
    i::SCREEN_RECORDING,
    i::IMAGE_UPLOAD,
    i::IMAGE_EDITOR,
    i::CLIPBOARD,
    i::HISTORY,
    i::SCREEN_COLOR_PICKER,
    i::SETTINGS,
];

#[allow(dead_code)]
pub fn open_icon_pack_prompt(store: AppStore) {
    store.quick.icon_pack_open.set(true);
    store.quick.icon_pack_rev.update(|n| *n += 1);
}

pub fn icon_pack_prompt_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::Floating);
    attrs.resizable = Some(false);
    app_window()
        .id("icon-pack-prompt")
        .kind(WindowKind::Dialog)
        .title(move || { let _ = store.theme.language.get(); tr(m::IconPackPrompt_Title) })
        .default_size(size(px(620.0), px(400.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.icon_pack_open.get())
        .on_close_press(move |_| {
            update_app_config(|c| c.show_icon_pack_prompt = false);
            q.icon_pack_open.set(false);
            crate::csharp_takeover::offer_once(store);
        })
        .content(move || {
            let _ = q.icon_pack_rev.get();
            let current_pack = icon_pack(&load_app_config().theme_options);
            let preview_strip = |pack: IconPack| {
                let mut row = view().flex_row().flex_wrap().gap(px(8.0));
                for k in ICON_PACK_PREVIEW_ICONS {
                    let markup = sharex_icons::svg_source(k, pack, pack == IconPack::Modern)
                        .and_then(|bytes| std::str::from_utf8(bytes).ok())
                        .unwrap_or("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'></svg>");
                    row = row.child(
                        view()
                            .text_color(move || t.text())
                            .child(svg(ImageSrc::svg_markup(markup)).size(px(18.0))),
                    );
                }
                row
            };
            let pack_card = |pack: IconPack, title: &'static str, desc: &'static str| {
                let active = current_pack == pack;
                button()
                    .on_press(move || {
                        update_app_config(|c| {
                            set_icon_pack(&mut c.theme_options, pack);
                        });
                        q.icon_pack_rev.update(|n| *n += 1);
                    })
                    .flex_1()
                    .p(px(14.0))
                    .rounded(px(8.0))
                    .bg(move || if active { t.accent() } else { t.control_bg() })
                    .border_1()
                    .border_color(move || {
                        if active {
                            t.accent_border()
                        } else {
                            t.control_border()
                        }
                    })
                    .gap(px(8.0))
                    .child(
                        text(title)
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || if active { t.accent_fg() } else { t.text() }),
                    )
                    .child(text(desc).text_size(px(12.0)).text_color(move || {
                        if active {
                            t.accent_fg()
                        } else {
                            t.text_secondary()
                        }
                    }))
                    .child(preview_strip(pack))
            };

            view()
                .flex_1()
                .p(px(18.0))
                .gap(px(14.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(flow_header(
                    t,
                    i::SPARKLES,
                    tr(m::IconPackPrompt_Title),
                    Some(SharedString::from(tr(m::IconPackPrompt_Subtitle))),
                    None,
                ))
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap(px(12.0))
                        .child(pack_card(
                            IconPack::Modern,
                            tr(m::ApplicationSettingsWindow_IconPackModern),
                            tr(m::IconPackPrompt_ModernDescription),
                        ))
                        .child(pack_card(
                            IconPack::Legacy,
                            tr(m::ApplicationSettingsWindow_IconPackLegacy),
                            tr(m::IconPackPrompt_LegacyDescription),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(tr(m::IconPackPrompt_ChangeLater))
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(flow_action_button(
                            t,
                            tr(m::AfterCaptureWindow_Continue),
                            ActionVariant::Primary,
                            true,
                            move || {
                                update_app_config(|c| c.show_icon_pack_prompt = false);
                                q.icon_pack_open.set(false);
                                crate::csharp_takeover::offer_once(store);
                            },
                        )),
                )
        })
}

/// The "Image files" filter of the pin to screen picker, the same five
/// types as GPUI's `image_file_types`.
pub(crate) fn pin_image_filter() -> nsh_core::file_dialog::FileFilter {
    nsh_core::file_dialog::FileFilter::new(
        format!(
            "{} (*.png, *.jpg, *.jpeg, *.jpe, *.jfif, *.gif, *.bmp)",
            sharex_nsh_ui::image_file_filter_label()
        ),
        ["png", "jpg", "jpeg", "jpe", "jfif", "gif", "bmp"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dont_show_print_settings_dialog_skips_the_dialog() {
        let mut cfg = sharex_core::settings::ApplicationConfig::default();
        assert!(!print_settings_dialog_skipped(&cfg, false));

        cfg.set_other(
            "DontShowPrintSettingsDialog",
            serde_json::Value::Bool(true),
        );
        assert!(print_settings_dialog_skipped(&cfg, false));
        // The Image print settings button in Application settings still opens it.
        assert!(!print_settings_dialog_skipped(&cfg, true));
    }

    /// Stand-ins for `lpr`, so nothing is printed.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_printed_image_is_deleted_and_an_unsent_one_is_kept() {
        let png = std::env::temp_dir().join(format!("sharex-print-test-{}.png", std::process::id()));
        for (program, sent) in [("true", true), ("false", false), ("sharex-no-such-lpr", false)] {
            std::fs::write(&png, b"png").unwrap();
            assert_eq!(spool_and_delete(std::process::Command::new(program), &png), sent, "{program}");
            assert_eq!(png.exists(), !sent, "{program}");
        }
        let _ = std::fs::remove_file(&png);
    }

    #[test]
    fn the_pin_picker_filters_to_image_files() {
        let f = pin_image_filter();
        assert!(f.name.starts_with("Image files"), "{}", f.name);
        assert!(f.matches(std::path::Path::new("a.PNG")));
        assert!(f.matches(std::path::Path::new("a.jfif")));
        assert!(!f.matches(std::path::Path::new("a.txt")));
    }

    #[test]
    fn quick_task_defaults_and_placeholder_resolve() {
        let placeholder = quick_task_name_placeholder(
            AfterCaptureTasks::CopyImageToClipboard | AfterCaptureTasks::SaveImageToFile,
            AfterUploadTasks::CopyURLToClipboard,
        );
        assert!(!placeholder.is_empty());

        let mut list = vec![HotkeyType::PrintScreen, HotkeyType::RectangleRegion, HotkeyType::ColorPicker];
        assert_eq!(toolbar_move_item(&mut list, 2, -1), Some(1));
        assert_eq!(list, vec![HotkeyType::PrintScreen, HotkeyType::ColorPicker, HotkeyType::RectangleRegion]);
        assert_eq!(toolbar_remove_at(&mut list, 1), Some(1));
        assert_eq!(list, vec![HotkeyType::PrintScreen, HotkeyType::RectangleRegion]);
    }

    #[test]
    fn pin_options_draft_round_trips_and_clamps() {
        let mut opts = PinToScreenOptions::default();
        opts.border_color = DColor(sharex_annotate::Rgba8 { r: 0x11, g: 0x22, b: 0x33, a: 255 });
        let mut draft = PinOptionsDraft::from_options(&opts);
        assert_eq!(draft.border_color, "#112233");
        draft.initial_scale = "9999".to_owned();
        draft.background_color = "#445566".to_owned();
        let saved = draft.to_options(&opts);
        assert_eq!(saved.initial_scale, 500);
        assert_eq!(saved.background_color.0.r, 0x44);
        assert_eq!(saved.background_color.0.g, 0x55);
        assert_eq!(saved.background_color.0.b, 0x66);
    }

    #[test]
    fn hotkey_icon_and_category_cover_all_categories() {
        let cats = toolbar_menu_categories();
        assert!(cats.contains(&HotkeyCategory::Upload));
        assert!(cats.contains(&HotkeyCategory::ScreenCapture));
        assert!(!hotkey_icon(HotkeyType::RectangleTransparent).is_empty());
        assert!(!hotkey_icon(HotkeyType::StopUploads).is_empty());
    }

    #[test]
    fn pin_to_screen_supports_multiple_windows_and_close_all() {
        use std::sync::Mutex;

        static RESULT: Mutex<Option<(usize, usize, usize, usize, bool)>> = Mutex::new(None);

        #[component]
        fn PinProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let c0 = store.quick.open_pin_count();

            pin_image(store, RgbaImage::new(32, 24));
            pin_image(store, RgbaImage::new(64, 48));
            pin_image(store, RgbaImage::new(16, 16));
            let c3 = store.quick.open_pin_count();
            let ids = store.quick.pin_ids.get_untracked();

            store.quick.close_pin(ids[1]);
            let c2 = store.quick.open_pin_count();
            let remaining_ok = store.quick.pin_ids.get_untracked() == vec![ids[0], ids[2]];

            store.run_hotkey_job(HotkeyType::PinToScreenCloseAll);
            let c_final = store.quick.open_pin_count();
            let empty_ok = remaining_ok && store.quick.pin_sessions.get_untracked().is_empty();

            *RESULT.lock().unwrap() = Some((c0, c3, c2, c_final, empty_ok));
            text("pin-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<PinProbe>(),
        ))
        .unwrap();
        app.wait_for("pin-probe-ready").unwrap();
        drop(app);
        let (c0, c3, c2, c_final, ok) = RESULT.lock().unwrap().take().unwrap();
        assert_eq!((c0, c3, c2, c_final), (0, 3, 2, 0));
        assert!(ok);
    }

    #[test]
    fn pin_options_target_only_originating_pin_and_ignore_closed_target() {
        use std::sync::Mutex;

        static CHECK: Mutex<Option<(i32, i32, i32, i32, i32, i32, i32, bool, bool)>> =
            Mutex::new(None);

        #[component]
        fn PinOptionsIsolationProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            pin_image(store, RgbaImage::new(32, 24));
            pin_image(store, RgbaImage::new(64, 48));
            let ids = store.quick.pin_ids.get_untracked();
            let (pin_a, pin_b) = (ids[0], ids[1]);

            // Give pin B distinct options so we can verify pin A edits never clobber pin B.
            store.quick.pin_sessions.update(|list| {
                if let Some(b) = list.iter_mut().find(|s| s.id == pin_b) {
                    b.options.initial_scale = 85;
                    b.options.initial_opacity = 70;
                }
            });

            // 1. Open options for pin A, edit scale/opacity, Save -> only pin A and pin_defaults change.
            store.quick.open_pin_options(pin_a);
            store.quick.pin_options_slot.update(|d| {
                d.initial_scale = "150".into();
                d.initial_opacity = "90".into();
            });
            store.quick.save_pin_options();

            let (a_scale, b_scale_after_a, b_opacity_after_a) =
                store.quick.pin_sessions.with(|list| {
                    let a = list.iter().find(|s| s.id == pin_a).unwrap();
                    let b = list.iter().find(|s| s.id == pin_b).unwrap();
                    (
                        a.options.initial_scale,
                        b.options.initial_scale,
                        b.options.initial_opacity,
                    )
                });

            // 2. Open options for pin A, close pin A BEFORE Save, then Save ->
            //    dialog closes, pin B stays untouched, and pin_defaults (future pins) stay unchanged.
            store.quick.open_pin_options(pin_a);
            store.quick.pin_options_slot.update(|d| {
                d.initial_scale = "200".into();
                d.initial_opacity = "40".into();
            });
            store.quick.close_pin(pin_a);
            let after_close_clean = store.quick.pin_ids.get_untracked() == vec![pin_b]
                && store.quick.pin_sessions.with(|l| l.len() == 1 && l[0].id == pin_b);
            store.quick.save_pin_options();

            let dialog_closed = !store.quick.pin_options_open.get_untracked()
                && store.quick.pin_options_target.get_untracked().is_none();
            let defaults_after_closed_save = store.quick.pin_defaults.get_untracked();
            let b_scale_after_closed_save = store.quick.pin_sessions.with(|list| {
                list.iter()
                    .find(|s| s.id == pin_b)
                    .unwrap()
                    .options
                    .initial_scale
            });

            // Pinning a new image C must use the unchanged pin_defaults (150/90), not 200/40.
            pin_image(store, RgbaImage::new(16, 16));
            let c_scale = store
                .quick
                .pin_sessions
                .with(|list| list.last().unwrap().options.initial_scale);

            store.quick.close_all_pins();
            let all_cleared = after_close_clean
                && store.quick.pin_ids.get_untracked().is_empty()
                && store.quick.pin_sessions.get_untracked().is_empty();

            *CHECK.lock().unwrap() = Some((
                a_scale,
                b_scale_after_a,
                b_opacity_after_a,
                b_scale_after_closed_save,
                defaults_after_closed_save.initial_scale,
                defaults_after_closed_save.initial_opacity,
                c_scale,
                dialog_closed,
                all_cleared,
            ));
            text("pin-options-isolation-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<PinOptionsIsolationProbe>(),
        ))
        .unwrap();
        app.wait_for("pin-options-isolation-ready").unwrap();
        drop(app);
        let (
            a_scale,
            b_scale_after_a,
            b_opacity_after_a,
            b_scale_after_closed_save,
            defaults_scale,
            defaults_opacity,
            c_scale,
            dialog_closed,
            all_cleared,
        ) = CHECK.lock().unwrap().take().unwrap();
        assert_eq!(a_scale, 150);
        assert_eq!(b_scale_after_a, 85);
        assert_eq!(b_opacity_after_a, 70);
        assert_eq!(b_scale_after_closed_save, 85);
        assert_eq!(defaults_scale, 150);
        assert_eq!(defaults_opacity, 90);
        assert_eq!(c_scale, 150);
        assert!(dialog_closed);
        assert!(all_cleared);
    }
}
