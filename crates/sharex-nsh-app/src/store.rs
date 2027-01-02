//! Reactive application state owned by the NSH shell.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use image::RgbaImage;
use nsh_core::{
    desktop::TrayStatus,
    element::{ImageSrc, desktop},
    
    prelude::*,
};
use sharex_annotate::EditorTool;
use sharex_capture::{PixelRect, Screenshot};
use sharex_core::{
    AfterCaptureTasks, AfterUploadTasks, HotkeyType, ImagePreviewLocation,
    ImagePreviewVisibility, TaskStatus, TaskViewMode, ThumbnailTitleLocation,
    ThumbnailViewClickAction,
    destinations_menu::DestinationSectionKind,
    drawing::DSize,
    files::is_image_file,
    name_parser::{NameParser, NameParserType},
    settings::{
        ApplicationConfig, HotkeySettings, HotkeysConfig, ImageCombinerOrientation, TaskSettings,
    },
};
use sharex_core::task_helpers::{ExistingFile, handle_exists_file};
use sharex_history::{
    AdvancedHistoryQuery, HistoryItem, HistoryPage, HistoryPageQuery, MediaFilter,
    timeline::{PendingUndo, UnifiedTimeline},
};
use sharex_l10n::{main as m, tr};
use sharex_nsh_editor::EditorSession;
use sharex_nsh_history::thumbs::ThumbService;
use sharex_nsh_photo_editor::PhotoSession;
use sharex_nsh_region::selection::{CaptureRegion, RectD};
use sharex_nsh_region::{RegionBackdrop, RegionOverlayOptions, RegionSelection, mask_region};
use sharex_nsh_ui::ShareXTheme;
use sharex_uploaders::{
    UploadersConfig,
    routes::{FileTypeRouteTable, RouteStore},
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::{
    capture_service,
    main_recent_tasks::{self, RecentTask, TrayRecentSettings},
    main_tasks_view::TaskFilter,
    tools_views::ActiveTool,
    updater_service,
};

/// Captured RGBA pixels shared without copying between the overlay image and the color sampler.
struct SharedRgba(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedRgba {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Active flyout panel anchored beside ShareX's left navigation panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlyoutPanel {
    Capture,
    Upload,
    Workflows,
    Tools,
    AfterCaptureTasks,
    AfterUploadTasks,
    Destinations,
    Debug,
}

/// Active expandable submenu inside the Capture flyout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureSubmenu {
    Window,
    Monitor,
    Delay,
}

/// Active right-hand view in the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    Tasks,
    ApplicationSettings,
    TaskSettings,
    HotkeySettings,
    DestinationSettings,
    CustomUploaderSettings,
    Tools,
    Stats,
    Debug,
    About,
}

/// Kind of item dragged over the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    Files,
    Text,
}

/// Where **Save image to file** saves a finished capture.
pub(crate) enum CaptureTarget {
    /// Under an automatic name in the screenshots folder, if the task is on.
    Automatic,
    /// Exactly here: the file exists action has been applied already.
    File(PathBuf),
    /// Nowhere, for this reason if it was to be saved. The other tasks still run, and use this file name.
    NotSaved { name: String, reason: Option<String> },
}

impl CaptureTarget {
    /// This file exists and is to be kept.
    pub(crate) fn kept(path: &std::path::Path) -> Self {
        Self::NotSaved {
            name: sharex_core::files::file_name(path),
            reason: Some("Save cancelled because file exists.".to_owned()),
        }
    }
}

/// A capture after its save tasks.
struct SavedCapture {
    name: String,
    /// The file that the other tasks use, if one was saved.
    path: Option<PathBuf>,
    /// Why there is no file.
    reason: Option<String>,
    error: Option<anyhow::Error>,
}

impl SavedCapture {
    fn save(&mut self, pending: &crate::flow_capture_upload::PendingCaptureSave, path: PathBuf) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        sharex_imaging::save_image_with_quality(&pending.img, &path, pending.task.image().image_jpeg_quality)?;
        *self = Self { name: sharex_core::files::file_name(&path), path: Some(path), reason: None, error: None };
        Ok(())
    }
}

/// One captured or uploaded item shown in the Task List / Thumbnail Grid.
#[derive(Clone)]
pub struct CaptureEntry {
    pub id: u64,
    pub label: String,
    pub dimensions: String,
    pub status: String,
    pub task_status: TaskStatus,
    pub path: Option<String>,
    pub url: Option<String>,
    pub shortened_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub deletion_url: Option<String>,
    pub thumbnail_file: Option<String>,
    pub error: Option<String>,
    pub host: String,
    pub data_kind: sharex_uploaders::DataKind,
    pub started: chrono::DateTime<chrono::Local>,
    pub progress: Option<sharex_uploaders::Progress>,
    pub upload_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub downloading: bool,
    pub upload_result: Option<sharex_uploaders::UploadResult>,
    pub image_preview: Option<(ImageSrc, u32, u32)>,
}

pub(crate) const HISTORY_ID_BIT: u64 = 1 << 63;

/// The outer bounds to restore the main window to when it opens: each half the matching
/// remember setting asks for (`MainFormPosition`, `MainFormSize`) over the bounds it opened
/// with, so the other half keeps the centered default. `None` when nothing is remembered or
/// saved yet. Like C#, the empty position (0, 0) is no position. A saved size is capped so a
/// corrupt config cannot open a window larger than any display.
pub(crate) fn main_window_restore_bounds(
    config: &ApplicationConfig,
    current: (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    const MAX_SIZE: i32 = 16384;
    let (mut x, mut y, mut width, mut height) = current;
    let mut restore = false;
    let position = config.main_form_position;
    if config.remember_main_form_position && (position.x != 0 || position.y != 0) {
        (x, y) = (position.x, position.y);
        restore = true;
    }
    let saved = config.main_form_size;
    if config.remember_main_form_size && saved.width > 0 && saved.height > 0 {
        width = saved.width.min(MAX_SIZE);
        height = saved.height.min(MAX_SIZE);
        restore = true;
    }
    restore.then_some((x, y, width, height))
}

/// Writes the main window's normal bounds (x, y, width, height) into the settings each
/// remember setting asks for. Returns whether anything changed.
fn apply_main_window_bounds(config: &mut ApplicationConfig, bounds: (i32, i32, i32, i32)) -> bool {
    let (x, y, width, height) = bounds;
    let mut changed = false;
    if config.remember_main_form_position
        && (config.main_form_position.x != x || config.main_form_position.y != y)
    {
        config.main_form_position = sharex_core::drawing::DPoint { x, y };
        changed = true;
    }
    if config.remember_main_form_size
        && width > 0
        && height > 0
        && (config.main_form_size.width != width || config.main_form_size.height != height)
    {
        config.main_form_size = DSize { width, height };
        changed = true;
    }
    changed
}

/// `AdvancedSettings.EarlyCopyURL` ("Copy URL before upload"): the callback an uploader
/// that knows the result URL beforehand (FTP, SFTP, S3, Google Cloud Storage, Azure
/// Storage) calls before sending the file, copying that URL to the clipboard at once.
/// Like C# `WorkerTask`, it is only wired when the after upload job copies the URL.
fn early_copy_url(task: &TaskSettings) -> Option<Arc<dyn Fn(&str) + Send + Sync>> {
    (task
        .after_upload_job
        .contains(AfterUploadTasks::CopyURLToClipboard)
        && task.advanced().early_copy_url)
        .then(|| {
            Arc::new(|url: &str| {
                if let Err(err) = sharex_core::clipboard::copy_text(url) {
                    log::warn!("failed to copy upload URL to clipboard early: {err}");
                }
            }) as Arc<dyn Fn(&str) + Send + Sync>
        })
}

/// The task's saved directory indexer settings (`ToolsSettings.IndexerSettings`, kept
/// untyped in `tools().other` when a C# settings backup is imported), mapped onto
/// `IndexerSettings` with the default standing in for any missing or mistyped field,
/// as C# `UploadManager.IndexFolder` passes the task's settings to the indexer. The
/// application binary-units setting is applied on top, like C# `IndexFolder` does.
fn task_indexer_settings(
    task: &TaskSettings,
    binary_units: bool,
) -> sharex_tools::directory_indexer::IndexerSettings {
    use sharex_tools::directory_indexer::{IndexerOutput, IndexerSettings};

    let mut settings = IndexerSettings {
        binary_units,
        ..Default::default()
    };
    let tools = task.tools();
    let Some(saved) = tools
        .other
        .get("IndexerSettings")
        .and_then(|value| value.as_object())
    else {
        return settings;
    };
    let bool_field = |name: &str, slot: &mut bool| {
        if let Some(value) = saved.get(name).and_then(|value| value.as_bool()) {
            *slot = value;
        }
    };
    let string_field = |name: &str, slot: &mut String| {
        if let Some(value) = saved.get(name).and_then(|value| value.as_str()) {
            *slot = value.to_owned();
        }
    };
    match saved.get("Output").and_then(|value| value.as_str()) {
        Some("Txt") => settings.output = IndexerOutput::Txt,
        Some("Html") => settings.output = IndexerOutput::Html,
        Some("Xml") => settings.output = IndexerOutput::Xml,
        Some("Json") => settings.output = IndexerOutput::Json,
        _ => {}
    }
    bool_field("SkipHiddenFolders", &mut settings.skip_hidden_folders);
    bool_field("SkipHiddenFiles", &mut settings.skip_hidden_files);
    bool_field("SkipFiles", &mut settings.skip_files);
    if let Some(value) = saved.get("MaxDepthLevel").and_then(|value| value.as_i64()) {
        settings.max_depth_level = value.clamp(0, i64::from(i32::MAX)) as i32;
    }
    bool_field("ShowSizeInfo", &mut settings.show_size_info);
    bool_field("AddFooter", &mut settings.add_footer);
    string_field("IndentationText", &mut settings.indentation_text);
    bool_field(
        "AddEmptyLineAfterFolders",
        &mut settings.add_empty_line_after_folders,
    );
    bool_field("UseCustomCSSFile", &mut settings.use_custom_css_file);
    bool_field("DisplayPath", &mut settings.display_path);
    bool_field("DisplayPathLimited", &mut settings.display_path_limited);
    string_field("CustomCSSFilePath", &mut settings.custom_css_file_path);
    bool_field("UseAttribute", &mut settings.use_attribute);
    bool_field("CreateParseableJson", &mut settings.create_parseable_json);
    settings
}

/// The name a file upload is sent under: the original file name, or the task's name
/// pattern when `FileUploadUseNamePattern` is on (C# `WorkerTask` renames the upload
/// the same way, keeping the original extension). The auto increment number advances
/// in the saved application config, as `TaskHelpers.GetFileName` advances it.
fn file_upload_name(path: &std::path::Path, task: &TaskSettings) -> String {
    if !task.upload().file_upload_use_name_pattern {
        return original_file_name(path);
    }
    // Keep multi-part extensions configured in the route table (such as tar.gz)
    // on the uploaded name; destination routing uses the original file name.
    let extension = crate::store_settings::open_route_store()
        .extension_to_keep(&original_file_name(path));
    let mut name = None;
    crate::store_settings::update_app_config(|config| {
        name = Some(pattern_file_upload_name(path, task, config, &extension));
    });
    // Headless mode saves no config, so name from the defaults there.
    name.unwrap_or_else(|| {
        pattern_file_upload_name(
            path,
            task,
            &mut crate::store_settings::load_app_config(),
            &extension,
        )
    })
}

/// `AdvancedSettings.TextTaskSaveAsFile` ("Save text as file"): C# `WorkerTask.DoTextJobs`
/// writes the text into the screenshots folder before uploading it, so a clipboard or
/// dialog text upload also leaves a local copy. An existing file is never overwritten.
fn text_task_output_dir(config: &ApplicationConfig, task: &TaskSettings) -> PathBuf {
    capture_service::screenshots_dir_for(config, task, None)
}

fn save_text_task_file(
    task: &TaskSettings,
    dir: &std::path::Path,
    name: &str,
    text: &str,
) -> Option<PathBuf> {
    use std::io::Write as _;
    if !task.advanced().text_task_save_as_file {
        return None;
    }
    if let Err(err) = std::fs::create_dir_all(dir) {
        log::warn!("failed to create screenshots folder for text task: {err}");
        return None;
    }
    let requested = dir.join(name);
    let (path, mut file) = loop {
        let candidate = sharex_core::task_helpers::unique_file_path(&requested);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && candidate.exists() => {
                continue;
            }
            Err(err) => {
                log::warn!("failed to save text task file {}: {err}", candidate.display());
                return None;
            }
        }
    };
    let result = file.write_all(text.as_bytes());
    drop(file);
    match result {
        Ok(()) => Some(path),
        Err(err) => {
            let _ = std::fs::remove_file(&path);
            log::warn!("failed to save text task file {}: {err}", path.display());
            None
        }
    }
}

fn original_file_name(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("upload.bin")
        .to_owned()
}

fn pattern_file_upload_name(
    path: &std::path::Path,
    task: &TaskSettings,
    config: &mut sharex_core::settings::ApplicationConfig,
    extension: &str,
) -> String {
    if !task.upload().file_upload_use_name_pattern {
        return original_file_name(path);
    }
    let name = sharex_core::task_helpers::get_file_name(
        config,
        task,
        Some(extension),
        &sharex_core::task_helpers::TaskMetadata::default(),
    );
    // An empty pattern leaves only the extension, which is no name at all.
    if name.is_empty() || (!extension.is_empty() && name == format!(".{extension}")) {
        original_file_name(path)
    } else {
        name
    }
}

fn history_capture_entry(item: &HistoryItem) -> CaptureEntry {
    let optional = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let data_kind = if item.kind.eq_ignore_ascii_case("Text") {
        sharex_uploaders::DataKind::Text
    } else if item.kind.eq_ignore_ascii_case("Image") {
        sharex_uploaders::DataKind::Image
    } else {
        sharex_uploaders::DataKind::File
    };
    CaptureEntry {
        id: HISTORY_ID_BIT | item.id as u64,
        label: item.file_name.clone(),
        dimensions: item.kind.clone(),
        status: tr(m::TaskListView_History).to_owned(),
        task_status: TaskStatus::History,
        path: optional(&item.file_path),
        url: optional(&item.url),
        shortened_url: optional(&item.shortened_url),
        thumbnail_url: optional(&item.thumbnail_url),
        deletion_url: optional(&item.deletion_url),
        thumbnail_file: None,
        error: None,
        host: item.host.clone(),
        data_kind,
        started: item
            .date_time
            .map(|date| date.with_timezone(&chrono::Local))
            .unwrap_or_else(|| chrono::DateTime::UNIX_EPOCH.with_timezone(&chrono::Local)),
        progress: None,
        upload_cancel: None,
        downloading: false,
        upload_result: None,
        image_preview: None,
    }
}

impl PartialEq for CaptureEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.dimensions == other.dimensions
            && self.status == other.status
            && self.task_status == other.task_status
            && self.path == other.path
            && self.url == other.url
            && self.shortened_url == other.shortened_url
            && self.thumbnail_url == other.thumbnail_url
            && self.deletion_url == other.deletion_url
            && self.thumbnail_file == other.thumbnail_file
            && self.error == other.error
            && self.host == other.host
            && self.started == other.started
            && self.downloading == other.downloading
            && self.image_preview.is_some() == other.image_preview.is_some()
    }
}

/// Pending `.sxcu` custom uploader import awaiting user confirmation (`TaskHelpers.ImportCustomUploader`).
#[derive(Clone, Debug)]
pub struct SxcuImportPending {
    pub path: PathBuf,
    pub item: sharex_uploaders::CustomUploaderItem,
    pub label: String,
    pub destinations: Option<String>,
}

impl PartialEq for SxcuImportPending {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.label == other.label && self.destinations == other.destinations
    }
}

/// Strip control and bidirectional override characters from a host name before displaying it.
fn sanitize_sxcu_host(url: &str) -> String {
    let url = url.trim();
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let is_hidden = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            )
    };
    host.chars()
        .filter(|&c| !is_hidden(c))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Display label for `.sxcu` import confirmation: `Name (host)` when host adds clarity.
pub fn custom_uploader_import_label(item: &sharex_uploaders::CustomUploaderItem) -> String {
    let name = item.display_name();
    let host = sanitize_sxcu_host(&item.request_url);
    if item.name.is_empty() || host.is_empty() || name.eq_ignore_ascii_case(&host) {
        name
    } else {
        format!("{name} ({host})")
    }
}

/// Slash-joined list of destination types for a custom uploader (`images/texts/files/urls`).
pub fn custom_uploader_destinations_text(
    dest: sharex_uploaders::custom::CustomUploaderDestinationType,
) -> Option<String> {
    use sharex_uploaders::custom::CustomUploaderDestinationType as D;
    let mut list: Vec<&str> = Vec::new();
    if dest.contains(D::ImageUploader) {
        list.push("images");
    }
    if dest.contains(D::TextUploader) {
        list.push("texts");
    }
    if dest.contains(D::FileUploader) {
        list.push("files");
    }
    if dest.contains(D::URLShortener) || dest.contains(D::URLSharingService) {
        list.push("urls");
    }
    (!list.is_empty()).then(|| list.join("/"))
}

pub(crate) fn is_sxcu_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sxcu"))
}

/// Reactive UI state for ShareX-Canary's silent background updater and About status block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateUiState {
    Idle,
    Checking,
    Downloading { version: String },
    ReadyToRestart { version: String, is_installer: bool },
    Applying { version: String, is_installer: bool },
    AvailableNotifyOnly {
        version: String,
        staging_error: Option<String>,
    },
    UpToDate,
    Failed,
    RateLimited { until: chrono::DateTime<chrono::Utc> },
    ApplyFailed,
}

/// Background update worker events streamed to the root-owned UI poller.
pub(crate) enum UpdateBgEvent {
    Downloading(updater_service::Release),
    ReadyToRestart(updater_service::Release, updater_service::StagedUpdate),
    AvailableNotifyOnly {
        release: updater_service::Release,
        staging_error: Option<String>,
    },
    UpToDate,
    Failed,
    RateLimited(chrono::DateTime<chrono::Utc>),
}

/// Whether to open the icon question at startup: only for someone who has been through the welcome screen, which has
/// an icon choice of its own and turns the question off as it closes, as in C# `Program.cs`.
pub(crate) fn asks_for_icons(config: &ApplicationConfig) -> bool {
    config.show_icon_pack_prompt && !config.show_start_screen
}

/// Single owner of ShareX-Canary's UI state.
#[derive(Clone, Copy)]
pub struct AppStore {
    pub app_owner: Option<nsh_core::element::Owner>,
    pub theme: ShareXTheme,
    pub active_flyout: Signal<Option<FlyoutPanel>>,
    pub main_view: Signal<MainView>,
    pub view_mode: Signal<TaskViewMode>,
    pub entries: Signal<Vec<CaptureEntry>>,
    pub history_items: Signal<Vec<HistoryItem>>,
    pub history_load_error: Signal<Option<(String, String)>>,
    pub history_loading: Signal<bool>,
    pub history_total: Signal<usize>,
    pub grid_preview_open: Signal<bool>,
    pub uploaded_only: Signal<bool>,
    pub favorites_only: Signal<bool>,
    pub advanced_filters: Signal<AdvancedHistoryQuery>,
    pub pending_undo: Signal<Option<PendingUndo>>,
    pub history_mutating: Signal<bool>,
    pub stats_items: Signal<Vec<HistoryItem>>,
    pub stats_loading: Signal<bool>,
    pub thumb_rev: Signal<u64>,
    pub thumbs: Stored<ThumbService>,
    history_timeline: Stored<RefCell<UnifiedTimeline>>,
    history_query_gen: Signal<u64>,
    history_applied_query: Signal<HistoryPageQuery>,
    history_requested_query: Signal<HistoryPageQuery>,
    history_owner: Owner,
    history_db_enabled: bool,
    history_path: Stored<PathBuf>,
    history_links: Stored<RefCell<std::collections::HashMap<u64, i64>>>,
    recent_bootstrap: Signal<Vec<u64>>,
    pub history_settings: Signal<sharex_core::settings::HistorySettings>,
    pub image_history_settings: Signal<sharex_core::settings::ImageHistorySettings>,
    pub next_id: Signal<u64>,
    pub selected_task_ids: Signal<Vec<u64>>,
    pub selection_anchor: Signal<Option<u64>>,
    pub task_search_query: Signal<String>,
    pub task_filter: Signal<TaskFilter>,
    pub show_task_bar: Signal<bool>,
    pub show_columns: Signal<bool>,
    pub task_list_column_widths: Signal<Vec<i32>>,
    pub image_preview_visibility: Signal<ImagePreviewVisibility>,
    pub image_preview_location: Signal<ImagePreviewLocation>,
    pub image_preview_width: Signal<i32>,
    pub image_preview_height: Signal<i32>,
    pub thumbnail_size: Signal<DSize>,
    pub thumbnail_title_location: Signal<ThumbnailTitleLocation>,
    /// `ShowThumbnailTitle`: whether thumbnail cards show their title bar. Whoever saves
    /// `ApplicationConfig.json` with another value sets it.
    pub show_thumbnail_title: Signal<bool>,
    /// The message of an import or a reset, until the Backup & reset page built after it shows it.
    pub settings_restored: Signal<Option<String>>,
    /// `ShowMostRecentTaskFirst`: whether the task list shows the newest task first.
    /// Whoever saves `ApplicationConfig.json` with another value calls `set_most_recent_task_first`.
    pub show_most_recent_task_first: Signal<bool>,
    pub thumbnail_click_action: Signal<ThumbnailViewClickAction>,
    pub binary_units: Signal<bool>,
    pub drop_overlay_kind: Signal<Option<DropKind>>,
    pub combine_drag_source: Signal<Option<u64>>,
    pub combine_drag_target: Signal<Option<u64>>,
    pub combine_drag_zone: Signal<Option<ImageCombinerOrientation>>,
    pub always_on_top: Signal<bool>,
    pub pending_clear: Signal<Vec<u64>>,
    hidden_history: Stored<RefCell<std::collections::HashSet<i64>>>,
    pub start_screen_open: Signal<bool>,
    pub delete_confirm_open: Signal<bool>,
    pub delete_confirm_ids: Signal<Vec<u64>>,
    /// A file to delete that may have no task row (the toast's Delete file); the ids are ignored then.
    pub delete_confirm_file: Signal<Option<PathBuf>>,
    pub delete_confirm_dont_remind: Signal<bool>,
    pub delete_remote_confirm_open: Signal<bool>,
    pub delete_remote_url: Signal<Option<String>>,
    pub recent_tasks: Signal<Vec<RecentTask>>,
    /// The tray menu's `Recent items` settings. Whoever saves `ApplicationConfig.json` with other values sets it.
    pub tray_recent: Signal<TrayRecentSettings>,
    /// `ShowTray`: whether the tray icon is shown. Whoever saves `ApplicationConfig.json` with another value sets it.
    pub show_tray: Signal<bool>,
    /// `UseWhiteShareXIcon`: the white tray icon instead of the colored logo. Whoever saves
    /// `ApplicationConfig.json` with another value sets it.
    pub use_white_share_x_icon: Signal<bool>,
    /// `TrayAutoExpandCaptureMenu`: the tray menu lists the capture items expanded instead of
    /// under a Capture submenu. Whoever saves `ApplicationConfig.json` with another value sets it.
    pub tray_auto_expand_capture_menu: Signal<bool>,
    /// `SilentRun` as it was at startup. Changing it later applies to the next start.
    pub(crate) silent_run: bool,
    pub registered_hotkeys: Signal<Vec<usize>>,
    pub failed_hotkeys: Signal<Vec<usize>>,
    pub failed_hotkey_reasons: Signal<std::collections::BTreeMap<usize, String>>,
    pub after_capture: Signal<AfterCaptureTasks>,
    pub after_upload: Signal<AfterUploadTasks>,
    pub status_line: Signal<String>,
    pub about_update_disabled: Signal<bool>,
    pub region_open: Signal<bool>,
    pub omasnap_in_flight: Signal<bool>,
    /// Captures waiting on a delay or a window before they take their picture.
    captures_waiting: Signal<u32>,
    pub region_backdrop: Signal<Option<RegionBackdrop>>,
    pub region_options: Signal<RegionOverlayOptions>,
    pub region_select_callback: Stored<RefCell<Option<Box<dyn FnOnce(sharex_capture::PixelRect)>>>>,
    pub main_window_open: Signal<bool>,
    pub main_window_ref: Stored<RefCell<Option<desktop::WindowRef>>>,
    /// The main window's normal bounds (x, y, width, height) as last reported, for
    /// `RememberMainFormPosition` and `RememberMainFormSize`.
    pub main_window_bounds: Stored<RefCell<Option<(i32, i32, i32, i32)>>>,
    pub history_started: Stored<std::cell::Cell<bool>>,
    pub reclaim_gen: Stored<std::cell::Cell<u64>>,
    pub restart_fx_active: Signal<bool>,
    pub(crate) restart_fx_state: Signal<crate::update_fx::UpdateBeamState>,
    pub(crate) restart_fx_gen: Signal<u64>,
    pub(crate) restart_fx_on_complete: Stored<RefCell<Option<Box<dyn FnOnce()>>>>,
    pub pending_screenshot: Stored<Option<Screenshot>>,
    pub latest_captured_image: Stored<RefCell<Option<RgbaImage>>>,
    pub editor_open: Signal<bool>,
    pub editor_session: Stored<RefCell<Option<EditorSession>>>,
    pub editor_rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    pub editor_tool: Signal<EditorTool>,
    pub photo_open: Signal<bool>,
    pub photo_session: Stored<RefCell<Option<PhotoSession>>>,
    pub photo_rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    pub photo_layers: Signal<Vec<(String, bool)>>,
    pub active_tool: Signal<ActiveTool>,
    pub hotkeys: Signal<Vec<HotkeySettings>>,
    pub image_dest: Signal<String>,
    pub text_dest: Signal<String>,
    pub file_dest: Signal<String>,
    pub route_store: Stored<Arc<RouteStore>>,
    pub routes_rev: Signal<u64>,
    sandbox_destination_uploaders: Stored<Option<UploadersConfig>>,
    pub shortener_dest: Signal<String>,
    /// The image and text tasks' file destination, used when their destination is "FileUploader".
    pub image_file_dest: Signal<String>,
    pub text_file_dest: Signal<String>,
    pub sharing_dest: Signal<String>,
    /// The Destinations flyout's open category, like the GPUI app's submenus.
    pub dest_section_open: Signal<Option<DestinationSectionKind>>,
    /// `ApplicationConfig.WorkflowsOnlyShowEdited`.
    pub workflows_only_edited: Signal<bool>,
    pub disable_upload: Signal<bool>,
    pub show_cursor: Signal<bool>,
    pub screenshot_delay: Signal<f64>,
    pub screenshot_delay_just_once: Signal<bool>,
    pub selected_image_effect_preset: Signal<i32>,
    pub image_effect_presets: Signal<Vec<String>>,
    pub hidden_tools: Signal<Vec<String>>,
    pub disable_hotkeys: Signal<bool>,
    /// True while Hotkey settings is actively recording a new shortcut, suspending global hooks.
    pub hotkeys_suspended: Signal<bool>,
    pub capture_submenu: Signal<Option<CaptureSubmenu>>,
    pub after_capture_presets_open: Signal<bool>,
    pub tools_editing: Signal<bool>,
    /// The rectangles of the last region capture; several after a multi region capture.
    pub last_region: Stored<RefCell<Vec<PixelRect>>>,
    pub pending_task: Stored<RefCell<Option<TaskSettings>>>,
    pub editing_task: Stored<RefCell<Option<TaskSettings>>>,
    pub update_status: Signal<String>,
    pub update_ui_state: Signal<UpdateUiState>,
    pub update_dialog_open: Signal<bool>,
    pub recording_exit_confirm_open: Signal<bool>,
    pub csharp_takeover_modal: Signal<crate::csharp_takeover::TakeoverModal>,
    pub sxcu_import_pending: Signal<Option<SxcuImportPending>>,
    pub available_update: Stored<RefCell<Option<updater_service::Release>>>,
    pub staged_update: Stored<RefCell<Option<updater_service::StagedUpdate>>>,
    pub update_ready_version: Signal<Option<String>>,
    pub(crate) update_schedule_generation: Stored<std::cell::Cell<u64>>,
    pub flow: crate::flow_capture_upload::FlowHub,
    pub quick: crate::flow_quick_actions::QuickHub,
    pub tools: crate::tool_windows::ToolHub,
    pub screen_record_setup: Signal<crate::screen_recording::SetupBarState>,
    pub screen_record_window: Signal<crate::screen_recording::RecordWindowState>,
    pub screen_record_backend: Stored<RefCell<Option<Box<dyn sharex_record::RecorderBackend>>>>,
}

struct HistoryMutation(Signal<bool>);

impl Drop for HistoryMutation {
    fn drop(&mut self) {
        self.0.try_set(false);
    }
}

fn history_worker_result<T, E: std::fmt::Display>(
    result: Result<Result<T, E>, impl std::fmt::Display>,
) -> Result<T, String> {
    result.map_err(|error| error.to_string())?.map_err(|error| error.to_string())
}

/// Keeps a saved capture's preview in the completion UI, outside the task list.
fn with_preview(mut entry: CaptureEntry, capture_preview: Option<RgbaImage>) -> CaptureEntry {
    if let Some(preview) = capture_preview {
        let (width, height) = preview.dimensions();
        entry.image_preview = Some((ImageSrc::rgba(width, height, preview.into_raw()), width, height));
    }
    entry
}

/// Entry carrying the fresh upload result, for expanding the After upload clipboard and open URL formats.
/// The stored entry only gains its URLs further down `apply_clipboard_and_after_upload`, after copy and open.
pub(crate) fn after_upload_format_entry(
    entry: Option<CaptureEntry>,
    result: &sharex_uploaders::UploadResult,
    final_short: &str,
    url: &str,
) -> CaptureEntry {
    let mut entry = entry.unwrap_or_else(|| CaptureEntry {
        id: 0,
        label: String::new(),
        dimensions: String::new(),
        status: String::new(),
        task_status: TaskStatus::Completed,
        path: None,
        url: None,
        shortened_url: None,
        thumbnail_url: None,
        deletion_url: None,
        thumbnail_file: None,
        error: None,
        host: String::new(),
        data_kind: sharex_uploaders::DataKind::File,
        started: chrono::Local::now(),
        progress: None,
        upload_cancel: None,
        downloading: false,
        upload_result: None,
        image_preview: None,
    });
    entry.url = Some(if result.url.is_empty() { url.to_owned() } else { result.url.clone() });
    entry.shortened_url = (!final_short.is_empty()).then(|| final_short.to_owned());
    entry.thumbnail_url = (!result.thumbnail_url.is_empty()).then(|| result.thumbnail_url.clone());
    entry.deletion_url = (!result.deletion_url.is_empty()).then(|| result.deletion_url.clone());
    entry
}

/// Expand an After upload format (`ClipboardContentFormat`, `OpenURLFormat`); an empty format keeps the plain result link.
pub(crate) fn apply_after_upload_format(format: &str, entry: &CaptureEntry) -> String {
    if format.trim().is_empty() {
        return entry
            .shortened_url
            .clone()
            .filter(|url| !url.is_empty())
            .or_else(|| entry.url.clone())
            .unwrap_or_default();
    }
    let mut parser = NameParser::new(NameParserType::Default);
    // Formats can come from imported settings: never read local files for them.
    parser.allow_file_read = false;
    crate::main_task_menu::upload_info(&mut parser, format, entry)
}

impl AppStore {
    pub fn with_history(load_db: bool) -> Self {
        let load_db = load_db && !capture_service::history_is_sandboxed();
        let mut initial = Vec::new();
        let mut next = 1u64;
        let (app_cfg, hk_cfg) = if load_db {
            let dir = capture_service::history_db_path()
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let mut app: ApplicationConfig =
                sharex_core::settings::load(&dir.join("ApplicationConfig.json"), None);
            sharex_core::settings::compat::upgrade_ocr_service_links(&mut app.default_task_settings);
            sharex_core::settings::compat::upgrade_task_order(&mut app);
            let mut hk: HotkeysConfig =
                sharex_core::settings::load(&dir.join("HotkeysConfig.json"), None);
            for h in &mut hk.hotkeys {
                sharex_core::settings::compat::upgrade_ocr_service_links(&mut h.task_settings);
            }
            (app, hk)
        } else {
            (ApplicationConfig::default(), HotkeysConfig::default())
        };
        let recent_list = if load_db && app_cfg.recent_tasks_save {
            main_recent_tasks::load_from_config(&app_cfg)
        } else {
            Vec::new()
        };
        if load_db && app_cfg.recent_tasks_save && app_cfg.recent_tasks_show_in_main_window && !recent_list.is_empty() {
            for rt in recent_list.iter().rev() {
                initial.push(rt.to_history_entry(next));
                next += 1;
            }
        }
        let bootstrap_ids = initial.iter().map(|entry| entry.id).collect();
        let dt = &app_cfg.default_task_settings;
        let quick = crate::flow_quick_actions::QuickHub::new();
        if load_db && !crate::store_settings::headless() && asks_for_icons(&app_cfg) {
            quick.icon_pack_open.set(true);
        }
        let current_owner = nsh_core::element::Owner::current();
        let app_owner = current_owner.is_live().then_some(current_owner);
        Self {
            app_owner,
            theme: ShareXTheme::new(true),
            active_flyout: signal(None),
            main_view: signal(MainView::Tasks),
            view_mode: signal(app_cfg.task_view_mode),
            entries: signal(initial),
            history_items: signal(Vec::new()),
            history_load_error: signal(None),
            history_loading: signal(load_db),
            history_total: signal(0),
            grid_preview_open: signal(false),
            uploaded_only: signal(false),
            favorites_only: signal(false),
            advanced_filters: signal(AdvancedHistoryQuery::default()),
            pending_undo: signal(None),
            history_mutating: signal(false),
            stats_items: signal(Vec::new()),
            stats_loading: signal(false),
            thumb_rev: signal(0),
            thumbs: stored(ThumbService::default()),
            history_timeline: stored(RefCell::new(UnifiedTimeline::default())),
            history_query_gen: signal(0),
            history_applied_query: signal(HistoryPageQuery::default()),
            history_requested_query: signal(HistoryPageQuery::default()),
            history_owner: Owner::current(),
            history_db_enabled: load_db,
            history_path: stored(capture_service::history_db_path()),
            history_links: stored(RefCell::new(Default::default())),
            recent_bootstrap: signal(bootstrap_ids),
            history_settings: signal(app_cfg.history_settings.clone()),
            image_history_settings: signal(app_cfg.image_history_settings.clone()),
            next_id: signal(next),
            selected_task_ids: signal(Vec::new()),
            selection_anchor: signal(None),
            task_search_query: signal(String::new()),
            task_filter: signal(TaskFilter::All),
            show_task_bar: signal(app_cfg.show_task_bar),
            show_columns: signal(app_cfg.show_columns),
            task_list_column_widths: signal(app_cfg.task_list_view_column_widths.clone()),
            image_preview_visibility: signal(app_cfg.image_preview),
            image_preview_location: signal(app_cfg.image_preview_location),
            image_preview_width: signal(app_cfg.image_preview_width),
            image_preview_height: signal(app_cfg.image_preview_height),
            thumbnail_size: signal(app_cfg.thumbnail_size),
            thumbnail_title_location: signal(app_cfg.thumbnail_title_location),
            show_thumbnail_title: signal(app_cfg.show_thumbnail_title),
            settings_restored: signal(None),
            show_most_recent_task_first: signal(app_cfg.show_most_recent_task_first),
            thumbnail_click_action: signal(app_cfg.thumbnail_click_action),
            binary_units: signal(app_cfg.binary_units),
            drop_overlay_kind: signal(None),
            combine_drag_source: signal(None),
            combine_drag_target: signal(None),
            combine_drag_zone: signal(None),
            always_on_top: signal(false),
            pending_clear: signal(Vec::new()),
            hidden_history: stored(RefCell::new(Default::default())),
            start_screen_open: signal(load_db && app_cfg.show_start_screen),
            delete_confirm_open: signal(false),
            delete_confirm_ids: signal(Vec::new()),
            delete_confirm_file: signal(None),
            delete_confirm_dont_remind: signal(false),
            delete_remote_confirm_open: signal(false),
            delete_remote_url: signal(None),
            recent_tasks: signal(recent_list),
            tray_recent: signal(TrayRecentSettings::from(&app_cfg)),
            show_tray: signal(app_cfg.show_tray),
            use_white_share_x_icon: signal(app_cfg.use_white_share_x_icon),
            tray_auto_expand_capture_menu: signal(app_cfg.tray_auto_expand_capture_menu),
            silent_run: app_cfg.silent_run,
            registered_hotkeys: signal(Vec::new()),
            failed_hotkeys: signal(Vec::new()),
            failed_hotkey_reasons: signal(std::collections::BTreeMap::new()),
            after_capture: signal(dt.after_capture_job),
            after_upload: signal(dt.after_upload_job),
            status_line: signal(tr(m::AutoCaptureWindow_Ready).to_owned()),
            about_update_disabled: signal(false),
            region_open: signal(false),
            omasnap_in_flight: signal(false),
            captures_waiting: signal(0),
            region_backdrop: signal(None),
            region_options: signal(RegionOverlayOptions::default()),
            region_select_callback: stored(RefCell::new(None)),
            main_window_open: signal(true),
            main_window_ref: stored(RefCell::new(None)),
            main_window_bounds: stored(RefCell::new(None)),
            history_started: stored(std::cell::Cell::new(false)),
            reclaim_gen: stored(std::cell::Cell::new(0)),
            restart_fx_active: signal(false),
            restart_fx_state: signal(crate::update_fx::UpdateBeamState::default()),
            restart_fx_gen: signal(0),
            restart_fx_on_complete: stored(RefCell::new(None)),
            pending_screenshot: stored(None),
            latest_captured_image: stored(RefCell::new(None)),
            editor_open: signal(false),
            editor_session: stored(RefCell::new(None)),
            editor_rendered: signal(None),
            editor_tool: signal(EditorTool::Rectangle),
            photo_open: signal(false),
            photo_session: stored(RefCell::new(None)),
            photo_rendered: signal(None),
            photo_layers: signal(Vec::new()),
            active_tool: signal(ActiveTool::QrCode),
            hotkeys: signal(hk_cfg.hotkeys),
            image_dest: signal(dt.image_destination.clone()),
            text_dest: signal(dt.text_destination.clone()),
            file_dest: signal(dt.file_destination.clone()),
            route_store: stored(if crate::store_settings::headless() {
                // Headless sessions keep their own routes and never load the installed profile.
                Arc::new(RouteStore::load(PathBuf::new(), true))
            } else {
                crate::store_settings::open_route_store()
            }),
            routes_rev: signal(0),
            sandbox_destination_uploaders: stored(None),
            shortener_dest: signal(dt.url_shortener_destination.clone()),
            image_file_dest: signal(dt.image_file_destination.clone()),
            text_file_dest: signal(dt.text_file_destination.clone()),
            sharing_dest: signal(dt.url_sharing_service_destination.clone()),
            dest_section_open: signal(None),
            workflows_only_edited: signal(app_cfg.workflows_only_show_edited),
            disable_upload: signal(app_cfg.disable_upload),
            show_cursor: signal(dt.capture().show_cursor),
            screenshot_delay: signal(dt.capture().screenshot_delay),
            screenshot_delay_just_once: signal(app_cfg.screenshot_delay_just_once),
            selected_image_effect_preset: signal(dt.image().selected_image_effect_preset),
            image_effect_presets: signal(
                dt.image()
                    .image_effect_presets
                    .iter()
                    .map(|p| p.display_name().to_string())
                    .collect(),
            ),
            hidden_tools: signal(app_cfg.hidden_tools),
            disable_hotkeys: signal(app_cfg.disable_hotkeys),
            hotkeys_suspended: signal(false),
            capture_submenu: signal(None),
            after_capture_presets_open: signal(false),
            tools_editing: signal(false),
            last_region: stored(RefCell::new(Vec::new())),
            pending_task: stored(RefCell::new(None)),
            editing_task: stored(RefCell::new(None)),
            update_status: signal(tr(m::AboutWindow_UpToDate).to_owned()),
            update_ui_state: signal(UpdateUiState::Idle),
            update_dialog_open: signal(false),
            recording_exit_confirm_open: signal(false),
            csharp_takeover_modal: signal(crate::csharp_takeover::TakeoverModal::Closed),
            sxcu_import_pending: signal(None),
            available_update: stored(RefCell::new(None)),
            staged_update: stored(RefCell::new(None)),
            update_ready_version: signal(None),
            update_schedule_generation: stored(std::cell::Cell::new(0)),
            flow: crate::flow_capture_upload::FlowHub::new(),
            quick,
            tools: crate::tool_windows::ToolHub::new(),
            screen_record_setup: signal(crate::screen_recording::SetupBarState::default()),
            screen_record_window: signal(crate::screen_recording::RecordWindowState::default()),
            screen_record_backend: stored(RefCell::new(None)),
        }
    }

    pub fn toggle_flyout(&self, panel: FlyoutPanel) {
        self.capture_submenu.set(None);
        self.after_capture_presets_open.set(false);
        self.tools_editing.set(false);
        if self.active_flyout.get_untracked() == Some(panel) {
            self.active_flyout.set(None);
        } else {
            self.active_flyout.set(Some(panel));
        }
    }

    pub fn open_view(&self, view: MainView) {
        self.active_flyout.set(None);
        self.capture_submenu.set(None);
        self.after_capture_presets_open.set(false);
        self.tools_editing.set(false);
        self.main_view.set(view);
        if view == MainView::Stats {
            self.load_history_stats();
        }
    }

    pub fn toggle_show_cursor(&self) {
        self.show_cursor.update(|v| *v = !*v);
        self.persist_config();
    }

    pub fn set_screenshot_delay(&self, delay: f64) {
        self.screenshot_delay.set(delay);
        self.persist_config();
    }

    pub fn toggle_screenshot_delay_just_once(&self) {
        self.screenshot_delay_just_once.update(|v| *v = !*v);
        self.persist_config();
    }

    pub fn select_image_effect_preset(&self, index: i32) {
        self.selected_image_effect_preset.set(index);
        self.persist_config();
    }

    pub fn is_tool_visible(&self, id: &str) -> bool {
        self.hidden_tools.with(|list| !list.iter().any(|h| h == id))
    }

    pub fn toggle_tool_visibility(&self, id: &str) {
        self.hidden_tools.update(|list| {
            if let Some(pos) = list.iter().position(|h| h == id) {
                list.remove(pos);
            } else {
                list.push(id.to_owned());
            }
        });
        self.persist_config();
    }

    pub fn toggle_after_capture(&self, flag: AfterCaptureTasks) {
        let mut current = self.after_capture.get_untracked();
        current.toggle(flag);
        self.after_capture.set(current);
        self.persist_config();
    }

    pub fn toggle_after_upload(&self, flag: AfterUploadTasks) {
        let mut current = self.after_upload.get_untracked();
        current.toggle(flag);
        self.after_upload.set(current);
        self.persist_config();
    }

    pub fn persist_config(&self) {
        if crate::store_settings::headless() {
            return;
        }
        if let Some(dir) = capture_service::history_db_path().parent() {
            let _ = std::fs::create_dir_all(dir);
            let path = dir.join("ApplicationConfig.json");
            let mut cfg: ApplicationConfig = sharex_core::settings::load(&path, None);
            cfg.default_task_settings.after_capture_job = self.after_capture.get_untracked();
            cfg.default_task_settings.after_upload_job = self.after_upload.get_untracked();
            cfg.default_task_settings.image_destination = self.image_dest.get_untracked();
            cfg.default_task_settings.text_destination = self.text_dest.get_untracked();
            cfg.default_task_settings.file_destination = self.file_dest.get_untracked();
            cfg.default_task_settings.url_shortener_destination = self.shortener_dest.get_untracked();
            cfg.default_task_settings.image_file_destination = self.image_file_dest.get_untracked();
            cfg.default_task_settings.text_file_destination = self.text_file_dest.get_untracked();
            cfg.default_task_settings.url_sharing_service_destination = self.sharing_dest.get_untracked();
            let capture = cfg.default_task_settings.capture_settings.get_or_insert_with(Default::default);
            capture.show_cursor = self.show_cursor.get_untracked();
            capture.screenshot_delay = self.screenshot_delay.get_untracked();
            cfg.default_task_settings
                .image_settings
                .get_or_insert_with(Default::default)
                .selected_image_effect_preset = self.selected_image_effect_preset.get_untracked();
            cfg.screenshot_delay_just_once = self.screenshot_delay_just_once.get_untracked();
            cfg.hidden_tools = self.hidden_tools.get_untracked();
            let _ = sharex_core::settings::save(&cfg, &path, None);
        }
    }

    pub fn routes_snapshot(&self) -> FileTypeRouteTable {
        self.routes_rev.get();
        self.route_store.with(|routes| routes.snapshot())
    }

    pub fn bump_routes(&self) {
        self.routes_rev.update(|revision| *revision = revision.wrapping_add(1));
    }

    pub(crate) fn destination_uploaders(&self) -> UploadersConfig {
        self.sandbox_destination_uploaders
            .get()
            .unwrap_or_else(crate::store_settings::load_uploaders)
    }

    pub(crate) fn save_destination_uploaders(&self, config: UploadersConfig) {
        if crate::store_settings::headless() {
            self.sandbox_destination_uploaders.replace(Some(config));
        } else {
            crate::store_settings::save_uploaders(&config);
        }
        self.bump_routes();
    }

    pub fn pick_route_destination(&self, kind: DestinationSectionKind, instance_id: &str) {
        let Some(file_type) = crate::destinations_menu::route_file_type(kind) else {
            return;
        };
        match self.route_store.with(|routes| {
            routes.update(|table| {
                if !table.find_instance(instance_id).is_some_and(|instance| instance.id == instance_id) {
                    return Err(tr(m::DestinationRoutesWindow_InstanceGone).into());
                }
                table.set_destination_route(file_type, instance_id)
            })
        }) {
            Ok(()) => self.bump_routes(),
            Err(error) => self.status_line.set(error),
        }
    }

    /// Picks `value` (the enum name, "AmazonS3") in `kind`. `file_child` is a file destination picked under the
    /// image or text category's "FileUploader" entry: the category switches to "FileUploader" and its file
    /// destination to `value`, as in the GPUI menu.
    pub fn pick_destination(&self, kind: DestinationSectionKind, value: &str, file_child: bool) {
        let value = value.to_owned();
        match (kind, file_child) {
            (DestinationSectionKind::Image, true) => {
                self.image_dest.set("FileUploader".to_owned());
                self.image_file_dest.set(value);
            }
            (DestinationSectionKind::Text, true) => {
                self.text_dest.set("FileUploader".to_owned());
                self.text_file_dest.set(value);
            }
            (DestinationSectionKind::Image, false) => self.image_dest.set(value),
            (DestinationSectionKind::Text, false) => self.text_dest.set(value),
            (DestinationSectionKind::File, _) => self.file_dest.set(value),
            (DestinationSectionKind::UrlShortener, _) => self.shortener_dest.set(value),
            (DestinationSectionKind::UrlSharing, _) => self.sharing_dest.set(value),
        }
        self.persist_config();
    }

    /// Current default `TaskSettings` reflecting both saved config and reactive store signals.
    pub fn default_task_settings(&self) -> TaskSettings {
        let mut t = crate::store_settings::load_app_config().default_task_settings;
        t.after_capture_job = self.after_capture.get_untracked();
        t.after_upload_job = self.after_upload.get_untracked();
        t.image_destination = self.image_dest.get_untracked();
        t.image_file_destination = self.image_file_dest.get_untracked();
        t.text_destination = self.text_dest.get_untracked();
        t.text_file_destination = self.text_file_dest.get_untracked();
        t.file_destination = self.file_dest.get_untracked();
        t.url_shortener_destination = self.shortener_dest.get_untracked();
        t.url_sharing_service_destination = self.sharing_dest.get_untracked();
        let capture = t.capture_settings.get_or_insert_with(Default::default);
        capture.show_cursor = self.show_cursor.get_untracked();
        capture.screenshot_delay = self.screenshot_delay.get_untracked();
        t.image_settings
            .get_or_insert_with(Default::default)
            .selected_image_effect_preset = self.selected_image_effect_preset.get_untracked();
        t
    }

    /// Resolves a hotkey/workflow `TaskSettings` against [`Self::default_task_settings`].
    pub fn resolve_task_settings(&self, job: HotkeyType, task: Option<TaskSettings>) -> TaskSettings {
        match task {
            Some(t) => t.resolved(&self.default_task_settings()),
            None => {
                let mut t = self.default_task_settings();
                t.job = job;
                t
            }
        }
    }

    /// Runs the workflow at `index` of the hotkey list (Workflows menu, Hotkey settings "Run")
    /// with its own resolved `TaskSettings`.
    pub fn run_workflow(&self, index: usize) {
        self.active_flyout.set(None);
        if let Some(h) = self.hotkeys.with_untracked(|v| v.get(index).cloned()) {
            self.run_hotkey_job_with_settings(h.task_settings.job, Some(h.task_settings));
        }
    }

    /// Runs `job` with the default task settings.
    #[allow(dead_code)]
    pub fn run_hotkey_job(&self, job: HotkeyType) {
        self.run_hotkey_job_with_settings(job, None);
    }

    /// Runs `job` with optional per-hotkey `task` settings (`TaskHelpers.ExecuteJob`).
    pub fn run_hotkey_job_with_settings(&self, job: HotkeyType, task: Option<TaskSettings>) {
        self.active_flyout.set(None);
        let resolved = self.resolve_task_settings(job, task);
        match job {
            HotkeyType::None => {}
            HotkeyType::PrintScreen => self.trigger_fullscreen_capture_with_task(resolved),
            HotkeyType::ActiveWindow => self.capture_active_window_with_task(resolved),
            HotkeyType::CustomWindow => self.capture_custom_window_with_task(resolved),
            HotkeyType::ActiveMonitor => self.capture_active_monitor_with_task(resolved),
            HotkeyType::RectangleRegion => self.open_region_capture_with_task(resolved),
            HotkeyType::RectangleTransparent => {
                self.open_transparent_region_capture_with_task(resolved);
            }
            HotkeyType::CustomRegion => self.capture_custom_region_with_task(resolved),
            HotkeyType::LastRegion => self.capture_last_region_with_task(resolved),
            HotkeyType::StopUploads => self.stop_all_uploads(),
            HotkeyType::ToggleActionsToolbar => {
                crate::flow_quick_actions::toggle_actions_toolbar(*self);
            }
            HotkeyType::PinToScreen => crate::flow_quick_actions::open_pin_startup(*self),
            HotkeyType::PinToScreenFromScreen => {
                let mut t = resolved;
                t.after_capture_job = AfterCaptureTasks::PinToScreen;
                self.open_region_capture_with_task(t);
            }
            HotkeyType::PinToScreenFromClipboard => {
                crate::flow_quick_actions::pin_from_clipboard(*self);
            }
            HotkeyType::PinToScreenFromFile => crate::flow_quick_actions::pin_from_file_dialog(*self),
            HotkeyType::PinToScreenCloseAll => {
                self.quick.close_all_pins();
                self.status_line.set("Closed pinned images.".to_owned());
            }
            HotkeyType::FileUpload => self.upload_file_dialog_with_task(resolved),
            HotkeyType::FolderUpload => {
                crate::flow_upload_dialogs::open_upload_folder_dialog(*self, resolved);
            }
            HotkeyType::ClipboardUpload => self.upload_clipboard_with_task(resolved),
            HotkeyType::ClipboardUploadWithContentViewer => {
                crate::flow_upload_dialogs::open_clipboard_upload_dialog(*self, resolved);
            }
            HotkeyType::UploadText => {
                crate::flow_upload_dialogs::open_text_upload_dialog(*self, resolved, None);
            }
            HotkeyType::UploadURL => {
                crate::flow_upload_dialogs::open_url_upload_dialog(*self, resolved);
            }
            HotkeyType::DragDropUpload => {
                crate::flow_upload_dialogs::open_drag_drop_upload(*self, Some(resolved));
            }
            HotkeyType::ShortenURL => {
                crate::flow_upload_dialogs::open_shorten_url_dialog(*self, resolved);
            }
            HotkeyType::ActiveWindowTopMost => {
                if crate::store_settings::headless() {
                    self.status_line.set("Toggled active window topmost".to_owned());
                } else {
                    let ok = sharex_capture::toggle_foreground_topmost();
                    self.status_line.set(if ok {
                        "Toggled active window topmost".to_owned()
                    } else {
                        "Could not toggle active window topmost".to_owned()
                    });
                }
            }
            HotkeyType::ActiveWindowBorderless => {
                if crate::store_settings::headless() {
                    self.status_line.set("Toggled active window borderless".to_owned());
                } else {
                    use sharex_tools::borderless_window as bw;
                    if let Some(backend) = bw::backend() {
                        let h = bw::foreground_window();
                        if h > 0 {
                            let exclude_taskbar = resolved.tools().borderless_window_settings.exclude_taskbar_area;
                            match bw::manager().toggle(backend, h, exclude_taskbar) {
                                Ok(_) => {
                                    crate::sound_service::play(
                                        sharex_core::NotificationSound::ActionCompleted,
                                        &resolved,
                                    );
                                    self.status_line.set("Toggled active window borderless".to_owned());
                                }
                                Err(e) => {
                                    self.status_line.set(format!("Borderless window failed: {e}"));
                                }
                            }
                        } else {
                            self.status_line.set("No active window found".to_owned());
                        }
                    } else {
                        self.status_line.set("Borderless window is not available on this platform".to_owned());
                    }
                }
            }
            HotkeyType::ImageEditor => {
                self.editing_task.with(|cell| *cell.borrow_mut() = Some(resolved));
                self.open_editor_start_screen();
            }
            HotkeyType::ImageBeautifier => {
                self.editing_task.with(|cell| *cell.borrow_mut() = Some(resolved));
                self.open_editor_beautifier(None);
            }
            HotkeyType::PhotoEditor => self.open_photo_editor(),
            HotkeyType::PixelEditor => {}
            HotkeyType::ImageViewer => self.open_tool(ActiveTool::ImageViewer),
            HotkeyType::ColorPicker => self.open_tool(ActiveTool::ColorPicker),
            HotkeyType::BackgroundRemover => self.open_tool(ActiveTool::BackgroundRemover),
            HotkeyType::ImageEffects => self.open_tool(ActiveTool::ImageEffects),
            HotkeyType::ImageResizer => self.open_tool(ActiveTool::ImageResizer),
            HotkeyType::ImageConverter => self.open_tool(ActiveTool::ImageConverter),
            HotkeyType::ImageCombiner => self.open_tool(ActiveTool::ImageCombiner),
            HotkeyType::ImageSplitter => self.open_tool(ActiveTool::ImageSplitter),
            HotkeyType::ImageThumbnailer => self.open_tool(ActiveTool::ImageThumbnailer),
            HotkeyType::ImageWatermark => self.open_tool(ActiveTool::ImageWatermark),
            HotkeyType::ImageComparer => self.open_tool(ActiveTool::ImageComparer),
            HotkeyType::IconConverter => self.open_tool(ActiveTool::IconConverter),
            HotkeyType::OCR => self.open_tool(ActiveTool::Ocr),
            HotkeyType::QRCode => self.open_tool(ActiveTool::QrCode),
            HotkeyType::QRCodeDecodeFromScreen => crate::tool_qr_code::scan_qr_screen(*self),
            HotkeyType::QRCodeScanRegion => crate::tool_qr_code::scan_qr_region(*self),
            HotkeyType::HashCheck => self.open_tool(ActiveTool::HashChecker),
            HotkeyType::Metadata => self.open_tool(ActiveTool::MetadataViewer),
            HotkeyType::StripMetadata => self.strip_metadata_dialog_with_task(resolved),
            HotkeyType::IndexFolder => self.open_tool(ActiveTool::DirectoryIndexer),
            HotkeyType::ClipboardViewer => self.open_tool(ActiveTool::ClipboardViewer),
            HotkeyType::InspectWindow => self.open_tool(ActiveTool::InspectWindow),
            HotkeyType::NetworkMonitor => self.open_tool(ActiveTool::NetworkMonitor),
            HotkeyType::MonitorTest => self.open_tool(ActiveTool::MonitorTest),
            HotkeyType::BorderlessWindow => self.open_tool(ActiveTool::BorderlessWindow),
            HotkeyType::AnalyzeImage => self.open_tool(ActiveTool::AnalyzeImage),
            HotkeyType::AnimatedGifTrimmer => self.open_tool(ActiveTool::AnimatedGifTrimmer),
            HotkeyType::VideoConverter => self.open_tool(ActiveTool::VideoConverter),
            HotkeyType::VideoThumbnailer => self.open_tool(ActiveTool::VideoThumbnailer),
            HotkeyType::VideoEditor => self.open_tool(ActiveTool::VideoEditor),
            HotkeyType::AudioEditor => self.open_tool(ActiveTool::AudioEditor),
            HotkeyType::VideoTrimmer => self.open_tool(ActiveTool::VideoTrimmer),
            HotkeyType::AutoCapture => self.open_tool(ActiveTool::AutoCapture),
            HotkeyType::StartAutoCapture => {
                self.tools.auto_capture_autostart.set(true);
                if crate::store_settings::headless() {
                    self.tools.auto_capture_running.set(true);
                }
                self.open_tool(ActiveTool::AutoCapture);
                self.status_line.set(tr(m::AutoCaptureWindow_Start).to_owned());
            }
            HotkeyType::StopAutoCapture => {
                self.tools.auto_capture_autostart.set(false);
                self.tools.auto_capture_running.set(false);
                self.status_line.set(tr(m::AutoCaptureWindow_Ready).to_owned());
            }
            HotkeyType::ScrollingCapture => self.open_tool(ActiveTool::ScrollingCapture),
            HotkeyType::ScreenRecorder => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::FFmpeg,
                    sharex_core::enums::ScreenRecordStartMethod::Region,
                    resolved,
                );
            }
            HotkeyType::ScreenRecorderActiveWindow => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::FFmpeg,
                    sharex_core::enums::ScreenRecordStartMethod::ActiveWindow,
                    resolved,
                );
            }
            HotkeyType::ScreenRecorderCustomRegion => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::FFmpeg,
                    sharex_core::enums::ScreenRecordStartMethod::CustomRegion,
                    resolved,
                );
            }
            HotkeyType::StartScreenRecorder => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::FFmpeg,
                    sharex_core::enums::ScreenRecordStartMethod::LastRegion,
                    resolved,
                );
            }
            HotkeyType::ScreenRecorderGIF => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::GIF,
                    sharex_core::enums::ScreenRecordStartMethod::Region,
                    resolved,
                );
            }
            HotkeyType::ScreenRecorderGIFActiveWindow => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::GIF,
                    sharex_core::enums::ScreenRecordStartMethod::ActiveWindow,
                    resolved,
                );
            }
            HotkeyType::ScreenRecorderGIFCustomRegion => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::GIF,
                    sharex_core::enums::ScreenRecordStartMethod::CustomRegion,
                    resolved,
                );
            }
            HotkeyType::StartScreenRecorderGIF => {
                crate::screen_recording::start_screen_recording_with_task(
                    *self,
                    sharex_core::enums::ScreenRecordOutput::GIF,
                    sharex_core::enums::ScreenRecordStartMethod::LastRegion,
                    resolved,
                );
            }
            HotkeyType::StopScreenRecording => {
                crate::screen_recording::stop_active_recording(*self);
            }
            HotkeyType::PauseScreenRecording => {
                self.screen_record_window.update(|w| {
                    crate::screen_recording::toggle_pause_backend(&self.screen_record_backend, w);
                });
            }
            HotkeyType::AbortScreenRecording => {
                crate::screen_recording::abort_active_recording(*self, false);
            }
            HotkeyType::Ruler => self.open_tool(ActiveTool::Ruler),
            HotkeyType::ClassicRuler => self.open_classic_ruler_with_task(resolved),
            HotkeyType::MouseHighlighter => self.open_tool(ActiveTool::MouseHighlighter),
            HotkeyType::ScreenColorPicker => self.open_tool(ActiveTool::ScreenColorPicker),
            HotkeyType::DisableHotkeys => self.toggle_disable_hotkeys_with(&resolved.general()),
            HotkeyType::OpenMainWindow => {
                self.show_main_window();
                self.status_line.set(tr(m::MainMenuBuilder_ShowShareX).to_owned());
            }
            HotkeyType::OpenScreenshotsFolder => self.open_screenshots_folder_for(&resolved),
            HotkeyType::OpenHistory => self.show_history_workspace(false),
            HotkeyType::OpenImageHistory => self.show_history_workspace(true),
            HotkeyType::ToggleTrayMenu => {
                if !crate::store_settings::headless() {
                    let items = crate::desktop_integration::build_tray_menu(*self);
                    let _ = desktop::popup_menu(items);
                }
                self.status_line
                    .set(sharex_core::text::hotkey_type_description(HotkeyType::ToggleTrayMenu).to_owned());
            }
            HotkeyType::ExitShareX => self.request_quit(),
        }
    }

    /// `TaskHelpers.OpenClassicRuler`: opens the frozen-screen region overlay with ruler ticks and
    /// measurement telemetry, copying the measured rectangle text when confirmed.
    pub fn open_classic_ruler_with_task(&self, task: TaskSettings) {
        let store = *self;
        self.start_select_region(move |rect| {
            let text = sharex_nsh_region::selection::ruler_text(rect);
            if !crate::store_settings::headless() {
                let _ = sharex_core::clipboard::copy_text(&text);
            }
            crate::sound_service::play(
                sharex_core::NotificationSound::ActionCompleted,
                &task,
            );
            store.status_line.set(text.replace('\n', " · "));
        });
        self.status_line
            .set(sharex_core::text::hotkey_type_description(HotkeyType::ClassicRuler).to_owned());
    }

    /// `TaskHelpers.StripMetadata`: prompts for a file and strips its metadata.
    pub fn strip_metadata_dialog_with_task(&self, task: TaskSettings) {
        if crate::store_settings::headless() {
            self.status_line
                .set(sharex_core::text::hotkey_type_description(HotkeyType::StripMetadata).to_owned());
            return;
        }
        let store = *self;
        let picked = pick_paths(
            OpenDialog::files()
                .title(sharex_core::text::hotkey_type_description(HotkeyType::StripMetadata)),
        );
        self.spawn_on_app_owner(async move {
            if let Ok(Some(paths)) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                match sharex_tools::metadata::strip(&path) {
                    Ok(()) => {
                        crate::sound_service::play(
                            sharex_core::NotificationSound::ActionCompleted,
                            &task,
                        );
                        store.status_line.set(format!("Stripped metadata: {}", path.display()));
                    }
                    Err(e) => {
                        store.status_line.set(format!("Strip metadata failed: {e}"));
                    }
                }
            }
        });
    }

    pub fn toggle_disable_hotkeys(&self) {
        self.toggle_disable_hotkeys_with(&self.default_task_settings().general());
    }

    /// `TaskHelpers.ToggleHotkeys`: flips the setting and tells the user with a tip, when `general`
    /// shows notifications.
    pub fn toggle_disable_hotkeys_with(&self, general: &sharex_core::settings::task::TaskSettingsGeneral) {
        let next = !self.disable_hotkeys.get_untracked();
        self.disable_hotkeys.set(next);
        crate::store_settings::update_app_config(|cfg| cfg.disable_hotkeys = next);
        let msg = if next {
            tr(m::TaskHelpers_ToggleHotkeys_Hotkeys_disabled_)
        } else {
            tr(m::TaskHelpers_ToggleHotkeys_Hotkeys_enabled_)
        };
        self.status_line.set(msg.to_owned());
        crate::notification::show_task_tip(*self, general, msg);
    }

    pub fn toggle_view_mode(&self) {
        let next = match self.view_mode.get_untracked() {
            TaskViewMode::ListView => TaskViewMode::ThumbnailView,
            TaskViewMode::ThumbnailView => TaskViewMode::ListView,
        };
        self.set_view_mode(next);
    }

    pub fn set_view_mode(&self, mode: TaskViewMode) {
        self.view_mode.set(mode);
        crate::store_settings::update_app_config(|cfg| cfg.task_view_mode = mode);
    }

    pub fn entry_count(&self) -> usize {
        self.entries.with(Vec::len)
    }

    pub fn entry_ids(&self) -> Vec<u64> {
        self.entries.with(|list| list.iter().map(|e| e.id).collect())
    }

    pub fn is_task_selected(&self, id: u64) -> bool {
        self.selected_task_ids.with(|sel| sel.contains(&id))
    }

    pub fn clear_task_selection(&self) {
        self.selected_task_ids.set(Vec::new());
        self.selection_anchor.set(None);
    }

    pub fn select_task_with_modifiers(
        &self,
        id: u64,
        ordered_ids: &[u64],
        ctrl: bool,
        shift: bool,
    ) {
        let Some(index) = ordered_ids.iter().position(|&x| x == id) else {
            return;
        };
        let anchor = self
            .selection_anchor
            .get_untracked()
            .and_then(|a| ordered_ids.iter().position(|&x| x == a));
        self.selected_task_ids.update(|sel| match anchor {
            Some(anchor_idx) if shift => {
                if !ctrl {
                    sel.clear();
                }
                let step: isize = if index >= anchor_idx { 1 } else { -1 };
                let mut i = anchor_idx as isize;
                loop {
                    let cur = ordered_ids[i as usize];
                    if !sel.contains(&cur) {
                        sel.push(cur);
                    }
                    if i == index as isize {
                        break;
                    }
                    i += step;
                }
            }
            _ if ctrl => {
                if let Some(pos) = sel.iter().position(|&x| x == id) {
                    sel.remove(pos);
                } else {
                    sel.push(id);
                }
                self.selection_anchor.set(Some(id));
            }
            _ => {
                sel.clear();
                sel.push(id);
                self.selection_anchor.set(Some(id));
            }
        });
    }

    pub fn right_select_task(&self, id: u64) {
        if !self.is_task_selected(id) {
            self.selected_task_ids.set(vec![id]);
            self.selection_anchor.set(Some(id));
        }
    }

    pub fn selected_entries(&self) -> Vec<CaptureEntry> {
        let sel = self.selected_task_ids.get_untracked();
        crate::main_tasks_view::visible_entries(*self)
            .into_iter()
            .filter(|entry| sel.contains(&entry.id))
            .collect()
    }

    pub fn stop_tasks(&self, ids: &[u64]) {
        self.entries.update(|list| {
            for e in list.iter_mut() {
                if ids.contains(&e.id) {
                    if let Some(ref flag) = e.upload_cancel {
                        flag.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if matches!(
                        e.task_status,
                        TaskStatus::InQueue | TaskStatus::Preparing | TaskStatus::Working
                    ) {
                        e.task_status = TaskStatus::Stopping;
                        e.status = tr(m::UploadTask_Stop_Stopping).to_owned();
                    }
                }
            }
        });
    }

    pub fn stop_all_uploads(&self) {
        let active_ids: Vec<u64> = self.entries.with_untracked(|list| {
            list.iter()
                .filter(|e| {
                    matches!(
                        e.task_status,
                        TaskStatus::InQueue | TaskStatus::Preparing | TaskStatus::Working
                    )
                })
                .map(|e| e.id)
                .collect()
        });
        if !active_ids.is_empty() {
            self.stop_tasks(&active_ids);
        }
        self.status_line.set(tr(m::UploadTask_OnUploadCompleted_Stopped).to_owned());
    }

    pub fn remove_tasks(&self, ids: &[u64]) {
        let mut persisted: Vec<_> = ids
            .iter()
            .filter_map(|id| self.history_row_id(*id))
            .collect();
        persisted.sort_unstable();
        persisted.dedup();
        let session: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| self.history_row_id(*id).is_none())
            .collect();
        self.delete_history_items(persisted, false);
        self.remove_tasks_from_view(&session);
    }

    pub(crate) fn remove_tasks_from_view(&self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        self.stop_tasks(ids);
        for id in ids {
            self.thumbs.with(|thumbs| thumbs.forget_entry(*id));
            self.history_links
                .with(|links| links.borrow_mut().remove(id));
        }
        let removed: Vec<CaptureEntry> = self.entries.with_untracked(|list| {
            list.iter().filter(|e| ids.contains(&e.id)).cloned().collect()
        });
        self.entries
            .update(|list| list.retain(|e| !ids.contains(&e.id)));
        self.selected_task_ids
            .update(|sel| sel.retain(|id| !ids.contains(id)));
        if self
            .selection_anchor
            .get_untracked()
            .is_some_and(|a| ids.contains(&a))
        {
            self.selection_anchor.set(None);
        }
        if !removed.is_empty() {
            let keys: Vec<(String, String)> = removed
                .iter()
                .map(|e| (e.path.clone().unwrap_or_default(), e.url.clone().unwrap_or_default()))
                .collect();
            self.recent_tasks.update(|rt| {
                rt.retain(|r| {
                    !keys
                        .iter()
                        .any(|(p, u)| *p == r.file_path && *u == r.url)
                });
            });
            self.persist_recent_tasks();
        }
    }

    fn clearable_ids(&self) -> Vec<u64> {
        crate::main_tasks_view::visible_entries(*self)
            .into_iter()
            .filter(|entry| !crate::main_task_menu::is_working_status(entry.task_status))
            .map(|entry| entry.id)
            .collect()
    }

    pub fn request_clear_view(&self) {
        self.pending_clear.set(self.clearable_ids());
    }

    pub fn confirm_clear_view(&self) {
        // Only clear rows visible both when prompted and when confirmed.
        let mut ids: std::collections::HashSet<_> =
            self.pending_clear.get_untracked().into_iter().collect();
        self.pending_clear.set(Vec::new());
        let visible: std::collections::HashSet<_> = self.clearable_ids().into_iter().collect();
        ids.retain(|id| visible.contains(id));
        for &id in &ids {
            if let Some(row) = self.history_row_id(id) {
                self.hidden_history.with(|hidden| hidden.borrow_mut().insert(row));
            }
            self.history_links.with(|links| links.borrow_mut().remove(&id));
            self.thumbs.with(|thumbs| thumbs.forget_entry(id));
        }
        self.entries.update(|rows| rows.retain(|row| !ids.contains(&row.id)));
        self.selected_task_ids.update(|sel| sel.retain(|id| !ids.contains(id)));
        if self.selection_anchor.get_untracked().is_some_and(|id| ids.contains(&id)) {
            self.selection_anchor.set(None);
        }
    }

    pub fn restore_history_view(&self) {
        self.hidden_history.with(|hidden| hidden.borrow_mut().clear());
        self.refresh_history();
    }

    fn persist_recent_tasks(&self) {
        if crate::store_settings::headless() {
            return;
        }
        let recent = self.recent_tasks.get_untracked();
        crate::store_settings::update_app_config(|cfg| {
            main_recent_tasks::save_to_config(&recent, cfg);
        });
    }

    fn record_recent_task_from_entry(&self, entry: &CaptureEntry) {
        let rt = RecentTask {
            file_path: entry.path.clone().unwrap_or_default(),
            url: entry.url.clone().unwrap_or_default(),
            thumbnail_url: entry.thumbnail_url.clone().unwrap_or_default(),
            deletion_url: entry.deletion_url.clone().unwrap_or_default(),
            shortened_url: entry.shortened_url.clone().unwrap_or_default(),
            time: main_recent_tasks::json_time(chrono::Local::now()),
        };
        if rt.text().is_empty() {
            return;
        }
        let cfg = crate::store_settings::load_app_config();
        let max = main_recent_tasks::max_count(&cfg);
        self.recent_tasks.update(|list| {
            while list.len() >= max {
                list.remove(0);
            }
            list.push(rt);
        });
        self.persist_recent_tasks();
    }

    pub fn is_hotkey_registered(&self, index: usize) -> bool {
        self.registered_hotkeys.with(|v| v.contains(&index))
    }

    pub fn can_combine_tasks(&self, src_id: u64, dst_id: u64) -> bool {
        if src_id == dst_id {
            return false;
        }
        self.entries.with_untracked(|list| {
            let find_img = |id: u64| {
                list.iter()
                    .find(|e| e.id == id)
                    .and_then(|e| e.path.as_deref())
                    .map(PathBuf::from)
                    .is_some_and(|p| p.is_file() && is_image_file(&p))
            };
            find_img(src_id) && find_img(dst_id)
        })
    }

    pub fn combine_task_ids(
        &self,
        src_id: u64,
        dst_id: u64,
        orientation: ImageCombinerOrientation,
    ) {
        let files: Vec<PathBuf> = self.entries.with_untracked(|list| {
            [src_id, dst_id]
                .into_iter()
                .filter_map(|id| {
                    list.iter()
                        .find(|e| e.id == id)
                        .and_then(|e| e.path.as_deref())
                        .map(PathBuf::from)
                })
                .collect()
        });
        if files.len() == 2 {
            self.combine_image_files(files, orientation);
        }
    }

    pub fn combine_image_files(
        &self,
        files: Vec<PathBuf>,
        orientation: ImageCombinerOrientation,
    ) {
        let orient = match orientation {
            ImageCombinerOrientation::Horizontal => sharex_tools::image_combiner::Orientation::Horizontal,
            ImageCombinerOrientation::Vertical => sharex_tools::image_combiner::Orientation::Vertical,
        };
        let options = sharex_tools::image_combiner::CombineOptions {
            orientation: orient,
            ..Default::default()
        };
        if let Some(combined) = sharex_tools::image_combiner::combine_files(&files, &options) {
            let task = self.default_task_settings();
            self.record_captured_image_with_task(combined, "Combined", task, false);
        } else {
            self.status_line.set("Could not combine selected images.".to_owned());
        }
    }

    pub fn open_editor_from_file(&self, path: &std::path::Path) {
        match crate::capture_service::load_rgba_image(path) {
            Ok(img) => {
                self.latest_captured_image
                    .with(|cell| *cell.borrow_mut() = Some(img.clone()));
                self.open_editor_with_options(img, Some(path.to_path_buf()), false, false);
            }
            Err(err) => self.status_line.set(format!("Could not open image: {err}")),
        }
    }

    pub fn open_photo_editor_from_file(&self, path: &std::path::Path) {
        match crate::capture_service::load_rgba_image(path) {
            Ok(img) => {
                self.latest_captured_image
                    .with(|cell| *cell.borrow_mut() = Some(img.clone()));
                let title = path.file_name().and_then(|n| n.to_str());
                self.open_photo_editor_with_image(img, title);
                self.status_line
                    .set(format!("Photo Editor open ({})", path.display()));
            }
            Err(err) => self.status_line.set(format!("Could not open image: {err}")),
        }
    }

    pub fn open_photo_editor_with_image(&self, img: RgbaImage, title: Option<&str>) {
        self.active_flyout.set(None);
        let w = img.width();
        let h = img.height();
        let session = PhotoSession::from_rgba(&img, title);
        let src = session.render_src();
        let names = session.layer_names();
        self.photo_session.with(|cell| {
            *cell.borrow_mut() = Some(session);
        });
        self.photo_rendered.set(Some(src));
        self.photo_layers.set(names);
        self.photo_open.set(true);
        self.status_line
            .set(format!("Photo Editor open ({w}×{h})"));
    }

    pub fn selected_or_latest_image(&self) -> Option<(RgbaImage, Option<String>)> {
        let selected_path = self.selected_task_ids.with_untracked(|ids| {
            ids.first().copied().and_then(|sel| {
                self.entries.with_untracked(|list| {
                    list.iter()
                        .find(|e| e.id == sel)
                        .and_then(|e| e.path.as_deref())
                        .map(PathBuf::from)
                        .filter(|p| p.is_file() && is_image_file(p))
                })
            })
        });
        if let Some(p) = selected_path
            && let Ok(img) = crate::capture_service::load_rgba_image(&p)
        {
            let name = p.file_name().and_then(|n| n.to_str()).map(str::to_owned);
            return Some((img, name));
        }

        let recent_path = self.entries.with_untracked(|list| {
            list.iter()
                .filter_map(|e| e.path.as_deref())
                .map(PathBuf::from)
                .find(|p| p.is_file() && is_image_file(p))
        });
        if let Some(p) = recent_path
            && let Ok(img) = crate::capture_service::load_rgba_image(&p)
        {
            let name = p.file_name().and_then(|n| n.to_str()).map(str::to_owned);
            return Some((img, name));
        }

        if let Some(img) = self.latest_captured_image.with(|cell| cell.borrow().clone()) {
            return Some((img, None));
        }

        if !crate::store_settings::headless()
            && let Some(img) = sharex_core::clipboard::read_image_by_mime().or_else(|| {
                arboard::Clipboard::new()
                    .and_then(|mut cb| cb.get_image())
                    .ok()
                    .and_then(|raw| {
                        RgbaImage::from_raw(
                            raw.width as u32,
                            raw.height as u32,
                            raw.bytes.into_owned(),
                        )
                    })
            })
        {
            return Some((img, None));
        }
        None
    }

    pub fn run_ocr_on_file(&self, path: PathBuf) {
        self.open_tool(ActiveTool::Ocr);
        if crate::store_settings::headless() {
            self.status_line.set(format!("OCR queued for {}", path.display()));
            return;
        }
        let store = *self;
        let job = blocking(move || -> anyhow::Result<String> {
            let img = crate::capture_service::load_rgba_image(&path)?;
            let res = sharex_ocr::recognize(&img)?;
            Ok(res.text(false, false, "\n"))
        });
        self.spawn_on_app_owner(async move {
            match job.await {
                Ok(Ok(txt)) => {
                    if !crate::store_settings::headless() {
                        let _ = sharex_core::clipboard::copy_text(&txt);
                    }
                    store.status_line.set(format!("OCR ({} chars copied)", txt.len()));
                }
                Ok(Err(err)) => store.status_line.set(format!("OCR failed: {err}")),
                Err(err) => store.status_line.set(format!("OCR task error: {err}")),
            }
        });
    }

    fn build_editor_config(&self, show_start_screen: bool, open_background_panel: bool) -> sharex_nsh_editor::EditorConfig {
        let store = *self;
        let task_pin = self.default_task_settings();
        let task_print = task_pin.clone();
        let task_up = task_pin.clone();
        let task_run = task_pin.clone();
        let fetch: sharex_nsh_editor::start_screen::FetchUrl = Arc::new(|url: &str| {
            sharex_uploaders::http::download_bytes(
                &crate::store_settings::network_job(),
                url,
                100 * 1024 * 1024,
            )
        });
        sharex_nsh_editor::EditorConfig {
            show_file_menu: true,
            show_bottom_toolbar: true,
            services: sharex_nsh_editor::HostServices {
                pin: Some(std::rc::Rc::new(move |img| {
                    let _ = &task_pin;
                    crate::flow_quick_actions::pin_image(store, img);
                })),
                print: Some(std::rc::Rc::new(move |img| {
                    let _ = &task_print;
                    crate::flow_quick_actions::open_print_window(store, img, false);
                })),
                upload: Some(std::rc::Rc::new(move |img| {
                    // C# `UploadManager.UploadImage`: the button uploads whatever the after capture tasks say, and
                    // runs none of the others. With uploads disabled they still run, so the image is not lost.
                    let mut task = task_up.clone();
                    if !store.uploads_disabled_untracked() {
                        task.after_capture_job = AfterCaptureTasks::UploadImageToHost;
                    }
                    store.record_captured_image_with_task(img, "Edited", task, true);
                })),
                capture_region: None,
                capture_fullscreen: Some(std::rc::Rc::new(move |done| {
                    let img = crate::capture_service::capture_desktop_with_cursor(
                        store.show_cursor.get_untracked(),
                    )
                    .ok()
                    .map(|s| s.image);
                    done(img);
                })),
                copy: None,
                save: None,
                save_as: None,
            },
            on_options: Some(std::rc::Rc::new(|opts| {
                crate::store_settings::update_app_config(|cfg| {
                    cfg.default_task_settings.set_image_editor_options(opts);
                });
            })),
            show_start_screen,
            fetch_url: Some(fetch),
            run_tasks: Some(std::rc::Rc::new(move |img| {
                store.record_captured_image_with_task(img, "Edited", task_run.clone(), false);
            })),
            open_background_panel,
            continue_workflow: self.editing_task.with(|c| c.borrow().is_some()),
        }
    }

    pub fn open_editor_with_options(
        &self,
        img: RgbaImage,
        path: Option<PathBuf>,
        show_start_screen: bool,
        open_background_panel: bool,
    ) {
        self.active_flyout.set(None);
        let options = crate::store_settings::load_app_config()
            .default_task_settings
            .image_editor_options();
        let config = self.build_editor_config(show_start_screen, open_background_panel);
        let mut session = EditorSession::with_options(img, path, options, config);
        if open_background_panel {
            session.background_open = true;
        }
        let tool = session.editor.tool;
        let src = session.render_src();
        self.editor_session.with(|cell| {
            *cell.borrow_mut() = Some(session);
        });
        self.editor_rendered.set(Some(src));
        self.editor_tool.set(tool);
        self.editor_open.set(true);
        self.status_line
            .set(tr(m::MainMenuBuilder_ImageEditor).to_owned());
    }

    pub fn open_editor_with_image(&self, img: RgbaImage) {
        self.open_editor_with_options(img, None, false, false);
    }

    pub fn open_editor_start_screen(&self) {
        self.open_editor_with_options(sharex_nsh_editor::blank_image(), None, true, false);
    }

    pub fn open_editor_beautifier(&self, path: Option<PathBuf>) {
        if let Some(p) = path
            && let Ok(img) = crate::capture_service::load_rgba_image(&p)
        {
            self.open_editor_with_options(img, Some(p), false, true);
        } else if let Some((img, _)) = self.selected_or_latest_image() {
            self.open_editor_with_options(img, None, false, true);
        } else {
            self.open_editor_with_options(sharex_nsh_editor::blank_image(), None, false, true);
        }
    }

    pub fn open_editor_sample(&self) {
        if let Some((img, _)) = self.selected_or_latest_image() {
            self.open_editor_with_image(img);
            return;
        }
        let img = RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
        self.open_editor_with_image(img);
    }

    pub fn open_photo_editor(&self) {
        if let Some((img, title)) = self.selected_or_latest_image() {
            self.open_photo_editor_with_image(img, title.as_deref());
            return;
        }
        self.active_flyout.set(None);
        let session = PhotoSession::new(960, 540);
        let src = session.render_src();
        let names = session.layer_names();
        self.photo_session.with(|cell| {
            *cell.borrow_mut() = Some(session);
        });
        self.photo_rendered.set(Some(src));
        self.photo_layers.set(names);
        self.photo_open.set(true);
        self.status_line
            .set("Photo Editor open (sharex-photo-editor)".to_owned());
    }

    pub fn open_tool(&self, tool: ActiveTool) {
        self.active_flyout.set(None);
        self.active_tool.set(tool);
        if self.tools.open_window(tool) {
            return;
        }
        self.main_view.set(MainView::Tools);
    }

    pub fn save_edited_image(&self, img: RgbaImage) {
        self.editor_open.set(false);
        self.photo_open.set(false);
        let mut task = self
            .editing_task
            .with(|cell| cell.borrow_mut().take())
            .unwrap_or_else(|| self.default_task_settings());
        task.after_capture_job.set(AfterCaptureTasks::AnnotateImage, false);
        task.after_capture_job.set(AfterCaptureTasks::OpenInPhotoEditor, false);
        self.record_captured_image_with_task(img, "Edited", task, false);
    }

    pub fn uploader_interaction(&self) -> Arc<dyn sharex_uploaders::Interaction> {
        Arc::new(crate::flow_upload_dialogs::NshInteraction::new(
            self.flow.prompt_tx.get_untracked(),
        ))
    }

    fn destinations_from_task(task: &TaskSettings) -> sharex_uploaders::Destinations {
        sharex_uploaders::Destinations {
            image: task.image_destination.clone(),
            image_file: task.image_file_destination.clone(),
            text: task.text_destination.clone(),
            text_file: task.text_file_destination.clone(),
            file: task.file_destination.clone(),
            url_shortener: task.url_shortener_destination.clone(),
        }
    }

    fn apply_routed_host(
        &self,
        entry_id: u64,
        resolution: Option<&sharex_uploaders::routes::RouteResolution>,
    ) {
        let Some(host) = resolution.map(|r| r.target.display_name()).filter(|h| !h.is_empty()) else {
            return;
        };
        self.entries.update(|list| {
            if let Some(e) = list.iter_mut().find(|e| e.id == entry_id) {
                e.host = host;
            }
        });
    }

    /// Whether the result URL goes through the URL shortener: the after upload task asks for it, or
    /// `AutoShortenURLLength` is set and the URL is longer than that many characters (0 disables it).
    fn should_shorten_url(
        after_upload: AfterUploadTasks,
        auto_shorten_url_length: i32,
        url: &str,
    ) -> bool {
        after_upload.contains(AfterUploadTasks::UseURLShortener)
            || (auto_shorten_url_length > 0
                && url.chars().count() > auto_shorten_url_length as usize)
    }

    fn apply_clipboard_and_after_upload(
        &self,
        label: &str,
        result: sharex_uploaders::UploadResult,
        task: &TaskSettings,
        cfg: &sharex_uploaders::UploadersConfig,
        entry_id: Option<u64>,
        capture_preview: Option<RgbaImage>,
    ) {
        self.apply_result(label, result, task, cfg, entry_id, capture_preview, false);
    }

    /// Shorten-only jobs keep the shortener link exactly as returned: C# `DoAfterUploadJobs`
    /// rewrites upload results, not shortener output, so neither URLRegexReplace nor
    /// ResultForceHTTPS touches it (an HTTP-only shortener would break).
    fn apply_shortened_url(
        &self,
        label: &str,
        result: sharex_uploaders::UploadResult,
        task: &TaskSettings,
        cfg: &sharex_uploaders::UploadersConfig,
        entry_id: Option<u64>,
    ) {
        self.apply_result(label, result, task, cfg, entry_id, None, true);
    }

    fn apply_result(
        &self,
        label: &str,
        mut result: sharex_uploaders::UploadResult,
        task: &TaskSettings,
        cfg: &sharex_uploaders::UploadersConfig,
        entry_id: Option<u64>,
        capture_preview: Option<RgbaImage>,
        shorten_only: bool,
    ) {
        if !result.errors.is_empty() {
            for error in &result.errors {
                log::warn!("{label} failed: {}", sharex_uploaders::http::log_line(error));
            }
            let msg = result.errors.join("; ");
            if let Some(id) = entry_id {
                self.entries.update(|list| {
                    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                        e.task_status = TaskStatus::Failed;
                        e.status = tr(m::TaskManager_task_UploadCompleted_Error).to_owned();
                        e.error = Some(msg.clone());
                        e.upload_result = Some(result.clone());
                    }
                });
            }
            let summary = crate::uploaders_views::upload_error_summary(&result.errors);
            self.status_line.set(format!("{label} failed: {summary}"));
            crate::notification::show_task_error_toast(*self, &task.general(), &summary);
            return;
        }
        // "Replace result URL using a regular expression" (`UploadSettings.URLRegexReplace`).
        let upload = task.upload();
        let regex_replace = |url: &str| {
            if upload.url_regex_replace && !url.is_empty() {
                sharex_uploaders::url::regex_replace(
                    url,
                    &upload.url_regex_replace_pattern,
                    &upload.url_regex_replace_replacement,
                )
            } else {
                url.to_string()
            }
        };
        // Only the result URL is rewritten, never a shortened link (as in C# ShareX).
        if !shorten_only {
            result.url = regex_replace(&result.url);
            // C# order: URLRegexReplace, then ResultForceHTTPS, then the shortener, so an
            // http:// link produced by the regex still gets upgraded. All four upload
            // result URL fields upgrade; a shortener link produced later is kept as returned.
            if task.advanced().result_force_https {
                result.force_https();
            }
        }
        let url = if !result.shortened_url.is_empty() {
            result.shortened_url.clone()
        } else {
            result.url.clone()
        };
        if url.is_empty() {
            let mut recorded = None;
            if let Some(id) = entry_id {
                self.entries.update(|list| {
                    if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                        e.task_status = TaskStatus::Completed;
                        e.status = tr(m::UploadTask_OnUploadCompleted_Done).to_owned();
                        e.upload_result = Some(result.clone());
                        recorded = Some(e.clone());
                    }
                });
            }
            self.status_line
                .set(format!("{label} completed (no URL returned)."));
            if let Some(entry) = recorded.map(|entry| with_preview(entry, capture_preview)) {
                if task
                    .after_upload_job
                    .contains(AfterUploadTasks::ShowAfterUploadWindow)
                {
                    crate::flow_capture_upload::open_after_upload_window(
                        *self,
                        entry.clone(),
                        task.advanced().auto_close_after_upload_form,
                    );
                }
                crate::notification::show_task_completed_toast(*self, &task.general(), &task.advanced().balloon_tip_content_format, &entry, self.session_image(&entry));
            }
            return;
        }
        let after_upload = task.after_upload_job;
        let final_short = result.shortened_url.clone();
        let shorten = Self::should_shorten_url(after_upload, task.advanced().auto_shorten_url_length, &url)
            && result.shortened_url.is_empty();
        let share = after_upload.contains(AfterUploadTasks::ShareURL)
            && !task.url_sharing_service_destination.is_empty();
        if !shorten && !share {
            self.finish_result(label, result, task, entry_id, capture_preview, url, final_short);
            return;
        }
        // The shortener and the sharing service are network requests: the UI thread does not wait for them, and what
        // follows them (clipboard, opening the link, history, window, toast) still runs after them.
        let dests = Self::destinations_from_task(task);
        let service = task.url_sharing_service_destination.clone();
        let cfg = cfg.clone();
        let (long_url, short_url) = (url.clone(), final_short.clone());
        let links = blocking(move || {
            let (mut url, mut final_short) = (long_url, short_url);
            let interaction: Arc<dyn sharex_uploaders::Interaction> =
                Arc::new(sharex_uploaders::NoInteraction);
            if shorten {
                let job = crate::store_settings::network_job();
                let shortened = sharex_uploaders::shorten_url(&job, &cfg, &dests, &url, &interaction);
                if !shortened.shortened_url.is_empty() {
                    final_short = shortened.shortened_url.clone();
                    url = final_short.clone();
                } else if !shortened.url.is_empty() {
                    final_short = shortened.url.clone();
                    url = final_short.clone();
                }
            }
            if share {
                let job = crate::store_settings::network_job();
                let _ = sharex_uploaders::share_url(&job, &cfg, &service, &url, &interaction);
            }
            (url, final_short)
        });
        let store = *self;
        let label = label.to_owned();
        let task = task.clone();
        self.spawn_on_app_owner(async move {
            // A worker that panicked still leaves a finished upload, with its own link.
            let (url, final_short) = links.await.unwrap_or_else(|error| {
                log::warn!("{label}: shortening or sharing the link failed: {error}");
                (url, final_short)
            });
            store.finish_result(&label, result, &task, entry_id, capture_preview, url, final_short);
        });
    }

    /// A capture that was not saved has only its picture in memory to act on.
    fn session_image(&self, entry: &CaptureEntry) -> Option<Arc<RgbaImage>> {
        entry.path.is_none().then(|| self.thumbs.with(|thumbs| thumbs.session_image(entry.id))).flatten()
    }

    /// The part of an upload's completion that follows the shortener and the sharing service.
    #[allow(clippy::too_many_arguments)]
    fn finish_result(
        &self,
        label: &str,
        result: sharex_uploaders::UploadResult,
        task: &TaskSettings,
        entry_id: Option<u64>,
        capture_preview: Option<RgbaImage>,
        url: String,
        final_short: String,
    ) {
        let after_upload = task.after_upload_job;
        let advanced = task.advanced();
        let format_entry = after_upload_format_entry(
            entry_id.and_then(|id| {
                self.entries
                    .with_untracked(|rows| rows.iter().find(|e| e.id == id).cloned())
            }),
            &result,
            &final_short,
            &url,
        );
        if after_upload.contains(AfterUploadTasks::CopyURLToClipboard)
            && !crate::store_settings::headless()
        {
            let text = apply_after_upload_format(&advanced.clipboard_content_format, &format_entry);
            if !text.is_empty()
                && let Err(err) = sharex_core::clipboard::copy_text(&text)
            {
                log::warn!("failed to copy upload URL to clipboard: {err}");
            }
        }
        if after_upload.contains(AfterUploadTasks::OpenURL)
            && !crate::store_settings::headless()
        {
            sharex_core::shell::open_url(&apply_after_upload_format(
                &advanced.open_url_format,
                &format_entry,
            ));
        }
        if let Some(id) = entry_id {
            let mut recorded = None;
            self.entries.update(|list| {
                if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                    e.task_status = TaskStatus::Completed;
                    e.status = tr(m::UploadTask_OnUploadCompleted_Done).to_owned();
                    if !result.url.is_empty() {
                        e.url = Some(result.url.clone());
                    } else {
                        e.url = Some(url.clone());
                    }
                    if !final_short.is_empty() {
                        e.shortened_url = Some(final_short.clone());
                    }
                    if !result.thumbnail_url.is_empty() {
                        e.thumbnail_url = Some(result.thumbnail_url.clone());
                    }
                    if !result.deletion_url.is_empty() {
                        e.deletion_url = Some(result.deletion_url.clone());
                    }
                    e.upload_result = Some(result.clone());
                    recorded = Some(e.clone());
                }
            });
            if let Some(entry) = recorded.map(|entry| with_preview(entry, capture_preview)) {
                self.persist_history_upload(&entry);
                self.record_recent_task_from_entry(&entry);
                if after_upload.contains(AfterUploadTasks::ShowAfterUploadWindow) {
                    crate::flow_capture_upload::open_after_upload_window(
                        *self,
                        entry.clone(),
                        task.advanced().auto_close_after_upload_form,
                    );
                }
                crate::notification::show_task_completed_toast(*self, &task.general(), &task.advanced().balloon_tip_content_format, &entry, self.session_image(&entry));
            }
        }
        self.status_line.set(format!("{label}: {url}"));
    }

    pub fn record_captured_image_with_task(
        &self,
        img: RgbaImage,
        prefix: &str,
        task: TaskSettings,
        allow_annotate: bool,
    ) {
        let flags = task.after_capture_job;
        if flags.contains(AfterCaptureTasks::ShowQuickTaskMenu) {
            crate::flow_quick_actions::open_quick_task_menu(
                *self,
                img,
                prefix,
                task,
                allow_annotate,
            );
            return;
        }
        if flags.contains(AfterCaptureTasks::ShowAfterCaptureWindow) {
            crate::flow_capture_upload::open_after_capture_window(
                *self,
                img,
                prefix,
                task,
            );
            return;
        }
        self.finish_captured_image_with_task(img, prefix, task, allow_annotate, None);
    }

    pub fn finish_captured_image_with_task(
        &self,
        img: RgbaImage,
        prefix: &str,
        task: TaskSettings,
        allow_annotate: bool,
        name_override: Option<String>,
    ) {
        self.latest_captured_image
            .with(|cell| *cell.borrow_mut() = Some(img.clone()));
        crate::sound_service::play(sharex_core::NotificationSound::Capture, &task);
        let flags = task.after_capture_job;
        if allow_annotate && flags.contains(AfterCaptureTasks::AnnotateImage) {
            self.editing_task
                .with(|cell| *cell.borrow_mut() = Some(task));
            self.open_editor_with_image(img);
            return;
        }
        if allow_annotate && flags.contains(AfterCaptureTasks::OpenInPhotoEditor) {
            self.editing_task
                .with(|cell| *cell.borrow_mut() = Some(task));
            self.open_photo_editor_with_image(img, Some(prefix));
            return;
        }

        let copy = flags.contains(AfterCaptureTasks::CopyImageToClipboard);
        let save = flags.contains(AfterCaptureTasks::SaveImageToFile);
        let dir = capture_service::task_screenshots_dir(&task, Some(img.dimensions()));
        let target_path = if let Some(ref stem) = name_override {
            let trimmed = stem.trim();
            if trimmed.is_empty() {
                None
            } else {
                let with_ext = if trimmed.to_ascii_lowercase().ends_with(".png") {
                    trimmed.to_owned()
                } else {
                    format!("{trimmed}.png")
                };
                Some(dir.join(with_ext))
            }
        } else {
            None
        };
        let pending = crate::flow_capture_upload::PendingCaptureSave {
            img: Arc::new(img),
            prefix: prefix.to_owned(),
            task,
            copy,
        };
        let target = match target_path {
            Some(path) if save => match handle_exists_file(path.clone(), pending.task.image().file_exist_action) {
                ExistingFile::Use(path) => CaptureTarget::File(path),
                ExistingFile::Cancel => CaptureTarget::kept(&path),
                ExistingFile::Ask(path) => {
                    crate::flow_capture_upload::open_file_exist_window(
                        *self,
                        path,
                        crate::flow_capture_upload::PendingSave::Capture(pending),
                    );
                    return;
                }
            },
            Some(path) => CaptureTarget::NotSaved { name: sharex_core::files::file_name(&path), reason: None },
            None => CaptureTarget::Automatic,
        };
        self.complete_pending_capture_after_file_exist(pending, target);
    }

    pub(crate) fn complete_pending_capture_after_file_exist(
        &self,
        pending: crate::flow_capture_upload::PendingCaptureSave,
        target: CaptureTarget,
    ) {
        let flags = pending.task.after_capture_job;
        let dir = capture_service::task_screenshots_dir(&pending.task, Some(pending.img.dimensions()));
        let (name, path, reason) = match target {
            CaptureTarget::Automatic => {
                let name = capture_service::automatic_file_name(&pending.prefix);
                let path = flags.contains(AfterCaptureTasks::SaveImageToFile).then(|| dir.join(&name));
                (name, path, None)
            }
            CaptureTarget::File(path) => (sharex_core::files::file_name(&path), Some(path), None),
            CaptureTarget::NotSaved { name, reason } => (name, None, reason),
        };
        let mut saved = SavedCapture { name, path: None, reason, error: None };
        if let Some(path) = path
            && let Err(error) = saved.save(&pending, path)
        {
            saved.error = Some(error);
        }
        // The tests answer the dialog themselves.
        let can_ask = cfg!(test) || !crate::store_settings::headless();
        if !can_ask || !flags.contains(AfterCaptureTasks::SaveImageToFileWithDialog) {
            self.run_after_capture_tasks(pending, saved);
            return;
        }
        let automatic_error = saved.error.as_ref().map(|error| format!("The automatic save failed: {error:#}"));
        let store = *self;
        self.spawn_on_app_owner(async move {
            store.save_with_dialog(&pending, &mut saved, dir).await;
            let task = pending.task.clone();
            // Without the dialog's file the after-capture tasks report it. With one, they go on, so it is shown after them.
            let missed = automatic_error.filter(|_| saved.path.is_some());
            store.run_after_capture_tasks(pending, saved);
            if let Some(error) = missed {
                store.show_capture_error(&error, &task);
            }
        });
    }

    /// Asks where to save the capture, again if it can't be saved there. A cancel keeps what is saved already.
    async fn save_with_dialog(
        self,
        pending: &crate::flow_capture_upload::PendingCaptureSave,
        saved: &mut SavedCapture,
        dir: PathBuf,
    ) {
        loop {
            let picked = pick_save_path(
                SaveDialog::new()
                    .title(sharex_core::text::after_capture_task_description(
                        AfterCaptureTasks::SaveImageToFileWithDialog,
                    ))
                    .file_name(saved.name.clone())
                    .directory(dir.clone()),
            );
            let chosen = match picked.await {
                Ok(Some(chosen)) => chosen,
                Ok(None) => {
                    saved.reason = Some("Save cancelled.".to_owned());
                    return;
                }
                Err(error) => {
                    let message = format!("The save dialog failed: {error}");
                    self.show_capture_error(&message, &pending.task);
                    saved.reason = Some(message);
                    return;
                }
            };
            match saved.save(pending, chosen.clone()) {
                Ok(()) => return,
                Err(error) => {
                    self.show_capture_error(&format!("Could not save {}: {error:#}", chosen.display()), &pending.task);
                }
            }
        }
    }

    /// Runs the after-capture tasks that follow the save.
    fn run_after_capture_tasks(&self, pending: crate::flow_capture_upload::PendingCaptureSave, saved: SavedCapture) {
        let img = (*pending.img).clone();
        let task = pending.task;
        let flags = task.after_capture_job;
        let copy = pending.copy;
        let w = img.width();
        let h = img.height();

        // AutoClearClipboard clears before the after-capture jobs copy the capture,
        // file or path to the clipboard, as C# WorkerTask.DoThreadJob does, so those
        // results survive. Only captures that will upload clear, and dispatch does
        // not clear again.
        if flags.contains(AfterCaptureTasks::UploadImageToHost)
            && !self.uploads_disabled_untracked()
        {
            crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        }

        if flags.contains(AfterCaptureTasks::PinToScreen) {
            crate::flow_quick_actions::pin_image(*self, img.clone());
        }
        if flags.contains(AfterCaptureTasks::SendImageToPrinter) {
            crate::flow_quick_actions::open_print_window(*self, img.clone(), false);
        }
        if flags.contains(AfterCaptureTasks::DoOCR) {
            let store = *self;
            let ocr_img = img.clone();
            if crate::store_settings::headless() {
                self.status_line.set(tr(m::MainMenuBuilder_OCR).to_owned());
            } else {
                let job = blocking(move || -> anyhow::Result<String> {
                    let res = sharex_ocr::recognize(&ocr_img)?;
                    Ok(res.text(false, false, "\n"))
                });
                self.spawn_on_app_owner(async move {
                    match job.await {
                        Ok(Ok(txt)) if !txt.trim().is_empty() => {
                            let _ = sharex_core::clipboard::copy_text(&txt);
                            crate::flow_upload_dialogs::open_output_box(
                                store,
                                "OCR".to_owned(),
                                txt,
                            );
                        }
                        Ok(Ok(_)) => store.status_line.set("OCR found no text.".to_owned()),
                        Ok(Err(e)) => store.status_line.set(format!("OCR failed: {e}")),
                        Err(e) => store.status_line.set(format!("OCR error: {e}")),
                    }
                });
            }
        }
        if flags.contains(AfterCaptureTasks::ScanQRCode) {
            let decoded = sharex_tools::qr_code::scan(&img);
            if decoded.is_empty() {
                self.status_line.set("No QR code found in capture.".to_owned());
            } else {
                let joined = decoded.join("\n");
                if !crate::store_settings::headless() {
                    let _ = sharex_core::clipboard::copy_text(&joined);
                }
                crate::flow_upload_dialogs::open_output_box(
                    *self,
                    "QR Code".to_owned(),
                    joined,
                );
            }
        }

        let SavedCapture { name: file_name, path, reason, error } = saved;
        let copy_error = (copy && !crate::store_settings::headless())
            .then(|| sharex_core::clipboard::copy_image(&img).err())
            .flatten()
            .map(|error| error.context("failed to copy image to clipboard"));
        // A saved file is listed even when the copy failed.
        let (result, copy_error) = match (error, copy_error) {
            (Some(error), _) => (Err(error), None),
            (None, Some(error)) if path.is_none() => (Err(error), None),
            (None, copy_error) => (Ok(()), copy_error),
        };

        match result {
            Ok(()) => {
                let history_item = path.as_deref().and_then(|path| capture_service::append_history_item(path, &file_name));
                #[cfg(test)]
                if copy {
                    crate::uploaders_views::record_clipboard_event("copy");
                }
                if let Some(ref saved) = path
                    && !crate::store_settings::headless()
                {
                    if flags.contains(AfterCaptureTasks::CopyFileToClipboard) {
                        let _ = sharex_core::clipboard::copy_file(saved);
                    }
                    if flags.contains(AfterCaptureTasks::CopyFilePathToClipboard) {
                        let _ = sharex_core::clipboard::copy_text(&saved.display().to_string());
                    }
                    if flags.contains(AfterCaptureTasks::CopyFolderPathToClipboard)
                        && let Some(parent) = saved.parent()
                    {
                        let _ = sharex_core::clipboard::copy_text(&parent.display().to_string());
                    }
                    if flags.contains(AfterCaptureTasks::ShowInExplorer) {
                        sharex_core::shell::show_in_explorer(saved);
                    }
                }

                if flags.contains(AfterCaptureTasks::PerformActions)
                    && let Some(ref saved) = path
                    && let Some(ref actions) = task.external_programs
                    && !crate::store_settings::headless()
                {
                    let actions_clone = actions.clone();
                    let saved_clone = saved.clone();
                    let store = *self;
                    let job = blocking(move || {
                        sharex_core::external_program::run_all(&actions_clone, &saved_clone)
                    });
                    self.spawn_on_app_owner(async move {
                        if let Ok(Err(failed)) = job.await {
                            store
                                .status_line
                                .set(format!("External action failed: {}", failed.display()));
                        }
                    });
                }
                let id = self.next_id.get_untracked();
                self.next_id.set(id + 1);
                let path_str = path.as_ref().map(|p| p.to_string_lossy().into_owned());
                let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let should_upload = flags.contains(AfterCaptureTasks::UploadImageToHost)
                    && !self.uploads_disabled_untracked();
                let entry = CaptureEntry {
                    id,
                    label: file_name.clone(),
                    dimensions: format!("{w}×{h}"),
                    status: tr(if should_upload {
                        m::UploadTask_DoUploadJob_Uploading
                    } else {
                        m::UploadTask_OnUploadCompleted_Done
                    })
                    .to_owned(),
                    task_status: if should_upload {
                        TaskStatus::Working
                    } else {
                        TaskStatus::Completed
                    },
                    path: path_str.clone(),
                    url: None,
                    shortened_url: None,
                    thumbnail_url: None,
                    deletion_url: None,
                    thumbnail_file: None,
                    error: None,
                    host: if should_upload {
                        task.image_destination.clone()
                    } else {
                        String::new()
                    },
                    data_kind: sharex_uploaders::DataKind::Image,
                    started: chrono::Local::now(),
                    progress: None,
                    upload_cancel: should_upload.then_some(cancel_flag),
                    downloading: false,
                    upload_result: None,
                    image_preview: if path.is_none() {
                        Some((ImageSrc::rgba(w, h, img.as_raw().clone()), w, h))
                    } else {
                        None
                    },
                };
                if path.is_some() {
                    // Saved captures load on-demand from disk via `ThumbService` and
                    // `selected_or_latest_image()`, so drop the full in-RAM RGBA copy.
                    self.latest_captured_image
                        .with(|cell| *cell.borrow_mut() = None);
                }
                self.entries.update(|list| list.insert(0, entry.clone()));
                if flags.contains(AfterCaptureTasks::SaveThumbnailImageToFile)
                    && !crate::store_settings::headless()
                {
                    // A capture that is not saved still gets its thumbnail, in the screenshots folder.
                    let saved = path.clone().unwrap_or_else(|| {
                        capture_service::task_screenshots_dir(&task, Some((w, h))).join(&file_name)
                    });
                    crate::capture_thumbnail::start(*self, id, &pending.img, &saved, &task.image());
                }
                if !should_upload {
                    self.record_recent_task_from_entry(&entry);
                    let general = task.general();
                    let unsaved = path.is_none().then(|| Arc::new(img.clone()));
                    crate::notification::show_task_completed_toast(*self, &general, &task.advanced().balloon_tip_content_format, &entry, unsaved);
                }
                if let Some(item) = history_item {
                    self.history_links
                        .with(|links| links.borrow_mut().insert(id, item.id));
                    self.history_items.update(|items| items.insert(0, item));
                    self.refresh_history();
                } else if path.is_none() {
                    self.thumbs
                        .with(|thumbs| thumbs.store_session_image(id, Arc::new(img.clone())));
                }
                self.main_view.set(MainView::Tasks);
                self.status_line.set(match (&path, reason) {
                    (Some(p), _) => format!("Saved {w}×{h} → {}", p.display()),
                    (None, Some(reason)) => reason,
                    (None, None) => format!("Captured {w}×{h} to clipboard"),
                });
                if let Some(error) = copy_error {
                    self.show_capture_error(&format!("Capture clipboard error: {error:#}"), &task);
                }

                let delete_after = flags.contains(AfterCaptureTasks::DeleteFile);
                let path_to_delete = path.filter(|_| delete_after);
                if should_upload {
                    if flags.contains(AfterCaptureTasks::ShowBeforeUploadWindow) {
                        crate::flow_capture_upload::open_before_upload_for_capture(
                            *self,
                            id,
                            img,
                            file_name,
                            path_to_delete,
                            task,
                        );
                        return;
                    }
                    let app_cfg = crate::store_settings::load_app_config();
                    if let Some(limit) = crate::flow_upload_dialogs::large_file_limit(
                        app_cfg.show_large_file_size_warning,
                        self.binary_units.get_untracked(),
                    ) {
                        let est = u64::from(w) * u64::from(h) * 4;
                        if est > limit && !crate::store_settings::headless() {
                            crate::flow_upload_dialogs::open_large_file_confirm_capture(
                                *self,
                                id,
                                Arc::new(img),
                                file_name,
                                path_to_delete,
                                task,
                            );
                            return;
                        }
                    }
                    self.dispatch_captured_image_upload(id, img, file_name, path_to_delete, task);
                } else if delete_after && let Some(saved) = path_to_delete {
                    let _ = std::fs::remove_file(saved);
                }
            }
            Err(err) => {
                let message = format!("Capture save/clipboard error: {err}");
                crate::notification::show_task_error_toast(*self, &task.general(), &message);
                self.status_line.set(message);
            }
        }
    }

    pub fn dispatch_captured_image_upload(
        &self,
        id: u64,
        img: RgbaImage,
        file_name: String,
        path_to_delete: Option<PathBuf>,
        task: TaskSettings,
    ) {
        // The setting or system policy may have changed while a prompt was open.
        if !self.ensure_upload_allowed() {
            self.entries.update(|entries| {
                if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                    entry.task_status = TaskStatus::Stopped;
                    entry.status = tr(m::UploadTask_OnUploadCompleted_Stopped).to_owned();
                    entry.upload_cancel = None;
                    entry.progress = None;
                }
            });
            return;
        }
        if crate::store_settings::headless() {
            self.status_line
                .set(format!("Queued capture upload: {file_name}"));
            return;
        }
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let dests = Self::destinations_from_task(&task);
        let cancel_flag = self
            .entries
            .with_untracked(|list| {
                list.iter()
                    .find(|e| e.id == id)
                    .and_then(|e| e.upload_cancel.clone())
            })
            .unwrap_or_else(|| Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let needs_preview = (task
            .after_upload_job
            .contains(AfterUploadTasks::ShowAfterUploadWindow)
            || task.general().show_toast_notification_after_task_completed)
            && self.entries.with_untracked(|entries| {
                entries.iter().any(|entry| entry.id == id && entry.path.is_some())
            });
        let interaction = self.uploader_interaction();
        let task_for_route = task.clone();
        let early_url = early_copy_url(&task);
        let job = blocking(move || -> anyhow::Result<_> {
            let image = image::DynamicImage::ImageRgba8(img);
            let mut encoded = Vec::new();
            image.write_to(
                &mut std::io::Cursor::new(&mut encoded),
                image::ImageFormat::Png,
            )?;
            let job = sharex_uploaders::Job {
                cancel: cancel_flag,
                early_url,
                ..Default::default()
            };
            let routed = crate::uploaders_views::upload_routed_with_resolution(
                &job,
                &cfg,
                &dests,
                Some(&task_for_route),
                sharex_uploaders::DataKind::Image,
                Arc::from(encoded),
                &file_name,
                &interaction,
            );
            let preview = (needs_preview && routed.result.errors.is_empty()).then(|| {
                const MAX_PREVIEW_EDGE: u32 = 800;
                if image.width() > MAX_PREVIEW_EDGE || image.height() > MAX_PREVIEW_EDGE {
                    image.thumbnail(MAX_PREVIEW_EDGE, MAX_PREVIEW_EDGE).into_rgba8()
                } else {
                    image.into_rgba8()
                }
            });
            if let Some(p) = path_to_delete {
                let _ = std::fs::remove_file(p);
            }
            Ok((routed, preview))
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(Ok((routed, preview))) => {
                    store.apply_routed_host(id, routed.resolution.as_ref());
                    store.apply_clipboard_and_after_upload(
                        "Capture upload",
                        routed.result,
                        &task,
                        &cfg,
                        Some(id),
                        preview,
                    );
                }
                Ok(Err(err)) => {
                    log::warn!("Capture encode failed: {err}");
                    store.status_line.set(format!("Capture encode failed: {err}"));
                }
                Err(err) => {
                    log::warn!("Capture upload failed: {err}");
                    store.status_line.set(format!("Capture upload failed: {err}"));
                }
            }
        });
    }

    fn schedule_capture_with_task(
        &self,
        task: TaskSettings,
        action: impl FnOnce(TaskSettings) + 'static,
    ) {
        let delay = task.capture().screenshot_delay.max(0.0);
        if task.use_default_capture_settings
            && self.screenshot_delay_just_once.get_untracked()
            && delay > 0.0
        {
            self.screenshot_delay.set(0.0);
            self.persist_config();
        }
        let headless = crate::store_settings::headless();
        let wait = Duration::try_from_secs_f64(delay).unwrap_or_default();
        let general = task.general();
        let closed = crate::notification::close_before_capture(*self, &general);
        if headless || (wait.is_zero() && !closed) {
            action(task);
            return;
        }
        let store = *self;
        self.captures_waiting.update(|n| *n += 1);
        self.spawn_on_app_owner(async move {
            if !wait.is_zero() {
                timer(wait).await;
            }
            // Another task may have finished during the delay.
            if crate::notification::close_before_capture(store, &general) || (closed && wait.is_zero()) {
                timer(crate::notification::NOTIFICATION_GONE).await;
            }
            action(task);
            store.captures_waiting.update(|n| *n -= 1);
        });
    }

    fn record_headless_capture_with_task(
        &self,
        label_prefix: &str,
        dimensions: String,
        task: &TaskSettings,
    ) {
        let flags = task.after_capture_job;
        let copy = flags.contains(AfterCaptureTasks::CopyImageToClipboard);
        let save = flags.contains(AfterCaptureTasks::SaveImageToFile);
        let upload = flags.contains(AfterCaptureTasks::UploadImageToHost)
            && !self.uploads_disabled_untracked();
        let dest = if task.image_destination == "FileUploader" {
            task.image_file_destination.as_str()
        } else {
            task.image_destination.as_str()
        };
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let entry = CaptureEntry {
            id,
            label: format!("{label_prefix} #{id}"),
            dimensions,
            status: tr(m::UploadTask_OnUploadCompleted_Done).to_owned(),
            task_status: TaskStatus::Completed,
            path: None,
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: String::new(),
            data_kind: sharex_uploaders::DataKind::Image,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.main_view.set(MainView::Tasks);
        let mut status = format!(
            "Captured {label_prefix} #{id} (clipboard={copy}, file={save}, upload={upload}, dest={dest})"
        );
        if task.override_screenshots_folder && !task.screenshots_folder.trim().is_empty() {
            status.push_str(&format!(", dir={}", capture_service::task_screenshots_dir(task, None).display()));
        }
        self.status_line.set(status);
    }

    pub fn trigger_fullscreen_capture(&self) {
        self.trigger_fullscreen_capture_with_task(self.default_task_settings());
    }

    pub fn trigger_fullscreen_capture_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Fullscreen Capture",
                    "Primary Monitor".to_owned(),
                    &task,
                );
                return;
            }
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            store.finish_capture("Fullscreen", shot, |shot| Some(shot.image), task);
        });
    }

    /// Draws the cursor into `shot`, cuts the capture out of it and runs the after-capture tasks. `name` starts the
    /// file name.
    fn finish_capture(
        &self,
        name: &str,
        shot: anyhow::Result<Screenshot>,
        cut: impl FnOnce(Screenshot) -> Option<RgbaImage>,
        task: TaskSettings,
    ) {
        let image = shot.and_then(|mut shot| {
            if task.capture().show_cursor {
                capture_service::draw_cursor(&mut shot);
            }
            cut(shot).ok_or_else(|| anyhow::anyhow!("the area is outside the captured screen"))
        });
        match image {
            Ok(image) => self.record_captured_image_with_task(image, name, task, true),
            Err(err) if err.is::<sharex_capture::CaptureCancelled>() => {
                self.status_line.set("Capture cancelled.".to_owned());
            }
            Err(err) => self.show_capture_error(&format!("Capture failed: {err:#}"), &task),
        }
    }

    /// Shows a failed capture in the status line and as a toast, because the main window may be hidden.
    fn show_capture_error(&self, message: &str, task: &TaskSettings) {
        log::warn!("{message}");
        crate::notification::show_task_error_toast(*self, &task.general(), message);
        self.status_line.set(message.to_owned());
    }

    pub fn capture_window(&self, handle: u64) {
        self.capture_window_with_task(handle, self.default_task_settings());
    }

    pub fn capture_window_with_task(&self, handle: u64, task: TaskSettings) {
        self.active_flyout.set(None);
        self.capture_submenu.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Window Capture",
                    format!("Window 0x{handle:x}"),
                    &task,
                );
                return;
            }
            if sharex_capture::compositor_draws_windows() {
                store.capture_compositor_window(Some(handle), "Window", task);
                return;
            }
            let finish = move |mut task: TaskSettings| {
                let Some((window, client)) = sharex_capture::window_by_handle(handle) else {
                    store.show_capture_error("Selected window is no longer available.", &task);
                    return;
                };
                let rect = if task.capture().capture_client_area {
                    client
                } else {
                    window.bounds
                };
                task.captured_window = Some((window.title, window.app_name));
                let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
                store.finish_capture("Window", shot, |shot| shot.crop(rect), task);
            };
            let (minimized, active) = sharex_capture::restore_and_activate_window(handle);
            let wait_ms = if minimized { 250 } else { 0 } + if !active { 100 } else { 0 };
            if wait_ms > 0 {
                store.captures_waiting.update(|n| *n += 1);
                store.spawn_on_app_owner(async move {
                    timer(Duration::from_millis(wait_ms)).await;
                    finish(task);
                    store.captures_waiting.update(|n| *n -= 1);
                });
            } else {
                finish(task);
            }
        });
    }

    pub fn capture_active_window_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |mut task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Active Window Capture",
                    "Active Window".to_owned(),
                    &task,
                );
                return;
            }
            if sharex_capture::compositor_draws_windows() {
                store.capture_compositor_window(None, "ActiveWindow", task);
                return;
            }
            let Some((window, client)) = sharex_capture::active_window() else {
                store.show_capture_error("No active window found.", &task);
                return;
            };
            let rect = if task.capture().capture_client_area {
                client
            } else {
                window.bounds
            };
            task.captured_window = Some((window.title, window.app_name));
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            store.finish_capture("ActiveWindow", shot, |shot| shot.crop(rect), task);
        });
    }

    /// Captures a window the compositor draws itself ([`sharex_capture::compositor_window_image`]), off the UI thread:
    /// the compositor takes a while to save it.
    fn capture_compositor_window(&self, handle: Option<u64>, prefix: &'static str, task: TaskSettings) {
        let store = *self;
        let show_cursor = task.capture().show_cursor;
        let job = blocking(move || sharex_capture::compositor_window_image(handle, show_cursor));
        self.captures_waiting.update(|n| *n += 1);
        self.spawn_on_app_owner(async move {
            match job.await {
                Ok(result) => store.record_compositor_window(result, prefix, task),
                Err(err) => store.show_capture_error(&format!("Capture failed: {err}"), &task),
            }
            store.captures_waiting.update(|n| *n -= 1);
        });
    }

    fn record_compositor_window(
        &self,
        result: anyhow::Result<(sharex_capture::WindowInfo, image::RgbaImage)>,
        prefix: &str,
        mut task: TaskSettings,
    ) {
        match result {
            Ok((window, image)) => {
                task.captured_window = Some((window.title, window.app_name));
                self.record_captured_image_with_task(image, prefix, task, true);
            }
            Err(err) => self.show_capture_error(&format!("Capture failed: {err:#}"), &task),
        }
    }

    pub fn capture_custom_window_with_task(&self, task: TaskSettings) {
        let title = task.capture().capture_custom_window.clone();
        if title.is_empty() {
            self.show_capture_error(tr(m::UnableToFindAWindowWithSpecifiedWindowTitle), &task);
            return;
        }
        if crate::store_settings::headless() {
            self.record_headless_capture_with_task(
                "Custom Window Capture",
                title,
                &task,
            );
            return;
        }
        match sharex_capture::find_window(&title) {
            Some(handle) => self.capture_window_with_task(handle, task),
            None => self.show_capture_error(tr(m::UnableToFindAWindowWithSpecifiedWindowTitle), &task),
        }
    }

    pub fn capture_monitor(&self, index: usize) {
        self.capture_monitor_with_task(index, self.default_task_settings());
    }

    pub fn capture_monitor_with_task(&self, index: usize, task: TaskSettings) {
        self.active_flyout.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    &format!("Monitor {} Capture", index + 1),
                    format!("Monitor {}", index + 1),
                    &task,
                );
                return;
            }
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            let cut = |shot: Screenshot| shot.crop(shot.monitors.get(index)?.bounds);
            store.finish_capture(&format!("Monitor{}", index + 1), shot, cut, task);
        });
    }

    pub fn capture_active_monitor_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Active Monitor Capture",
                    "Active Monitor".to_owned(),
                    &task,
                );
                return;
            }
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            let cut = |shot: Screenshot| {
                let (x, y) = shot.pointer().unwrap_or(shot.origin);
                let monitor = shot.monitor_at(x, y).and_then(|m| shot.crop(m.bounds));
                Some(monitor.unwrap_or(shot.image))
            };
            store.finish_capture("ActiveMonitor", shot, cut, task);
        });
    }

    pub fn capture_custom_region_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        let r = task.capture().capture_custom_region;
        let rect = PixelRect {
            x: r.x,
            y: r.y,
            width: r.width.max(0) as u32,
            height: r.height.max(0) as u32,
        };
        if rect.width == 0 || rect.height == 0 {
            self.show_capture_error("Custom region has zero size.", &task);
            return;
        }
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Custom Region Capture",
                    format!("{}×{} at ({}, {})", rect.width, rect.height, rect.x, rect.y),
                    &task,
                );
                return;
            }
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            store.finish_capture("CustomRegion", shot, |shot| shot.crop(rect), task);
        });
    }

    pub fn capture_last_region(&self) {
        self.capture_last_region_with_task(self.default_task_settings());
    }

    pub fn capture_last_region_with_task(&self, task: TaskSettings) {
        let regions = self.last_region.with(|slot| slot.borrow().clone());
        let Some(rect) = regions.iter().copied().reduce(|all, one| all.union(&one)) else {
            self.open_region_capture_with_task(task);
            return;
        };
        self.active_flyout.set(None);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            if crate::store_settings::headless() {
                store.record_headless_capture_with_task(
                    "Last Region Capture",
                    format!("{}×{} at ({}, {})", rect.width, rect.height, rect.x, rect.y),
                    &task,
                );
                return;
            }
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            let cut = |shot: Screenshot| {
                let mut cropped = capture_service::crop_screenshot(&shot, rect)?;
                // Several rectangles keep their gaps transparent, as C# ShareX does.
                if regions.len() > 1 {
                    let in_crop: Vec<_> = regions
                        .iter()
                        .map(|r| {
                            CaptureRegion::rectangle(RectD::new(
                                f64::from(r.x - rect.x),
                                f64::from(r.y - rect.y),
                                f64::from(r.width),
                                f64::from(r.height),
                            ))
                        })
                        .collect();
                    mask_region(&mut cropped, &in_crop);
                }
                Some(cropped)
            };
            store.finish_capture("Region", shot, cut, task);
        });
    }

    pub fn open_region_capture(&self) {
        self.open_region_capture_with_task(self.default_task_settings());
    }

    pub fn open_transparent_region_capture_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        self.region_select_callback.with(|c| {
            c.borrow_mut().take();
        });
        let rc = &task.capture().region_capture_options;
        let opts = RegionOverlayOptions {
            select_only: false,
            transparent_region: true,
            enable_annotations: false,
            quick_capture: rc.quick_capture,
            detect_windows: rc.detect_windows,
            multi_region_mode: rc.multi_region_mode,
            show_magnifier: rc.show_magnifier,
            show_info: rc.show_info,
            show_fps: rc.show_fps,
            show_screen_crosshair: rc.show_screen_crosshair,
            show_center_crosshair: rc.show_center_crosshair,
            magnifier_size: rc.magnifier_size.clamp(50, 500) as u32,
            magnifier_pixel_count: rc.magnifier_pixel_count.clamp(3, 35) as u32,
            editor_options: task.image_editor_options(),
        };
        self.region_options.set(opts);
        let store = *self;
        self.schedule_capture_with_task(task, move |task| {
            store.pending_task.with(|cell| *cell.borrow_mut() = Some(task));
            store.region_backdrop.set(None);
            store.pending_screenshot.replace(None);
            store.region_open.set(true);
            store.status_line.set(tr(m::MainMenuBuilder_RegionTransparent).to_owned());
        });
    }

    /// Whether uploads are disabled by either `SystemOptions.DisableUpload` or the current `DisableUpload` setting (reactive).
    pub fn uploads_disabled(&self) -> bool {
        crate::debug_menu::disable_upload_policy() || self.disable_upload.get()
    }

    /// Untracked check for whether uploads are disabled by system policy or the current `DisableUpload` setting.
    pub fn uploads_disabled_untracked(&self) -> bool {
        crate::debug_menu::disable_upload_policy() || self.disable_upload.get_untracked()
    }

    /// Refusal message if uploads are currently disabled by system policy or user setting.
    pub fn upload_refusal_untracked(&self) -> Option<&'static str> {
        crate::debug_menu::upload_refusal_message(
            crate::debug_menu::disable_upload_policy(),
            self.disable_upload.get_untracked(),
        )
    }

    /// Enforces `SystemOptions.DisableUpload` + `ApplicationConfig.DisableUpload` before dispatching any upload/URL action.
    pub fn ensure_upload_allowed(&self) -> bool {
        if let Some(msg) = self.upload_refusal_untracked() {
            self.status_line.set(msg.to_owned());
            return false;
        }
        true
    }

    pub fn test_image_upload(&self, as_file: bool) {
        crate::debug_menu::run_test_image_upload(*self, as_file);
    }

    pub fn open_region_capture_with_task(&self, task: TaskSettings) {
        if self.region_open.get_untracked() || self.omasnap_in_flight.get_untracked() {
            return;
        }
        // `SHAREX_PROFILE_STARTUP=1 RUST_LOG=info` traces hotkey to first overlay frame.
        sharex_capture::profile::start("region capture: requested");
        self.active_flyout.set(None);
        self.region_select_callback.with(|c| {
            c.borrow_mut().take();
        });
        let rc = &task.capture().region_capture_options;
        let use_omasnap = rc.use_omasnap
            && !rc.multi_region_mode
            && !crate::store_settings::headless()
            && crate::omasnap::is_available();
        let store = *self;
        if use_omasnap {
            self.omasnap_in_flight.set(true);
            self.schedule_capture_with_task(task, move |task| {
                if store.region_open.get_untracked() {
                    store.omasnap_in_flight.set(false);
                    return;
                }
                let detect_windows = task.capture().region_capture_options.detect_windows;
                let job = blocking(move || crate::omasnap::capture_region(detect_windows));
                store.spawn_on_app_owner(async move {
                    let result = job.await;
                    match result {
                        Ok(crate::omasnap::OmaSnapOutcome::Captured(img)) => {
                            store.record_captured_image_with_task(img, "Region", task, true);
                            store.schedule_memory_reclaim();
                        }
                        Ok(crate::omasnap::OmaSnapOutcome::Cancelled) => {}
                        Ok(crate::omasnap::OmaSnapOutcome::Failed(err)) => {
                            log::warn!(
                                "OmaSnap region capture failed ({err}); falling back to built-in overlay"
                            );
                            store.open_builtin_region_capture_now(task);
                        }
                        Err(err) => {
                            log::warn!(
                                "OmaSnap region capture task failed ({err}); falling back to built-in overlay"
                            );
                            store.open_builtin_region_capture_now(task);
                        }
                    }
                    // Last, so there is no moment between this and the fallback overlay with neither open.
                    store.omasnap_in_flight.set(false);
                });
            });
            return;
        }
        self.schedule_capture_with_task(task, move |task| {
            store.open_builtin_region_capture_now(task);
        });
    }

    fn open_builtin_region_capture_now(&self, task: TaskSettings) {
        if self.region_open.get_untracked() {
            return;
        }
        self.region_select_callback.with(|c| {
            c.borrow_mut().take();
        });
        let rc = &task.capture().region_capture_options;
        let opts = RegionOverlayOptions {
            select_only: false,
            transparent_region: false,
            enable_annotations: true,
            quick_capture: rc.quick_capture,
            detect_windows: rc.detect_windows,
            multi_region_mode: rc.multi_region_mode,
            show_magnifier: rc.show_magnifier,
            show_info: rc.show_info,
            show_fps: rc.show_fps,
            show_screen_crosshair: rc.show_screen_crosshair,
            show_center_crosshair: rc.show_center_crosshair,
            magnifier_size: rc.magnifier_size.clamp(50, 500) as u32,
            magnifier_pixel_count: rc.magnifier_pixel_count.clamp(3, 35) as u32,
            editor_options: task.image_editor_options(),
        };
        self.region_options.set(opts);
        let show_cursor = task.capture().show_cursor;
        let detect_windows = rc.detect_windows;
        self.pending_task.with(|cell| *cell.borrow_mut() = Some(task));
        let shot = (!crate::store_settings::headless()).then(|| capture_service::capture_desktop_with_cursor(show_cursor));
        self.show_region_selection(shot, detect_windows);
    }

    /// Opens the region selection over the captured screen, or over the live one when the capture failed. Cancelling the
    /// system's prompt ends the region capture.
    fn show_region_selection(&self, shot: Option<anyhow::Result<Screenshot>>, detect_windows: bool) {
        if let Some(Err(err)) = &shot
            && err.is::<sharex_capture::CaptureCancelled>()
        {
            self.cancel_region_selection();
            self.status_line.set("Capture cancelled.".to_owned());
            return;
        }
        if let Some(Ok(shot)) = shot {
            let w = shot.image.width();
            let h = shot.image.height();
            let scale = shot
                .monitors
                .first()
                .map(|m| m.pixels_per_point())
                .unwrap_or(1.0);
            // One copy of the frame, shared by the overlay texture and the color sampler.
            let raw = Arc::new(shot.image.as_raw().clone());
            let image = ImageSrc::rgba(w, h, SharedRgba(Arc::clone(&raw)));
            let bounds = shot.bounds();
            let snap_rects = if detect_windows {
                shot.windows
                    .iter()
                    .filter(|win| win.kind.is_window())
                    .map(|win| win.bounds.offset(-bounds.x, -bounds.y))
                    .collect()
            } else {
                Vec::new()
            };
            let monitors = shot
                .monitors
                .iter()
                .map(|mon| mon.bounds.offset(-bounds.x, -bounds.y))
                .collect();
            let initial_pointer = shot
                .pointer()
                .map(|(x, y)| (x - bounds.x, y - bounds.y));
            self.region_backdrop.set(Some(RegionBackdrop {
                image,
                pixel_width: w,
                pixel_height: h,
                scale,
                snap_rects,
                monitors,
                initial_pointer,
                raw_rgba: raw,
            }));
            sharex_capture::profile::mark("region capture: backdrop ready");
            self.pending_screenshot.replace(Some(shot));
        } else {
            self.region_backdrop.set(None);
            self.pending_screenshot.replace(None);
        }
        self.region_open.set(true);
        self.status_line.set(tr(m::MainMenuBuilder_Region).to_owned());
    }

    pub(crate) fn cancel_region_selection(&self) {
        self.region_select_callback.with(|c| {
            c.borrow_mut().take();
        });
        self.pending_task.with(|cell| cell.borrow_mut().take());
        self.region_open.set(false);
        self.region_backdrop.set(None);
        self.pending_screenshot.replace(None);
        self.schedule_memory_reclaim();
    }

    pub fn start_select_region(
        &self,
        on_selected: impl FnOnce(sharex_capture::PixelRect) + 'static,
    ) {
        self.active_flyout.set(None);
        let general = self.default_task_settings().general();
        if crate::notification::close_before_capture(*self, &general) {
            let store = *self;
            self.captures_waiting.update(|n| *n += 1);
            self.spawn_on_app_owner(async move {
                timer(crate::notification::NOTIFICATION_GONE).await;
                store.select_region_now(on_selected);
                store.captures_waiting.update(|n| *n -= 1);
            });
        } else {
            self.select_region_now(on_selected);
        }
    }

    fn select_region_now(
        &self,
        on_selected: impl FnOnce(sharex_capture::PixelRect) + 'static,
    ) {
        self.region_select_callback.with(|c| {
            *c.borrow_mut() = Some(Box::new(on_selected));
        });
        let rc = &self.default_task_settings().capture().region_capture_options;
        let detect_windows = rc.detect_windows;
        self.region_options.set(RegionOverlayOptions {
            select_only: true,
            transparent_region: false,
            enable_annotations: false,
            quick_capture: rc.quick_capture,
            detect_windows,
            multi_region_mode: false,
            show_magnifier: rc.show_magnifier,
            show_info: rc.show_info,
            show_fps: rc.show_fps,
            show_screen_crosshair: rc.show_screen_crosshair,
            show_center_crosshair: rc.show_center_crosshair,
            magnifier_size: rc.magnifier_size.clamp(50, 500) as u32,
            magnifier_pixel_count: rc.magnifier_pixel_count.clamp(3, 35) as u32,
            editor_options: Default::default(),
        });
        let shot = (!crate::store_settings::headless()).then(|| capture_service::capture_desktop_with_cursor(false));
        self.show_region_selection(shot, detect_windows);
    }

    /// `drawn`: the selection's pixels with the overlay's drawings, used in place of a crop of the screenshot.
    pub fn record_region_capture(&self, sel: RegionSelection, drawn: Option<RgbaImage>, shapes: Vec<CaptureRegion>) {
        // `drawn` is cut to its regions already; a crop made here is not.
        let cut = |mut image: RgbaImage| {
            mask_region(&mut image, &shapes);
            image
        };
        self.region_open.set(false);
        let scale = self
            .region_backdrop
            .with(|b| b.as_ref().map(|bg| bg.scale).unwrap_or(1.0));
        self.region_backdrop.set(None);
        let rect = sel.to_pixel_rect(scale);
        if let Some(cb) = self.region_select_callback.with(|c| c.borrow_mut().take()) {
            // The overlay starts at the screenshot's top left. Selection consumers
            // use desktop coordinates, which may start left of or above (0, 0).
            let desktop_rect = self.pending_screenshot.with(|slot| {
                slot.as_ref().map_or(rect, |shot| rect.offset(shot.origin.0, shot.origin.1))
            });
            self.pending_screenshot.replace(None);
            self.schedule_memory_reclaim();
            cb(desktop_rect);
            return;
        }
        let regions = if shapes.len() > 1 {
            shapes
                .iter()
                .map(|r| {
                    let local = r.bounds.to_pixels((rect.width as i32, rect.height as i32));
                    PixelRect { x: local.x + rect.x, y: local.y + rect.y, ..local }
                })
                .collect()
        } else {
            vec![rect]
        };
        self.last_region.with(|slot| *slot.borrow_mut() = regions);
        let task = self
            .pending_task
            .with(|cell| cell.borrow_mut().take())
            .unwrap_or_else(|| self.default_task_settings());

        if let Some(cropped) = drawn.or_else(|| {
            self.pending_screenshot
                .with(|slot| slot.as_ref().and_then(|shot| capture_service::crop_screenshot(shot, rect)))
                .map(cut)
        }) {
            self.pending_screenshot.replace(None);
            self.record_captured_image_with_task(cropped, "Region", task, true);
            self.schedule_memory_reclaim();
            return;
        }
        self.pending_screenshot.replace(None);
        if crate::store_settings::headless() {
            self.record_headless_capture_with_task(
                "Region Capture",
                format!("{}×{} at ({}, {})", rect.width, rect.height, rect.x, rect.y),
                &task,
            );
        } else {
            let shot = capture_service::capture_desktop_with_cursor(task.capture().show_cursor);
            let cut = |shot: Screenshot| capture_service::crop_screenshot(&shot, rect).map(cut);
            self.finish_capture("Transparent", shot, cut, task);
        }
        self.schedule_memory_reclaim();
    }

    pub fn open_external_url(&self, url: &str) {
        self.active_flyout.set(None);
        if !crate::store_settings::headless() {
            sharex_core::shell::open_url(url);
        }
        self.status_line.set(format!("Opened {url}"));
    }

    pub fn upload_file_path(&self, path: PathBuf, task: TaskSettings) {
        self.upload_file_path_inner(path, task, true, true);
    }

    pub fn upload_file_path_skip_before_window(&self, path: PathBuf, task: TaskSettings) {
        self.upload_file_path_inner(path, task, false, true);
    }

    pub fn upload_file_path_skip_large_warning(&self, path: PathBuf, task: TaskSettings) {
        self.upload_file_path_inner(path, task, false, false);
    }

    fn upload_file_path_inner(
        &self,
        path: PathBuf,
        task: TaskSettings,
        check_before: bool,
        check_large: bool,
    ) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if check_before
            && task
                .after_capture_job
                .contains(AfterCaptureTasks::ShowBeforeUploadWindow)
        {
            crate::flow_capture_upload::open_before_upload_for_file(*self, path, task);
            return;
        }
        if check_large
            && !crate::store_settings::headless()
            && let Ok(meta) = std::fs::metadata(&path)
        {
            let cfg = crate::store_settings::load_app_config();
            if let Some(limit) = crate::flow_upload_dialogs::large_file_limit(
                cfg.show_large_file_size_warning,
                self.binary_units.get_untracked(),
            ) && meta.len() > limit
            {
                crate::flow_upload_dialogs::open_large_file_confirm_file(*self, path, task);
                return;
            }
        }
        let original_name = original_file_name(&path);
        let file_name = file_upload_name(&path, &task);
        let data_kind = if is_image_file(&path) {
            sharex_uploaders::DataKind::Image
        } else if sharex_core::files::is_text_file(&path) {
            sharex_uploaders::DataKind::Text
        } else {
            sharex_uploaders::DataKind::File
        };
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let entry = CaptureEntry {
            id,
            label: file_name.clone(),
            dimensions: String::new(),
            status: tr(m::UploadTask_DoUploadJob_Uploading).to_owned(),
            task_status: TaskStatus::Working,
            path: Some(path.to_string_lossy().into_owned()),
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: task.file_destination.clone(),
            data_kind,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: Some(cancel_flag.clone()),
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.main_view.set(MainView::Tasks);
        if crate::store_settings::headless() {
            self.status_line.set(format!("Queued file upload: {file_name}"));
            return;
        }
        crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let dests = Self::destinations_from_task(&task);
        let interaction = self.uploader_interaction();
        let task_for_route = task.clone();
        let early_url = early_copy_url(&task);
        let job = blocking(move || -> anyhow::Result<sharex_uploaders::routes::RoutedUpload> {
            let bytes = std::fs::read(&path)?;
            let job = sharex_uploaders::Job {
                cancel: cancel_flag,
                early_url,
                ..Default::default()
            };
            Ok(crate::uploaders_views::upload_routed_with_resolution_as(
                &job,
                &cfg,
                &dests,
                Some(&task_for_route),
                data_kind,
                Arc::from(bytes),
                &original_name,
                &file_name,
                &interaction,
            ))
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(Ok(routed)) => {
                    store.apply_routed_host(id, routed.resolution.as_ref());
                    store.apply_clipboard_and_after_upload(
                        "File upload",
                        routed.result,
                        &task,
                        &cfg,
                        Some(id),
                        None,
                    );
                }
                Ok(Err(err)) => store.status_line.set(format!("Could not read file: {err}")),
                Err(err) => store.status_line.set(format!("File upload error: {err}")),
            }
        });
    }

    pub fn upload_files_batch(&self, paths: Vec<PathBuf>, task: TaskSettings) {
        let mut files = Vec::new();
        for p in paths {
            if p.is_file() {
                files.push(p);
            } else if p.is_dir()
                && let Ok(read) = std::fs::read_dir(&p)
            {
                for entry in read.flatten() {
                    let child = entry.path();
                    if child.is_file() {
                        files.push(child);
                    }
                }
            }
        }
        if files.is_empty() {
            return;
        }
        let app_cfg = crate::store_settings::load_app_config();
        if files.len() > 10 && app_cfg.show_multi_upload_warning {
            crate::flow_upload_dialogs::open_multi_upload_confirm(*self, files, task);
            return;
        }
        for p in files {
            self.upload_file_path(p, task.clone());
        }
    }

    pub fn upload_folder_path(&self, folder: PathBuf, task: TaskSettings) {
        self.upload_files_batch(vec![folder], task);
    }

    /// GPUI `ProcessTextUpload`: clipboard text that is a single URL follows the task's
    /// clipboard URL settings instead of uploading as text. Returns false when the caller
    /// should upload the text as-is.
    pub fn upload_clipboard_url_action(&self, text: &str, task: &TaskSettings) -> bool {
        let url = text.trim();
        if url.contains(char::is_whitespace) || !crate::flow_upload_dialogs::is_supported_url(url) {
            return false;
        }
        let upload = task.upload();
        if upload.clipboard_upload_url_contents {
            self.upload_url_value(url.to_owned(), task.clone());
        } else if upload.clipboard_upload_shorten_url {
            self.shorten_url_value(url.to_owned(), task.clone());
        } else if upload.clipboard_upload_share_url {
            self.share_url_value(url.to_owned(), task.clone());
        } else {
            return false;
        }
        true
    }

    /// C# `ProcessTextUpload`: with `ClipboardUploadAutoIndexFolder` on, clipboard text that
    /// is a folder path (at most 260 characters, as in C#) is indexed and the index uploaded
    /// instead of the path text. Returns false when the caller should upload the text as-is.
    pub fn upload_clipboard_folder_index_action(&self, text: &str, task: &TaskSettings) -> bool {
        if !task.upload().clipboard_upload_auto_index_folder
            || text.encode_utf16().count() > 260
            || !std::path::Path::new(text).is_dir()
        {
            return false;
        }
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return true;
        }
        if crate::store_settings::headless() {
            self.status_line
                .set(format!("Queued folder index upload: {text}"));
            return true;
        }
        // C# `IndexFolder` indexes on a background task with the task's saved indexer
        // settings and the application binary-units setting, and the uploaded file name
        // takes the extension of the indexer output the settings pick.
        let settings = task_indexer_settings(
            task,
            crate::store_settings::load_app_config().binary_units,
        );
        let extension = sharex_tools::directory_indexer::output_choices()
            .into_iter()
            .find(|choice| choice.value == settings.output)
            .map(|choice| choice.extension)
            .unwrap_or("html");
        let file_name = format!("TextUpload.{extension}");
        let folder = text.to_owned();
        let job = blocking(move || sharex_tools::directory_indexer::index(&folder, &settings));
        let store = *self;
        let task = task.clone();
        self.spawn_on_app_owner(async move {
            match job.await {
                Ok(Ok(source)) if !source.is_empty() => {
                    store.upload_text_value_named(source, task, &file_name);
                }
                Ok(Ok(_)) => {}
                Ok(Err(err)) => store
                    .status_line
                    .set(format!("Folder index failed: {err}")),
                Err(err) => store
                    .status_line
                    .set(format!("Folder index failed: {err}")),
            }
        });
        true
    }

    pub fn upload_text_value(&self, text_value: String, task: TaskSettings) {
        self.upload_text_value_named(text_value, task, "TextUpload.txt");
    }

    fn upload_text_value_named(&self, text_value: String, task: TaskSettings, file_name: &str) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if text_value.is_empty() {
            return;
        }
        let saved_path = if crate::store_settings::headless() {
            None
        } else {
            let dir = text_task_output_dir(&crate::store_settings::load_app_config(), &task);
            save_text_task_file(&task, &dir, file_name, &text_value)
        };
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let entry = CaptureEntry {
            id,
            label: file_name.to_owned(),
            dimensions: format!("{} chars", text_value.chars().count()),
            status: tr(m::UploadTask_DoUploadJob_Uploading).to_owned(),
            task_status: TaskStatus::Working,
            path: saved_path.map(|p| p.to_string_lossy().into_owned()),
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host: task.text_destination.clone(),
            data_kind: sharex_uploaders::DataKind::Text,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: Some(cancel_flag.clone()),
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.main_view.set(MainView::Tasks);
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "Queued text upload ({} chars)",
                text_value.chars().count()
            ));
            return;
        }
        // The text is already in memory, so clearing cannot lose the upload input.
        crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let dests = Self::destinations_from_task(&task);
        let bytes: Arc<[u8]> = Arc::from(text_value.into_bytes());
        let interaction = self.uploader_interaction();
        let task_for_route = task.clone();
        let early_url = early_copy_url(&task);
        let file_name = file_name.to_owned();
        let job = blocking(move || {
            let job = sharex_uploaders::Job {
                cancel: cancel_flag,
                early_url,
                ..Default::default()
            };
            crate::uploaders_views::upload_routed_with_resolution(
                &job,
                &cfg,
                &dests,
                Some(&task_for_route),
                sharex_uploaders::DataKind::Text,
                bytes,
                &file_name,
                &interaction,
            )
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(routed) => {
                    store.apply_routed_host(id, routed.resolution.as_ref());
                    store.apply_clipboard_and_after_upload(
                        "Text upload",
                        routed.result,
                        &task,
                        &cfg,
                        Some(id),
                        None,
                    );
                }
                Err(err) => store.status_line.set(format!("Text upload failed: {err}")),
            }
        });
    }

    pub fn upload_url_value(&self, url: String, task: TaskSettings) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if crate::store_settings::headless() {
            self.status_line.set(format!("Queued URL upload: {url}"));
            return;
        }
        let store = *self;
        let dir = capture_service::task_screenshots_dir(&task, None);
        let download_job = sharex_uploaders::Job {
            proxy: crate::store_settings::job_proxy(),
            ..Default::default()
        };
        let job = blocking(move || download_url_to_file(&download_job, &url, &dir, "upload.bin"));
        self.spawn_on_app_owner(async move {
            match job.await {
                Ok(Ok(dest)) => store.upload_file_path(dest, task),
                Ok(Err(err)) => store.show_download_failed(&task, &err.to_string()),
                Err(err) => store.status_line.set(format!("URL upload error: {err}")),
            }
        });
    }

    /// GPUI `download_failed`: the localized "Download failed" text, shown as a task error.
    fn show_download_failed(&self, task: &TaskSettings, err: &str) {
        let msg = download_failed_text(err);
        self.status_line.set(msg.replace('\n', " "));
        crate::notification::show_task_error_toast(*self, &task.general(), &msg);
    }

    pub fn upload_dropped_paths(&self, paths: Vec<PathBuf>, links: Vec<String>) {
        let mut sxcu_paths = Vec::new();
        let mut sxie_paths = Vec::new();
        let mut upload_paths = Vec::new();
        for p in paths {
            if is_sxcu_path(&p) {
                sxcu_paths.push(p);
            } else if crate::image_effects_browser::is_sxie_path(&p) {
                sxie_paths.push(p);
            } else {
                upload_paths.push(p);
            }
        }
        if let Some(first_sxcu) = sxcu_paths.into_iter().next() {
            self.request_import_custom_uploader(&first_sxcu);
        }
        if let Some(first_sxie) = sxie_paths.into_iter().next() {
            self.import_image_effect_file(&first_sxie);
        }
        let task = self.default_task_settings();
        if !upload_paths.is_empty() {
            self.upload_files_batch(upload_paths, task.clone());
        }
        for link in links {
            self.shorten_url_value(link, task.clone());
        }
    }

    /// Imports a local `.sxie` image effect package via the shared importer, saves it, and opens Image Effects.
    pub fn import_image_effect_file(&self, path: &std::path::Path) {
        use crate::image_effects_browser::{DuplicatePolicy, ImportOutcome, import_sxie_into_config};
        match import_sxie_into_config(path, DuplicatePolicy::AddUnique) {
            Ok(ImportOutcome::Added { index, name })
            | Ok(ImportOutcome::AlreadyLoaded { index, name }) => {
                self.selected_image_effect_preset.set(index as i32);
                self.tools.image_effects_presets_rev.update(|n| *n += 1);
                self.open_tool(ActiveTool::ImageEffects);
                self.status_line.set(
                    sharex_l10n::tr(sharex_l10n::image_effects::ImageEffectsWindow_Imported_preset)
                        .replace("{0}", &name),
                );
            }
            Err(err) => {
                log::error!("importing image effect {} failed: {err}", path.display());
                self.status_line.set(
                    sharex_l10n::tr(sharex_l10n::image_effects::ImageEffectsWindow_Import_failed)
                        .replace("{0}", &err),
                );
            }
        }
    }

    /// Reads a `.sxcu` file and opens the Yes/No/Cancel confirmation modal (`TaskHelpers.ImportCustomUploader`).
    pub fn request_import_custom_uploader(&self, path: &std::path::Path) {
        let parsed = std::fs::read_to_string(path)
            .map_err(anyhow::Error::from)
            .and_then(|t| sharex_uploaders::CustomUploaderItem::from_json(&t));
        match parsed {
            Ok(item) => {
                let label = custom_uploader_import_label(&item);
                let destinations = custom_uploader_destinations_text(item.destination_type);
                self.sxcu_import_pending.set(Some(SxcuImportPending {
                    path: path.to_path_buf(),
                    item,
                    label,
                    destinations,
                }));
            }
            Err(err) => {
                log::error!("importing custom uploader {} failed: {err:#}", path.display());
                self.status_line
                    .set(format!("Custom uploader import failed: {err}"));
            }
        }
    }

    /// Completes a pending `.sxcu` import: appends the uploader and optionally activates it for its destination types.
    pub fn confirm_import_custom_uploader(&self, activate: bool) -> Option<usize> {
        let pending = self.sxcu_import_pending.get_untracked()?;
        self.sxcu_import_pending.set(None);
        let dest = pending.item.destination_type;
        let mut uploaders = self.destination_uploaders();
        uploaders.custom_uploaders_list.push(pending.item);
        let index = uploaders.custom_uploaders_list.len() - 1;
        let idx = index as i32;
        if activate {
            use sharex_uploaders::custom::CustomUploaderDestinationType as D;
            if dest.contains(D::ImageUploader) {
                uploaders.custom_image_uploader_selected = idx;
                self.image_dest.set("CustomImageUploader".into());
            }
            if dest.contains(D::TextUploader) {
                uploaders.custom_text_uploader_selected = idx;
                self.text_dest.set("CustomTextUploader".into());
            }
            if dest.contains(D::FileUploader) {
                uploaders.custom_file_uploader_selected = idx;
                self.file_dest.set("CustomFileUploader".into());
            }
            if dest.contains(D::URLShortener) {
                uploaders.custom_url_shortener_selected = idx;
                self.shortener_dest.set("CustomURLShortener".into());
            }
            if dest.contains(D::URLSharingService) {
                uploaders.custom_url_sharing_service_selected = idx;
                self.sharing_dest.set("CustomURLSharingService".into());
            }
            crate::store_settings::update_app_config(move |cfg| {
                if dest.contains(D::ImageUploader) {
                    cfg.default_task_settings.image_destination = "CustomImageUploader".into();
                }
                if dest.contains(D::TextUploader) {
                    cfg.default_task_settings.text_destination = "CustomTextUploader".into();
                }
                if dest.contains(D::FileUploader) {
                    cfg.default_task_settings.file_destination = "CustomFileUploader".into();
                }
                if dest.contains(D::URLShortener) {
                    cfg.default_task_settings.url_shortener_destination = "CustomURLShortener".into();
                }
                if dest.contains(D::URLSharingService) {
                    cfg.default_task_settings.url_sharing_service_destination =
                        "CustomURLSharingService".into();
                }
            });
        }
        self.save_destination_uploaders(uploaders);
        log::info!(
            "imported custom uploader #{index} (activate={activate}) from {}",
            pending.path.display()
        );
        self.status_line
            .set(format!("Imported custom uploader: {}", pending.label));
        Some(index)
    }

    pub fn download_url_to_screenshots(&self, url: String) {
        if crate::store_settings::headless() {
            self.status_line.set(format!("Download URL: {url}"));
            return;
        }
        let store = *self;
        let dir = capture_service::screenshots_dir();
        let download_job = sharex_uploaders::Job {
            proxy: crate::store_settings::job_proxy(),
            ..Default::default()
        };
        let job = blocking(move || download_url_to_file(&download_job, &url, &dir, "download.bin"));
        self.spawn_on_app_owner(async move {
            match job.await {
                Ok(Ok(dest)) => {
                    store.status_line.set(format!("Downloaded → {}", dest.display()));
                }
                Ok(Err(err)) => {
                    let task = store.default_task_settings();
                    store.show_download_failed(&task, &err.to_string());
                }
                Err(err) => store.status_line.set(format!("Download error: {err}")),
            }
        });
    }

    /// Adds a Working task row for a URL job (`UploadTask.CreateURLShortenerTask` and
    /// `CreateShareURLTask` in GPUI: a named task with no file).
    fn add_url_task_entry(&self, name: String, host: String) -> u64 {
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let entry = CaptureEntry {
            id,
            label: name,
            dimensions: String::new(),
            status: tr(m::UploadTask_DoUploadJob_Uploading).to_owned(),
            task_status: TaskStatus::Working,
            path: None,
            url: None,
            shortened_url: None,
            thumbnail_url: None,
            deletion_url: None,
            thumbnail_file: None,
            error: None,
            host,
            data_kind: sharex_uploaders::DataKind::File,
            started: chrono::Local::now(),
            progress: None,
            upload_cancel: None,
            downloading: false,
            upload_result: None,
            image_preview: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.main_view.set(MainView::Tasks);
        id
    }

    fn fail_url_task_entry(&self, id: u64, msg: &str) {
        self.entries.update(|list| {
            if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                e.task_status = TaskStatus::Failed;
                e.status = tr(m::TaskManager_task_UploadCompleted_Error).to_owned();
                e.error = Some(msg.to_owned());
            }
        });
    }

    pub fn shorten_url_value(&self, url: String, task: TaskSettings) {
        self.active_flyout.set(None);
        if url.trim().is_empty() {
            self.status_line
                .set(tr(m::UploadTask_ThreadDoWork_URL_is_empty_).to_owned());
            return;
        }
        if !self.ensure_upload_allowed() {
            return;
        }
        let dests = Self::destinations_from_task(&task);
        let name = shorten_task_name(&sharex_uploaders::shortener_name(&dests));
        let id = self.add_url_task_entry(name, task.url_shortener_destination.clone());
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "Shorten URL ({}): {url}",
                task.url_shortener_destination
            ));
            return;
        }
        crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let interaction = self.uploader_interaction();
        let job = blocking(move || {
            let job = crate::store_settings::network_job();
            sharex_uploaders::shorten_url(&job, &cfg, &dests, &url, &interaction)
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(res) => store.apply_shortened_url("URL shortened", res, &task, &cfg, Some(id)),
                Err(err) => {
                    store.fail_url_task_entry(id, &err.to_string());
                    store.status_line.set(format!("URL shorten failed: {err}"));
                }
            }
        });
    }

    pub fn share_url_value(&self, url: String, task: TaskSettings) {
        self.active_flyout.set(None);
        if url.trim().is_empty() {
            self.status_line
                .set(tr(m::UploadTask_ThreadDoWork_URL_is_empty_).to_owned());
            return;
        }
        if !self.ensure_upload_allowed() {
            return;
        }
        let service = task.url_sharing_service_destination.clone();
        let name = share_task_name(&sharex_uploaders::sharing_service_name(&service));
        let id = self.add_url_task_entry(name, service.clone());
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "Share URL ({}): {url}",
                task.url_sharing_service_destination
            ));
            return;
        }
        crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        if let Some(link) = sharex_uploaders::services::simple_share_url(&service, &url) {
            sharex_core::shell::open_url(&link);
            self.entries.update(|list| {
                if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                    e.task_status = TaskStatus::Completed;
                    e.status = tr(m::UploadTask_OnUploadCompleted_Done).to_owned();
                    e.url = Some(url.clone());
                }
            });
            self.status_line.set(format!("Shared URL via {service}"));
            return;
        }
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let interaction = self.uploader_interaction();
        let job = blocking(move || {
            let job = crate::store_settings::network_job();
            sharex_uploaders::share_url(&job, &cfg, &service, &url, &interaction)
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(res) => store.apply_clipboard_and_after_upload(
                    "URL shared",
                    res,
                    &task,
                    &cfg,
                    Some(id),
                    None,
                ),
                Err(err) => {
                    store.fail_url_task_entry(id, &err.to_string());
                    store.status_line.set(format!("URL share failed: {err}"));
                }
            }
        });
    }

    pub fn delete_remote_s3_object(&self, url: String) {
        if crate::store_settings::headless() {
            self.status_line.set(tr(m::MainWindow_RemoteDeleteSucceeded).to_owned());
            return;
        }
        let store = *self;
        let uploaders = crate::uploaders_views::load_uploaders_config();
        let settings = uploaders.amazon_s3_settings.clone();
        let job = blocking(move || {
            let Some(key) = sharex_uploaders::s3::try_get_object_key(&settings, &url) else {
                return false;
            };
            let job = crate::store_settings::network_job();
            sharex_uploaders::s3::delete_object(&job, &settings, &key).is_ok()
        });
        self.spawn_on_app_owner(async move {
            let ok = matches!(job.await, Ok(true));
            store.status_line.set(
                tr(if ok {
                    m::MainWindow_RemoteDeleteSucceeded
                } else {
                    m::MainWindow_RemoteDeleteFailed
                })
                .to_owned(),
            );
        });
    }

    pub fn upload_file_dialog(&self) {
        self.upload_file_dialog_with_task(self.default_task_settings());
    }

    pub fn upload_file_dialog_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "{}: {}",
                tr(m::MainMenuBuilder_UploadFile),
                task.file_destination
            ));
            return;
        }
        let store = *self;
        let dialog = OpenDialog::files()
            .multiple(true)
            .title(upload_dialog_title(tr(m::UploadManager_UploadFile_File_upload)));
        self.spawn_on_app_owner(async move {
            let Some(paths) = pick_upload_paths(dialog).await else { return };
            store.upload_files_batch(paths, task);
        });
    }

    pub fn upload_clipboard_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "{}: {}, {}",
                tr(m::MainMenuBuilder_UploadClipboard),
                task.text_destination,
                task.image_destination
            ));
            return;
        }
        let Ok(mut cb) = arboard::Clipboard::new() else {
            self.status_line.set("Failed to open clipboard.".to_owned());
            return;
        };
        let cfg = crate::uploaders_views::load_uploaders_config();
        let dests = Self::destinations_from_task(&task);
        if let Ok(txt) = cb.get_text()
            && !txt.trim().is_empty()
        {
            if self.upload_clipboard_url_action(&txt, &task)
                || self.upload_clipboard_folder_index_action(&txt, &task)
            {
                return;
            }
            // The text is already in memory, so clearing cannot lose the upload input.
            crate::uploaders_views::clear_clipboard_for_upload_job(&task);
            let dir = text_task_output_dir(&crate::store_settings::load_app_config(), &task);
            save_text_task_file(&task, &dir, "clipboard.txt", &txt);
            let store = *self;
            let bytes: Arc<[u8]> = Arc::from(txt.into_bytes());
            let interaction = self.uploader_interaction();
            let task_for_route = task.clone();
            let job = blocking(move || {
                let job = crate::store_settings::network_job();
                crate::uploaders_views::upload_routed(
                    &job,
                    &cfg,
                    &dests,
                    Some(&task_for_route),
                    sharex_uploaders::DataKind::Text,
                    bytes,
                    "clipboard.txt",
                    &interaction,
                )
            });
            self.spawn_on_app_owner(async move {
                let cfg = crate::uploaders_views::load_uploaders_config();
                match job.await {
                    Ok(res) => store.apply_clipboard_and_after_upload(
                        "Clipboard text upload",
                        res,
                        &task,
                        &cfg,
                        None,
                        None,
                    ),
                    Err(err) => store.status_line.set(format!("Clipboard upload failed: {err}")),
                }
            });
            return;
        }
        if let Ok(img) = cb.get_image()
            && let Some(rgba) =
                RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
        {
            // The image is already in memory, so clearing cannot lose the upload input.
            crate::uploaders_views::clear_clipboard_for_upload_job(&task);
            let store = *self;
            let interaction = self.uploader_interaction();
            let task_for_route = task.clone();
            let job = blocking(move || -> anyhow::Result<sharex_uploaders::UploadResult> {
                let mut encoded = Vec::new();
                image::DynamicImage::ImageRgba8(rgba).write_to(
                    &mut std::io::Cursor::new(&mut encoded),
                    image::ImageFormat::Png,
                )?;
                let job = crate::store_settings::network_job();
                Ok(crate::uploaders_views::upload_routed(
                    &job,
                    &cfg,
                    &dests,
                    Some(&task_for_route),
                    sharex_uploaders::DataKind::Image,
                    Arc::from(encoded),
                    "clipboard.png",
                    &interaction,
                ))
            });
            self.spawn_on_app_owner(async move {
                let cfg = crate::uploaders_views::load_uploaders_config();
                match job.await {
                    Ok(Ok(res)) => store.apply_clipboard_and_after_upload(
                        "Clipboard image upload",
                        res,
                        &task,
                        &cfg,
                        None,
                        None,
                    ),
                    Ok(Err(err)) => store.status_line.set(format!("Clipboard image encode failed: {err}")),
                    Err(err) => store.status_line.set(format!("Clipboard upload failed: {err}")),
                }
            });
            return;
        }
        self.status_line.set("Clipboard has no text or image to upload.".to_owned());
    }

    pub fn shorten_clipboard_url_with_task(&self, task: TaskSettings) {
        self.active_flyout.set(None);
        if !self.ensure_upload_allowed() {
            return;
        }
        if crate::store_settings::headless() {
            self.status_line.set(format!(
                "{}: {}",
                tr(m::MainMenuBuilder_ShortenUrl),
                task.url_shortener_destination
            ));
            return;
        }
        let url = arboard::Clipboard::new()
            .ok()
            .and_then(|mut cb| cb.get_text().ok())
            .unwrap_or_default();
        let trimmed = url.trim().to_owned();
        if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
            self.status_line
                .set("Clipboard does not contain an http(s) URL to shorten.".to_owned());
            return;
        }
        // The URL is already in memory, so clearing cannot lose the shorten input.
        crate::uploaders_views::clear_clipboard_for_upload_job(&task);
        let store = *self;
        let cfg = crate::uploaders_views::load_uploaders_config();
        let dests = Self::destinations_from_task(&task);
        let interaction = self.uploader_interaction();
        let job = blocking(move || {
            let job = crate::store_settings::network_job();
            sharex_uploaders::shorten_url(&job, &cfg, &dests, &trimmed, &interaction)
        });
        self.spawn_on_app_owner(async move {
            let cfg = crate::uploaders_views::load_uploaders_config();
            match job.await {
                Ok(res) => store.apply_shortened_url("URL shortened", res, &task, &cfg, None),
                Err(err) => store.status_line.set(format!("URL shorten failed: {err}")),
            }
        });
    }

    /// Starts history work once (deferred on `-silent` launch until the main window opens).
    pub fn ensure_history_started(&self) {
        let already = self.history_started.with(|c| c.replace(true));
        if !already {
            self.start_history();
        }
    }

    /// Stores the live `WindowRef` of `"main"` while mounted.
    pub fn set_main_window_ref(&self, win: Option<desktop::WindowRef>) {
        self.main_window_ref.with(|cell| *cell.borrow_mut() = win);
    }

    /// Notes the main window's normal bounds as the platform reports them.
    pub fn note_main_window_bounds(&self, bounds: (i32, i32, i32, i32)) {
        self.main_window_bounds.with(|cell| *cell.borrow_mut() = Some(bounds));
    }

    /// Saves the noted main window bounds to `MainFormPosition` and `MainFormSize`, each only
    /// while its remember setting is on, as C# `MainWindow` does on closing.
    pub(crate) fn save_main_window_placement(&self) {
        if crate::store_settings::headless() {
            return;
        }
        let Some(bounds) = self.main_window_bounds.with(|cell| *cell.borrow()) else {
            return;
        };
        crate::store_settings::update_app_config_if_changed(move |config| {
            apply_main_window_bounds(config, bounds)
        });
    }

    /// Opens (if closed after `-silent` or hide-to-tray) and focuses the `"main"` window.
    pub fn show_main_window(&self) {
        self.ensure_history_started();
        self.main_window_open.set(true);
        if !crate::store_settings::headless() {
            self.main_window_ref.with(|cell| {
                if let Some(w) = cell.borrow().as_ref() {
                    w.show();
                    w.focus();
                }
            });
        }
    }

    /// Reclaims unleased decoded image caches and returns freed heap pages to the OS after
    /// transient capture overlays finish tearing down on the platform thread.
    pub fn schedule_memory_reclaim(&self) {
        if crate::store_settings::headless() {
            return;
        }
        let generation = self.reclaim_gen.with(|c| {
            let next = c.get().wrapping_add(1);
            c.set(next);
            next
        });
        let store = *self;
        let run = move || {
            spawn(async move {
                timer(Duration::from_millis(200)).await;
                if store.reclaim_gen.with(|c| c.get()) == generation
                    && !store.region_open.get_untracked()
                {
                    nsh_core::image::budget().clear();
                }
            });
        };
        if let Some(owner) = self.app_owner {
            owner.run(run);
        } else {
            run();
        }
    }

    /// Starts history work after the root is mounted. Image workers are started lazily by the first visible request.
    pub fn start_history(&self) {
        let store = *self;
        let thumbs = self.thumbs.with(|thumbs| thumbs.clone());
        self.spawn_on_app_owner(async move {
            loop {
                thumbs.changed().await;
                store
                    .thumb_rev
                    .update(|revision| *revision = revision.wrapping_add(1));
            }
        });
        self.refresh_history();
    }

    pub fn show_history_workspace(&self, images: bool) {
        self.ensure_history_started();
        self.task_filter.set(if images {
            TaskFilter::Images
        } else {
            TaskFilter::All
        });
        self.uploaded_only.set(false);
        self.favorites_only.set(false);
        self.task_search_query.set(String::new());
        self.advanced_filters.set(AdvancedHistoryQuery::default());
        self.grid_preview_open.set(images);
        self.set_view_mode(if images {
            TaskViewMode::ThumbnailView
        } else {
            TaskViewMode::ListView
        });
        self.open_view(MainView::Tasks);
        self.restore_history_view();
        if self.history_db_enabled && !crate::store_settings::headless() {
            self.show_main_window();
        }
    }

    fn history_query(&self, offset: usize) -> HistoryPageQuery {
        HistoryPageQuery {
            search: self.task_search_query.get(),
            media: match self.task_filter.get() {
                TaskFilter::All => MediaFilter::All,
                TaskFilter::Images => MediaFilter::Images,
                TaskFilter::Videos => MediaFilter::VideosAndGifs,
            },
            uploaded_only: self.uploaded_only.get(),
            favorites_only: self.favorites_only.get(),
            advanced: self.advanced_filters.get(),
            oldest_first: !self.show_most_recent_task_first.get(),
            offset,
            ..Default::default()
        }
    }

    pub(crate) fn history_db_enabled(&self) -> bool {
        self.history_db_enabled
    }

    fn history_db_file(&self) -> PathBuf {
        self.history_path.with(|path| path.clone())
    }

    pub(crate) fn history_results_current(&self) -> bool {
        !self.history_db_enabled || self.history_applied_query.get() == self.history_query(0)
    }

    pub(crate) fn spawn_history(&self, future: impl std::future::Future<Output = ()> + 'static) {
        self.history_owner.run(|| spawn(future));
    }

    fn begin_history_mutation(&self) -> HistoryMutation {
        self.history_mutating.set(true);
        self.history_query_gen.update(|id| *id = id.wrapping_add(1));
        self.history_loading.set(false);
        HistoryMutation(self.history_mutating)
    }

    pub fn history_query_is_active(&self) -> bool {
        !self.task_search_query.with(|query| query.trim().is_empty())
            || self.task_filter.get() != TaskFilter::All
            || self.uploaded_only.get()
            || self.favorites_only.get()
            || self
                .advanced_filters
                .with(|filters| *filters != AdvancedHistoryQuery::default())
    }

    pub fn refresh_history(&self) {
        self.thumb_rev.update(|revision| *revision = revision.wrapping_add(1));
        self.schedule_history_page(0, Duration::ZERO);
    }

    pub fn search_history(&self, query: String) {
        self.task_search_query.set(query);
        self.schedule_history_page(0, Duration::from_millis(120));
    }

    pub fn set_history_advanced(&self, edit: impl FnOnce(&mut AdvancedHistoryQuery)) {
        self.advanced_filters.update(edit);
        self.schedule_history_page(0, Duration::from_millis(120));
    }

    /// Changes the order of the task list. History is read again from the other end, as only part of it is loaded.
    pub(crate) fn set_most_recent_task_first(&self, on: bool) {
        if self.show_most_recent_task_first.get_untracked() != on {
            self.show_most_recent_task_first.set(on);
            self.schedule_history_page(0, Duration::ZERO);
        }
    }

    pub fn load_next_history_page(&self) {
        if self.history_loading.get_untracked() {
            return;
        }
        let offset = self.history_timeline.with(|timeline| {
            let timeline = timeline.borrow();
            timeline.has_more().then(|| timeline.offset())
        });
        if let Some(offset) = offset {
            self.schedule_history_page(offset, Duration::ZERO);
        }
    }

    fn schedule_history_page(&self, offset: usize, delay: Duration) {
        let current = self.history_query(0);
        if self.history_requested_query.get_untracked() != current {
            self.history_requested_query.set(current.clone());
            self.clear_task_selection();
        }
        if !self.history_db_enabled || self.history_mutating.get_untracked() {
            return;
        }
        let generation = self.history_query_gen.get_untracked().wrapping_add(1);
        self.history_query_gen.set(generation);
        self.history_loading.set(true);
        let query = self.history_query(offset);
        let path = self.history_path.with(|path| path.clone());
        let store = *self;
        self.spawn_history(async move {
            if !delay.is_zero() {
                timer(delay).await;
            }
            if store.history_query_gen.get_untracked() != generation {
                return;
            }
            let result = blocking(move || capture_service::query_history_page(path, &query)).await;
            if store.history_query_gen.get_untracked() != generation {
                return;
            }
            store.history_loading.set(false);
            match result {
                Ok(Ok(page)) => {
                    store.history_load_error.set(None);
                    store.merge_history_page(page, offset == 0);
                    store.history_applied_query.set(current);
                }
                Ok(Err((path, error))) => {
                    store.history_load_error.set(Some(
                        sharex_nsh_history::history_read_error_notice(&path, &error),
                    ));
                }
                Err(error) => store.report_history_error(&error.to_string()),
            }
        });
    }

    fn merge_history_page(&self, page: HistoryPage, first: bool) {
        let items = self.history_timeline.with(|timeline| {
            let mut timeline = timeline.borrow_mut();
            if first {
                timeline.replace_page(page);
            } else {
                timeline.append_page(page);
            }
            self.history_total.set(timeline.total());
            timeline
                .entries()
                .map(|entry| entry.item.clone())
                .collect::<Vec<_>>()
        });
        let by_path: std::collections::HashMap<_, _> = items
            .iter()
            .filter(|item| !item.file_path.is_empty())
            .rev()
            .map(|item| (item.file_path.as_str(), item.id))
            .collect();
        let by_url: std::collections::HashMap<_, _> = items
            .iter()
            .filter(|item| !item.url.is_empty())
            .rev()
            .map(|item| (item.url.as_str(), item.id))
            .collect();
        let bootstrap = self.recent_bootstrap.get_untracked();
        self.entries.update(|entries| {
            // Automatic refreshes must not bring cleared rows back on the next capture.
            let mut linked = self.hidden_history.with(|hidden| hidden.borrow().clone());
            entries.retain(|entry| {
                if entry.id >= HISTORY_ID_BIT {
                    return false;
                }
                if bootstrap.contains(&entry.id) {
                    let matched = entry
                        .path
                        .as_deref()
                        .and_then(|path| by_path.get(path))
                        .or_else(|| entry.url.as_deref().and_then(|url| by_url.get(url)));
                    if matched.is_some() {
                        return false;
                    }
                }
                if let Some(id) = self.history_row_id(entry.id) {
                    linked.insert(id);
                }
                true
            });
            entries.extend(
                items
                    .iter()
                    .filter(|item| !linked.contains(&item.id))
                    .map(history_capture_entry),
            );
        });
        self.history_items.set(items);
    }

    pub fn history_row_id(&self, task_id: u64) -> Option<i64> {
        if task_id >= HISTORY_ID_BIT {
            return Some((task_id ^ HISTORY_ID_BIT) as i64);
        }
        self.history_links
            .with(|links| links.borrow().get(&task_id).copied())
    }

    fn report_history_error(&self, error: &str) {
        self.history_load_error
            .set(Some(sharex_nsh_history::history_read_error_notice(
                &self.history_db_file(),
                &error,
            )));
    }

    fn load_history_stats(&self) {
        if !self.history_db_enabled {
            self.stats_items.set(self.history_items.get_untracked());
            return;
        }
        if self.stats_loading.get_untracked() {
            return;
        }
        self.stats_loading.set(true);
        let guard = HistoryMutation(self.stats_loading);
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || sharex_history::History::open(&path)?.load()).await;
            drop(guard);
            match history_worker_result(result) {
                Ok(items) => store.stats_items.set(items),
                Err(error) => store.report_history_error(&error),
            }
        });
    }

    fn persist_history_upload(&self, entry: &CaptureEntry) {
        if !self.history_db_enabled
            || !capture_service::should_save_task_history(
                &crate::store_settings::load_app_config(),
                entry.url.as_deref(),
            )
        {
            return;
        }
        let task_id = entry.id;
        let mut item = HistoryItem {
            id: self.history_row_id(task_id).unwrap_or(0),
            file_name: entry.label.clone(),
            file_path: entry.path.clone().unwrap_or_default(),
            date_time: Some(entry.started.fixed_offset()),
            kind: format!("{:?}", entry.data_kind),
            url: entry.url.clone().unwrap_or_default(),
            shortened_url: entry.shortened_url.clone().unwrap_or_default(),
            thumbnail_url: entry.thumbnail_url.clone().unwrap_or_default(),
            deletion_url: entry.deletion_url.clone().unwrap_or_default(),
            host: entry.host.clone(),
            ..Default::default()
        };
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || -> anyhow::Result<i64> {
                let mut history = sharex_history::History::open(&path)?;
                if item.id == 0 {
                    history.append(std::slice::from_mut(&mut item))?;
                } else {
                    history.update_upload_result(&item)?;
                }
                Ok(item.id)
            })
            .await;
            match history_worker_result(result) {
                Ok(id) => {
                    if store
                        .entries
                        .with_untracked(|entries| entries.iter().any(|entry| entry.id == task_id))
                    {
                        store
                            .history_links
                            .with(|links| links.borrow_mut().insert(task_id, id));
                    }
                    store.refresh_history();
                }
                Err(error) => store.report_history_error(&error),
            }
        });
    }

    pub fn toggle_history_favorite(&self, id: i64) {
        if self.history_mutating.get_untracked() {
            return;
        }
        if !self.history_db_enabled {
            self.history_items.update(|items| {
                if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                    item.set_favorite(!item.favorite());
                }
            });
            return;
        }
        let guard = self.begin_history_mutation();
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || sharex_history::History::open(&path)?.toggle_favorite(id)).await;
            drop(guard);
            if let Err(error) = history_worker_result(result) {
                store.report_history_error(&error);
            }
            store.refresh_history();
        });
    }

    pub fn update_history_item(&self, item: HistoryItem) {
        if !self.history_db_enabled {
            self.apply_history_edit(item);
            return;
        }
        let store = *self;
        self.edit_history(move || Ok(item), move |result| {
            if let Err(error) = result {
                store.report_history_error(&error);
            }
        });
    }

    pub(crate) fn edit_history(
        &self,
        edit: impl FnOnce() -> anyhow::Result<HistoryItem> + Send + 'static,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        if self.history_mutating.get_untracked() {
            done(Err(tr(sharex_l10n::history::HistoryWindows_Loading).to_owned()));
            return;
        }
        let guard = self.begin_history_mutation();
        let store = *self;
        let path = self.history_db_file();
        let persist = self.history_db_enabled;
        self.spawn_history(async move {
            let result = blocking(move || -> anyhow::Result<HistoryItem> {
                let item = edit()?;
                if persist {
                    sharex_history::History::open(&path)?.edit(&item)?;
                }
                Ok(item)
            })
            .await;
            drop(guard);
            let result = history_worker_result(result).map(|item| store.apply_history_edit(item));
            store.refresh_history();
            done(result);
        });
    }

    fn apply_history_edit(&self, item: HistoryItem) {
        self.history_items.update(|items| {
            if let Some(current) = items.iter_mut().find(|current| current.id == item.id) {
                *current = item.clone();
            }
        });
        let edited = history_capture_entry(&item);
        self.entries.update(|entries| {
            for entry in entries.iter_mut().filter(|entry| self.history_row_id(entry.id) == Some(item.id)) {
                if entry.path != edited.path {
                    entry.image_preview = None;
                    entry.thumbnail_file = None;
                    self.thumbs.with(|thumbs| thumbs.forget_entry(entry.id));
                }
                entry.label.clone_from(&edited.label);
                entry.path.clone_from(&edited.path);
                entry.data_kind = edited.data_kind;
                entry.url.clone_from(&edited.url);
                entry.shortened_url.clone_from(&edited.shortened_url);
                entry.thumbnail_url.clone_from(&edited.thumbnail_url);
                entry.deletion_url.clone_from(&edited.deletion_url);
                entry.host.clone_from(&edited.host);
            }
        });
    }

    pub fn delete_history_items(&self, ids: Vec<i64>, delete_files: bool) {
        self.remove_history_rows(ids, delete_files, !delete_files);
    }

    pub(crate) fn forget_trashed_tasks(&self, task_ids: &[u64]) {
        let mut persisted: Vec<_> = task_ids
            .iter()
            .filter_map(|id| self.history_row_id(*id))
            .collect();
        persisted.sort_unstable();
        persisted.dedup();
        let session: Vec<_> = task_ids
            .iter()
            .copied()
            .filter(|id| self.history_row_id(*id).is_none())
            .collect();
        self.remove_history_rows(persisted, false, false);
        self.remove_tasks_from_view(&session);
    }

    fn remove_history_rows(&self, ids: Vec<i64>, delete_files: bool, can_undo: bool) {
        if ids.is_empty() || self.history_mutating.get_untracked() {
            return;
        }
        let removed = self.history_items.with_untracked(|items| {
            items
                .iter()
                .filter(|item| ids.contains(&item.id))
                .cloned()
                .collect::<Vec<_>>()
        });
        if can_undo {
            self.pending_undo.set(None);
        }
        self.history_total.update(|total| *total = total.saturating_sub(removed.len()));
        self.history_items
            .update(|items| items.retain(|item| !ids.contains(&item.id)));
        let task_ids = self.entries.with_untracked(|entries| {
            entries
                .iter()
                .filter(|entry| {
                    self.history_row_id(entry.id)
                        .is_some_and(|id| ids.contains(&id))
                })
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        });
        self.remove_tasks_from_view(&task_ids);
        if !self.history_db_enabled {
            if can_undo && !removed.is_empty() {
                self.pending_undo.set(Some(PendingUndo { items: removed }));
            }
            return;
        }
        let guard = self.begin_history_mutation();
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || -> anyhow::Result<_> {
                let mut history = sharex_history::History::open(&path)?;
                if can_undo {
                    Ok(Some(history.take_items(&ids)?))
                } else {
                    if delete_files {
                        for id in ids {
                            history.delete_entry_and_file(id)?;
                        }
                    } else {
                        history.delete(&ids)?;
                    }
                    Ok(None)
                }
            }).await;
            drop(guard);
            match history_worker_result(result) {
                Ok(Some(items)) => store.pending_undo.set((!items.is_empty()).then_some(PendingUndo { items })),
                Ok(None) => {}
                Err(error) => store.report_history_error(&error),
            }
            store.refresh_history();
        });
    }

    pub fn undo_history_delete(&self) {
        if self.history_mutating.get_untracked() {
            return;
        }
        let Some(undo) = self.pending_undo.get_untracked() else {
            return;
        };
        if !self.history_db_enabled {
            let mut rows = self.history_items.get_untracked();
            rows.splice(0..0, undo.items);
            self.merge_history_page(
                HistoryPage {
                    total: rows.len(),
                    items: rows,
                },
                true,
            );
            self.pending_undo.set(None);
            return;
        }
        let guard = self.begin_history_mutation();
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || sharex_history::History::open(&path)?.restore_items(&undo.items)).await;
            drop(guard);
            match history_worker_result(result) {
                Ok(_) => store.pending_undo.set(None),
                Err(error) => store.report_history_error(&error),
            }
            store.refresh_history();
        });
    }

    pub(crate) fn import_history_folder(
        &self,
        folder: String,
        images_only: bool,
        skip_duplicates: bool,
        done: impl FnOnce(Result<usize, String>) + 'static,
    ) {
        if self.history_mutating.get_untracked() {
            done(Err(tr(sharex_l10n::history::HistoryWindows_Loading).to_owned()));
            return;
        }
        let guard = self.begin_history_mutation();
        let store = *self;
        let path = self.history_db_file();
        let persist = self.history_db_enabled;
        let known = if persist { Vec::new() } else { self.history_items.get_untracked() };
        self.spawn_history(async move {
            let result = blocking(move || -> anyhow::Result<_> {
                let mut db = persist.then(|| sharex_history::History::open(&path)).transpose()?;
                let known = match &db {
                    Some(db) if skip_duplicates => db.load()?,
                    _ => known,
                };
                let mut items = sharex_nsh_history::dialogs::import_folder(
                    &folder, images_only, skip_duplicates, &known,
                ).map_err(anyhow::Error::msg)?;
                if let Some(db) = &mut db {
                    db.append(&mut items)?;
                }
                Ok(items)
            }).await;
            drop(guard);
            let result = history_worker_result(result).map(|items| {
                let count = items.len();
                if !persist {
                    store.import_history(items);
                }
                count
            });
            store.refresh_history();
            done(result);
        });
    }

    pub fn import_history(&self, mut items: Vec<HistoryItem>) {
        if !self.history_db_enabled {
            let mut id = self.history_items.with_untracked(|current| {
                current.iter().map(|item| item.id).max().unwrap_or_default()
            });
            for item in &mut items {
                id += 1;
                item.id = id;
            }
            let mut rows = self.history_items.get_untracked();
            rows.splice(0..0, items);
            self.merge_history_page(
                HistoryPage {
                    total: rows.len(),
                    items: rows,
                },
                true,
            );
            return;
        }
        let store = *self;
        let path = self.history_db_file();
        self.spawn_history(async move {
            let result = blocking(move || sharex_history::History::open(&path)?.append(&mut items)).await;
            match history_worker_result(result) {
                Ok(()) => store.refresh_history(),
                Err(error) => store.report_history_error(&error),
            }
        });
    }

    pub fn history_services(&self) -> sharex_nsh_history::HistoryServices {
        let store = *self;
        sharex_nsh_history::HistoryServices {
            upload_file: Some(std::rc::Rc::new(move |path, _| {
                store.upload_file_path(PathBuf::from(path), store.default_task_settings());
            })),
            edit_image: Some(std::rc::Rc::new(move |path, _| {
                store.open_editor_from_file(std::path::Path::new(path));
            })),
            edit_image_in_photo_editor: Some(std::rc::Rc::new(move |path, _| {
                store.open_photo_editor_from_file(std::path::Path::new(path));
            })),
            edit_video: Some(std::rc::Rc::new(move |path, _| {
                crate::video_editor::open(store, vec![PathBuf::from(path)]);
            })),
            edit_audio: Some(std::rc::Rc::new(move |path, _| {
                crate::audio_editor::open(store, PathBuf::from(path));
            })),
            trim_video: Some(std::rc::Rc::new(move |path, _| {
                store.tools.video_trimmer_initial_file.set(Some(PathBuf::from(path)));
                store.open_tool(ActiveTool::VideoTrimmer);
            })),
            trim_animated_gif: Some(std::rc::Rc::new(move |path, _| {
                store.tools.gif_trimmer_initial_file.set(Some(PathBuf::from(path)));
                store.open_tool(ActiveTool::AnimatedGifTrimmer);
            })),
            pin_to_screen: Some(std::rc::Rc::new(move |path, _| {
                crate::flow_quick_actions::pin_file(store, std::path::Path::new(path));
            })),
            analyze_image: Some(std::rc::Rc::new(move |path, _| {
                store.tools.analyze_image_initial_file.set(Some(PathBuf::from(path)));
                store.open_tool(ActiveTool::AnalyzeImage);
            })),
            show_images: Some(std::rc::Rc::new(move |imgs, selected_id| {
                if let Some(target) = imgs
                    .iter()
                    .find(|i| i.id == selected_id)
                    .or_else(|| imgs.first())
                {
                    store.tools.image_viewer_initial_file.set(Some(PathBuf::from(&target.file_path)));
                    store.open_tool(ActiveTool::ImageViewer);
                }
            })),
            open_file: Some(std::rc::Rc::new(move |path| {
                crate::flow_diagnostics::open_existing_file(store, std::path::Path::new(path));
            })),
            share_stats_snapshot: Some(std::rc::Rc::new(move |img| {
                store.record_captured_image_with_task(
                    img,
                    "Stats",
                    store.default_task_settings(),
                    false,
                );
            })),
            on_import: Some(std::rc::Rc::new(move |items| store.import_history(items))),
            on_update_item: Some(std::rc::Rc::new(move |item| {
                store.update_history_item(item)
            })),
            on_delete_items: Some(std::rc::Rc::new(move |ids, files| {
                store.delete_history_items(ids, files)
            })),
            on_save_history_settings: Some(std::rc::Rc::new(move |h| {
                store.history_settings.set(h.clone());
                crate::store_settings::update_app_config(move |cfg| {
                    cfg.history_settings = h;
                });
            })),
            on_save_image_settings: Some(std::rc::Rc::new(move |ih| {
                store.image_history_settings.set(ih.clone());
                crate::store_settings::update_app_config(move |cfg| {
                    cfg.image_history_settings = ih;
                });
            })),
            on_open_stats_tab: Some(std::rc::Rc::new(move || {
                store.open_view(MainView::Stats);
            })),
            load_error: Some(store.history_load_error),
        }
    }

    pub fn open_screenshots_folder(&self) {
        self.open_screenshots_folder_for(&self.default_task_settings());
    }

    pub fn open_screenshots_folder_for(&self, task: &TaskSettings) {
        self.active_flyout.set(None);
        let dir = capture_service::task_screenshots_dir(task, None);
        if !crate::store_settings::headless() {
            let _ = std::fs::create_dir_all(&dir);
            sharex_core::shell::open_path(&dir);
        }
        self.status_line.set(format!("Opened {}", dir.display()));
    }

    /// Spawns a UI async task under the root `AppStore` owner so disposing a transient
    /// `when()` or `dynamic()` child owner never cancels background update pollers.
    pub(crate) fn spawn_on_app_owner<F>(&self, future: F)
    where
        F: std::future::Future<Output = ()> + 'static,
    {
        if let Some(owner) = self.app_owner.filter(nsh_core::element::Owner::is_live) {
            owner.run(|| {
                spawn(future);
            });
        } else {
            spawn(future);
        }
    }

    pub fn trigger_restart_fx_preview(&self) {
        self.active_flyout.set(None);
        self.status_line
            .set(tr(m::AboutWindow_PreviewUpdateEffect).to_owned());
        crate::update_fx::play_restart_sweep(
            *self,
            tr(m::UpdateMessageWindow_RestartToUpdate),
            || {},
        );
    }

    /// Switches the main workspace to the inline About panel and kicks off a non-blocking
    /// background update check when permitted.
    pub fn open_about(&self) {
        self.show_main_window();
        self.open_view(MainView::About);
        let disabled = if crate::store_settings::headless() {
            false
        } else {
            !updater_service::should_auto_check(&self.load_app_config())
        };
        self.about_update_disabled.set(disabled);
        if !disabled {
            self.check_updates_in_background();
        }
    }

    pub fn check_updates(&self) {
        self.check_updates_in_background();
    }

    /// Starts the Chrome-style automatic background updater: waits briefly after startup so cold
    /// launch is never delayed, then silently checks, downloads, verifies, and stages updates on
    /// [`updater_service::AUTO_CHECK_INTERVAL`] (5 hours) whenever `AutoCheckUpdate` is enabled.
    pub fn install_auto_update_scheduler(&self) {
        self.configure_auto_update_scheduler(
            updater_service::AUTO_CHECK_STARTUP_DELAY,
            updater_service::AUTO_CHECK_INTERVAL,
        );
    }

    /// Stops any active periodic update timer by advancing its generation counter.
    pub fn stop_auto_update_scheduler(&self) {
        self.update_schedule_generation
            .with(|g| g.set(g.get().wrapping_add(1)));
    }

    /// Reconfigures the background update timer from current app settings.
    pub fn configure_auto_update_scheduler(
        &self,
        initial_delay: std::time::Duration,
        interval: std::time::Duration,
    ) {
        let policy_enabled = updater_service::should_auto_check(&self.load_app_config());
        let headless = crate::store_settings::headless();
        self.about_update_disabled.set(!headless && !policy_enabled);
        if headless || !policy_enabled {
            self.stop_auto_update_scheduler();
            return;
        }
        let store = *self;
        self.start_auto_update_scheduler_with(initial_delay, interval, move || {
            let still_allowed = !crate::store_settings::headless()
                && updater_service::should_auto_check(&store.load_app_config());
            store.about_update_disabled.set(!still_allowed);
            if !still_allowed {
                return false;
            }
            store.check_updates_in_background();
            true
        });
    }

    /// Reacts immediately when the user toggles `AutoCheckUpdate` or switches `UpdateChannel` in
    /// Application settings so changes take effect without waiting for the next 5-hour tick.
    pub fn on_update_settings_changed(&self, path: &str) {
        match path {
            "AutoCheckUpdate" => {
                self.configure_auto_update_scheduler(
                    std::time::Duration::ZERO,
                    updater_service::AUTO_CHECK_INTERVAL,
                );
            }
            "UpdateChannel" => {
                let policy_enabled = updater_service::should_auto_check(&self.load_app_config());
                let headless = crate::store_settings::headless();
                self.about_update_disabled.set(!headless && !policy_enabled);
                if !headless && policy_enabled {
                    self.check_updates_in_background();
                }
            }
            _ => {}
        }
    }

    /// Runs a cancellable background schedule under the root `AppStore` owner. Returns the active
    /// generation token; any later call or [`Self::stop_auto_update_scheduler`] cancels prior loops.
    pub(crate) fn start_auto_update_scheduler_with<F>(
        &self,
        initial_delay: std::time::Duration,
        interval: std::time::Duration,
        mut on_tick: F,
    ) -> u64
    where
        F: FnMut() -> bool + 'static,
    {
        let generation = self.update_schedule_generation.with(|g| {
            let next = g.get().wrapping_add(1);
            g.set(next);
            next
        });
        let store = *self;
        self.spawn_on_app_owner(async move {
            if !initial_delay.is_zero() {
                timer(initial_delay).await;
            }
            loop {
                if store.update_schedule_generation.with(|g| g.get()) != generation {
                    break;
                }
                if !on_tick() {
                    break;
                }
                if interval.is_zero() {
                    break;
                }
                timer(interval).await;
            }
        });
        generation
    }

    /// Non-blocking update check + silent A/B background staging (never blocks the UI thread).
    pub fn check_updates_in_background(&self) {
        if matches!(
            self.update_ui_state.get_untracked(),
            UpdateUiState::Checking
                | UpdateUiState::Downloading { .. }
                | UpdateUiState::ReadyToRestart { .. }
                | UpdateUiState::Applying { .. }
        ) {
            return;
        }
        if crate::store_settings::headless() {
            if matches!(
                self.update_ui_state.get_untracked(),
                UpdateUiState::Idle
                    | UpdateUiState::Failed
                    | UpdateUiState::RateLimited { .. }
                    | UpdateUiState::ApplyFailed
            ) {
                self.update_ui_state.set(UpdateUiState::UpToDate);
                self.update_status.set(tr(m::AboutWindow_UpToDate).to_owned());
            }
            return;
        }

        let cfg = self.load_app_config();
        self.begin_update_check_with(move |tx| match updater_service::check_for_update(&cfg) {
            updater_service::UpdateStatus::Available(release) => {
                if updater_service::can_self_update(&cfg) {
                    let _ = tx.send(UpdateBgEvent::Downloading(release.clone()));
                    match updater_service::stage_release(&cfg, &release) {
                        Ok(Some(staged)) => {
                            let _ = tx.send(UpdateBgEvent::ReadyToRestart(release, staged));
                        }
                        Ok(None) => {
                            let _ = tx.send(UpdateBgEvent::AvailableNotifyOnly {
                                release,
                                staging_error: None,
                            });
                        }
                        Err(err) => {
                            log::warn!(
                                "Silent update staging failed for {}: {err}",
                                release.tag_name
                            );
                            let _ = tx.send(UpdateBgEvent::AvailableNotifyOnly {
                                release,
                                staging_error: Some(err),
                            });
                        }
                    }
                } else {
                    let _ = tx.send(UpdateBgEvent::AvailableNotifyOnly {
                        release,
                        staging_error: None,
                    });
                }
            }
            updater_service::UpdateStatus::UpToDate | updater_service::UpdateStatus::Disabled => {
                let _ = tx.send(UpdateBgEvent::UpToDate);
            }
            updater_service::UpdateStatus::RateLimited(until) => {
                log::warn!("Update check not completed: GitHub rate limit reached until {until}");
                let _ = tx.send(UpdateBgEvent::RateLimited(until));
            }
            updater_service::UpdateStatus::Failed(err) => {
                log::warn!("Update check failed: {err}");
                let _ = tx.send(UpdateBgEvent::Failed);
            }
        });
    }

    pub(crate) fn begin_update_check_with<F>(&self, check_fn: F)
    where
        F: FnOnce(std::sync::mpsc::Sender<UpdateBgEvent>) + Send + 'static,
    {
        self.update_ui_state.set(UpdateUiState::Checking);
        self.update_status
            .set(tr(m::AboutWindow_CheckingForUpdates).to_owned());
        let (tx, rx) = std::sync::mpsc::channel::<UpdateBgEvent>();
        let spawned = std::thread::Builder::new()
            .name("update-check".to_owned())
            .spawn(move || check_fn(tx));

        if let Err(err) = spawned {
            log::warn!("Failed to spawn update-check thread: {err}");
            self.update_ui_state.set(UpdateUiState::Failed);
            self.update_status
                .set(tr(m::AboutWindow_UpdateCheckFailed).to_owned());
            return;
        }

        let store = *self;
        self.spawn_on_app_owner(async move {
            loop {
                match rx.try_recv() {
                    Ok(UpdateBgEvent::Downloading(release)) => {
                        let ver = release.tag_name.clone();
                        store.available_update.with(|cell| {
                            *cell.borrow_mut() = Some(release);
                        });
                        store.staged_update.with(|cell| {
                            *cell.borrow_mut() = None;
                        });
                        store.update_ready_version.set(None);
                        store
                            .update_ui_state
                            .set(UpdateUiState::Downloading { version: ver });
                        store.update_status.set(
                            tr(sharex_l10n::helpers::DownloaderForm_StartDownload_Downloading_)
                                .to_owned(),
                        );
                    }
                    Ok(UpdateBgEvent::ReadyToRestart(release, staged)) => {
                        let ver = release.tag_name.clone();
                        let is_installer = matches!(
                            staged.action,
                            updater_service::StagedAction::LaunchInstaller { .. }
                        );
                        store.available_update.with(|cell| {
                            *cell.borrow_mut() = Some(release);
                        });
                        store.staged_update.with(|cell| {
                            *cell.borrow_mut() = Some(staged);
                        });
                        store.update_ready_version.set(Some(ver.clone()));
                        store.update_ui_state.set(UpdateUiState::ReadyToRestart {
                            version: ver,
                            is_installer,
                        });
                        store
                            .update_status
                            .set(tr(m::AboutWindow_RestartToUpdate).to_owned());
                        break;
                    }
                    Ok(UpdateBgEvent::AvailableNotifyOnly {
                        release,
                        staging_error,
                    }) => {
                        let ver = release.tag_name.clone();
                        let staging_error =
                            staging_error.and_then(|err| updater_service::format_staging_error(&err));
                        store.available_update.with(|cell| {
                            *cell.borrow_mut() = Some(release);
                        });
                        store.staged_update.with(|cell| {
                            *cell.borrow_mut() = None;
                        });
                        store.update_ready_version.set(None);
                        store
                            .update_ui_state
                            .set(UpdateUiState::AvailableNotifyOnly {
                                version: ver,
                                staging_error,
                            });
                        store
                            .update_status
                            .set(tr(m::AboutWindow_NewVersionAvailable).to_owned());
                        break;
                    }
                    Ok(UpdateBgEvent::UpToDate) => {
                        store.available_update.with(|cell| {
                            *cell.borrow_mut() = None;
                        });
                        store.staged_update.with(|cell| {
                            *cell.borrow_mut() = None;
                        });
                        store.update_ready_version.set(None);
                        store.update_ui_state.set(UpdateUiState::UpToDate);
                        store
                            .update_status
                            .set(tr(m::AboutWindow_UpToDate).to_owned());
                        break;
                    }
                    Ok(UpdateBgEvent::RateLimited(until)) => {
                        store
                            .update_ui_state
                            .set(UpdateUiState::RateLimited { until });
                        store
                            .update_status
                            .set(updater_service::rate_limit_message(until));
                        break;
                    }
                    Ok(UpdateBgEvent::Failed) => {
                        store.update_ui_state.set(UpdateUiState::Failed);
                        store
                            .update_status
                            .set(tr(m::AboutWindow_UpdateCheckFailed).to_owned());
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        timer(std::time::Duration::from_millis(50)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if matches!(
                            store.update_ui_state.get_untracked(),
                            UpdateUiState::Checking | UpdateUiState::Downloading { .. }
                        ) {
                            store.update_ui_state.set(UpdateUiState::Failed);
                            store
                                .update_status
                                .set(tr(m::AboutWindow_UpdateCheckFailed).to_owned());
                        }
                        break;
                    }
                }
            }
        });
    }

    pub fn is_screen_recording_active(&self) -> bool {
        let st = self.screen_record_window.get_untracked();
        st.open
            && (st.encoding
                || matches!(
                    st.status,
                    crate::screen_recording::ScreenRecordingStatus::Working
                        | crate::screen_recording::ScreenRecordingStatus::Recording
                        | crate::screen_recording::ScreenRecordingStatus::Paused
                        | crate::screen_recording::ScreenRecordingStatus::Waiting
                ))
    }

    /// Whether a tray icon can bring the main window back: "Show tray icon" is on and the desktop has a tray,
    /// or may have one. Linux says `Unknown` until it has seen a tray or missed one for a few seconds.
    pub(crate) fn tray_usable(&self) -> bool {
        self.show_tray.get() && desktop::tray_status() != TrayStatus::Unavailable
    }

    /// `-silent` or `SilentRun` keeps the main window closed at startup, only while the tray icon can bring it back,
    /// as C# `Program.cs` does.
    pub(crate) fn starts_hidden(&self, silent: bool) -> bool {
        (silent || self.silent_run) && self.tray_usable()
    }

    /// An editor that can hold unsaved work is open. Reading subscribes.
    fn editor_window_open(&self) -> bool {
        self.editor_open.get()
            || self.photo_open.get()
            || self.tools.video_editor_open.get()
            || self.tools.audio_editor_open.get()
            || self.tools.image_effects_open.get()
    }

    /// The user closed the main window. With no tray icon nothing could bring it back, so ShareX quits, as C#
    /// `MainWindow.OnClosing` does. An open editor keeps it running, so its unsaved work isn't lost;
    /// [`reopen_without_tray`](Self::reopen_without_tray) opens the main window again after it closes.
    pub(crate) fn main_window_closed(&self) {
        self.save_main_window_placement();
        self.hotkeys_suspended.set(false);
        self.main_window_open.set(false);
        self.set_main_window_ref(None);
        if !self.tray_usable() && !self.editor_window_open() {
            self.request_quit();
        }
    }

    /// The user chose to keep recording. With no tray icon the main window has to come back.
    pub(crate) fn cancel_quit(&self) {
        self.recording_exit_confirm_open.set(false);
        if !self.tray_usable() {
            self.show_main_window();
        }
    }

    /// A capture is waiting, selecting or recording, so a window opened now could be in the picture. Reading
    /// subscribes.
    fn capture_busy(&self) -> bool {
        self.screen_record_window.with(|_| ());
        self.captures_waiting.get() > 0
            || self.omasnap_in_flight.get()
            || self.region_open.get()
            || self.is_screen_recording_active()
    }

    /// Opens the main window once the desktop turns out to have no tray, or loses it, while the window is closed.
    /// For an effect: it follows the tray, captures and editors, not the window, so closing the window still quits.
    pub(crate) fn reopen_without_tray(&self) {
        if !self.tray_usable()
            && !self.capture_busy()
            && !self.editor_window_open()
            && !self.main_window_open.get_untracked()
        {
            let store = *self;
            // Outside the effect: what opening the window starts must outlive the effect's next run.
            self.spawn_on_app_owner(async move { store.show_main_window() });
        }
    }

    pub fn request_quit(&self) {
        if self.is_screen_recording_active() {
            self.recording_exit_confirm_open.set(true);
            return;
        }
        self.force_quit();
    }

    pub fn force_quit(&self) {
        self.save_main_window_placement();
        self.recording_exit_confirm_open.set(false);
        nsh_core::element::desktop::quit();
    }

    pub fn open_update_release_page(&self) {
        let url = self
            .available_update
            .with(|cell| cell.borrow().as_ref().map(|r| r.page_url()));
        if let Some(url) = url {
            self.open_external_url(&url);
        }
    }

    pub fn install_and_restart_update(&self) {
        if matches!(
            self.update_ui_state.get_untracked(),
            UpdateUiState::Applying { .. }
        ) {
            return;
        }
        let staged = self.staged_update.with(|cell| cell.borrow().clone());
        if let Some(staged_apply) = staged {
            let is_installer = matches!(
                staged_apply.action,
                updater_service::StagedAction::LaunchInstaller { .. }
            );
            let version = self
                .update_ready_version
                .get_untracked()
                .unwrap_or_else(|| staged_apply.tag.clone());
            let label = if is_installer {
                tr(m::UpdateMessageWindow_InstallUpdate)
            } else {
                tr(m::UpdateMessageWindow_RestartToUpdate)
            };
            self.update_ui_state.set(UpdateUiState::Applying {
                version,
                is_installer,
            });
            self.update_status.set(label.to_owned());
            self.update_dialog_open.set(false);
            let store = *self;
            crate::update_fx::play_restart_sweep(store, label, move || {
                store.start_staged_update_apply(staged_apply);
            });
            return;
        }
        if let Some(release) = self.available_update.with(|cell| cell.borrow().clone()) {
            self.open_external_url(&release.page_url());
        }
    }

    fn start_staged_update_apply(&self, staged_apply: updater_service::StagedUpdate) {
        // The apply can exit the process directly, without a close or quit to save in.
        self.save_main_window_placement();
        if crate::store_settings::headless() {
            return;
        }
        self.begin_staged_apply_with(staged_apply, |staged| {
            updater_service::apply_staged(&staged)
        });
    }

    pub(crate) fn begin_staged_apply_with<F>(
        &self,
        staged_apply: updater_service::StagedUpdate,
        apply_fn: F,
    ) where
        F: FnOnce(updater_service::StagedUpdate) -> Result<(), String> + Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let spawned = std::thread::Builder::new()
            .name("update-apply".to_owned())
            .spawn(move || {
                let _ = tx.send(apply_fn(staged_apply));
            });

        if let Err(err) = spawned {
            self.handle_apply_update_failed(&format!(
                "failed to spawn update-apply thread: {err}"
            ));
            return;
        }

        let store = *self;
        self.spawn_on_app_owner(async move {
            loop {
                match rx.try_recv() {
                    Ok(Ok(())) => {
                        log::info!("Staged update apply succeeded; awaiting restart.");
                        break;
                    }
                    Ok(Err(err)) => {
                        store.handle_apply_update_failed(&err);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        timer(std::time::Duration::from_millis(50)).await;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        store.handle_apply_update_failed(
                            "update-apply worker thread exited unexpectedly",
                        );
                        break;
                    }
                }
            }
        });
    }

    /// Clears invalid staged state, dismisses the restart sweep, and surfaces a localized
    /// retryable failure strictly on the UI thread.
    pub(crate) fn handle_apply_update_failed(&self, err: &str) {
        log::error!("Update install failed: {err}");
        self.staged_update.with(|cell| {
            *cell.borrow_mut() = None;
        });
        self.update_ready_version.set(None);
        crate::update_fx::dismiss_restart_sweep(*self);
        self.update_status
            .set(tr(m::AboutWindow_UpdateInstallFailed).to_owned());
        self.show_main_window();
        self.open_view(MainView::About);
        self.update_ui_state.set(UpdateUiState::ApplyFailed);
    }

    pub(crate) fn load_app_config(&self) -> ApplicationConfig {
        let dir = capture_service::history_db_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let mut cfg: ApplicationConfig =
            sharex_core::settings::load(&dir.join("ApplicationConfig.json"), None);
        sharex_core::settings::compat::upgrade_ocr_service_links(&mut cfg.default_task_settings);
        sharex_core::settings::compat::upgrade_task_order(&mut cfg);
        cfg
    }
}

/// `ThumbnailCheckSize`: with the check on, a thumbnail is created only when the image is bigger
/// than the thumbnail size. A thumbnail height of 0 keeps the aspect ratio, so only the width
/// decides then.
pub(crate) fn should_create_thumbnail(
    check_size: bool,
    image_width: u32,
    image_height: u32,
    thumbnail_width: i32,
    thumbnail_height: i32,
) -> bool {
    !check_size
        || (image_width > thumbnail_width.max(0) as u32
            && (thumbnail_height <= 0 || image_height > thumbnail_height as u32))
}

/// Where the upload file picker opens: `FileUploadDefaultDirectory` when it still exists, else the
/// desktop, as in C# `UploadManager.UploadFile`.
pub(crate) fn file_upload_initial_directory(
    configured: &str,
    desktop: Option<PathBuf>,
) -> Option<PathBuf> {
    let configured = PathBuf::from(configured);
    if configured.is_dir() {
        Some(configured)
    } else {
        desktop
    }
}

/// Shows an upload picker in the folder of the last upload, and saves the folder of this one: the
/// folder of the first picked file, or the picked folder itself.
pub(crate) async fn pick_upload_paths(dialog: OpenDialog) -> Option<Vec<PathBuf>> {
    pick_upload_paths_with(
        dialog,
        || crate::store_settings::load_app_config().file_upload_default_directory,
        |dir| crate::store_settings::update_app_config(|cfg| cfg.file_upload_default_directory = dir),
    )
    .await
}

/// [`pick_upload_paths`] with its setting read by `load` and written by `save`. The folder is looked
/// up on a worker thread, because a disconnected network folder can take long to answer. Until it
/// does, another pick is ignored, so extra clicks do not each open a picker later.
async fn pick_upload_paths_with(
    mut dialog: OpenDialog,
    load: impl FnOnce() -> String + Send + 'static,
    save: impl FnOnce(String),
) -> Option<Vec<PathBuf>> {
    static LOOKING_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Ends the lookup, also when the task is dropped while it waits.
    struct Lookup;
    impl Drop for Lookup {
        fn drop(&mut self) {
            LOOKING_UP.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    if LOOKING_UP.swap(true, std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    let lookup = Lookup;
    let initial = blocking(move || file_upload_initial_directory(&load(), dirs::desktop_dir())).await;
    drop(lookup);
    if let Ok(Some(dir)) = initial {
        dialog = dialog.directory(dir);
    }
    let folders = dialog.folders;
    let paths = pick_paths(dialog).await.ok().flatten()?;
    if let Some(dir) = paths.first().and_then(|path| if folders { Some(path.as_path()) } else { path.parent() }) {
        save(dir.to_string_lossy().into_owned());
    }
    Some(paths)
}

/// Title of the upload file and folder pickers (GPUI `upload_jobs.rs`).
pub(crate) fn upload_dialog_title(label: &str) -> String {
    format!("ShareX - {label}")
}

/// Task name of a URL shortening job.
pub(crate) fn shorten_task_name(service: &str) -> String {
    tr(m::UploadTask_CreateURLShortenerTask_Shorten_URL___0__).replace("{0}", service)
}

/// Task name of a URL sharing job.
pub(crate) fn share_task_name(service: &str) -> String {
    tr(m::UploadTask_CreateShareURLTask_Share_URL___0__).replace("{0}", service)
}

/// Stream URL downloads to disk through the shared uploader HTTP client. Open a unique
/// destination exclusively so concurrent downloads cannot truncate an existing file.
fn download_url_to_file(
    job: &sharex_uploaders::Job,
    url: &str,
    dir: &std::path::Path,
    fallback_name: &str,
) -> anyhow::Result<PathBuf> {
    let name = url
        .split(['?', '#'])
        .next()
        .and_then(|path| path.rsplit('/').next())
        .map(sharex_core::name_parser::sanitize_file_name)
        .unwrap_or_default();
    let name = if name.is_empty() || name == "." || name == ".." {
        fallback_name
    } else {
        &name
    };
    std::fs::create_dir_all(dir)?;
    let requested = dir.join(name);
    let (dest, mut file) = loop {
        let candidate = sharex_core::task_helpers::unique_file_path(&requested);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && candidate.exists() => {
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    };
    let result = sharex_uploaders::http::download_to_writer(job, url, &[], &mut file);
    drop(file); // Close the handle before cleanup (required on Windows).
    if let Err(err) = result {
        let _ = std::fs::remove_file(&dest);
        return Err(err);
    }
    sharex_core::files::mark_downloaded(&dest, Some(url));
    Ok(dest)
}

/// Error text of a failed download (GPUI `download_failed`).
pub(crate) fn download_failed_text(err: &str) -> String {
    tr(m::UploadManager_DownloadAndUploadFile_Download_failed).replace("{0}", err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_core::{FileExistAction, settings::TaskSettingsCapture};

    #[test]
    fn main_window_placement_follows_the_remember_settings() {
        // The bounds the window opens with before any restore: centered default.
        let opened = (100, 80, 1280, 820);
        let mut config = ApplicationConfig::default();
        // Both off by default: nothing to restore, and bounds save nothing.
        assert_eq!(main_window_restore_bounds(&config, opened), None);
        assert!(!apply_main_window_bounds(&mut config, (10, 20, 900, 600)));

        config.remember_main_form_position = true;
        config.remember_main_form_size = true;
        // On, but nothing saved yet: still nothing to restore.
        assert_eq!(main_window_restore_bounds(&config, opened), None);

        // Close, then reopen: the saved outer bounds come back whole, not the
        // startup placement, and saving them again changes nothing.
        assert!(apply_main_window_bounds(&mut config, (10, 20, 900, 600)));
        assert_eq!(
            main_window_restore_bounds(&config, opened),
            Some((10, 20, 900, 600))
        );
        assert!(!apply_main_window_bounds(&mut config, (10, 20, 900, 600)));

        // Each setting gates its own half: the other keeps the opened bounds.
        config.remember_main_form_size = false;
        assert!(apply_main_window_bounds(&mut config, (30, 40, 700, 500)));
        assert_eq!(
            main_window_restore_bounds(&config, opened),
            Some((30, 40, 1280, 820))
        );
        config.remember_main_form_position = false;
        config.remember_main_form_size = true;
        assert_eq!(
            main_window_restore_bounds(&config, opened),
            Some((100, 80, 900, 600))
        );

        // A corrupt saved size is capped instead of opening an enormous window.
        config.main_form_size = DSize {
            width: 999_999,
            height: 999_999,
        };
        assert_eq!(
            main_window_restore_bounds(&config, opened),
            Some((100, 80, 16384, 16384))
        );
    }

    #[test]
    fn text_task_file_is_saved_only_with_the_setting() {
        let dir = std::env::temp_dir()
            .join(format!("sharex-text-task-{}", uuid::Uuid::new_v4()));
        let mut task = TaskSettings::default();
        assert!(task.advanced().text_task_save_as_file);
        let saved = save_text_task_file(&task, &dir, "clipboard.txt", "hello").unwrap();
        assert_eq!(saved, dir.join("clipboard.txt"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "hello");
        // A second save never overwrites the first copy.
        let again = save_text_task_file(&task, &dir, "clipboard.txt", "world").unwrap();
        assert_eq!(again, dir.join("clipboard (2).txt"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "hello");

        task.advanced_settings
            .get_or_insert_with(Default::default)
            .text_task_save_as_file = false;
        assert_eq!(save_text_task_file(&task, &dir, "other.txt", "x"), None);
        assert!(!dir.join("other.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_task_file_uses_app_wide_custom_screenshots_folder() {
        let dir = std::env::temp_dir()
            .join(format!("sharex-text-task-app-{}", uuid::Uuid::new_v4()));
        let mut config = ApplicationConfig::default();
        config.use_custom_screenshots_path = true;
        config.custom_screenshots_path = dir.to_string_lossy().into_owned();
        config.save_image_sub_folder_pattern = String::new();
        let task = TaskSettings::default();
        assert!(!task.override_screenshots_folder);
        let resolved = text_task_output_dir(&config, &task);
        assert_eq!(resolved, dir);
        let saved = save_text_task_file(&task, &resolved, "clipboard.txt", "hello").unwrap();
        assert_eq!(saved, dir.join("clipboard.txt"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn url_download_streams_large_files_and_cleans_up_failed_transfers() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        fn serve_download(length: usize, actual: usize) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let thread = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                stream.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut reader = BufReader::new(&stream);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                drop(reader);
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                let block = [0x5a; 8192];
                let mut remaining = actual;
                while remaining > 0 {
                    let n = remaining.min(block.len());
                    if stream.write_all(&block[..n]).is_err() {
                        break;
                    }
                    remaining -= n;
                }
            });
            (format!("http://{addr}/video.mp4?source=test"), thread)
        }

        let dir = std::env::temp_dir()
            .join(format!("sharex-url-download-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let existing = dir.join("video.mp4");
        std::fs::write(&existing, b"existing").unwrap();
        let job = sharex_uploaders::Job::default();
        let size = 11 * 1024 * 1024;
        let (url, server) = serve_download(size, size);
        let downloaded = download_url_to_file(&job, &url, &dir, "upload.bin");
        server.join().unwrap();
        let downloaded = downloaded.unwrap();
        assert_eq!(downloaded, dir.join("video (2).mp4"));
        assert_eq!(std::fs::read(&downloaded).unwrap(), vec![0x5a; size]);
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing");

        // A truncated response must not leave a partial file or clobber either download.
        let (url, server) = serve_download(size, 8192);
        let result = download_url_to_file(&job, &url, &dir, "download.bin");
        server.join().unwrap();
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert_eq!(std::fs::read(&existing).unwrap(), b"existing");
        assert_eq!(std::fs::metadata(&downloaded).unwrap().len(), size as u64);
        // A job cancelled before the request must not leave the reserved file behind.
        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(download_url_to_file(&job, &url, &dir, "download.bin").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn early_copy_url_needs_the_setting_and_copy_url_job() {
        let mut task = TaskSettings::default();
        assert!(
            task.after_upload_job
                .contains(AfterUploadTasks::CopyURLToClipboard)
        );
        assert!(early_copy_url(&task).is_none(), "setting off by default");
        task.advanced_settings = Some(sharex_core::settings::TaskSettingsAdvanced {
            early_copy_url: true,
            ..Default::default()
        });
        assert!(early_copy_url(&task).is_some());
        task.after_upload_job = AfterUploadTasks::None;
        assert!(
            early_copy_url(&task).is_none(),
            "no copy job, no early copy"
        );
    }

    #[test]
    fn file_upload_name_uses_the_pattern_only_when_enabled() {
        let path = std::path::Path::new("/tmp/holiday photo.png");
        let mut task = TaskSettings::default();
        let mut config = sharex_core::settings::ApplicationConfig::default();
        assert_eq!(
            pattern_file_upload_name(path, &task, &mut config, "png"),
            "holiday photo.png"
        );

        let upload = task.upload_settings.as_mut().unwrap();
        upload.file_upload_use_name_pattern = true;
        upload.name_format_pattern = "pattern-name".into();
        assert_eq!(
            pattern_file_upload_name(path, &task, &mut config, "png"),
            "pattern-name.png"
        );
        assert_eq!(
            pattern_file_upload_name(std::path::Path::new("/tmp/README"), &task, &mut config, ""),
            "pattern-name"
        );

        task.upload_settings.as_mut().unwrap().name_format_pattern = String::new();
        assert_eq!(
            pattern_file_upload_name(path, &task, &mut config, "png"),
            "holiday photo.png"
        );
    }

    #[test]
    fn file_upload_name_keeps_a_multi_part_route_extension() {
        let mut task = TaskSettings::default();
        let upload = task.upload_settings.as_mut().unwrap();
        upload.file_upload_use_name_pattern = true;
        upload.name_format_pattern = "pattern-name".into();
        let mut config = sharex_core::settings::ApplicationConfig::default();
        let table = sharex_uploaders::routes::FileTypeRouteTable::default();
        let extension = table.extension_to_keep("backup.tar.gz");
        assert_eq!(extension, "tar.gz");
        let name = pattern_file_upload_name(
            std::path::Path::new("/tmp/backup.tar.gz"),
            &task,
            &mut config,
            &extension,
        );
        assert_eq!(name, "pattern-name.tar.gz");
        assert_eq!(table.extension_to_keep(&name), "tar.gz");
    }

    #[test]
    fn renamed_file_uploads_route_by_original_name() {
        use sharex_uploaders::{
            DataKind, FileTypeRef, PremadeFileType, RouteOutcome, RouteSource, RouteTarget,
            UploaderService, UploadersConfig, resolve_upload_route_for_task,
        };

        let mut task = TaskSettings::default();
        task.file_destination = "AmazonS3".into();
        let upload = task.upload_settings.as_mut().unwrap();
        upload.file_upload_use_name_pattern = true;
        upload.name_format_pattern = "pattern-name".into();
        let dests = AppStore::destinations_from_task(&task);
        let cfg = UploadersConfig::default();
        let mut app_cfg = sharex_core::settings::ApplicationConfig::default();

        // Direct file_type_overrides: `.env` must stay on the default destination even when renamed
        // to `pattern-name.env`, while `backup.tar.gz` must hit the `tar.gz` rule and keep `.tar.gz`.
        let mut direct_table = FileTypeRouteTable::default();
        let public_dest = RouteTarget::resolve("Dropbox", &cfg).unwrap();
        let archive_dest = RouteTarget::resolve("Backblaze B2", &cfg).unwrap();
        direct_table.set("env", &public_dest).unwrap();
        direct_table.set("gz", &public_dest).unwrap();
        direct_table.set("tar.gz", &archive_dest).unwrap();

        let env_path = std::path::Path::new("/tmp/.env");
        let env_original = original_file_name(env_path);
        let env_ext = direct_table.extension_to_keep(&env_original);
        let env_upload = pattern_file_upload_name(env_path, &task, &mut app_cfg, &env_ext);
        assert_eq!(env_original, ".env");
        assert_eq!(env_upload, "pattern-name.env");

        let RouteOutcome::Resolved(env_res) = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &direct_table,
            &task.route_overrides,
            &[],
            None,
            DataKind::File,
            &env_original,
        ) else {
            panic!("expected default destination for .env");
        };
        assert_eq!(env_res.source, RouteSource::CategoryDefault(DataKind::File));
        assert_eq!(env_res.target, RouteTarget::BuiltIn(UploaderService::File("AmazonS3")));

        // Sanity check: routing by the renamed upload name would have hit the `env` override.
        let RouteOutcome::Resolved(env_renamed_res) = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &direct_table,
            &task.route_overrides,
            &[],
            None,
            DataKind::File,
            &env_upload,
        ) else {
            panic!("expected env override for renamed pattern-name.env");
        };
        assert_eq!(env_renamed_res.target, public_dest);

        let tgz_path = std::path::Path::new("/tmp/backup.tar.gz");
        let tgz_original = original_file_name(tgz_path);
        let tgz_ext = direct_table.extension_to_keep(&tgz_original);
        let tgz_upload = pattern_file_upload_name(tgz_path, &task, &mut app_cfg, &tgz_ext);
        assert_eq!(tgz_original, "backup.tar.gz");
        assert_eq!(tgz_upload, "pattern-name.tar.gz");

        let RouteOutcome::Resolved(tgz_res) = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &direct_table,
            &task.route_overrides,
            &[],
            None,
            DataKind::File,
            &tgz_original,
        ) else {
            panic!("expected tar.gz override for backup.tar.gz");
        };
        assert_eq!(
            tgz_res.source,
            RouteSource::FileTypeRoute {
                extension: "tar.gz".into(),
            }
        );
        assert_eq!(tgz_res.target, archive_dest);

        // Custom file types: `.env` must fall back to `OtherFiles` (not the `env` custom type),
        // while `backup.tar.gz` must match the `tar.gz` custom type.
        let mut custom_table = FileTypeRouteTable::default();
        let private_default = custom_table
            .add_instance("Private Default", "AmazonS3", serde_json::json!({}), None)
            .unwrap();
        let public_env = custom_table
            .add_instance("Public Env", "Dropbox", serde_json::json!({}), None)
            .unwrap();
        let archives = custom_table
            .add_instance("Archives", "BackblazeB2", serde_json::json!({}), None)
            .unwrap();
        let env_type = custom_table.add_custom_file_type("EnvFiles", &["env"]).unwrap();
        let tgz_type = custom_table.add_custom_file_type("TarGzArchives", &["tar.gz"]).unwrap();
        custom_table
            .set_destination_route(FileTypeRef::Custom(env_type.id), &public_env.id)
            .unwrap();
        custom_table
            .set_destination_route(FileTypeRef::Custom(tgz_type.id), &archives.id)
            .unwrap();
        custom_table
            .set_destination_route(FileTypeRef::Premade(PremadeFileType::OtherFiles), &private_default.id)
            .unwrap();

        let RouteOutcome::Resolved(custom_env_res) = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &custom_table,
            &task.route_overrides,
            &[],
            None,
            DataKind::File,
            &env_original,
        ) else {
            panic!("expected OtherFiles fallback for .env");
        };
        assert_eq!(custom_env_res.instance_id.as_deref(), Some(private_default.id.as_str()));
        assert_ne!(custom_env_res.instance_id.as_deref(), Some(public_env.id.as_str()));

        let RouteOutcome::Resolved(custom_tgz_res) = resolve_upload_route_for_task(
            &cfg,
            &dests,
            &custom_table,
            &task.route_overrides,
            &[],
            None,
            DataKind::File,
            &tgz_original,
        ) else {
            panic!("expected TarGzArchives custom route for backup.tar.gz");
        };
        assert_eq!(custom_tgz_res.instance_id.as_deref(), Some(archives.id.as_str()));
    }

    #[test]
    fn unified_history_starts_empty_then_receives_an_indexed_page() {
        static DB: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

        #[component]
        fn HistoryStartupProbe() -> impl IntoElement {
            let mut store = AppStore::with_history(false);
            assert!(store.history_items.get_untracked().is_empty());
            store.history_db_enabled = true;
            store.history_path = stored(DB.get().unwrap().clone());
            store.start_history();
            assert!(
                store.history_items.get_untracked().is_empty(),
                "construction must not read SQLite"
            );
            assert!(store.history_loading.get_untracked());
            text(move || {
                format!(
                    "{} loaded of {}",
                    store.history_items.with(Vec::len),
                    store.history_total.get(),
                )
            })
        }

        let path =
            std::env::temp_dir().join(format!("sharex-history-startup-{}.db", std::process::id()));
        DB.set(path.clone()).unwrap();
        let mut history = sharex_history::History::open(&path).unwrap();
        let mut items: Vec<_> = (0..65)
            .map(|index| HistoryItem {
                file_name: format!("fixture-{index}.png"),
                ..Default::default()
            })
            .collect();
        history.append(&mut items).unwrap();
        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                HistoryStartupProbe,
            >()))
            .unwrap();
        app.wait_for("60 loaded of 65").unwrap();
        drop(app);
        drop(history);
        std::fs::remove_file(path).unwrap();
    }

    /// With `ShowMostRecentTaskFirst` off, history is paged from its oldest row, later pages go below the earlier
    /// ones, and the session's own tasks come last.
    #[test]
    fn history_pages_follow_show_most_recent_task_first() {
        static DB: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

        #[component]
        fn HistoryOrderProbe() -> impl IntoElement {
            let mut store = AppStore::with_history(false);
            store.history_db_enabled = true;
            store.history_path = stored(DB.get().unwrap().clone());
            let session = [(2, "session-2"), (1, "session-1")].map(|(id, name)| {
                let mut entry = history_capture_entry(&HistoryItem { file_name: name.into(), ..Default::default() });
                entry.id = id;
                entry
            });
            store.entries.set(session.to_vec());
            store.start_history();
            let button = |label: &'static str, run: fn(AppStore)| {
                sharex_nsh_ui::action_button(store.theme, label, sharex_nsh_ui::ActionVariant::Secondary, move || run(store))
            };
            view()
                .child(button("oldest", |store| store.set_most_recent_task_first(false)))
                .child(button("newest", |store| store.set_most_recent_task_first(true)))
                .child(button("more", |store| store.load_next_history_page()))
                .child(text(move || {
                    let rows = crate::main_tasks_view::visible_entries(store);
                    let names: Vec<_> = rows.iter().map(|row| row.label.as_str()).collect();
                    let edge = |names: &[&str]| names.join(",");
                    let n = names.len();
                    if n < 6 { return format!("{n} rows") }
                    format!("{n} rows {} .. {}", edge(&names[..3]), edge(&names[n - 3..]))
                }))
        }

        let path = std::env::temp_dir().join(format!("sharex-history-order-{}.db", std::process::id()));
        DB.set(path.clone()).unwrap();
        let mut history = sharex_history::History::open(&path).unwrap();
        let mut items: Vec<_> =
            (0..65).map(|index| HistoryItem { file_name: format!("h{index}"), ..Default::default() }).collect();
        history.append(&mut items).unwrap();
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<HistoryOrderProbe>())).unwrap();
        app.wait_for("62 rows session-2,session-1,h64 .. h7,h6,h5").unwrap();
        app.press("role:button[oldest]").unwrap();
        app.wait_for("62 rows h0,h1,h2 .. h59,session-1,session-2").unwrap();
        app.press("role:button[more]").unwrap();
        app.wait_for("67 rows h0,h1,h2 .. h64,session-1,session-2").unwrap();
        app.press("role:button[newest]").unwrap();
        app.wait_for("62 rows session-2,session-1,h64 .. h7,h6,h5").unwrap();
        drop(app);
        drop(history);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn unified_history_deduplicates_bootstrap_and_undo_restores_the_row() {
        #[component]
        fn UndoProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let item = HistoryItem {
                id: 7,
                file_name: "fixture.png".into(),
                file_path: "fixture.png".into(),
                ..Default::default()
            };
            let mut recent = history_capture_entry(&item);
            recent.id = 2;
            store.entries.set(vec![recent]);
            store.recent_bootstrap.set(vec![2]);
            store.merge_history_page(
                HistoryPage {
                    items: vec![item.clone()],
                    total: 1,
                },
                true,
            );
            assert_eq!(store.entry_ids(), [HISTORY_ID_BIT | 7]);
            // A view clear survives automatic refresh, but History restores the saved row.
            store.request_clear_view();
            assert_eq!(store.pending_clear.get_untracked(), [HISTORY_ID_BIT | 7]);
            let mut active = history_capture_entry(&item);
            active.id = 3;
            active.task_status = TaskStatus::Working;
            store.entries.update(|entries| entries.push(active));
            store.confirm_clear_view();
            assert_eq!(store.entry_ids(), [3]);
            assert_eq!(store.history_items.get_untracked(), [item.clone()]);
            let page = || HistoryPage { items: vec![item.clone()], total: 1 };
            store.merge_history_page(page(), true);
            assert_eq!(store.entry_ids(), [3]);
            store.entries.set(Vec::new());
            store.restore_history_view();
            store.merge_history_page(page(), true);
            assert_eq!(store.entry_ids(), [HISTORY_ID_BIT | 7]);
            store.remove_tasks(&[HISTORY_ID_BIT | 7]);
            assert!(store.entry_ids().is_empty());
            assert_eq!(
                store.pending_undo.get_untracked().unwrap().items,
                [item.clone()]
            );
            store.undo_history_delete();
            assert_eq!(store.entry_ids(), [HISTORY_ID_BIT | 7]);
            assert_eq!(store.history_items.get_untracked(), [item]);
            assert!(store.pending_undo.get_untracked().is_none());
            text("undo-restored")
        }

        crate::set_headless_for_tests(true);
        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                UndoProbe,
            >()))
            .unwrap();
        app.wait_for("undo-restored").unwrap();
    }

    #[test]
    fn delete_and_shift_delete_ignore_hidden_filtered_captures() {
        use std::sync::Mutex;

        static TEMP_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
        static DB_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

        #[component]
        fn HiddenDeleteProbe() -> impl IntoElement {
            let mut store = AppStore::with_history(false);
            let db_path = DB_PATH.lock().unwrap().clone().unwrap();
            let file_path = TEMP_FILE.lock().unwrap().clone().unwrap();
            store.history_db_enabled = true;
            store.history_path = stored(db_path);

            let mut item = HistoryItem {
                file_name: "session-shot.png".into(),
                file_path: file_path.to_string_lossy().into_owned(),
                kind: "Image".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            };
            sharex_history::History::open(&store.history_db_file())
                .unwrap()
                .append(std::slice::from_mut(&mut item))
                .unwrap();

            let mut entry = history_capture_entry(&item);
            entry.id = 1;
            entry.task_status = TaskStatus::Completed;
            store.entries.set(vec![entry]);
            store
                .history_links
                .with(|links| links.borrow_mut().insert(1, item.id));
            store.history_items.set(vec![item.clone()]);
            store.select_task_with_modifiers(1, &[1], false, false);
            assert_eq!(store.selected_entries().len(), 1);

            // Filter out the image capture with Videos filter: selection must clear.
            store.task_filter.set(TaskFilter::Videos);
            store.refresh_history();
            assert!(store.selected_task_ids.get_untracked().is_empty());
            assert!(store.selected_entries().is_empty());

            // Even if a stale ID is present, Delete and Shift+Delete must not target the hidden capture.
            store.selected_task_ids.set(vec![1]);
            assert!(store.selected_entries().is_empty());

            let mut parser = sharex_core::name_parser::NameParser::new(
                sharex_core::name_parser::NameParserType::Default,
            );
            for (shift, expected_cmd) in [
                (false, crate::main_task_menu::Command::DeleteItem),
                (true, crate::main_task_menu::Command::DeleteFile),
            ] {
                let cmd = crate::main_task_menu::shortcut("Delete", false, shift, false).unwrap();
                assert_eq!(cmd, expected_cmd);
                let sel = store.selected_entries();
                crate::main_task_menu::run_command(store, cmd, &sel, &mut parser);
            }

            assert_eq!(store.entries.with_untracked(Vec::len), 1);
            assert!(!store.delete_confirm_open.get_untracked());
            assert!(file_path.is_file());
            let db_rows = sharex_history::History::open(&store.history_db_file())
                .unwrap()
                .load()
                .unwrap();
            assert_eq!(db_rows.len(), 1);
            text("hidden-delete-safe")
        }

        crate::set_headless_for_tests(true);
        let dir = std::env::temp_dir().join(format!(
            "sharex-hidden-delete-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("session-shot.png");
        std::fs::write(&file, b"png-bytes").unwrap();
        let db = dir.join("History.db");
        *TEMP_FILE.lock().unwrap() = Some(file.clone());
        *DB_PATH.lock().unwrap() = Some(db);

        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<HiddenDeleteProbe>(),
        ))
        .unwrap();
        app.wait_for("hidden-delete-safe").unwrap();
        drop(app);
        assert!(file.is_file(), "hidden capture file must remain untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_and_edit_update_linked_session_task_preserving_progress_and_cancel() {
        use std::sync::Mutex;

        static WORK_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

        #[component]
        fn LinkedRenameProbe() -> impl IntoElement {
            let dir = WORK_DIR.lock().unwrap().clone().unwrap();
            let db_path = dir.join("History.db");
            let old_path = dir.join("before.png");
            let new_path = dir.join("after.png");

            let mut store = AppStore::with_history(false);
            store.history_db_enabled = true;
            store.history_path = stored(db_path.clone());

            let mut item = HistoryItem {
                file_name: "before.png".into(),
                file_path: old_path.to_string_lossy().into_owned(),
                kind: "Image".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            };
            sharex_history::History::open(&db_path)
                .unwrap()
                .append(std::slice::from_mut(&mut item))
                .unwrap();

            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let progress = sharex_uploaders::Progress {
                position: 42,
                length: 100,
                speed: 1024.0,
                elapsed: Duration::from_secs(1),
            };
            let mut session_entry = history_capture_entry(&item);
            session_entry.id = 1;
            session_entry.task_status = TaskStatus::Working;
            session_entry.progress = Some(progress);
            session_entry.upload_cancel = Some(Arc::clone(&cancel));
            store.entries.set(vec![session_entry]);
            store
                .history_links
                .with(|links| links.borrow_mut().insert(1, item.id));
            store.history_items.set(vec![item.clone()]);

            let done_signal = signal(false);
            let mut renamed = item.clone();
            let old_for_worker = old_path.clone();
            let new_for_worker = new_path.clone();
            let cancel_check = Arc::clone(&cancel);
            store.edit_history(
                move || {
                    sharex_core::sys::rename_no_replace(&old_for_worker, &new_for_worker)?;
                    renamed.file_name = "after.png".into();
                    renamed.file_path = new_for_worker.to_string_lossy().into_owned();
                    renamed.url = "https://example.com/after.png".into();
                    Ok(renamed)
                },
                move |res| {
                    assert!(res.is_ok(), "rename edit failed: {res:?}");
                    let entry = store
                        .entries
                        .with_untracked(|entries| entries.iter().find(|e| e.id == 1).cloned())
                        .expect("linked session task must remain present");
                    assert_eq!(entry.label, "after.png");
                    assert_eq!(
                        entry.path.as_deref(),
                        Some(new_path.to_string_lossy().as_ref())
                    );
                    assert_eq!(entry.url.as_deref(), Some("https://example.com/after.png"));
                    assert!(entry.progress.is_some(), "progress must be preserved");
                    assert!(
                        entry
                            .upload_cancel
                            .as_ref()
                            .is_some_and(|c| Arc::ptr_eq(c, &cancel_check)),
                        "cancellation token must be preserved"
                    );
                    done_signal.set(true);
                },
            );

            text(move || {
                if done_signal.get() {
                    "linked-rename-ok"
                } else {
                    "working"
                }
            })
        }

        crate::set_headless_for_tests(true);
        let dir = std::env::temp_dir().join(format!(
            "sharex-linked-rename-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("before.png"), b"img").unwrap();
        *WORK_DIR.lock().unwrap() = Some(dir.clone());

        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<LinkedRenameProbe>(),
        ))
        .unwrap();
        app.wait_for("linked-rename-ok").unwrap();
        drop(app);
        assert!(!dir.join("before.png").exists());
        assert!(dir.join("after.png").is_file());
        let rows = sharex_history::History::open(&dir.join("History.db"))
            .unwrap()
            .load()
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].file_name, "after.png");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_history_waits_for_sqlite_commit_and_blocks_overlapping_imports() {
        use std::sync::Mutex;

        static IMPORT_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

        #[component]
        fn ImportCommitProbe() -> impl IntoElement {
            let dir = IMPORT_DIR.lock().unwrap().clone().unwrap();
            let db_path = dir.join("History.db");
            let folder = dir.join("drop");

            let mut store = AppStore::with_history(false);
            store.history_db_enabled = true;
            store.history_path = stored(db_path.clone());

            let status = signal(String::new());
            let overlap_rejected = signal(false);
            let db_check = db_path.clone();
            store.import_history_folder(
                folder.to_string_lossy().into_owned(),
                true,
                true,
                move |result| {
                    let count = result.expect("import should commit cleanly");
                    assert_eq!(count, 2);
                    assert!(!store.history_mutating.get_untracked());
                    let committed = sharex_history::History::open(&db_check)
                        .unwrap()
                        .load()
                        .unwrap();
                    assert_eq!(
                        committed.len(),
                        2,
                        "SQLite rows must already be committed when import reports success"
                    );
                    status.set(format!("committed-{count}"));
                },
            );
            assert!(
                store.history_mutating.get_untracked(),
                "import must hold mutation lock until SQLite append completes"
            );
            // A second concurrent import attempt must be rejected while busy.
            store.import_history_folder(
                folder.to_string_lossy().into_owned(),
                true,
                true,
                move |result| {
                    assert!(result.is_err());
                    overlap_rejected.set(true);
                },
            );

            text(move || {
                if overlap_rejected.get() && status.get() == "committed-2" {
                    "import-committed-ok"
                } else {
                    "importing"
                }
            })
        }

        crate::set_headless_for_tests(true);
        let dir = std::env::temp_dir().join(format!(
            "sharex-import-commit-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("drop")).unwrap();
        std::fs::write(dir.join("drop").join("a.png"), b"a").unwrap();
        std::fs::write(dir.join("drop").join("b.png"), b"b").unwrap();
        std::fs::write(dir.join("drop").join("ignore.txt"), b"t").unwrap();
        *IMPORT_DIR.lock().unwrap() = Some(dir.clone());

        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ImportCommitProbe>(),
        ))
        .unwrap();
        app.wait_for("import-committed-ok").unwrap();
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlite_delete_undo_and_filter_switch_do_not_freeze_or_leak_slot_zero() {
        use sharex_l10n::{history as h, main as m, tr};
        use std::sync::Mutex;

        static FIXTURE_DB: Mutex<Option<PathBuf>> = Mutex::new(None);

        #[component]
        fn WorkspaceRegressionProbe() -> impl IntoElement {
            let db_path = FIXTURE_DB.lock().unwrap().clone().unwrap();
            let mut store = AppStore::with_history(false);
            store.history_db_enabled = true;
            store.history_path = stored(db_path);
            store.grid_preview_open.set(true);
            store.set_view_mode(TaskViewMode::ThumbnailView);
            store.start_history();
            view()
                .flex_1()
                .size_full()
                .child(crate::main_tasks_view::tasks_workspace(store))
        }

        crate::set_headless_for_tests(true);
        let dir = std::env::temp_dir().join(format!(
            "sharex-delete-undo-slot0-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("History.db");
        let mut history = sharex_history::History::open(&db).unwrap();
        let mut seed = vec![
            HistoryItem {
                file_name: "clip-only.gif".into(),
                file_path: dir.join("clip-only.gif").to_string_lossy().into_owned(),
                kind: "Image".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            },
            HistoryItem {
                file_name: "alpha-upload.png".into(),
                file_path: dir.join("alpha-upload.png").to_string_lossy().into_owned(),
                kind: "Image".into(),
                url: "https://example.com/alpha.png".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            },
            HistoryItem {
                file_name: "beta-upload.png".into(),
                file_path: dir.join("beta-upload.png").to_string_lossy().into_owned(),
                kind: "Image".into(),
                url: "https://example.com/beta.png".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            },
            HistoryItem {
                file_name: "gamma-local.png".into(),
                file_path: dir.join("gamma-local.png").to_string_lossy().into_owned(),
                kind: "Image".into(),
                date_time: Some(sharex_history::now()),
                ..Default::default()
            },
        ];
        history.append(&mut seed).unwrap();
        drop(history);
        *FIXTURE_DB.lock().unwrap() = Some(db.clone());

        let mut config =
            nsh_engine::EngineConfig::new(nsh_engine::Root::of::<WorkspaceRegressionProbe>());
        config.viewport = nsh_core::geometry::Size::new(
            nsh_core::geometry::Points(1280.0),
            nsh_core::geometry::Points(800.0),
        );
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("4 / 4").unwrap();

        // Finding #5: switch Videos & GIFs (1 / 1, GIF in slot 0) -> Images (3 / 3, PNGs only).
        app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterVideos)))
            .unwrap();
        app.wait_for("1 / 1").unwrap();
        app.wait_for("clip-only.gif").unwrap();

        app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterImages)))
            .unwrap();
        app.wait_for("3 / 3").unwrap();
        app.wait_for("alpha-upload.png").unwrap();
        assert!(
            !app.shows("clip-only.gif"),
            "GIF from Videos & GIFs must not leak into slot 0 under Images"
        );

        // Finding #4: filter to Uploaded (2 / 2), select an item, click Delete from history...
        app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterAll)))
            .unwrap();
        app.wait_for("4 / 4").unwrap();
        app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterUploaded)))
            .unwrap();
        app.wait_for("2 / 2").unwrap();
        app.press("text:alpha-upload.png").unwrap();
        app.wait_for(&format!(
            "role:button[{}]",
            tr(h::HistoryWindows_Delete_from_history)
        ))
        .unwrap();
        app.press(&format!(
            "role:button[{}]",
            tr(h::HistoryWindows_Delete_from_history)
        ))
        .unwrap();
        app.wait_for("1 / 1").unwrap();
        app.wait_for(&format!("role:button[{}]", tr(m::MainWindow_Undo)))
            .unwrap();
        assert_eq!(
            sharex_history::History::open(&db)
                .unwrap()
                .load()
                .unwrap()
                .len(),
            3,
            "SQLite must commit the delete"
        );

        // Undo restores both SQLite and UI, and subsequent filter switches & Refresh still work.
        app.press(&format!("role:button[{}]", tr(m::MainWindow_Undo)))
            .unwrap();
        app.wait_for("2 / 2").unwrap();
        app.wait_for("alpha-upload.png").unwrap();
        assert_eq!(
            sharex_history::History::open(&db)
                .unwrap()
                .load()
                .unwrap()
                .len(),
            4,
            "SQLite must restore the undone row"
        );

        app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterAll)))
            .unwrap();
        app.wait_for("4 / 4").unwrap();
        app.press(&format!("role:button[{}]", tr(h::StatsWindow_Refresh)))
            .unwrap();
        app.wait_for("4 / 4").unwrap();

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_capture_prompts_recheck_upload_permission() {
        #[component]
        fn PendingCaptureProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            for large in [false, true] {
                store.disable_upload.set(false);
                let task = TaskSettings::default();
                store.record_headless_capture_with_task("test", "1x1".into(), &task);
                store.entries.update(|rows| rows[0].task_status = TaskStatus::Working);
                let id = store.entries.with_untracked(|rows| rows[0].id);
                let img = RgbaImage::new(1, 1);
                if large {
                    crate::flow_upload_dialogs::open_large_file_confirm_capture(
                        store, id, Arc::new(img), "test.png".into(), None, task,
                    );
                    crate::debug_menu::with_disable_upload_policy_for_test(true, || {
                        crate::flow_upload_dialogs::finish_confirmation(store, true);
                    });
                    assert!(!store.flow.confirm_open.get_untracked());
                } else {
                    crate::flow_capture_upload::open_before_upload_for_capture(
                        store, id, img, "test.png".into(), None, task,
                    );
                    let pending = store.flow.before_upload_slot.get_untracked().unwrap();
                    store.disable_upload.set(true);
                    crate::flow_capture_upload::confirm_before_upload(store, pending);
                    assert!(!store.flow.before_upload_open.get_untracked());
                }
                assert!(store.entries.with_untracked(|rows| rows[0].task_status == TaskStatus::Stopped));
                assert!(!store.status_line.get_untracked().starts_with("Queued"));
            }
            text("pending-capture-ok")
        }

        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<PendingCaptureProbe>(),
        )).unwrap();
        app.wait_for("pending-capture-ok").unwrap();
    }

    /// A local URL shortener that answers after `delay` with `status`.
    fn slow_shortener(status: &'static str, delay: Duration) -> String {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else { return };
            let mut reader = std::io::BufReader::new(&stream);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                line.clear();
            }
            std::thread::sleep(delay);
            let body = "https://short.invalid/x";
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        address
    }

    /// Completes a made-up upload that asks for the shortener at `address`, and shows the status line.
    fn shortening_probe(address: &str) -> impl IntoElement {
        use sharex_uploaders::custom::{CustomUploaderDestinationType, CustomUploaderItem};
        let store = AppStore::with_history(false);
        let mut task = TaskSettings::default();
        task.after_upload_job = AfterUploadTasks::UseURLShortener;
        task.url_shortener_destination = "CustomURLShortener".into();
        task.general_settings = Some(sharex_core::settings::TaskSettingsGeneral {
            show_toast_notification_after_task_completed: false,
            ..Default::default()
        });
        let mut cfg = sharex_uploaders::UploadersConfig::default();
        cfg.custom_uploaders_list.push(CustomUploaderItem {
            version: "18.0.0".into(),
            name: "Local".into(),
            destination_type: CustomUploaderDestinationType::URLShortener,
            request_url: address.to_owned(),
            url: "{response}".into(),
            ..Default::default()
        });
        store.record_headless_capture_with_task("capture.png", "4x2".into(), &task);
        let id = store.entries.with_untracked(|rows| rows[0].id);
        let started = std::time::Instant::now();
        store.apply_clipboard_and_after_upload(
            "File upload",
            sharex_uploaders::UploadResult { url: "https://example.invalid/capture.png".into(), ..Default::default() },
            &task,
            &cfg,
            Some(id),
            None,
        );
        let held = started.elapsed();
        assert!(held < Duration::from_millis(500), "the UI thread waited {held:?} for the shortener");
        text(move || store.status_line.get())
    }

    fn run_shortening(root: nsh_engine::Root, expected: &str) {
        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(root)).unwrap();
        app.wait_for(expected).unwrap();
    }

    #[test]
    fn the_editors_upload_button_uploads_without_the_after_capture_task() {
        #[component]
        fn Probe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.after_capture.set(AfterCaptureTasks::None);
            let upload = store.build_editor_config(false, false).services.upload.unwrap();
            upload(RgbaImage::new(4, 2));
            let queued = store.status_line.get_untracked().starts_with("Queued capture upload: ShareX_Edited_");
            text(if queued { "upload queued" } else { "upload not queued" })
        }

        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<Probe>())).unwrap();
        app.wait_for("upload queued").unwrap();
    }

    #[test]
    fn shortening_after_an_upload_leaves_the_ui_thread_free() {
        static ADDRESS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        #[component]
        fn Probe() -> impl IntoElement {
            shortening_probe(ADDRESS.get().unwrap())
        }
        ADDRESS.set(slow_shortener("200 OK", Duration::from_millis(1500))).unwrap();
        run_shortening(nsh_engine::Root::of::<Probe>(), "File upload: https://short.invalid/x");
    }

    #[test]
    fn a_failed_shortening_completes_the_upload_with_its_own_link() {
        static ADDRESS: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        #[component]
        fn Probe() -> impl IntoElement {
            shortening_probe(ADDRESS.get().unwrap())
        }
        ADDRESS.set(slow_shortener("500 Internal Server Error", Duration::from_millis(800))).unwrap();
        run_shortening(nsh_engine::Root::of::<Probe>(), "File upload: https://example.invalid/capture.png");
    }

    #[test]
    fn a_failed_upload_report_keeps_the_status_bar_one_row_high() {
        use nsh_core::geometry::{Points, Size};

        fn report() -> String {
            let headers: String = (0..40).map(|n| format!("x-header-{n}: {}\n", "value ".repeat(60))).collect();
            format!(
                "{}\nResponse status code does not indicate success: 429 (Too Many Requests).\n\nHeaders:\n{headers}",
                tr(sharex_l10n::uploaders::Uploader_Error_message)
            )
        }

        #[component]
        fn StatusBarProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.record_headless_capture_with_task("test", "1x1".into(), &TaskSettings::default());
            let id = store.entries.with_untracked(|rows| rows[0].id);
            let result = sharex_uploaders::UploadResult { errors: vec![report()], ..Default::default() };
            store.apply_clipboard_and_after_upload(
                "File upload",
                result,
                &TaskSettings::default(),
                &sharex_uploaders::UploadersConfig::default(),
                Some(id),
                None,
            );
            let short = "Response status code does not indicate success: 429 (Too Many Requests).";
            assert_eq!(store.status_line.get_untracked(), format!("File upload failed: {short}"));
            assert_eq!(store.flow.toast_slot.get_untracked().unwrap().text, short);
            // Show errors still has the whole report.
            store.entries.with_untracked(|rows| {
                assert_eq!(crate::flow_diagnostics::task_errors_text(&rows[0]), Some(report()));
            });
            // Whatever else reaches the bar must not grow it either.
            store.status_line.set(report());
            view().w_full().h_full().child(view().flex_1()).child(crate::shell::status_bar(store))
        }

        crate::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<StatusBarProbe>());
        config.viewport = Size::new(Points(960.0), Points(620.0));
        let mut app = nsh_testing::Headless::start(config).unwrap();
        let version = format!("v{} · NSH", env!("CARGO_PKG_VERSION"));
        app.wait_for(&version).unwrap();
        let bounds = |sel: &str| app.screen().layout(sel).unwrap().expect("has layout").bounds;
        let message = bounds("text:/Too Many Requests/");
        let version = bounds(&format!("text:{version}"));
        assert!(message.size.height.0 <= 24.0, "status message is {message:?}");
        assert!(message.origin.y.0 >= 590.0, "status bar grew upwards: {message:?}");
        assert!(message.origin.x.0 + message.size.width.0 <= version.origin.x.0, "{message:?} covers {version:?}");
        assert!(version.origin.x.0 + version.size.width.0 <= 960.0, "version pushed out: {version:?}");
    }

    #[test]
    fn saved_upload_preview_outlives_file_without_staying_in_task_list() {
        #[component]
        fn SavedUploadProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let task = TaskSettings {
                after_upload_job: AfterUploadTasks::ShowAfterUploadWindow,
                ..TaskSettings::default()
            };
            let dir = std::env::temp_dir().join(format!("sharex-preview-{}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            let path = dir.join("capture.png");
            let preview = RgbaImage::from_pixel(4, 2, image::Rgba([20, 40, 60, 255]));
            preview.save(&path).unwrap();
            for delete in [false, true] {
                store.record_headless_capture_with_task("capture.png", "4×2".into(), &task);
                let id = store.entries.with_untracked(|rows| rows[0].id);
                store.entries.update(|rows| rows[0].path = Some(path.display().to_string()));
                if delete {
                    std::fs::remove_file(&path).unwrap();
                }
                store.apply_clipboard_and_after_upload(
                    "Capture upload",
                    sharex_uploaders::UploadResult {
                        url: "https://example.invalid/capture.png".into(),
                        ..Default::default()
                    },
                    &task,
                    &sharex_uploaders::UploadersConfig::default(),
                    Some(id),
                    Some(preview.clone()),
                );
                let after_upload = store.flow.after_upload_slot.get_untracked().unwrap();
                assert_eq!(after_upload.file_exists, !delete);
                let (_, width, height) = after_upload.entry.image_preview.unwrap();
                assert_eq!((width, height), (4, 2));
                let toast = store.flow.toast_slot.get_untracked().unwrap();
                let (_, width, height) = toast.preview.unwrap();
                assert_eq!((width, height), (4, 2));
                assert!(store.entries.with_untracked(|rows| rows[0].image_preview.is_none()));
            }
            std::fs::remove_dir(dir).unwrap();
            text("saved-upload-preview-ok")
        }

        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<SavedUploadProbe>(),
        )).unwrap();
        app.wait_for("saved-upload-preview-ok").unwrap();
    }

    #[test]
    fn after_upload_formats_expand_the_result_variables() {
        let result = sharex_uploaders::UploadResult {
            url: "https://i.example/shot.png".into(),
            thumbnail_url: "https://i.example/shot_t.png".into(),
            ..Default::default()
        };
        let entry = after_upload_format_entry(None, &result, "https://s.example/1", &result.url);
        assert_eq!(apply_after_upload_format("$result", &entry), "https://s.example/1");
        assert_eq!(
            apply_after_upload_format("[img]$url[/img] $thumbnailurl", &entry),
            "[img]https://i.example/shot.png[/img] https://i.example/shot_t.png"
        );
        assert_eq!(apply_after_upload_format("", &entry), "https://s.example/1");
        // An empty expansion stays empty so the caller can skip copying.
        assert_eq!(apply_after_upload_format("$deletionurl", &entry), "");
        // Substituted values are never re-scanned for variables.
        let tricky = sharex_uploaders::UploadResult {
            url: "https://i.example/$deletionurl".into(),
            deletion_url: "https://i.example/delete".into(),
            ..Default::default()
        };
        let tricky_entry = after_upload_format_entry(None, &tricky, "", &tricky.url);
        assert_eq!(
            apply_after_upload_format("$result", &tricky_entry),
            "https://i.example/$deletionurl"
        );
        // Imported formats must not read local files through %rf.
        assert_eq!(apply_after_upload_format("%rf{/etc/hostname}", &entry), "");
    }

    #[test]
    fn auto_shorten_url_length_shortens_only_longer_urls() {
        let none = AfterUploadTasks::None;
        let url = "https://example.com/a/very/long/path.png";
        // 0 disables automatic shortening, and a URL at the limit is left alone.
        assert!(!AppStore::should_shorten_url(none, 0, url));
        assert!(!AppStore::should_shorten_url(none, url.len() as i32, url));
        assert!(AppStore::should_shorten_url(none, url.len() as i32 - 1, url));
        // The after upload task shortens regardless of the length setting.
        assert!(AppStore::should_shorten_url(
            AfterUploadTasks::UseURLShortener,
            0,
            "https://sho.rt/a"
        ));
    }

    #[test]
    fn after_upload_window_auto_close_follows_the_setting() {
        #[component]
        fn AutoCloseProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            for auto_close in [false, true] {
                let task = TaskSettings {
                    after_upload_job: AfterUploadTasks::ShowAfterUploadWindow,
                    advanced_settings: Some(sharex_core::settings::TaskSettingsAdvanced {
                        auto_close_after_upload_form: auto_close,
                        ..Default::default()
                    }),
                    ..TaskSettings::default()
                };
                store.record_headless_capture_with_task("capture.png", "4x2".into(), &task);
                let id = store.entries.with_untracked(|rows| rows[0].id);
                store.apply_clipboard_and_after_upload(
                    "Capture upload",
                    sharex_uploaders::UploadResult {
                        url: "https://example.invalid/capture.png".into(),
                        ..Default::default()
                    },
                    &task,
                    &sharex_uploaders::UploadersConfig::default(),
                    Some(id),
                    None,
                );
                let session = store.flow.after_upload_slot.get_untracked().unwrap();
                assert_eq!(session.auto_close, auto_close);
            }
            text("after-upload-auto-close-ok")
        }

        crate::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<AutoCloseProbe>(),
        )).unwrap();
        app.wait_for("after-upload-auto-close-ok").unwrap();
    }

    #[test]
    fn thumbnail_check_size_skips_images_not_bigger_than_the_thumbnail() {
        // Check off: always create, as before.
        assert!(should_create_thumbnail(false, 100, 100, 200, 150));
        // Check on: only when the image is bigger than the thumbnail size.
        assert!(should_create_thumbnail(true, 800, 600, 200, 150));
        assert!(!should_create_thumbnail(true, 200, 600, 200, 150));
        assert!(!should_create_thumbnail(true, 800, 150, 200, 150));
        assert!(!should_create_thumbnail(true, 100, 100, 200, 150));
        // Height 0 keeps the aspect ratio: the width alone decides.
        assert!(should_create_thumbnail(true, 800, 100, 200, 0));
        assert!(!should_create_thumbnail(true, 100, 100, 200, 0));
    }

    #[test]
    fn file_upload_picker_opens_in_the_configured_directory() {
        let dir = std::env::temp_dir().join(format!("sharex-upload-dir-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let desktop = PathBuf::from("/desktop");
        assert_eq!(
            file_upload_initial_directory(&dir.to_string_lossy(), Some(desktop.clone())),
            Some(dir.clone())
        );
        // A missing configured directory falls back to the desktop, like C#.
        assert_eq!(
            file_upload_initial_directory("/no/such/dir", Some(desktop.clone())),
            Some(desktop)
        );
        assert_eq!(file_upload_initial_directory("", None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The saved upload folder and what the last pick returned, for [`UploadPickerProbe`].
    static UPLOAD_PICKER: std::sync::Mutex<(String, Option<Vec<PathBuf>>)> = std::sync::Mutex::new((String::new(), None));

    /// Held by the test to keep the folder lookup of [`UploadPickerProbe`] waiting.
    static UPLOAD_LOOKUP: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Picks files or a folder with the upload picker; the label counts the finished picks.
    #[component]
    fn UploadPickerProbe() -> impl IntoElement {
        let done = signal(0);
        let pick = move |label: &'static str, dialog: fn() -> OpenDialog| {
            nsh_base::button().child(text(label)).on_press(move || {
                let saved = UPLOAD_PICKER.lock().unwrap().0.clone();
                spawn(async move {
                    let paths = pick_upload_paths_with(
                        dialog(),
                        move || {
                            drop(UPLOAD_LOOKUP.lock());
                            saved
                        },
                        |dir| UPLOAD_PICKER.lock().unwrap().0 = dir,
                    )
                    .await;
                    UPLOAD_PICKER.lock().unwrap().1 = paths;
                    done.update(|n| *n += 1);
                });
            })
        };
        view()
            .child(text(move || format!("picked {}", done.get())))
            .child(pick("Files", || OpenDialog::files().multiple(true)))
            .child(pick("Folder", OpenDialog::folders))
    }

    /// The folder that the last file dialog opened in.
    fn last_dialog_directory(app: &nsh_testing::Headless) -> Option<PathBuf> {
        match app.screen().file_requests().last() {
            Some(nsh_core::file_dialog::FileRequest::OpenDialog(dialog)) => dialog.directory.clone(),
            other => panic!("no open dialog: {other:?}"),
        }
    }

    #[test]
    fn upload_pickers_remember_the_last_folder_and_open_once() {
        let root = std::env::temp_dir().join(format!("sharex-upload-last-{}", uuid::Uuid::new_v4()));
        let (first, second) = (root.join("first"), root.join("second"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let saved = || PathBuf::from(&UPLOAD_PICKER.lock().unwrap().0);
        *UPLOAD_PICKER.lock().unwrap() = (first.to_string_lossy().into_owned(), None);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<UploadPickerProbe>(),
        ))
        .unwrap();

        app.wait_for("picked 0").unwrap();

        // No file dialogs on this platform yet: the pick fails, and the next one still opens.
        app.press("role:button[Files]").unwrap();
        app.wait_for("picked 1").unwrap();
        assert!(app.screen().file_requests().is_empty());

        // Cancelled: it opened in the saved folder, which stays.
        app.on_open_dialog(Vec::new()).unwrap();
        app.press("role:button[Files]").unwrap();
        app.wait_for("picked 2").unwrap();
        assert_eq!(last_dialog_directory(&app), Some(first.clone()));
        assert_eq!(UPLOAD_PICKER.lock().unwrap().1.clone(), None);
        assert_eq!(saved(), first);

        // Picked: the folder of the first file is saved, and the next picker opens there.
        let files = vec![second.join("a.png"), second.join("b.png")];
        app.on_open_dialog(files.clone()).unwrap();
        app.press("role:button[Files]").unwrap();
        app.wait_for("picked 3").unwrap();
        assert_eq!(UPLOAD_PICKER.lock().unwrap().1.clone(), Some(files));
        assert_eq!(saved(), second);
        app.press("role:button[Files]").unwrap();
        app.wait_for("picked 4").unwrap();
        assert_eq!(last_dialog_directory(&app), Some(second.clone()));

        // The folder picker opens there too, and saves the picked folder itself.
        app.on_open_dialog(vec![first.clone()]).unwrap();
        app.press("role:button[Folder]").unwrap();
        app.wait_for("picked 5").unwrap();
        assert_eq!(last_dialog_directory(&app), Some(second));
        assert_eq!(saved(), first);

        // While the folder lookup waits, more clicks on either button end at once without a picker.
        let waiting = UPLOAD_LOOKUP.lock().unwrap();
        for button in ["Files", "Files", "Folder"] {
            app.press(&format!("role:button[{button}]")).unwrap();
        }
        app.wait_for("picked 7").unwrap();
        assert_eq!(app.screen().file_requests().len(), 4);
        drop(waiting);
        app.wait_for("picked 8").unwrap();
        assert_eq!(app.screen().file_requests().len(), 5);

        // Both buttons work again after that pick, and after a cancelled one.
        app.on_open_dialog(Vec::new()).unwrap();
        for (button, picks) in [("Files", 9), ("Folder", 10)] {
            app.press(&format!("role:button[{button}]")).unwrap();
            app.wait_for(&format!("picked {picks}")).unwrap();
            assert_eq!(app.screen().file_requests().len(), picks - 3);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn upload_task_texts_match_gpui() {
        assert_eq!(upload_dialog_title("File upload"), "ShareX - File upload");
        assert_eq!(shorten_task_name("is.gd"), "Shorten URL (is.gd)");
        assert_eq!(share_task_name("Twitter"), "Share URL (Twitter)");
        assert_eq!(download_failed_text("404"), "Download failed:\n404");
    }

    /// GPUI `jobs.rs`: toggling the hotkeys shows a "ShareX" tip, when the task shows notifications.
    #[test]
    fn toggling_hotkeys_shows_a_tip_only_when_the_task_shows_notifications() {
        use std::sync::Mutex;

        static SEEN: Mutex<Vec<(bool, String)>> = Mutex::new(Vec::new());

        #[component]
        fn ToggleProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut quiet = TaskSettings::default().general();
            quiet.show_toast_notification_after_task_completed = false;
            store.toggle_disable_hotkeys_with(&quiet);
            let mut seen = vec![(store.flow.toast_open.get_untracked(), String::new())];
            let mut loud = TaskSettings::default().general();
            loud.show_toast_notification_after_task_completed = true;
            store.toggle_disable_hotkeys_with(&loud);
            let session = store.flow.toast_slot.get_untracked();
            seen.push((
                store.flow.toast_open.get_untracked(),
                session.map(|s| format!("{}|{}", s.title, s.text)).unwrap_or_default(),
            ));
            *SEEN.lock().unwrap() = seen;
            text("toggle-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ToggleProbe>(),
        ))
        .unwrap();
        app.wait_for("toggle-probe-ready").unwrap();
        drop(app);
        let seen = SEEN.lock().unwrap().clone();
        assert!(!seen[0].0, "no tip when the task hides notifications");
        // The second toggle puts the hotkeys back on.
        assert!(seen[1].0);
        assert_eq!(seen[1].1, format!("ShareX|{}", tr(m::TaskHelpers_ToggleHotkeys_Hotkeys_enabled_)));
    }

    #[test]
    fn shorten_and_share_url_add_a_named_task_row() {
        use std::sync::Mutex;

        static ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());

        #[component]
        fn UrlTaskProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let task = TaskSettings {
                url_shortener_destination: "BITLY".to_owned(),
                ..TaskSettings::default()
            };
            store.shorten_url_value("https://example.com".to_owned(), task.clone());
            store.share_url_value("https://example.com".to_owned(), task);
            *ROWS.lock().unwrap() =
                store.entries.get_untracked().iter().map(|e| e.label.clone()).collect();
            text("url-task-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<UrlTaskProbe>(),
        ))
        .unwrap();
        app.wait_for("url-task-probe-ready").unwrap();
        drop(app);
        let rows = ROWS.lock().unwrap().clone();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].starts_with("Share URL ("), "{rows:?}");
        assert!(rows[1].starts_with("Shorten URL ("), "{rows:?}");
    }

    #[test]
    fn url_regex_replace_rewrites_the_result_url() {
        #[component]
        fn UrlRegexProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            for enabled in [false, true] {
                let mut task = TaskSettings::default();
                task.upload_settings.as_mut().unwrap().url_regex_replace = enabled;
                store.record_headless_capture_with_task("test", "1x1".into(), &task);
                let id = store.entries.with_untracked(|rows| rows[0].id);
                store.apply_clipboard_and_after_upload(
                    "File upload",
                    sharex_uploaders::UploadResult {
                        url: "http://example.com/file.png".into(),
                        shortened_url: "http://sho.rt/a".into(),
                        ..Default::default()
                    },
                    &task,
                    &sharex_uploaders::UploadersConfig::default(),
                    Some(id),
                    None,
                );
                let expected = if enabled {
                    "https://example.com/file.png"
                } else {
                    "http://example.com/file.png"
                };
                // The shortened link is shown as returned, never rewritten.
                assert_eq!(store.status_line.get_untracked(), "File upload: http://sho.rt/a");
                store.entries.with_untracked(|rows| {
                    assert_eq!(rows[0].url.as_deref(), Some(expected));
                    assert_eq!(rows[0].shortened_url.as_deref(), Some("http://sho.rt/a"));
                });
            }
            text("url-regex-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<UrlRegexProbe>(),
        ))
        .unwrap();
        app.wait_for("url-regex-probe-ready").unwrap();
    }

    #[test]
    fn result_force_https_upgrades_upload_links_but_not_shorten_only() {
        #[component]
        fn ForceHttpsProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut task = TaskSettings::default();
            task.advanced_settings.as_mut().unwrap().result_force_https = true;
            // Regex runs first and produces an http link, force HTTPS upgrades it and
            // every other upload result URL field.
            task.upload_settings.as_mut().unwrap().url_regex_replace = true;
            task.upload_settings.as_mut().unwrap().url_regex_replace_pattern =
                "^https://(.+)$".into();
            task.upload_settings.as_mut().unwrap().url_regex_replace_replacement =
                "http://$1".into();
            store.record_headless_capture_with_task("test", "1x1".into(), &task);
            let id = store.entries.with_untracked(|rows| rows[0].id);
            store.apply_clipboard_and_after_upload(
                "File upload",
                sharex_uploaders::UploadResult {
                    url: "https://example.com/file.png".into(),
                    shortened_url: "http://sho.rt/a".into(),
                    thumbnail_url: "http://example.com/thumb.png".into(),
                    deletion_url: "http://example.com/delete".into(),
                    ..Default::default()
                },
                &task,
                &sharex_uploaders::UploadersConfig::default(),
                Some(id),
                None,
            );
            store.entries.with_untracked(|rows| {
                assert_eq!(rows[0].url.as_deref(), Some("https://example.com/file.png"));
                assert_eq!(rows[0].shortened_url.as_deref(), Some("https://sho.rt/a"));
                assert_eq!(rows[0].thumbnail_url.as_deref(), Some("https://example.com/thumb.png"));
                assert_eq!(rows[0].deletion_url.as_deref(), Some("https://example.com/delete"));
            });
            // A shorten-only job keeps the shortener link exactly as returned.
            store.apply_shortened_url(
                "URL shortened",
                sharex_uploaders::UploadResult {
                    shortened_url: "http://sho.rt/b".into(),
                    ..Default::default()
                },
                &task,
                &sharex_uploaders::UploadersConfig::default(),
                None,
            );
            assert_eq!(store.status_line.get_untracked(), "URL shortened: http://sho.rt/b");
            text("force-https-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ForceHttpsProbe>(),
        ))
        .unwrap();
        app.wait_for("force-https-probe-ready").unwrap();
    }

    #[test]
    fn clipboard_url_text_follows_the_task_clipboard_url_settings() {
        use std::sync::Mutex;

        static OUT: Mutex<Vec<(bool, String)>> = Mutex::new(Vec::new());

        #[component]
        fn ClipboardUrlProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let url = "https://example.com/video.mp4";
            let mut out = Vec::new();

            // No clipboard URL setting on: the caller uploads the text as-is.
            let task = TaskSettings::default();
            out.push((store.upload_clipboard_url_action(url, &task), String::new()));

            // Download and upload the URL contents wins over shorten and share.
            let mut task = TaskSettings::default();
            let upload = task.upload_settings.as_mut().unwrap();
            upload.clipboard_upload_url_contents = true;
            upload.clipboard_upload_shorten_url = true;
            upload.clipboard_upload_share_url = true;
            out.push((
                store.upload_clipboard_url_action(url, &task),
                store.status_line.get_untracked(),
            ));

            // Plain text and a URL inside a sentence stay text uploads.
            out.push((
                store.upload_clipboard_url_action("not a url", &task),
                String::new(),
            ));
            out.push((
                store.upload_clipboard_url_action("see https://example.com/a.mp4", &task),
                String::new(),
            ));

            let mut task = TaskSettings::default();
            task.upload_settings
                .as_mut()
                .unwrap()
                .clipboard_upload_shorten_url = true;
            out.push((
                store.upload_clipboard_url_action(url, &task),
                store.status_line.get_untracked(),
            ));

            let mut task = TaskSettings::default();
            task.upload_settings
                .as_mut()
                .unwrap()
                .clipboard_upload_share_url = true;
            out.push((
                store.upload_clipboard_url_action(url, &task),
                store.status_line.get_untracked(),
            ));

            *OUT.lock().unwrap() = out;
            text("clipboard-url-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ClipboardUrlProbe>(),
        ))
        .unwrap();
        app.wait_for("clipboard-url-probe-ready").unwrap();
        drop(app);

        let out = OUT.lock().unwrap().clone();
        assert!(!out[0].0, "{out:?}");
        assert!(out[1].0, "{out:?}");
        assert_eq!(out[1].1, "Queued URL upload: https://example.com/video.mp4");
        assert!(!out[2].0, "{out:?}");
        assert!(!out[3].0, "{out:?}");
        assert!(out[4].0, "{out:?}");
        assert!(out[4].1.starts_with("Shorten URL ("), "{out:?}");
        assert!(out[5].0, "{out:?}");
        assert!(out[5].1.starts_with("Share URL ("), "{out:?}");
    }

    #[test]
    fn clipboard_folder_path_is_indexed_when_the_setting_is_on() {
        use std::sync::Mutex;

        static OUT: Mutex<Vec<(bool, String)>> = Mutex::new(Vec::new());

        #[component]
        fn ClipboardFolderProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let dir = std::env::temp_dir().join("sharex-clipboard-folder-index-test");
            std::fs::create_dir_all(&dir).unwrap();
            let folder = dir.to_string_lossy().into_owned();
            let file = dir.join("file.txt");
            std::fs::write(&file, "x").unwrap();
            let mut out = Vec::new();

            // Setting off: the caller uploads the path text as-is.
            let task = TaskSettings::default();
            out.push((
                store.upload_clipboard_folder_index_action(&folder, &task),
                String::new(),
            ));

            let mut task = TaskSettings::default();
            task.upload_settings
                .as_mut()
                .unwrap()
                .clipboard_upload_auto_index_folder = true;
            out.push((
                store.upload_clipboard_folder_index_action(&folder, &task),
                store.status_line.get_untracked(),
            ));

            // A file path, a missing path and an over-long path stay text uploads.
            out.push((
                store.upload_clipboard_folder_index_action(&file.to_string_lossy(), &task),
                String::new(),
            ));
            out.push((
                store.upload_clipboard_folder_index_action("/no/such/folder", &task),
                String::new(),
            ));
            // An existing folder whose path is over 260 characters, so only the
            // length limit keeps it a text upload.
            let long = format!("{}{}", folder, "/.".repeat(140));
            out.push((
                store.upload_clipboard_folder_index_action(&long, &task),
                String::new(),
            ));

            *OUT.lock().unwrap() = out;
            text("clipboard-folder-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ClipboardFolderProbe>(),
        ))
        .unwrap();
        app.wait_for("clipboard-folder-probe-ready").unwrap();
        drop(app);

        let out = OUT.lock().unwrap().clone();
        assert!(!out[0].0, "{out:?}");
        assert!(out[1].0, "{out:?}");
        assert!(
            out[1].1.starts_with("Queued folder index upload: "),
            "{out:?}"
        );
        assert!(!out[2].0, "{out:?}");
        assert!(!out[3].0, "{out:?}");
        assert!(!out[4].0, "{out:?}");
    }

    #[test]
    fn saved_indexer_settings_limit_the_clipboard_folder_index() {
        let dir = std::env::temp_dir().join("sharex-clipboard-folder-index-settings-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub").join("deep")).unwrap();
        std::fs::write(dir.join("top.txt"), "x").unwrap();
        std::fs::write(dir.join("sub").join("deep").join("deep.txt"), "x").unwrap();

        // A C# settings backup keeps IndexerSettings untyped in tools().other; the
        // saved SkipFiles and MaxDepthLevel must limit what the index shares.
        let mut task = TaskSettings::default();
        task.tools_settings
            .as_mut()
            .unwrap()
            .other
            .insert(
                "IndexerSettings".to_owned(),
                serde_json::json!({
                    "Output": "Txt",
                    "SkipFiles": true,
                    "MaxDepthLevel": 1,
                    "SkipHiddenFolders": false,
                    "SkipHiddenFiles": false,
                    "AddFooter": false
                }),
            );
        let settings = task_indexer_settings(&task, false);
        assert!(settings.skip_files);
        assert_eq!(settings.max_depth_level, 1);
        assert!(!settings.skip_hidden_folders);
        assert!(!settings.skip_hidden_files);
        assert!(settings.show_size_info, "missing fields keep the default");

        let index =
            sharex_tools::directory_indexer::index(&dir.to_string_lossy(), &settings).unwrap();
        assert!(index.contains("sub"), "{index}");
        assert!(!index.contains("top.txt"), "{index}");
        assert!(!index.contains("deep"), "{index}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_capture_shows_an_error_and_adds_no_entry() {
        #[component]
        fn FailedCaptureProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let screen = || Screenshot {
                image: RgbaImage::new(8, 6),
                origin: (0, 0),
                monitors: Vec::new(),
                windows: Vec::new(),
                pointer: None,
            };
            let task = || {
                let mut task = TaskSettings::default();
                task.after_capture_job = AfterCaptureTasks::None;
                task.capture_settings.get_or_insert_default().show_cursor = false;
                task
            };
            let inside = PixelRect { x: 1, y: 1, width: 4, height: 3 };
            let outside = PixelRect { x: 50, y: 50, width: 4, height: 3 };
            let assert_error = |message: &str| {
                assert_eq!(store.status_line.get_untracked(), message);
                assert!(store.entries.with_untracked(Vec::is_empty));
                let toast = store.flow.toast_slot.get_untracked().expect("a toast");
                assert!(toast.is_error);
                store.flow.toast_slot.set(None);
            };

            store.finish_capture("Test", Err(anyhow::anyhow!("no screen")), |shot| Some(shot.image), task());
            assert_error("Capture failed: no screen");
            store.finish_capture("Test", Ok(screen()), |shot| shot.crop(outside), task());
            assert_error("Capture failed: the area is outside the captured screen");
            store.record_compositor_window(Err(anyhow::anyhow!("no window")), "Window", task());
            assert_error("Capture failed: no window");
            store.capture_custom_region_with_task(task());
            assert_error("Custom region has zero size.");
            store.capture_custom_window_with_task(task());
            assert_error(tr(m::UnableToFindAWindowWithSpecifiedWindowTitle));

            // Cancelling the system's screenshot prompt is no error.
            let cancelled = anyhow::Error::from(sharex_capture::CaptureCancelled).context("desktop screen capture failed");
            store.finish_capture("Test", Err(cancelled), |shot| Some(shot.image), task());
            assert!(store.flow.toast_slot.with_untracked(Option::is_none));
            assert_eq!(store.status_line.get_untracked(), "Capture cancelled.");
            assert!(store.entries.with_untracked(Vec::is_empty));

            // Cancelled before a region capture, it opens no selection and leaves nothing behind.
            let cancelled = || Some(Err(anyhow::Error::from(sharex_capture::CaptureCancelled).context("desktop screen capture failed")));
            store.status_line.set(String::new());
            store.pending_task.with(|cell| *cell.borrow_mut() = Some(task()));
            store.region_select_callback.with(|c| *c.borrow_mut() = Some(Box::new(|_| panic!("nothing was selected"))));
            store.show_region_selection(cancelled(), true);
            assert!(!store.region_open.get_untracked());
            assert!(store.pending_task.with(|cell| cell.borrow().is_none()));
            assert!(store.region_select_callback.with(|c| c.borrow().is_none()));
            assert!(store.flow.toast_slot.with_untracked(Option::is_none));
            assert_eq!(store.status_line.get_untracked(), "Capture cancelled.");
            // Any other failure still selects on the live screen.
            store.show_region_selection(Some(Err(anyhow::anyhow!("no screen"))), true);
            assert!(store.region_open.get_untracked());
            store.cancel_region_selection();

            // A capture that works still adds its entry.
            store.finish_capture("Test", Ok(screen()), |shot| Some(shot.image), task());
            store.finish_capture("Test", Ok(screen()), |shot| shot.crop(inside), task());
            let sizes = store.entries.with_untracked(|list| list.iter().map(|e| e.dimensions.clone()).collect::<Vec<_>>());
            assert_eq!(sizes, ["4×3", "8×6"]);
            text("failed-capture-ok")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<FailedCaptureProbe>(),
        ))
        .unwrap();
        app.wait_for("failed-capture-ok").unwrap();
    }

    #[test]
    fn a_cancelled_save_keeps_the_existing_file_and_runs_the_other_tasks() {
        use crate::flow_capture_upload::{FileExistAnswer, complete_file_exist};

        #[component]
        fn CancelSaveProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let dir = std::env::temp_dir().join(format!("sharex-cancel-save-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let existing = dir.join("shot.png");
            std::fs::write(&existing, "old").unwrap();
            let files = || std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name()).collect::<Vec<_>>();
            let capture = |action| {
                let mut task = TaskSettings::default();
                task.after_capture_job = AfterCaptureTasks::SaveImageToFile | AfterCaptureTasks::CopyImageToClipboard;
                task.override_screenshots_folder = true;
                task.screenshots_folder = dir.to_string_lossy().into_owned();
                task.image_settings.get_or_insert_default().file_exist_action = action;
                let _ = crate::uploaders_views::take_clipboard_events();
                store.finish_captured_image_with_task(
                    RgbaImage::new(4, 2),
                    "Test",
                    task,
                    false,
                    Some("shot".to_owned()),
                );
            };
            let assert_cancelled = || {
                assert_eq!(std::fs::read(&existing).unwrap(), b"old");
                assert_eq!(files(), ["shot.png"]);
                assert_eq!(crate::uploaders_views::take_clipboard_events(), ["copy"]);
                let entry = store.entries.with_untracked(|entries| entries[0].clone());
                assert_eq!((entry.label.as_str(), entry.path), ("shot.png", None));
            };

            capture(FileExistAction::Cancel);
            assert_cancelled();

            capture(FileExistAction::Ask);
            assert!(store.flow.file_exist_open.get_untracked());
            complete_file_exist(store, FileExistAnswer::Cancel);
            assert_cancelled();

            // The actions that do save still do.
            capture(FileExistAction::UniqueName);
            assert_eq!(std::fs::read(&existing).unwrap(), b"old");
            assert_eq!(image::image_dimensions(dir.join("shot (2).png")).unwrap(), (4, 2));
            capture(FileExistAction::Overwrite);
            assert_eq!(image::image_dimensions(&existing).unwrap(), (4, 2));
            assert_eq!(files().len(), 2);

            std::fs::remove_dir_all(&dir).unwrap();
            text("cancel-save-ok")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<CancelSaveProbe>(),
        ))
        .unwrap();
        app.wait_for("cancel-save-ok").unwrap();
    }

    #[test]
    fn the_save_dialog_works_alone_and_beside_the_automatic_save() {
        use nsh_base::button;
        use nsh_core::file_dialog::FileRequest;

        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        static BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

        #[component]
        fn SaveDialogProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let capture = move |save: bool, name: Option<&str>| {
                let mut task = TaskSettings::default();
                task.after_capture_job =
                    AfterCaptureTasks::SaveImageToFileWithDialog | AfterCaptureTasks::CopyImageToClipboard;
                task.after_capture_job.set(AfterCaptureTasks::SaveImageToFile, save);
                task.override_screenshots_folder = true;
                let blocked = BLOCKED.load(std::sync::atomic::Ordering::Relaxed);
                let folder = DIR.get().unwrap().join(if blocked { "blocked" } else { "" });
                task.screenshots_folder = folder.to_string_lossy().into_owned();
                task.image_settings.get_or_insert_default().file_exist_action = FileExistAction::Cancel;
                task.image_settings.get_or_insert_default().image_jpeg_quality = 35;
                let _ = crate::uploaders_views::take_clipboard_events();
                let image = RgbaImage::new(4, 2);
                store.finish_captured_image_with_task(image, "Test", task, false, name.map(str::to_owned));
            };
            let show_entry = move || {
                let entry = store.entries.with_untracked(|entries| entries[0].clone());
                let events = crate::uploaders_views::take_clipboard_events();
                let path = entry.path.map(|path| sharex_core::files::file_name(std::path::Path::new(&path)));
                store.status_line.set(format!("entry {} {path:?} {events:?}", entry.label));
            };
            view()
                .child(text(move || store.status_line.get()))
                .child(button().on_press(move || capture(false, None)).child(text("Dialog")))
                .child(button().on_press(move || capture(false, Some("shot"))).child(text("Dialog named")))
                .child(button().on_press(move || capture(true, None)).child(text("Both")))
                .child(button().on_press(move || capture(true, Some("shot"))).child(text("Both named")))
                .child(button().on_press(show_entry).child(text("Show entry")))
        }

        let dir = std::env::temp_dir().join(format!("sharex-save-dialog-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shot.png"), "old").unwrap();
        DIR.set(dir.clone()).unwrap();
        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<SaveDialogProbe>(),
        ))
        .unwrap();

        let jpeg = dir.join("picked.jpg");
        let png = dir.join("picked.png");
        const AUTOMATIC: &str = r"ShareX_Test_\d+_\d+_\d+\.png";
        // The button, the file picked, the status, the entry's name and file, and the number of files afterwards.
        // `shot.png` is taken and kept, so only the dialog can save a capture of that name.
        let cases = [
            ("Dialog", None, "Save cancelled.", format!("{AUTOMATIC} None"), 1),
            ("Dialog named", None, "Save cancelled.", r"shot\.png None".to_owned(), 1),
            ("Both named", None, "Save cancelled.", r"shot\.png None".to_owned(), 1),
            ("Dialog", Some(&jpeg), "/^Saved .*picked/", r#"picked\.jpg Some\("picked\.jpg"\)"#.to_owned(), 2),
            ("Both", None, "/^Saved .*ShareX_Test/", format!(r#"{AUTOMATIC} Some\("{AUTOMATIC}"\)"#), 3),
            ("Both", Some(&png), "/^Saved .*picked/", r#"picked\.png Some\("picked\.png"\)"#.to_owned(), 5),
        ];
        for (step, (press, picked, status, entry, files)) in cases.into_iter().enumerate() {
            app.on_save_dialog(picked.cloned()).unwrap();
            app.press(press).unwrap();
            app.wait_for(&format!("text:{status}")).unwrap();
            app.press("Show entry").unwrap();
            app.wait_for(&format!(r#"text:/^entry {entry} \["copy"\]$/"#)).unwrap();
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), files, "{press}");
            assert_eq!(std::fs::read(dir.join("shot.png")).unwrap(), b"old");
            let dialogs = app.screen().file_requests();
            assert_eq!(dialogs.len(), step + 1);
            if press.ends_with("named") {
                assert!(matches!(&dialogs[step], FileRequest::SaveDialog(d) if d.file_name.as_deref() == Some("shot.png")));
            }
        }
        // The folder for the automatic save can't be made, because a file has its name. The dialog's file is still saved.
        std::fs::write(dir.join("blocked"), "").unwrap();
        BLOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
        app.on_save_dialog(Some(png.clone())).unwrap();
        app.press("Both").unwrap();
        app.wait_for("text:/^The automatic save failed: /").unwrap();
        app.press("Show entry").unwrap();
        app.wait_for(r#"text:/^entry picked\.png Some\("picked\.png"\)/"#).unwrap();
        assert_eq!(image::ImageReader::open(&jpeg).unwrap().with_guessed_format().unwrap().format(), Some(image::ImageFormat::Jpeg));
        // Written with the task's quality, not the default one.
        let expected = sharex_imaging::encode(&RgbaImage::new(4, 2), image::ImageFormat::Jpeg, 35).unwrap();
        assert_eq!(std::fs::read(&jpeg).unwrap(), expected);
        assert_eq!(image::image_dimensions(&png).unwrap(), (4, 2));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn auto_clear_clipboard_clears_before_the_after_capture_copy() {
        #[component]
        fn ClearOrderProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut task = TaskSettings::default();
            task.after_capture_job =
                AfterCaptureTasks::CopyImageToClipboard | AfterCaptureTasks::UploadImageToHost;
            task.advanced_settings = Some(sharex_core::settings::TaskSettingsAdvanced {
                auto_clear_clipboard: true,
                ..Default::default()
            });
            let _ = crate::uploaders_views::take_clipboard_events();
            store.complete_pending_capture_after_file_exist(
                crate::flow_capture_upload::PendingCaptureSave {
                    img: Arc::new(RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255]))),
                    prefix: "test".into(),
                    task,
                    copy: true,
                },
                CaptureTarget::Automatic,
            );
            // The clear runs first, the after-capture copy survives it, and dispatch
            // does not clear a second time.
            assert_eq!(
                crate::uploaders_views::take_clipboard_events(),
                vec!["clear", "copy"]
            );
            text("clear-order-ok")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ClearOrderProbe>(),
        ))
        .unwrap();
        app.wait_for("clear-order-ok").unwrap();
    }

    #[test]
    fn hotkey_task_settings_overrides_win_over_defaults() {
        let mut defaults = TaskSettings::default();
        defaults.after_capture_job = AfterCaptureTasks::SaveImageToFile;
        defaults.image_destination = "Imgur".to_owned();

        let mut custom = TaskSettings::for_job(HotkeyType::RectangleRegion);
        custom.use_default_after_capture_job = false;
        custom.after_capture_job =
            AfterCaptureTasks::CopyImageToClipboard | AfterCaptureTasks::UploadImageToHost;
        custom.use_default_after_upload_job = false;
        custom.after_upload_job = AfterUploadTasks::UseURLShortener | AfterUploadTasks::OpenURL;
        custom.use_default_destinations = false;
        custom.image_destination = "Flickr".to_owned();
        custom.override_screenshots_folder = true;
        custom.screenshots_folder = "/tmp/custom-shots".to_owned();
        custom.use_default_capture_settings = false;
        custom.capture_settings = Some(TaskSettingsCapture {
            show_cursor: false,
            screenshot_delay: 3.0,
            ..Default::default()
        });

        let resolved = custom.resolved(&defaults);
        assert_eq!(resolved.after_capture_job, custom.after_capture_job);
        assert_eq!(resolved.after_upload_job, custom.after_upload_job);
        assert_eq!(AppStore::destinations_from_task(&resolved).image, "Flickr");
        assert_eq!(
            (resolved.override_screenshots_folder, resolved.screenshots_folder.as_str()),
            (true, "/tmp/custom-shots")
        );
        assert!(!resolved.capture().show_cursor);
        assert!((resolved.capture().screenshot_delay - 3.0).abs() < 1e-6);

        let inherited = TaskSettings::for_job(HotkeyType::PrintScreen).resolved(&defaults);
        assert_eq!(inherited.after_capture_job, AfterCaptureTasks::SaveImageToFile);
        assert_eq!(AppStore::destinations_from_task(&inherited).image, "Imgur");
        assert!(!inherited.override_screenshots_folder);
    }

    #[test]
    fn editors_open_real_captured_and_loaded_images_instead_of_blank_960x540() {
        use std::sync::Mutex;

        static RESULTS: Mutex<Vec<((u32, u32), [u8; 4])>> = Mutex::new(Vec::new());

        #[component]
        fn EditorProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut out = Vec::new();

            // 1. AfterCaptureTasks::AnnotateImage opens EditorSession with real captured pixels.
            let img_a = RgbaImage::from_pixel(137, 89, image::Rgba([44, 155, 222, 255]));
            let mut t1 = TaskSettings::default();
            t1.after_capture_job = AfterCaptureTasks::AnnotateImage;
            store.record_captured_image_with_task(img_a, "Region", t1, true);
            assert!(store.editor_open.get_untracked());
            let (_, w1, h1) = store.editor_rendered.get_untracked().unwrap();
            let px1 = store.editor_session.with(|c| {
                c.borrow_mut().as_mut().unwrap().flatten().get_pixel(10, 10).0
            });
            out.push(((w1, h1), px1));

            // 2. AfterCaptureTasks::OpenInPhotoEditor opens PhotoSession with real pixels.
            let img_b = RgbaImage::from_pixel(191, 73, image::Rgba([210, 80, 40, 255]));
            let mut t2 = TaskSettings::default();
            t2.after_capture_job = AfterCaptureTasks::OpenInPhotoEditor;
            store.record_captured_image_with_task(img_b, "Window", t2, true);
            assert!(store.photo_open.get_untracked());
            let (_, w2, h2) = store.photo_rendered.get_untracked().unwrap();
            let px2 = store.photo_session.with(|c| {
                c.borrow().as_ref().unwrap().flatten_rgba().get_pixel(5, 5).0
            });
            out.push(((w2, h2), px2));

            // 3. save_edited_image closes both editors and does not re-open them.
            let edited = RgbaImage::from_pixel(80, 50, image::Rgba([9, 88, 77, 255]));
            store.save_edited_image(edited);
            assert!(!store.editor_open.get_untracked());
            assert!(!store.photo_open.get_untracked());

            // 4. open_photo_editor_from_file loads real pixels from PNG, and open_editor_sample /
            //    open_photo_editor pick up the latest captured/loaded image instead of blank 960x540.
            let png_path = std::env::temp_dir().join(format!(
                "sharex-nsh-slice4-probe-{}.png",
                std::process::id()
            ));
            let disk_img = RgbaImage::from_pixel(64, 48, image::Rgba([15, 200, 90, 255]));
            image::DynamicImage::ImageRgba8(disk_img)
                .save(&png_path)
                .unwrap();
            store.open_photo_editor_from_file(&png_path);
            let _ = std::fs::remove_file(&png_path);
            let (_, w3, h3) = store.photo_rendered.get_untracked().unwrap();
            let px3 = store.photo_session.with(|c| {
                c.borrow().as_ref().unwrap().flatten_rgba().get_pixel(4, 4).0
            });
            out.push(((w3, h3), px3));

            store.open_editor_sample();
            let (_, w4, h4) = store.editor_rendered.get_untracked().unwrap();
            let px4 = store.editor_session.with(|c| {
                c.borrow_mut().as_mut().unwrap().flatten().get_pixel(4, 4).0
            });
            out.push(((w4, h4), px4));

            store.open_editor_start_screen();
            assert!(
                store
                    .editor_session
                    .with(|c| c.borrow().as_ref().unwrap().config.show_start_screen)
            );
            store.open_editor_beautifier(None);
            assert!(
                store
                    .editor_session
                    .with(|c| c.borrow().as_ref().unwrap().background_open)
            );

            *RESULTS.lock().unwrap() = out;
            text("editor-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<EditorProbe>(),
        ))
        .unwrap();
        app.wait_for("editor-probe-ready").unwrap();
        drop(app);

        let got = RESULTS.lock().unwrap().clone();
        assert_eq!(got.len(), 4);
        assert_eq!(got[0], ((137, 89), [44, 155, 222, 255]));
        assert_eq!(got[1], ((191, 73), [210, 80, 40, 255]));
        assert_eq!(got[2], ((64, 48), [15, 200, 90, 255]));
        assert_eq!(got[3], ((64, 48), [15, 200, 90, 255]));
    }

    #[test]
    fn empty_url_reports_localized_error_without_adding_task_row() {
        use std::sync::Mutex;
        static OUT: Mutex<Option<(String, usize, String, usize)>> = Mutex::new(None);

        #[component]
        fn UrlEmptyProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let before = store.entries.get_untracked().len();
            store.shorten_url_value("   ".to_owned(), TaskSettings::default());
            let s1 = store.status_line.get_untracked();
            let c1 = store.entries.get_untracked().len() - before;

            store.share_url_value(String::new(), TaskSettings::default());
            let s2 = store.status_line.get_untracked();
            let c2 = store.entries.get_untracked().len() - before;

            *OUT.lock().unwrap() = Some((s1, c1, s2, c2));
            text("url-empty-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<UrlEmptyProbe>(),
        ))
        .unwrap();
        app.wait_for("url-empty-probe-ready").unwrap();
        drop(app);

        let (s1, c1, s2, c2) = OUT.lock().unwrap().take().unwrap();
        assert_eq!(s1, tr(m::UploadTask_ThreadDoWork_URL_is_empty_));
        assert_eq!(s2, tr(m::UploadTask_ThreadDoWork_URL_is_empty_));
        assert_eq!(c1, 0);
        assert_eq!(c2, 0);
    }

    #[test]
    fn avalonia_parity_hotkey_jobs_route_correctly() {
        use std::sync::Mutex;

        static CHECKS: Mutex<Vec<(&'static str, bool)>> = Mutex::new(Vec::new());

        #[component]
        fn HotkeyParityProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let mut out = Vec::new();

            // 1. ImageViewer opens the dedicated Image Viewer tool window.
            store.run_hotkey_job_with_settings(HotkeyType::ImageViewer, None);
            out.push(("image_viewer_open", store.tools.image_viewer_open.get_untracked()));

            // 2. QRCodeDecodeFromScreen opens QR Code window without "not available yet".
            store.run_hotkey_job_with_settings(HotkeyType::QRCodeDecodeFromScreen, None);
            out.push(("qr_screen_open", store.tools.qr_code_open.get_untracked()));
            out.push((
                "qr_screen_status_ok",
                !store.status_line.get_untracked().contains("not available yet"),
            ));

            // 3. QRCodeScanRegion enters region selection overlay.
            store.region_open.set(false);
            store.run_hotkey_job_with_settings(HotkeyType::QRCodeScanRegion, None);
            out.push(("qr_region_select_open", store.region_open.get_untracked()));
            store.region_open.set(false);

            // 4. ClassicRuler enters frozen-screen region overlay, not the floating Ruler tool.
            store.tools.ruler_open.set(false);
            store.run_hotkey_job_with_settings(HotkeyType::ClassicRuler, None);
            out.push(("classic_ruler_overlay_open", store.region_open.get_untracked()));
            out.push(("classic_ruler_not_floating_tool", !store.tools.ruler_open.get_untracked()));
            store.region_open.set(false);

            // 5. StartAutoCapture starts running; StopAutoCapture stops it.
            store.run_hotkey_job_with_settings(HotkeyType::StartAutoCapture, None);
            out.push(("auto_capture_started", store.tools.auto_capture_running.get_untracked()));
            store.run_hotkey_job_with_settings(HotkeyType::StopAutoCapture, None);
            out.push(("auto_capture_stopped", !store.tools.auto_capture_running.get_untracked()));

            // 6. A missing active window must not record the configured custom region.
            let mut rec_task = TaskSettings::for_job(HotkeyType::ScreenRecorderActiveWindow);
            rec_task.override_screenshots_folder = true;
            rec_task.screenshots_folder = "/tmp/workflow-rec-out".to_owned();
            rec_task.use_default_capture_settings = false;
            let mut cap = TaskSettingsCapture::default();
            cap.screen_record_show_bar = true;
            cap.capture_custom_region = sharex_core::drawing::DRect { x: 10, y: 20, width: 640, height: 480 };
            rec_task.capture_settings = Some(cap);
            store.run_hotkey_job_with_settings(HotkeyType::ScreenRecorderActiveWindow, Some(rec_task.clone()));
            out.push(("rec_active_window_no_region_picker", !store.region_open.get_untracked()));
            out.push(("rec_missing_window_cancelled", !store.screen_record_setup.get_untracked().open));

            // 7. Custom recording preserves both workflow settings and the requested region.
            store.run_hotkey_job_with_settings(HotkeyType::ScreenRecorderCustomRegion, Some(rec_task));
            out.push((
                "rec_workflow_task_preserved",
                store
                    .screen_record_setup
                    .get_untracked()
                    .task
                    .as_ref()
                    .is_some_and(|t| t.screenshots_folder == "/tmp/workflow-rec-out"),
            ));

            let custom_setup = store.screen_record_setup.get_untracked();
            out.push((
                "rec_custom_region_applied",
                custom_setup.region.width == 640 && custom_setup.region.height == 480,
            ));

            // 8. StripMetadata, ActiveWindowBorderless, ToggleTrayMenu, PinToScreenFromFile do not report "not available yet".
            for (name, job) in [
                ("strip_metadata", HotkeyType::StripMetadata),
                ("active_window_borderless", HotkeyType::ActiveWindowBorderless),
                ("toggle_tray_menu", HotkeyType::ToggleTrayMenu),
                ("pin_from_file", HotkeyType::PinToScreenFromFile),
            ] {
                store.status_line.set(String::new());
                store.run_hotkey_job_with_settings(job, None);
                let s = store.status_line.get_untracked();
                out.push((name, !s.is_empty() && !s.contains("not available yet")));
            }

            *CHECKS.lock().unwrap() = out;
            text("hotkey-parity-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<HotkeyParityProbe>(),
        ))
        .unwrap();
        app.wait_for("hotkey-parity-probe-ready").unwrap();
        drop(app);

        for (label, ok) in CHECKS.lock().unwrap().iter() {
            assert!(*ok, "hotkey parity check failed: {label}");
        }
    }

    fn test_staged_update() -> updater_service::StagedUpdate {
        updater_service::StagedUpdate {
            tag: "v0.5.0".to_owned(),
            action: updater_service::StagedAction::RestartToSlot,
            appimage: None,
            bundle: None,
        }
    }

    #[test]
    fn failed_update_apply_runs_off_thread_clears_staged_and_allows_retry() {
        use std::sync::{Arc, Mutex};

        static RESULTS: Mutex<Vec<(&'static str, bool)>> = Mutex::new(Vec::new());

        #[component]
        fn ApplyFailProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let worker_info: Arc<Mutex<Option<(Option<String>, std::thread::ThreadId)>>> =
                Arc::new(Mutex::new(None));
            let worker_info_bg = Arc::clone(&worker_info);
            let caller_id = std::thread::current().id();

            store.staged_update.with(|c| {
                *c.borrow_mut() = Some(test_staged_update());
            });
            store.update_ready_version.set(Some("v0.5.0".to_owned()));
            store.update_ui_state.set(UpdateUiState::ReadyToRestart {
                version: "v0.5.0".to_owned(),
                is_installer: false,
            });
            store.main_view.set(MainView::Tasks);
            store.restart_fx_active.set(true);

            store.begin_staged_apply_with(test_staged_update(), move |_| {
                let name = std::thread::current().name().map(str::to_owned);
                let tid = std::thread::current().id();
                *worker_info_bg.lock().unwrap() = Some((name, tid));
                Err("simulated apply failure".to_owned())
            });

            let done = signal(false);
            let verified_once = std::rc::Rc::new(std::cell::Cell::new(false));
            effect(move || {
                if store.update_ui_state.get() == UpdateUiState::ApplyFailed
                    && !verified_once.replace(true)
                {
                    let info = worker_info.lock().unwrap().clone();
                    let ran_on_worker = info.as_ref().is_some_and(|(name, tid)| {
                        name.as_deref() == Some("update-apply") && *tid != caller_id
                    });
                    let staged_cleared = store.staged_update.with(|c| c.borrow().is_none());
                    let ready_cleared = store.update_ready_version.get_untracked().is_none();
                    let overlay_dismissed = !store.restart_fx_active.get_untracked();
                    let localized_status =
                        store.update_status.get_untracked() == tr(m::AboutWindow_UpdateInstallFailed);
                    let about_reopened = store.main_view.get_untracked() == MainView::About;

                    // Re-running check_updates_in_background after ApplyFailed must be unblocked.
                    store.check_updates_in_background();
                    let retry_unblocked =
                        store.update_ui_state.get_untracked() == UpdateUiState::UpToDate;

                    *RESULTS.lock().unwrap() = vec![
                        ("ran_on_update_apply_thread", ran_on_worker),
                        ("staged_cleared", staged_cleared),
                        ("ready_version_cleared", ready_cleared),
                        ("overlay_dismissed", overlay_dismissed),
                        ("localized_status", localized_status),
                        ("about_reopened", about_reopened),
                        ("retry_unblocked", retry_unblocked),
                    ];
                    done.set(true);
                }
            });

            view().child(when(move || done.get(), || text("apply-failed-verified")))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ApplyFailProbe>(),
        ))
        .unwrap();
        app.wait_for("apply-failed-verified").unwrap();
        drop(app);

        for (label, ok) in RESULTS.lock().unwrap().iter() {
            assert!(*ok, "apply failure recovery check failed: {label}");
        }
    }

    #[test]
    fn duplicate_install_and_restart_update_is_ignored_while_applying() {
        use std::sync::Mutex;

        static RESULTS: Mutex<Vec<(&'static str, bool)>> = Mutex::new(Vec::new());

        #[component]
        fn DuplicateApplyProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.staged_update.with(|c| {
                *c.borrow_mut() = Some(test_staged_update());
            });
            store.update_ready_version.set(Some("v0.5.0".to_owned()));
            store.update_ui_state.set(UpdateUiState::ReadyToRestart {
                version: "v0.5.0".to_owned(),
                is_installer: false,
            });
            store.main_view.set(MainView::About);

            let gen_before = store.restart_fx_gen.get_untracked();
            store.install_and_restart_update();
            let state_after_first = store.update_ui_state.get_untracked();
            let gen_after_first = store.restart_fx_gen.get_untracked();

            // Second click while Applying must be ignored.
            store.install_and_restart_update();
            let gen_after_second = store.restart_fx_gen.get_untracked();
            let state_after_second = store.update_ui_state.get_untracked();

            // Background update check must also stay blocked while Applying.
            store.check_updates_in_background();
            let state_after_check = store.update_ui_state.get_untracked();

            let expected = UpdateUiState::Applying {
                version: "v0.5.0".to_owned(),
                is_installer: false,
            };
            *RESULTS.lock().unwrap() = vec![
                ("first_transitions_to_applying", state_after_first == expected),
                ("first_bumps_generation", gen_after_first != gen_before),
                ("second_keeps_generation", gen_after_second == gen_after_first),
                ("second_keeps_applying", state_after_second == expected),
                ("check_blocked_while_applying", state_after_check == expected),
            ];
            text("duplicate-apply-verified")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<DuplicateApplyProbe>(),
        ))
        .unwrap();
        app.wait_for("duplicate-apply-verified").unwrap();
        drop(app);

        for (label, ok) in RESULTS.lock().unwrap().iter() {
            assert!(*ok, "duplicate apply guard check failed: {label}");
        }
    }

    #[test]
    fn when_disposal_before_begin_staged_apply_does_not_cancel_poller() {
        use std::sync::Mutex;

        static RESULTS: Mutex<Vec<(&'static str, bool)>> = Mutex::new(Vec::new());

        #[component]
        fn WhenDisposalProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.staged_update.with(|c| {
                *c.borrow_mut() = Some(test_staged_update());
            });
            store.update_ready_version.set(Some("v0.5.0".to_owned()));
            store.update_ui_state.set(UpdateUiState::Applying {
                version: "v0.5.0".to_owned(),
                is_installer: false,
            });
            store.main_view.set(MainView::Tasks);
            store.restart_fx_active.set(true);

            let done = signal(false);
            let verified_once = std::rc::Rc::new(std::cell::Cell::new(false));
            effect(move || {
                if store.update_ui_state.get() == UpdateUiState::ApplyFailed
                    && !verified_once.replace(true)
                {
                    let staged_cleared = store.staged_update.with(|c| c.borrow().is_none());
                    let ready_cleared = store.update_ready_version.get_untracked().is_none();
                    let switched_to_about = store.main_view.get_untracked() == MainView::About;
                    let overlay_dismissed = !store.restart_fx_active.get_untracked();
                    let localized_status =
                        store.update_status.get_untracked() == tr(m::AboutWindow_UpdateInstallFailed);
                    *RESULTS.lock().unwrap() = vec![
                        ("staged_cleared", staged_cleared),
                        ("ready_cleared", ready_cleared),
                        ("switched_to_about", switched_to_about),
                        ("overlay_dismissed", overlay_dismissed),
                        ("localized_status", localized_status),
                    ];
                    done.set(true);
                }
            });

            view()
                .child(when(
                    move || store.restart_fx_active.get(),
                    move || {
                        // Mirror update_fx::restart_fx_overlay: inside a transient `when()`
                        // branch, flip the condition signal to `false` (disposing this branch's
                        // owner) immediately before calling `begin_staged_apply_with`.
                        spawn(async move {
                            timer(std::time::Duration::from_millis(15)).await;
                            store.restart_fx_active.set(false);
                            store.begin_staged_apply_with(test_staged_update(), move |_| {
                                std::thread::sleep(std::time::Duration::from_millis(40));
                                Err("simulated apply failure after when disposal".to_owned())
                            });
                        });
                        text("transient-fx-branch")
                    },
                ))
                .child(when(
                    move || done.get(),
                    || text("when-disposal-poller-survived"),
                ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<WhenDisposalProbe>(),
        ))
        .unwrap();
        app.wait_for("when-disposal-poller-survived").unwrap();
        drop(app);

        for (label, ok) in RESULTS.lock().unwrap().iter() {
            assert!(*ok, "when() disposal poller regression check failed: {label}");
        }
    }

    #[test]
    fn dynamic_retry_disposal_does_not_cancel_update_check_poller() {
        #[component]
        fn DynamicRetryProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.update_ui_state.set(UpdateUiState::ApplyFailed);

            view().child(dynamic(move || match store.update_ui_state.get() {
                UpdateUiState::ApplyFailed => nsh_base::button()
                    .on_press(move || {
                        // Mirror about_window's Retry link inside `dynamic()`: calling
                        // `begin_update_check_with` sets `UpdateUiState::Checking` (disposing
                        // this `ApplyFailed` branch owner) before spawning the UI poller.
                        store.begin_update_check_with(|tx| {
                            std::thread::sleep(std::time::Duration::from_millis(40));
                            let _ = tx.send(UpdateBgEvent::UpToDate);
                        });
                    })
                    .child(text("Retry"))
                    .into_element(),
                UpdateUiState::Checking => text("retry-checking").into_element(),
                UpdateUiState::UpToDate => text("dynamic-retry-poller-survived").into_element(),
                _ => view().into_element(),
            }))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<DynamicRetryProbe>(),
        ))
        .unwrap();
        app.wait_for("Retry").unwrap();
        app.press("role:button[Retry]").unwrap();
        app.wait_for("dynamic-retry-poller-survived").unwrap();
    }

    #[test]
    fn rate_limited_update_check_reaches_the_ui_and_allows_another_check() {
        #[component]
        fn RateLimitedProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.begin_update_check_with(|tx| {
                let _ = tx.send(UpdateBgEvent::RateLimited(chrono::DateTime::UNIX_EPOCH));
            });

            view()
                .child(dynamic(move || text(store.update_status.get()).into_element()))
                .child(dynamic(move || match store.update_ui_state.get() {
                    UpdateUiState::RateLimited { .. } => nsh_base::button()
                        .on_press(move || {
                            store.begin_update_check_with(|tx| {
                                let _ = tx.send(UpdateBgEvent::UpToDate);
                            });
                        })
                        .child(text("Retry"))
                        .into_element(),
                    UpdateUiState::UpToDate => text("checked-again").into_element(),
                    _ => view().into_element(),
                }))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<RateLimitedProbe>(),
        ))
        .unwrap();
        let message = updater_service::rate_limit_message(chrono::DateTime::UNIX_EPOCH);
        app.wait_for(&format!("text:{message}")).unwrap();
        app.wait_for("Retry").unwrap();
        app.press("role:button[Retry]").unwrap();
        app.wait_for("checked-again").unwrap();
    }

    #[test]
    fn available_notify_only_preserves_sanitized_staging_error_and_distinguishes_notify_only() {
        fn make_release(tag: &str) -> updater_service::Release {
            updater_service::Release {
                tag_name: tag.to_owned(),
                html_url: String::new(),
                body: String::new(),
                prerelease: false,
                draft: false,
                published_at: String::new(),
            }
        }

        #[component]
        fn StagingFallbackProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let step = signal(0u8);
            let results = stored(RefCell::new(Vec::<(&'static str, bool)>::new()));
            store.begin_update_check_with(|tx| {
                let _ = tx.send(UpdateBgEvent::AvailableNotifyOnly {
                    release: make_release("v0.7.0"),
                    staging_error: Some("  manifest\u{202E} seq 9\nis not newer than 9  ".to_owned()),
                });
            });

            effect(move || match (step.get_untracked(), store.update_ui_state.get()) {
                (
                    0,
                    UpdateUiState::AvailableNotifyOnly {
                        version,
                        staging_error,
                    },
                ) => {
                    results.with(|c| {
                        let mut v = c.borrow_mut();
                        v.push(("failed_version", version == "v0.7.0"));
                        v.push((
                            "sanitized_reason",
                            staging_error.as_deref() == Some("manifest seq 9 is not newer than 9"),
                        ));
                    });
                    step.set(1);
                    store.begin_update_check_with(|tx| {
                        let _ = tx.send(UpdateBgEvent::AvailableNotifyOnly {
                            release: make_release("v0.7.0"),
                            staging_error: None,
                        });
                    });
                }
                (
                    1,
                    UpdateUiState::AvailableNotifyOnly {
                        version,
                        staging_error,
                    },
                ) => {
                    results.with(|c| {
                        let mut v = c.borrow_mut();
                        v.push(("notify_only_version", version == "v0.7.0"));
                        v.push(("notify_only_no_reason", staging_error.is_none()));
                    });
                    step.set(2);
                }
                _ => {}
            });

            view().child(when(
                move || step.get() == 2,
                move || {
                    let ok = results.with(|c| c.borrow().iter().all(|(_, ok)| *ok));
                    let summary = results.with(|c| {
                        c.borrow()
                            .iter()
                            .filter(|(_, ok)| !*ok)
                            .map(|(k, _)| *k)
                            .collect::<Vec<_>>()
                            .join(",")
                    });
                    if ok {
                        text("staging-fallback-verified")
                    } else {
                        text(format!("failed:{summary}"))
                    }
                },
            ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<StagingFallbackProbe>(),
        ))
        .unwrap();
        app.wait_for("staging-fallback-verified").unwrap();
    }

    #[test]
    fn closing_transient_when_branch_does_not_cancel_upload_completion() {
        #[component]
        fn UploadCompletionProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let prompt_open = signal(true);
            let finished = signal(false);

            effect(move || {
                let done = store.entries.with(|list| {
                    list.iter().any(|e| {
                        e.id == 1
                            && e.task_status == TaskStatus::Completed
                            && e.url.as_deref() == Some("https://cdn.example.com/ShareX/2026-12/test.png")
                            && e.host == "Amazon S3 (example)"
                    })
                });
                if done {
                    finished.set(true);
                }
            });

            view()
                .child(when(
                    move || prompt_open.get(),
                    move || {
                        nsh_base::button()
                            .on_press(move || {
                                // Mirror AfterCaptureWindow / RegionOverlay closing its own `when()`
                                // owner immediately before spawning an upload completion task.
                                prompt_open.set(false);
                                store.entries.update(|list| {
                                    list.push(CaptureEntry {
                                        id: 1,
                                        label: "test.png".to_owned(),
                                        dimensions: "100×100".to_owned(),
                                        status: tr(m::UploadTask_DoUploadJob_Uploading).to_owned(),
                                        task_status: TaskStatus::Working,
                                        path: None,
                                        url: None,
                                        shortened_url: None,
                                        thumbnail_url: None,
                                        deletion_url: None,
                                        thumbnail_file: None,
                                        error: None,
                                        host: "Imgur".to_owned(),
                                        data_kind: sharex_uploaders::DataKind::Image,
                                        started: chrono::Local::now(),
                                        progress: None,
                                        upload_cancel: None,
                                        downloading: false,
                                        upload_result: None,
                                        image_preview: None,
                                    });
                                });
                                let job = blocking(|| {
                                    std::thread::sleep(std::time::Duration::from_millis(35));
                                    sharex_uploaders::routes::RoutedUpload {
                                        result: sharex_uploaders::UploadResult {
                                            url: "https://cdn.example.com/ShareX/2026-12/test.png".to_owned(),
                                            ..Default::default()
                                        },
                                        resolution: Some(sharex_uploaders::routes::RouteResolution {
                                            target: sharex_uploaders::routes::RouteTarget::Instance {
                                                id: "inst-s3".to_owned(),
                                                name: "Amazon S3 (example)".to_owned(),
                                                uploader: "AmazonS3".to_owned(),
                                            },
                                            source: sharex_uploaders::routes::RouteSource::DestinationRoute {
                                                file_type: "Images".to_owned(),
                                            },
                                            rule_description: "Images".to_owned(),
                                            route_name: Some("Images".to_owned()),
                                            instance_id: Some("inst-s3".to_owned()),
                                        }),
                                    }
                                });
                                let task = TaskSettings::default();
                                let cfg = sharex_uploaders::config::UploadersConfig::default();
                                store.spawn_on_app_owner(async move {
                                    if let Ok(routed) = job.await {
                                        store.apply_routed_host(1, routed.resolution.as_ref());
                                        store.apply_clipboard_and_after_upload(
                                            "Capture upload",
                                            routed.result,
                                            &task,
                                            &cfg,
                                            Some(1),
                                            None,
                                        );
                                    }
                                });
                            })
                            .child(text("Continue"))
                    },
                ))
                .child(when(
                    move || finished.get(),
                    || text("upload-completion-survived"),
                ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<UploadCompletionProbe>(),
        ))
        .unwrap();
        app.wait_for("Continue").unwrap();
        app.press("role:button[Continue]").unwrap();
        app.wait_for("upload-completion-survived").unwrap();
    }

    #[test]
    fn auto_update_scheduler_fires_on_startup_repeats_and_stops_when_cancelled() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static TICKS: AtomicUsize = AtomicUsize::new(0);
        static AFTER_STOP_TICKS: AtomicUsize = AtomicUsize::new(0);

        TICKS.store(0, Ordering::SeqCst);
        AFTER_STOP_TICKS.store(0, Ordering::SeqCst);

        #[component]
        fn SchedulerProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let done = signal(false);

            store.start_auto_update_scheduler_with(
                std::time::Duration::from_millis(15),
                std::time::Duration::from_millis(20),
                move || {
                    let count = TICKS.fetch_add(1, Ordering::SeqCst) + 1;
                    if count == 2 {
                        store.stop_auto_update_scheduler();
                        store.spawn_on_app_owner(async move {
                            timer(std::time::Duration::from_millis(60)).await;
                            AFTER_STOP_TICKS.store(TICKS.load(Ordering::SeqCst), Ordering::SeqCst);
                            done.set(true);
                        });
                    }
                    true
                },
            );

            view().child(when(
                move || done.get(),
                || text("scheduler-verified"),
            ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<SchedulerProbe>(),
        ))
        .unwrap();
        app.wait_for("scheduler-verified").unwrap();
        drop(app);

        assert_eq!(TICKS.load(Ordering::SeqCst), 2);
        assert_eq!(AFTER_STOP_TICKS.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn exit_hotkey_asks_before_quitting_during_recording() {
        #[component]
        fn ExitHotkeyRecordingProbe() -> impl IntoElement {
            nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
            let store = AppStore::with_history(false);
            store.screen_record_window.update(|w| {
                w.open = true;
                w.status = crate::screen_recording::ScreenRecordingStatus::Recording;
            });
            view()
                .child(
                    nsh_core::element::desktop::window().id("main").open(true).content(move || {
                        nsh_base::button()
                            .on_press(move || store.run_hotkey_job(HotkeyType::ExitShareX))
                            .child(text("Trigger exit hotkey"))
                    }),
                )
                .child(crate::tool_windows::lazy_window(
                    move || store.recording_exit_confirm_open.get(),
                    move || crate::shell::recording_exit_confirm_dialog(store),
                ))
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<ExitHotkeyRecordingProbe>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("Trigger exit hotkey").unwrap();
        app.press("role:button[Trigger exit hotkey]").unwrap();
        assert!(!app.quit());
        assert!(
            app.window_ids()
                .unwrap()
                .iter()
                .any(|id| id == "recording-exit-confirm")
        );
    }

    #[test]
    fn exit_hotkey_quits_when_not_recording() {
        #[component]
        fn ExitHotkeyIdleProbe() -> impl IntoElement {
            nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
            let store = AppStore::with_history(false);
            nsh_core::element::desktop::window().id("main").open(true).content(move || {
                nsh_base::button()
                    .on_press(move || store.run_hotkey_job(HotkeyType::ExitShareX))
                    .child(text("Trigger exit hotkey"))
            })
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<ExitHotkeyIdleProbe>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("Trigger exit hotkey").unwrap();
        assert!(!app.quit());
        app.press("role:button[Trigger exit hotkey]").unwrap();
        assert!(app.quit());
    }
}
