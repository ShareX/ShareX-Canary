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

static HEADLESS_OVERRIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Headless means no disk, no tray and no real windows: `SHAREX_NSH_HEADLESS` is set, or a test asked for it.
pub(crate) fn headless() -> bool {
    HEADLESS_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var_os("SHAREX_NSH_HEADLESS").is_some()
}

/// Turns headless on for this process without touching the environment, which is not safe to change while tests run on threads.
pub fn set_headless_for_tests(on: bool) {
    HEADLESS_OVERRIDE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The folder that holds `ApplicationConfig.json`, `HotkeysConfig.json`, `UploadersConfig.json`, and `FileTypeRoutes.json`.
pub(crate) fn config_dir() -> Option<PathBuf> {
    capture_service::history_db_path().parent().map(|p| p.to_path_buf())
}

/// The saved uploaders config, or defaults when headless.
pub(crate) fn load_uploaders() -> sharex_uploaders::config::UploadersConfig {
    if headless() {
        return Default::default();
    }
    crate::uploaders_views::load_uploaders_config()
}

/// Saves `UploadersConfig.json` when not headless.
pub(crate) fn save_uploaders(cfg: &sharex_uploaders::config::UploadersConfig) {
    crate::uploaders_views::save_uploaders_config(cfg);
}

/// Builds the HTTP proxy settings from `ApplicationConfig.ProxySettings`, matching `crate::upload::job_proxy`.
pub(crate) fn job_proxy() -> Option<sharex_uploaders::http::ProxySettings> {
    #[cfg(test)]
    if let Some(proxy) = TEST_PROXY.with_borrow(Clone::clone) {
        return Some(proxy);
    }
    proxy_from(&load_app_config())
}

#[cfg(test)]
thread_local! {
    /// Headless settings name no proxy; a test sets one here for its own thread.
    pub(crate) static TEST_PROXY: std::cell::RefCell<Option<sharex_uploaders::http::ProxySettings>> = const { std::cell::RefCell::new(None) };
}

/// The proxy the settings name now, for what the app starts outside this crate (the destination extensions).
pub fn proxy_settings() -> Option<sharex_uploaders::http::ProxySettings> {
    job_proxy()
}

/// The job for a request the app sends for the user: it goes through the proxy from the settings. A job without one
/// goes direct.
pub(crate) fn network_job() -> sharex_uploaders::Job {
    sharex_uploaders::Job { proxy: job_proxy(), ..Default::default() }
}

pub(crate) fn proxy_from(config: &ApplicationConfig) -> Option<sharex_uploaders::http::ProxySettings> {
    Some(sharex_uploaders::http::ProxySettings {
        method: config.other_str("ProxySettings.ProxyMethod"),
        host: config.other_str("ProxySettings.Host"),
        port: config.other_i64("ProxySettings.Port", 0),
        username: config.other_str("ProxySettings.Username"),
        password: config.other_str("ProxySettings.Password"),
    })
}

/// Path to the SFTP `known_hosts` file, or `None` when headless (sandboxed).
pub(crate) fn known_hosts_path() -> Option<PathBuf> {
    if headless() {
        None
    } else {
        config_dir().map(|d| d.join("known_hosts"))
    }
}

/// Opens the cross-process `FileTypeRoutes.json` store (`sandbox = headless()`).
pub(crate) fn open_route_store() -> std::sync::Arc<sharex_uploaders::routes::RouteStore> {
    let path = config_dir()
        .map(|d| d.join("FileTypeRoutes.json"))
        .unwrap_or_else(|| PathBuf::from("FileTypeRoutes.json"));
    std::sync::Arc::new(sharex_uploaders::routes::RouteStore::load(path, headless()))
}

/// Creates a platform secret store (`None` / unavailable errors stay handled by callers).
pub(crate) fn secret_store() -> Option<Box<dyn sharex_uploaders::oauth::secrets::SecretStore>> {
    if headless() {
        Some(Box::new(sharex_uploaders::oauth::secrets::MemorySecretStore::new()))
    } else {
        let dir = config_dir().unwrap_or_else(sharex_core::paths::default_personal_folder);
        Some(Box::new(sharex_uploaders::oauth::secrets::PlatformSecretStore::for_personal_folder(&dir)))
    }
}

/// Thread-local handle-backed reactive storage for values that do not implement `PartialEq`.
pub(crate) struct LocalSlot<T> {
    index: usize,
    rev: nsh_core::prelude::Signal<u64>,
    _marker: std::marker::PhantomData<fn() -> T>,
}

impl<T> Clone for LocalSlot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for LocalSlot<T> {}

thread_local! {
    static LOCAL_SLOTS: std::cell::RefCell<std::collections::HashMap<std::any::TypeId, Vec<Box<dyn std::any::Any>>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

impl<T: 'static> LocalSlot<T> {
    pub(crate) fn new(value: T) -> Self {
        let index = LOCAL_SLOTS.with(|map| {
            let mut map = map.borrow_mut();
            let list = map.entry(std::any::TypeId::of::<T>()).or_default();
            let idx = list.len();
            list.push(Box::new(std::cell::RefCell::new(value)));
            idx
        });
        Self {
            index,
            rev: nsh_core::prelude::signal(0u64),
            _marker: std::marker::PhantomData,
        }
    }

    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.rev.get();
        self.with_untracked(f)
    }

    pub(crate) fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        LOCAL_SLOTS.with(|map| {
            let map = map.borrow();
            let cell = map
                .get(&std::any::TypeId::of::<T>())
                .and_then(|v| v.get(self.index))
                .and_then(|b| b.downcast_ref::<std::cell::RefCell<T>>())
                .expect("LocalSlot exists");
            let borrowed = cell.borrow();
            f(&borrowed)
        })
    }

    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let out = LOCAL_SLOTS.with(|map| {
            let map = map.borrow();
            let cell = map
                .get(&std::any::TypeId::of::<T>())
                .and_then(|v| v.get(self.index))
                .and_then(|b| b.downcast_ref::<std::cell::RefCell<T>>())
                .expect("LocalSlot exists");
            let mut borrowed = cell.borrow_mut();
            f(&mut borrowed)
        });
        self.rev.update(|n| *n += 1);
        out
    }

    pub(crate) fn set(&self, value: T) {
        self.update(|slot| *slot = value);
    }
}

impl<T: Clone + 'static> LocalSlot<T> {
    #[allow(dead_code)]
    pub(crate) fn get(&self) -> T {
        self.with(Clone::clone)
    }

    pub(crate) fn get_untracked(&self) -> T {
        self.with_untracked(Clone::clone)
    }
}

/// The saved application config, or the defaults when headless.
pub(crate) fn load_app_config() -> ApplicationConfig {
    if headless() {
        return ApplicationConfig::default();
    }
    match config_dir() {
        Some(dir) => {
            let mut cfg: ApplicationConfig =
                sharex_core::settings::load(&dir.join("ApplicationConfig.json"), None);
            sharex_core::settings::compat::upgrade_ocr_service_links(&mut cfg.default_task_settings);
            sharex_core::settings::compat::upgrade_task_order(&mut cfg);
            cfg
        }
        None => ApplicationConfig::default(),
    }
}

/// Loads `ApplicationConfig.json`, lets `edit` change it and saves it. Does nothing when headless.
pub(crate) fn update_app_config(edit: impl FnOnce(&mut ApplicationConfig)) {
    update_app_config_inner(
        move |cfg| {
            edit(cfg);
            true
        },
        true,
    );
}

/// Like [`update_app_config`], but saves only when `edit` reports a change.
pub(crate) fn update_app_config_if_changed(edit: impl FnOnce(&mut ApplicationConfig) -> bool) {
    update_app_config_inner(edit, false);
}

fn update_app_config_inner(edit: impl FnOnce(&mut ApplicationConfig) -> bool, always: bool) {
    if headless() {
        return;
    }
    let Some(dir) = config_dir() else { return };
    let path = dir.join("ApplicationConfig.json");
    let mut cfg: ApplicationConfig = sharex_core::settings::load(&path, None);
    sharex_core::settings::compat::upgrade_ocr_service_links(&mut cfg.default_task_settings);
    sharex_core::settings::compat::upgrade_task_order(&mut cfg);
    if edit(&mut cfg) || always {
        let _ = std::fs::create_dir_all(&dir);
        let _ = sharex_core::settings::save(&cfg, &path, None);
    }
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
