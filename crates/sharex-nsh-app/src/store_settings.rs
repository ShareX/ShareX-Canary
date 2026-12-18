//! Settings persistence and the hotkey list operations behind the NSH settings pages (#2009).
//!
//! The settings pages keep their own page state in signals made when the page opens. This module owns the
//! disk side: the same config folder as `AppStore::persist_config`, skipped under `SHAREX_NSH_HEADLESS`.

use std::path::PathBuf;

use sharex_core::{
    HotkeyInfo, InputKey,
    settings::{ApplicationConfig, HotkeySettings, HotkeysConfig, hotkeys::default_hotkeys},
};

use crate::{capture_service, store::AppStore};

pub(crate) fn headless() -> bool {
    std::env::var_os("SHAREX_NSH_HEADLESS").is_some()
}

/// The folder that holds `ApplicationConfig.json` and `HotkeysConfig.json`.
pub(crate) fn config_dir() -> Option<PathBuf> {
    capture_service::history_db_path().parent().map(|p| p.to_path_buf())
}

/// The saved application config, or the defaults when headless.
pub(crate) fn load_app_config() -> ApplicationConfig {
    if headless() {
        return ApplicationConfig::default();
    }
    match config_dir() {
        Some(dir) => sharex_core::settings::load(&dir.join("ApplicationConfig.json"), None),
        None => ApplicationConfig::default(),
    }
}

/// Loads `ApplicationConfig.json`, lets `edit` change it and saves it. Does nothing when headless.
pub(crate) fn update_app_config(edit: impl FnOnce(&mut ApplicationConfig)) {
    if headless() {
        return;
    }
    let Some(dir) = config_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("ApplicationConfig.json");
    let mut cfg: ApplicationConfig = sharex_core::settings::load(&path, None);
    edit(&mut cfg);
    let _ = sharex_core::settings::save(&cfg, &path, None);
}

impl AppStore {
    /// Saves the hotkey list to `HotkeysConfig.json`. Does nothing when headless.
    pub(crate) fn save_hotkeys(&self) {
        if headless() {
            return;
        }
        let Some(dir) = config_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("HotkeysConfig.json");
        let mut cfg: HotkeysConfig = sharex_core::settings::load(&path, None);
        cfg.hotkeys = self.hotkeys.get_untracked();
        let _ = sharex_core::settings::save(&cfg, &path, None);
    }

    /// Runs `edit` on the hotkey list, then saves it.
    pub(crate) fn edit_hotkeys(&self, edit: impl FnOnce(&mut Vec<HotkeySettings>)) {
        let mut list = self.hotkeys.get_untracked();
        edit(&mut list);
        self.hotkeys.set(list);
        self.save_hotkeys();
    }

    /// Adds an empty hotkey at the end; returns its index.
    pub(crate) fn add_hotkey(&self) -> usize {
        let mut index = 0;
        self.edit_hotkeys(|list| {
            list.push(HotkeySettings::new(sharex_core::HotkeyType::None, InputKey::NONE));
            index = list.len() - 1;
        });
        index
    }

    /// Removes a hotkey; returns the index to select next.
    pub(crate) fn remove_hotkey(&self, index: usize) -> Option<usize> {
        let mut next = None;
        self.edit_hotkeys(|list| {
            if index < list.len() {
                list.remove(index);
            }
            if !list.is_empty() {
                next = Some(index.min(list.len() - 1));
            }
        });
        next
    }

    /// Copies a hotkey below itself: the same task and settings, without the key. Returns the new index.
    pub(crate) fn duplicate_hotkey(&self, index: usize) -> Option<usize> {
        let mut made = None;
        self.edit_hotkeys(|list| {
            if let Some(h) = list.get(index).cloned() {
                list.insert(index + 1, HotkeySettings { hotkey_info: HotkeyInfo::default(), ..h });
                made = Some(index + 1);
            }
        });
        made
    }

    /// Moves a hotkey one place up (`delta` -1) or down (1); returns its new index.
    pub(crate) fn move_hotkey(&self, index: usize, delta: i32) -> Option<usize> {
        let mut moved = None;
        self.edit_hotkeys(|list| {
            let to = index as i64 + delta as i64;
            if to >= 0 && (to as usize) < list.len() && index < list.len() {
                list.swap(index, to as usize);
                moved = Some(to as usize);
            }
        });
        moved
    }

    /// Sets the job a hotkey runs.
    pub(crate) fn set_hotkey_job(&self, index: usize, job: sharex_core::HotkeyType) {
        self.edit_hotkeys(|list| {
            if let Some(h) = list.get_mut(index) {
                h.task_settings.job = job;
            }
        });
    }

    /// Sets (or clears, with `None`) the key of a hotkey.
    pub(crate) fn set_hotkey_key(&self, index: usize, key: Option<HotkeyInfo>) {
        self.edit_hotkeys(|list| {
            if let Some(h) = list.get_mut(index) {
                h.hotkey_info = key.unwrap_or_default();
            }
        });
    }

    /// Puts back ShareX's default hotkeys.
    pub(crate) fn reset_hotkeys(&self) {
        self.edit_hotkeys(|list| *list = default_hotkeys());
    }
}
