//! Reactive application state owned by the NSH shell.

use image::RgbaImage;
use nsh_core::{element::ImageSrc, prelude::*};
use sharex_annotate::EditorTool;
use sharex_capture::Screenshot;
use sharex_core::{
    AfterCaptureTasks, AfterUploadTasks, HotkeyType, TaskViewMode,
    destinations_menu::DestinationSectionKind,
    settings::{ApplicationConfig, HotkeySettings, HotkeysConfig, TaskSettings},
};
use sharex_history::HistoryItem;
use sharex_nsh_editor::EditorSession;
use sharex_nsh_photo_editor::PhotoSession;
use sharex_nsh_region::{RegionBackdrop, RegionSelection};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;
use std::sync::Arc;

use crate::{capture_service, tools_views::ActiveTool, updater_service};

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
}

/// Active right-hand view in the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    Tasks,
    History,
    ApplicationSettings,
    TaskSettings,
    HotkeySettings,
    DestinationSettings,
    CustomUploaderSettings,
    Tools,
    Stats,
    Debug,
}

/// One captured item shown in the Task List / Thumbnail Grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureEntry {
    pub id: u64,
    pub label: String,
    pub dimensions: String,
    pub status: String,
    pub path: Option<String>,
}

/// Single owner of ShareX-Canary's UI state.
#[derive(Clone, Copy)]
pub struct AppStore {
    pub theme: ShareXTheme,
    pub active_flyout: Signal<Option<FlyoutPanel>>,
    pub main_view: Signal<MainView>,
    pub view_mode: Signal<TaskViewMode>,
    pub entries: Signal<Vec<CaptureEntry>>,
    pub history_items: Signal<Vec<HistoryItem>>,
    pub next_id: Signal<u64>,
    pub after_capture: Signal<AfterCaptureTasks>,
    pub after_upload: Signal<AfterUploadTasks>,
    pub status_line: Signal<String>,
    pub about_open: Signal<bool>,
    pub region_open: Signal<bool>,
    pub region_backdrop: Signal<Option<RegionBackdrop>>,
    pub latest_preview: Signal<Option<(ImageSrc, u32, u32)>>,
    pub restart_fx_active: Signal<bool>,
    pub pending_screenshot: Stored<Option<Screenshot>>,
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
    pub shortener_dest: Signal<String>,
    /// The image and text tasks' file destination, used when their destination is "FileUploader".
    pub image_file_dest: Signal<String>,
    pub text_file_dest: Signal<String>,
    pub sharing_dest: Signal<String>,
    /// The Destinations flyout's open category, like the GPUI app's submenus.
    pub dest_section_open: Signal<Option<DestinationSectionKind>>,
    /// `ApplicationConfig.WorkflowsOnlyShowEdited`.
    pub workflows_only_edited: Signal<bool>,
    pub update_status: Signal<String>,
    pub available_update: Stored<RefCell<Option<nsh_updater::Available>>>,
    pub update_ready_version: Signal<Option<String>>,
}

impl AppStore {
    pub fn with_history(load_db: bool) -> Self {
        let mut initial = Vec::new();
        let mut db_items = Vec::new();
        let mut next = 1u64;
        if load_db {
            db_items = capture_service::load_history(200);
            for item in &db_items {
                initial.push(CaptureEntry {
                    id: next,
                    label: item.file_name.clone(),
                    dimensions: item.kind.clone(),
                    status: "Done".to_owned(),
                    path: (!item.file_path.is_empty()).then_some(item.file_path.clone()),
                });
                next += 1;
            }
        }
        let (app_cfg, hk_cfg) = if load_db {
            let dir = capture_service::history_db_path()
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let app: ApplicationConfig =
                sharex_core::settings::load(&dir.join("ApplicationConfig.json"), None);
            let hk: HotkeysConfig =
                sharex_core::settings::load(&dir.join("HotkeysConfig.json"), None);
            (app, hk)
        } else {
            (ApplicationConfig::default(), HotkeysConfig::default())
        };
        let dt = &app_cfg.default_task_settings;
        Self {
            theme: ShareXTheme::new(true),
            active_flyout: signal(None),
            main_view: signal(MainView::Tasks),
            view_mode: signal(TaskViewMode::ListView),
            entries: signal(initial),
            history_items: signal(db_items),
            next_id: signal(next),
            after_capture: signal(dt.after_capture_job),
            after_upload: signal(dt.after_upload_job),
            status_line: signal("Ready — ShareX Canary on Native Shell".to_owned()),
            about_open: signal(false),
            region_open: signal(false),
            region_backdrop: signal(None),
            latest_preview: signal(None),
            restart_fx_active: signal(false),
            pending_screenshot: stored(None),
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
            shortener_dest: signal(dt.url_shortener_destination.clone()),
            image_file_dest: signal(dt.image_file_destination.clone()),
            text_file_dest: signal(dt.text_file_destination.clone()),
            sharing_dest: signal(dt.url_sharing_service_destination.clone()),
            dest_section_open: signal(None),
            workflows_only_edited: signal(app_cfg.workflows_only_show_edited),
            update_status: signal("Up to date (nsh-updater · ShareX/ShareX-Canary)".to_owned()),
            available_update: stored(RefCell::new(None)),
            update_ready_version: signal(None),
        }
    }

    pub fn toggle_flyout(&self, panel: FlyoutPanel) {
        if self.active_flyout.get_untracked() == Some(panel) {
            self.active_flyout.set(None);
        } else {
            self.active_flyout.set(Some(panel));
        }
    }

    pub fn open_view(&self, view: MainView) {
        self.active_flyout.set(None);
        self.main_view.set(view);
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
        if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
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
            let _ = sharex_core::settings::save(&cfg, &path, None);
        }
    }

    /// The default task's destinations, for `sharex_core::destinations_menu::destinations_menu_model`.
    /// Reads every destination signal, so a view built from it follows each pick.
    pub fn destination_task(&self) -> TaskSettings {
        TaskSettings {
            image_destination: self.image_dest.get(),
            image_file_destination: self.image_file_dest.get(),
            text_destination: self.text_dest.get(),
            text_file_destination: self.text_file_dest.get(),
            file_destination: self.file_dest.get(),
            url_shortener_destination: self.shortener_dest.get(),
            url_sharing_service_destination: self.sharing_dest.get(),
            ..TaskSettings::default()
        }
    }

    /// `destination_task` without tracking: for building a view once.
    pub fn destination_task_untracked(&self) -> TaskSettings {
        untracked(|| self.destination_task())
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

    /// Runs the workflow at `index` of the hotkey list (Workflows menu, Hotkey settings "Run").
    pub fn run_workflow(&self, index: usize) {
        self.active_flyout.set(None);
        if let Some(h) = self.hotkeys.with_untracked(|v| v.get(index).cloned()) {
            self.run_hotkey_job(h.task_settings.job);
        }
    }

    pub fn run_hotkey_job(&self, job: HotkeyType) {
        match job {
            HotkeyType::RectangleRegion | HotkeyType::RectangleTransparent => {
                self.open_region_capture()
            }
            HotkeyType::PrintScreen | HotkeyType::ActiveMonitor => self.trigger_fullscreen_capture(),
            HotkeyType::ImageEditor => self.open_editor_sample(),
            HotkeyType::OpenHistory | HotkeyType::OpenImageHistory => self.open_view(MainView::History),
            HotkeyType::OpenScreenshotsFolder => self.open_screenshots_folder(),
            other => {
                self.status_line
                    .set(format!("Triggered job: {}", other.name()));
            }
        }
    }

    pub fn toggle_view_mode(&self) {
        let next = match self.view_mode.get_untracked() {
            TaskViewMode::ListView => TaskViewMode::ThumbnailView,
            TaskViewMode::ThumbnailView => TaskViewMode::ListView,
        };
        self.view_mode.set(next);
    }

    pub fn entry_count(&self) -> usize {
        self.entries.with(Vec::len)
    }

    pub fn entry_ids(&self) -> Vec<u64> {
        self.entries.with(|list| list.iter().map(|e| e.id).collect())
    }

    pub fn entry_at(&self, index: usize) -> Option<CaptureEntry> {
        self.entries.with(|list| list.get(index).cloned())
    }

    pub fn open_editor_with_image(&self, img: RgbaImage) {
        self.active_flyout.set(None);
        let mut session = EditorSession::new(img);
        let src = session.render_src();
        self.editor_session.with(|cell| {
            *cell.borrow_mut() = Some(session);
        });
        self.editor_rendered.set(Some(src));
        self.editor_tool.set(EditorTool::Rectangle);
        self.editor_open.set(true);
        self.status_line
            .set("Image Editor open (sharex-annotate + sharex-render)".to_owned());
    }

    pub fn open_editor_sample(&self) {
        let img = RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
        self.open_editor_with_image(img);
    }

    pub fn open_photo_editor(&self) {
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
        self.main_view.set(MainView::Tools);
    }

    pub fn save_edited_image(&self, img: RgbaImage) {
        self.editor_open.set(false);
        let flags = self.after_capture.get_untracked();
        let copy = flags.contains(AfterCaptureTasks::CopyImageToClipboard);
        let save = flags.contains(AfterCaptureTasks::SaveImageToFile);
        self.record_captured_image(img, "Edited", copy, save, false);
    }

    fn record_captured_image(
        &self,
        img: RgbaImage,
        prefix: &str,
        copy: bool,
        save: bool,
        allow_annotate: bool,
    ) {
        if allow_annotate
            && self
                .after_capture
                .get_untracked()
                .contains(AfterCaptureTasks::AnnotateImage)
        {
            self.open_editor_with_image(img);
            return;
        }

        let w = img.width();
        let h = img.height();
        let preview = ImageSrc::rgba(w, h, img.as_raw().clone());
        self.latest_preview.set(Some((preview, w, h)));

        match capture_service::finalize_capture(&img, prefix, copy, save) {
            Ok((path, file_name)) => {
                let id = self.next_id.get_untracked();
                self.next_id.set(id + 1);
                let path_str = path.as_ref().map(|p| p.to_string_lossy().into_owned());
                let entry = CaptureEntry {
                    id,
                    label: file_name.clone(),
                    dimensions: format!("{w}×{h}"),
                    status: "Done".to_owned(),
                    path: path_str.clone(),
                };
                self.entries.update(|list| list.insert(0, entry));
                self.history_items.update(|items| {
                    items.insert(
                        0,
                        HistoryItem {
                            id: id as i64,
                            file_name,
                            file_path: path_str.unwrap_or_default(),
                            date_time: Some(sharex_history::now()),
                            kind: "Image".to_owned(),
                            ..HistoryItem::default()
                        },
                    );
                });
                self.main_view.set(MainView::Tasks);
                self.status_line.set(match path {
                    Some(p) => format!("Saved {w}×{h} → {}", p.display()),
                    None => format!("Captured {w}×{h} to clipboard"),
                });
            }
            Err(err) => {
                self.status_line
                    .set(format!("Capture save/clipboard error: {err}"));
            }
        }
    }

    pub fn trigger_fullscreen_capture(&self) {
        self.active_flyout.set(None);
        let flags = self.after_capture.get_untracked();
        let copy = flags.contains(AfterCaptureTasks::CopyImageToClipboard);
        let save = flags.contains(AfterCaptureTasks::SaveImageToFile);

        let headless = std::env::var_os("SHAREX_NSH_HEADLESS").is_some();
        let desktop_shot = if headless {
            Err(anyhow::anyhow!("headless mode"))
        } else {
            capture_service::capture_desktop()
        };

        match desktop_shot {
            Ok(shot) => {
                self.record_captured_image(shot.image, "Fullscreen", copy, save, true);
            }
            Err(_) => {
                let id = self.next_id.get_untracked();
                self.next_id.set(id + 1);
                let entry = CaptureEntry {
                    id,
                    label: format!("Fullscreen Capture #{id}"),
                    dimensions: "Primary Monitor".to_owned(),
                    status: "Done".to_owned(),
                    path: None,
                };
                self.entries.update(|list| list.insert(0, entry));
                self.main_view.set(MainView::Tasks);
                self.status_line.set(format!(
                    "Captured fullscreen #{id} (clipboard={copy}, file={save})"
                ));
            }
        }
    }

    pub fn open_region_capture(&self) {
        // `SHAREX_PROFILE_STARTUP=1 RUST_LOG=info` traces hotkey to first overlay frame.
        sharex_capture::profile::start("region capture: requested");
        self.active_flyout.set(None);
        if std::env::var_os("SHAREX_NSH_HEADLESS").is_none()
            && let Ok(shot) = capture_service::capture_desktop()
        {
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
            let snap_rects = sharex_capture::visible_windows()
                .into_iter()
                .map(|win| win.bounds.offset(-bounds.x, -bounds.y))
                .collect();
            self.region_backdrop.set(Some(RegionBackdrop {
                image,
                pixel_width: w,
                pixel_height: h,
                scale,
                snap_rects,
                raw_rgba: raw,
            }));
            sharex_capture::profile::mark("region capture: backdrop ready");
            self.pending_screenshot.replace(Some(shot));
        } else {
            self.region_backdrop.set(None);
            self.pending_screenshot.replace(None);
        }
        self.region_open.set(true);
        self.status_line
            .set("Region capture overlay open — drag to select or click window to snap".to_owned());
    }

    pub fn record_region_capture(&self, sel: RegionSelection) {
        self.region_open.set(false);
        let scale = self
            .region_backdrop
            .with(|b| b.as_ref().map(|bg| bg.scale).unwrap_or(1.0));
        let rect = sel.to_pixel_rect(scale);
        let flags = self.after_capture.get_untracked();
        let copy = flags.contains(AfterCaptureTasks::CopyImageToClipboard);
        let save = flags.contains(AfterCaptureTasks::SaveImageToFile);

        if let Some(cropped) = self
            .pending_screenshot
            .with(|slot| slot.as_ref().and_then(|shot| capture_service::crop_screenshot(shot, rect)))
        {
            self.pending_screenshot.replace(None);
            self.record_captured_image(cropped, "Region", copy, save, true);
            return;
        }

        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let entry = CaptureEntry {
            id,
            label: format!("Region Capture #{id}"),
            dimensions: format!("{}×{} at ({}, {})", rect.width, rect.height, rect.x, rect.y),
            status: "Done".to_owned(),
            path: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.main_view.set(MainView::Tasks);
        self.status_line
            .set(format!("Captured region {}×{}", rect.width, rect.height));
        self.pending_screenshot.replace(None);
    }

    pub fn toggle_history_favorite(&self, id: i64) {
        let mut updated_item = None;
        self.history_items.update(|items| {
            if let Some(item) = items.iter_mut().find(|i| i.id == id) {
                let next = !item.favorite();
                item.set_favorite(next);
                updated_item = Some(item.clone());
            }
        });
        if let Some(item) = updated_item
            && std::env::var_os("SHAREX_NSH_HEADLESS").is_none()
        {
            capture_service::set_history_favorite(&item);
        }
    }

    pub fn delete_history_item(&self, id: i64) {
        self.history_items
            .update(|items| items.retain(|i| i.id != id));
        if std::env::var_os("SHAREX_NSH_HEADLESS").is_none() {
            capture_service::delete_history_item(id);
        }
    }

    pub fn open_screenshots_folder(&self) {
        self.active_flyout.set(None);
        let dir = capture_service::screenshots_dir();
        let _ = std::fs::create_dir_all(&dir);
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&dir).spawn();
        self.status_line.set(format!("Opened {}", dir.display()));
    }

    pub fn trigger_restart_fx_preview(&self) {
        self.about_open.set(false);
        self.active_flyout.set(None);
        self.restart_fx_active.set(true);
        self.status_line
            .set("Playing Optical Aperture & Prism Shutter restart FX preview".to_owned());
    }

    pub fn check_updates(&self) {
        if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
            self.update_status
                .set("Up to date (headless test mode)".to_owned());
            return;
        }
        self.update_status
            .set("Checking ShareX/ShareX-Canary releases...".to_owned());
        match updater_service::check_for_update() {
            Ok(Some(avail)) => {
                let ver = avail.version.clone();
                self.available_update.with(|cell| {
                    *cell.borrow_mut() = Some(avail);
                });
                self.update_ready_version.set(Some(ver.clone()));
                self.update_status
                    .set(format!("Update v{ver} available via nsh-updater"));
            }
            Ok(None) => {
                self.available_update.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                self.update_ready_version.set(None);
                self.update_status
                    .set(format!("ShareX v{} is up to date.", env!("CARGO_PKG_VERSION")));
            }
            Err(err) => {
                self.update_status
                    .set(format!("Update check failed: {err}"));
            }
        }
    }

    pub fn install_and_restart_update(&self) {
        let avail = self.available_update.with(|cell| cell.borrow().clone());
        let Some(avail) = avail else { return };
        self.update_status
            .set(format!("Downloading & installing v{}...", avail.version));
        match updater_service::download_and_install(&avail) {
            Ok(true) => {
                self.about_open.set(false);
                self.restart_fx_active.set(true);
                self.status_line
                    .set(format!("Installed v{} — restarting via NSH...", avail.version));
                nsh_core::element::desktop::restart();
            }
            Ok(false) => {
                self.update_status.set(format!(
                    "Unpackaged run — download v{} from {}",
                    avail.version, avail.url
                ));
            }
            Err(err) => {
                self.update_status.set(format!("Update install failed: {err}"));
            }
        }
    }
}
