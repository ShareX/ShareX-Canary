//! How ShareX opens the Audio editor: the Tools menu, its hotkey, and "Edit audio" of the main window and History.

use nsh_core::prelude::*;
use sharex_nsh_audio_editor::{AudioEditorServices, audio_editor_window};
use std::path::PathBuf;
use std::rc::Rc;

use crate::{
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
    tools_views::ActiveTool,
};

/// Opens the editor with `file`.
pub(crate) fn open(store: AppStore, file: PathBuf) {
    store.tools.audio_editor_files.set(vec![file]);
    store.open_tool(ActiveTool::AudioEditor);
}

/// Where recordings are kept: in the personal folder. Without one, in the sandbox, next to the exported sound.
fn recordings_folder() -> Option<PathBuf> {
    if crate::store_settings::headless() {
        return None;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    sharex_core::paths::AppPaths::detect(&args).audio_recordings_folder()
}

fn services(store: AppStore) -> AudioEditorServices {
    let task = store.default_task_settings();
    AudioEditorServices {
        default_folder: Some(crate::screen_recording::resolve_recording_output_dir(
            &load_app_config(),
            &task,
        )),
        recordings_folder: recordings_folder(),
        import_folder: Some(Rc::new(|| {
            let folder = load_app_config().audio_editor_import_directory;
            (!folder.is_empty()).then(|| PathBuf::from(folder))
        })),
        save_import_folder: Some(Rc::new(|folder: PathBuf| {
            let folder = folder.to_string_lossy().into_owned();
            update_app_config(|c| c.audio_editor_import_directory = folder);
        })),
        on_exported: Some(Rc::new(move |_| {
            crate::sound_service::play(sharex_core::NotificationSound::ActionCompleted, &task)
        })),
        file_actions: crate::video_editor::file_actions(store),
    }
}

pub(crate) fn window(store: AppStore) -> impl IntoElement {
    let open = store.tools.audio_editor_open;
    audio_editor_window(
        store.theme,
        open,
        store.tools.audio_editor_files,
        services(store),
        move || open.set(false),
    )
}
