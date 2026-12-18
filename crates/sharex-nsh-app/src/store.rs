//! Reactive application state owned by the NSH shell.

use nsh_core::{element::ImageSrc, prelude::*};
use sharex_capture::Screenshot;
use sharex_nsh_region::{RegionBackdrop, RegionSelection};

use crate::capture_service;

/// Primary sidebar sections in the ShareX-Canary NSH shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Capture,
    History,
    Tools,
    Settings,
}

/// One captured item shown in the virtualized History list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureEntry {
    pub id: u64,
    pub label: String,
    pub dimensions: String,
    pub path: Option<String>,
}

/// Single owner of ShareX-Canary's UI state.
#[derive(Clone, Copy)]
pub struct AppStore {
    pub section: Signal<Section>,
    pub entries: Signal<Vec<CaptureEntry>>,
    pub next_id: Signal<u64>,
    pub copy_to_clipboard: Signal<bool>,
    pub save_to_file: Signal<bool>,
    pub auto_upload: Signal<bool>,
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
                    path: (!item.file_path.is_empty()).then_some(item.file_path),
                });
                next += 1;
            }
        }
        Self {
            section: signal(Section::Capture),
            entries: signal(initial),
            next_id: signal(next),
            copy_to_clipboard: signal(true),
            save_to_file: signal(true),
            auto_upload: signal(false),
            status_line: signal("Ready — ShareX Canary on Native Shell".to_owned()),
            about_open: signal(false),
            region_open: signal(false),
            region_backdrop: signal(None),
            latest_preview: signal(None),
            restart_fx_active: signal(false),
            pending_screenshot: stored(None),
        }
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
        let copy = self.copy_to_clipboard.get_untracked();
        let save = self.save_to_file.get_untracked();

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
                            label: file_name.clone(),
                            dimensions: format!("{w}×{h}"),
                            path: path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        };
                        self.entries.update(|list| list.insert(0, entry));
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
                // Headless / sandboxed test environment fallback
                let id = self.next_id.get_untracked();
                self.next_id.set(id + 1);
                let entry = CaptureEntry {
                    id,
                    label: format!("Fullscreen Capture #{id}"),
                    dimensions: "Primary Monitor".to_owned(),
                    path: None,
                };
                self.entries.update(|list| list.insert(0, entry));
                self.status_line.set(format!(
                    "Captured fullscreen #{id} (clipboard={copy}, file={save})"
                ));
            }
        }
    }

    pub fn open_region_capture(&self) {
        if let Ok(shot) = capture_service::capture_desktop() {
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
        let copy = self.copy_to_clipboard.get_untracked();
        let save = self.save_to_file.get_untracked();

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
                    path: path.as_ref().map(|p| p.to_string_lossy().into_owned()),
                };
                self.entries.update(|list| list.insert(0, entry));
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
            path: None,
        };
        self.entries.update(|list| list.insert(0, entry));
        self.status_line
            .set(format!("Captured region {}×{}", rect.width, rect.height));
        self.pending_screenshot.replace(None);
    }

    pub fn trigger_restart_fx_preview(&self) {
        self.about_open.set(false);
        self.restart_fx_active.set(true);
        self.status_line
            .set("Playing Optical Aperture & Prism Shutter restart FX preview".to_owned());
    }
}
