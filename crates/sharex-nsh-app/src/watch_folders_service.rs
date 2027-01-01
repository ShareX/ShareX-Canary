//! Watch Folders runtime daemon (`WatchFolderManager`) for NSH.
//!
//! Monitors every enabled `WatchFolderSettings` in default task settings and configured
//! hotkeys via `notify::recommended_watcher`, deduplicates events with
//! `sharex_core::watch_folder::DuplicateEvents`, waits for newly created files to finish
//! writing, optionally moves them to the screenshots folder, and dispatches upload.

use notify::{EventKind, RecursiveMode, Watcher};
use nsh_core::prelude::*;
use sharex_core::files::file_name;
use sharex_core::settings::TaskSettings;
use sharex_core::watch_folder::{self, DuplicateEvents, WatchFolderSettings};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::store::AppStore;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Default,
    Hotkey(usize),
}

struct WatchState {
    folders: Vec<(Owner, WatchFolderSettings)>,
    generation: u64,
    watchers: Vec<notify::RecommendedWatcher>,
    duplicates: DuplicateEvents,
}

fn collect_wanted(store: AppStore) -> Vec<(Owner, WatchFolderSettings)> {
    let mut out = Vec::new();
    let cfg = store.load_app_config();
    if cfg.default_task_settings.watch_folder_enabled {
        out.extend(
            cfg.default_task_settings
                .watch_folder_list
                .into_iter()
                .map(|f| (Owner::Default, f)),
        );
    }
    let hotkeys = store.hotkeys.get_untracked();
    for (i, hk) in hotkeys.iter().enumerate() {
        if hk.task_settings.watch_folder_enabled {
            out.extend(
                hk.task_settings
                    .watch_folder_list
                    .iter()
                    .cloned()
                    .map(|f| (Owner::Hotkey(i), f)),
            );
        }
    }
    out
}

fn owner_task(owner: Owner, store: AppStore) -> Option<TaskSettings> {
    match owner {
        Owner::Default => Some(store.load_app_config().default_task_settings),
        Owner::Hotkey(i) => store
            .hotkeys
            .get_untracked()
            .get(i)
            .map(|h| h.task_settings.clone()),
    }
}

/// Installs the reactive Watch Folders daemon inside the NSH UI runtime.
pub(crate) fn install(store: AppStore) {
    if crate::store_settings::headless() {
        return;
    }
    let (tx, rx) = mpsc::channel::<(u64, usize, PathBuf)>();
    let state = Rc::new(RefCell::new(WatchState {
        folders: Vec::new(),
        generation: 0,
        watchers: Vec::new(),
        duplicates: DuplicateEvents::default(),
    }));

    // Rebuild OS file watchers whenever hotkeys or settings change.
    let sync_state = state.clone();
    let sync_tx = tx.clone();
    effect(move || {
        let _ = store.hotkeys.get();
        let wanted = collect_wanted(store);
        let mut st = sync_state.borrow_mut();
        if st.folders == wanted {
            return;
        }
        st.generation += 1;
        st.watchers.clear();
        let generation = st.generation;
        for (idx, (_, folder)) in wanted.iter().enumerate() {
            let path = folder.folder();
            if folder.folder_path.is_empty() || !path.is_dir() {
                continue;
            }
            let events = sync_tx.clone();
            let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(ev) = res
                    && matches!(ev.kind, EventKind::Create(_))
                {
                    for p in ev.paths {
                        let _ = events.send((generation, idx, p));
                    }
                }
            });
            let mode = if folder.include_subdirectories {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            match watcher {
                Ok(mut w) => match w.watch(&path, mode) {
                    Ok(()) => st.watchers.push(w),
                    Err(e) => log::warn!("watch folder {} failed: {e}", path.display()),
                },
                Err(e) => log::warn!("watch folder {} failed: {e}", path.display()),
            }
        }
        if !st.watchers.is_empty() {
            log::info!("watching {} folder(s)", st.watchers.len());
        }
        st.folders = wanted;
    });

    // Drain created-file events on the UI loop, wait for settlement off-thread, then upload.
    spawn(async move {
        loop {
            timer(Duration::from_millis(150)).await;
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok((generation, idx, path)) => {
                        let (owner, folder) = {
                            let mut st = state.borrow_mut();
                            if generation != st.generation {
                                continue;
                            }
                            let Some(pair) = st.folders.get(idx).cloned() else {
                                continue;
                            };
                            let name = file_name(&path);
                            if !pair.1.takes(&name) || !st.duplicates.is_new(&path, Instant::now())
                            {
                                continue;
                            }
                            pair
                        };
                        let Some(task) = owner_task(owner, store) else {
                            continue;
                        };
                        let (done_tx, done_rx) = mpsc::channel::<bool>();
                        let file = path.clone();
                        std::thread::spawn(move || {
                            let ok = watch_folder::wait_until_complete(
                                || watch_folder::unlocked_size(&file),
                                std::thread::sleep,
                            );
                            let _ = done_tx.send(ok);
                        });
                        spawn(async move {
                            loop {
                                match done_rx.try_recv() {
                                    Ok(true) => {
                                        if folder.move_files_to_screenshots_folder {
                                            let dest_dir =
                                                crate::capture_service::task_screenshots_dir(&task, None);
                                            let _ = std::fs::create_dir_all(&dest_dir);
                                            let dest = dest_dir.join(file_name(&path));
                                            if std::fs::rename(&path, &dest).is_ok() {
                                                store.upload_files_batch(vec![dest], task);
                                                return;
                                            }
                                        }
                                        store.upload_files_batch(vec![path], task);
                                        return;
                                    }
                                    Ok(false) | Err(mpsc::TryRecvError::Disconnected) => return,
                                    Err(mpsc::TryRecvError::Empty) => {
                                        timer(Duration::from_millis(100)).await;
                                    }
                                }
                            }
                        });
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if disconnected {
                break;
            }
        }
    });
}
