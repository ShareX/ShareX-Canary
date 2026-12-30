//! The Audio editor in Native Shell: tracks of sound that are cut, faded, changed with effects, recorded onto and saved.
//!
//! What the editor does is in `sharex-audio-editor`, which has no window. Here `editor` holds the project, the player and
//! every command, and the other modules show it.

mod chrome;
mod deck;
mod editor;
mod effects_panel;
mod export_dialog;
mod heads;
mod inspector;
mod layout;
mod recording;
mod ringtone;
#[cfg(test)]
mod tests;
mod timeline;
mod timeline_view;
mod window;

use std::path::{Path, PathBuf};
use std::rc::Rc;

pub use sharex_nsh_media_ui::Callback;
pub use sharex_nsh_media_ui::export::FileActions;
pub use window::audio_editor_window;

/// What the app does for the editor.
#[derive(Clone, Default)]
pub struct AudioEditorServices {
    /// Where projects and sound are saved when the project has no folder of its own.
    pub default_folder: Option<PathBuf>,
    /// Where recordings are kept.
    pub recordings_folder: Option<PathBuf>,
    /// The folder that sound was last added from.
    pub import_folder: Option<Rc<dyn Fn() -> Option<PathBuf>>>,
    pub save_import_folder: Option<Callback<PathBuf>>,
    pub on_exported: Option<Callback<PathBuf>>,
    pub file_actions: FileActions,
}

/// Whether the editor opens files of this kind.
pub fn opens(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|extension| {
            let extension = extension.to_ascii_lowercase();
            extension == sharex_audio_editor::file::EXTENSION
                || window::extensions().contains(&extension.as_str())
        })
}
