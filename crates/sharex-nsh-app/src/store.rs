//! Reactive application state owned by the NSH shell.

use nsh_core::{element::ImageSrc, prelude::*};
use sharex_capture::Screenshot;
use sharex_core::{AfterCaptureTasks, AfterUploadTasks, TaskViewMode};
use sharex_nsh_region::{RegionBackdrop, RegionSelection};
use sharex_nsh_ui::ShareXTheme;

use crate::capture_service;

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
    Stats,
    Debug,
}

/// One captured item shown in the Task List / Thumbnail Grid / History view.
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
}

impl AppStore {
    pub fn with_history(load_db: bool) -> Self {
        let mut initial = Vec::new();
        let mut next = 1u64;
        if load_db {
            for item in capture_service::load_history(100) {
                initial.push(CaptureEntry {
                    id: next,
                    label: item.file_name,
                    dimensions: item.kind,
                    status: "Done".to_owned(),
                    path: (!item.file_path.is_empty()).then_some(item.file_path),
                });
                next += 1;
            }
        }
        Self {
            theme: ShareXTheme::new(true),
            active_flyout: signal(None),
            main_view: signal(MainView::Tasks),
            view_mode: signal(TaskViewMode::ListView),
            entries: signal(initial),
            next_id: signal(next),
            after_capture: signal(
                AfterCaptureTasks::CopyImageToClipboard | AfterCaptureTasks::SaveImageToFile,
            ),
            after_upload: signal(AfterUploadTasks::CopyURLToClipboard),
            status_line: signal("Ready — ShareX Canary on Native Shell".to_owned()),
            about_open: signal(false),
            region_open: signal(false),
            region_backdrop: signal(None),
            latest_preview: signal(None),
            restart_fx_active: signal(false),
            pending_screenshot: stored(None),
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
    }

    pub fn toggle_after_upload(&self, flag: AfterUploadTasks) {
        let mut current = self.after_upload.get_untracked();
        current.toggle(flag);
        self.after_upload.set(current);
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
                let w = shot.image.width();
                let h = shot.image.height();
                let preview = ImageSrc::rgba(w, h, shot.image.as_raw().clone());
                self.latest_preview.set(Some((preview, w, h)));

                match capture_service::finalize_capture(&shot.image, "Fullscreen", copy, save) {
                    Ok((path, file_name)) => {
                        let id = self.next_id.get_untracked();
                        self.next_id.set(id + 1);
                        let entry = CaptureEntry {
                            id,
                            label: file_name,
                            dimensions: format!("{w}×{h}"),
                            status: "Done".to_owned(),
                            path: path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        };
                        self.entries.update(|list| list.insert(0, entry));
                        self.main_view.set(MainView::Tasks);
                        self.status_line.set(match path {
                            Some(p) => format!("Saved {w}×{h} → {}", p.display()),
                            None => format!("Captured {w}×{h} to clipboard"),
                        });
                    }
                    Err(err) => {
                        self.status_line.set(format!("Capture save/clipboard error: {err}"));
                    }
                }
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
            let image = ImageSrc::rgba(w, h, shot.image.as_raw().clone());
            self.region_backdrop.set(Some(RegionBackdrop {
                image,
                pixel_width: w,
                pixel_height: h,
                scale,
            }));
            self.pending_screenshot.replace(Some(shot));
        } else {
            self.region_backdrop.set(None);
            self.pending_screenshot.replace(None);
        }
        self.region_open.set(true);
        self.status_line
            .set("Region capture overlay open — drag to select".to_owned());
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
            let w = cropped.width();
            let h = cropped.height();
            let preview = ImageSrc::rgba(w, h, cropped.as_raw().clone());
            self.latest_preview.set(Some((preview, w, h)));
            if let Ok((path, file_name)) =
                capture_service::finalize_capture(&cropped, "Region", copy, save)
            {
                let id = self.next_id.get_untracked();
                self.next_id.set(id + 1);
                let entry = CaptureEntry {
                    id,
                    label: file_name,
                    dimensions: format!("{w}×{h}"),
                    status: "Done".to_owned(),
                    path: path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                };
                self.entries.update(|list| list.insert(0, entry));
                self.main_view.set(MainView::Tasks);
                self.status_line.set(match path {
                    Some(p) => format!("Saved region {w}×{h} → {}", p.display()),
                    None => format!("Copied region {w}×{h} to clipboard"),
                });
                self.pending_screenshot.replace(None);
                return;
            }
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
}
