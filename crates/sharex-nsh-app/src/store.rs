//! Reactive application state owned by the NSH shell.

use nsh_core::{element::ImageSrc, prelude::*};
use sharex_nsh_region::RegionSelection;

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
    pub region_backdrop: Signal<Option<(ImageSrc, f32, f32)>>,
    pub restart_fx_active: Signal<bool>,
}

impl AppStore {
    pub fn new() -> Self {
        Self {
            section: signal(Section::Capture),
            entries: signal(Vec::new()),
            next_id: signal(1),
            copy_to_clipboard: signal(true),
            save_to_file: signal(true),
            auto_upload: signal(false),
            status_line: signal("Ready — ShareX Canary on Native Shell".to_owned()),
            about_open: signal(false),
            region_open: signal(false),
            region_backdrop: signal(None),
            restart_fx_active: signal(false),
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
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let entry = CaptureEntry {
            id,
            label: format!("Fullscreen Capture #{id}"),
            dimensions: "Primary Monitor".to_owned(),
        };
        self.entries.update(|list| list.insert(0, entry));
        self.status_line
            .set(format!("Captured fullscreen #{id} (clipboard={}, file={})",
                self.copy_to_clipboard.get_untracked(),
                self.save_to_file.get_untracked(),
            ));
    }

    pub fn open_region_capture(&self) {
        self.region_open.set(true);
        self.status_line
            .set("Region capture overlay open (Wayland layer-shell / fullscreen)".to_owned());
    }

    pub fn record_region_capture(&self, sel: RegionSelection) {
        self.region_open.set(false);
        let rect = sel.to_pixel_rect(1.0);
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        let entry = CaptureEntry {
            id,
            label: format!("Region Capture #{id}"),
            dimensions: format!("{}x{} at ({}, {})", rect.width, rect.height, rect.x, rect.y),
        };
        self.entries.update(|list| list.insert(0, entry));
        self.status_line
            .set(format!("Captured region {}x{}", rect.width, rect.height));
    }

    pub fn trigger_restart_fx_preview(&self) {
        self.about_open.set(false);
        self.restart_fx_active.set(true);
        self.status_line
            .set("Playing Optical Aperture & Prism Shutter restart FX preview".to_owned());
    }
}
