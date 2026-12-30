//! How ShareX opens the Video editor: the Tools menu, its hotkey, and "Edit video" of the main window and History.

use nsh_core::prelude::*;
use sharex_nsh_media_ui::export::FileActions;
use sharex_nsh_video_editor::{VideoEditorServices, video_editor_window};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::{
    store::AppStore,
    store_settings::{headless, load_app_config, update_app_config},
    tools_views::ActiveTool,
};

/// Opens the editor with `files` on its timeline, or with the project among them.
pub(crate) fn open(store: AppStore, files: Vec<PathBuf>) {
    if !files.is_empty() {
        store.tools.video_editor_files.set(files);
    }
    store.open_tool(ActiveTool::VideoEditor);
}

/// Whether "Edit video" takes the file.
pub(crate) fn is_video(path: &Path) -> bool {
    path.is_file() && sharex_core::files::is_video_file(path)
}

fn services(store: AppStore) -> VideoEditorServices {
    let task = store.default_task_settings();
    VideoEditorServices {
        default_folder: Some(crate::screen_recording::resolve_recording_output_dir(
            &load_app_config(),
            &task,
        )),
        import_folder: Some(Rc::new(|| {
            let folder = load_app_config().video_editor_import_directory;
            (!folder.is_empty()).then(|| PathBuf::from(folder))
        })),
        save_import_folder: Some(Rc::new(|folder: PathBuf| {
            let folder = folder.to_string_lossy().into_owned();
            update_app_config(|c| c.video_editor_import_directory = folder);
        })),
        pointer_folder: crate::pointer_log::folder(),
        on_exported: Some(Rc::new(move |_| {
            crate::sound_service::play(sharex_core::NotificationSound::ActionCompleted, &task)
        })),
        file_actions: file_actions(store),
    }
}

/// What a finished export offers to do with its file.
pub(crate) fn file_actions(store: AppStore) -> FileActions {
    let task = store.default_task_settings();
    FileActions {
        upload_file: Some(Rc::new(move |path| {
            store.upload_file_path(path, task.clone())
        })),
        show_file: Some(Rc::new(|path: PathBuf| {
            if !headless() {
                sharex_core::shell::show_in_explorer(&path);
            }
        })),
        open_file: Some(Rc::new(move |path: PathBuf| {
            crate::flow_diagnostics::open_existing_file(store, &path);
        })),
    }
}

pub(crate) fn window(store: AppStore) -> impl IntoElement {
    let open = store.tools.video_editor_open;
    video_editor_window(
        store.theme,
        open,
        store.tools.video_editor_files,
        services(store),
        move || open.set(false),
    )
}
