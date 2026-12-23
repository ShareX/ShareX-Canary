//! ShareX's audio editor on Native Shell: one sound, trimmed to the part to keep, faded and saved as an iPhone ringtone or
//! an audio file. The engine is `sharex-video-editor`, and what its window shares with the Video editor's is
//! `sharex-nsh-media-ui`.

mod editor;
mod panel;
mod wave;
mod wave_view;
mod window;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

pub use sharex_nsh_media_ui::Callback;
pub use sharex_nsh_media_ui::export::FileActions;
pub use window::audio_editor_window;

/// What the app does for the editor.
#[derive(Clone, Default)]
pub struct AudioEditorServices {
    /// Where files are opened from and saved first when there is no better folder.
    pub default_folder: Option<PathBuf>,
    /// The folder a file was last opened from.
    pub import_folder: Option<Rc<dyn Fn() -> Option<PathBuf>>>,
    pub save_import_folder: Option<Callback<PathBuf>>,
    /// A sound was saved.
    pub on_exported: Option<Callback<PathBuf>>,
    pub file_actions: FileActions,
}

/// Whether the editor opens `path`: a sound, or a video for its sound.
pub fn opens(path: &std::path::Path) -> bool {
    let Some(extension) = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) else { return false };
    window::extensions().contains(&extension.as_str())
}
