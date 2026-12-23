//! ShareX's video editor on Native Shell: clips on tracks, text, shapes, zooms and transitions, exported with FFmpeg's
//! libraries. The engine is `sharex-video-editor`; this crate is its window.

mod chrome;
mod editor;
mod export_dialog;
mod inspector;
mod layout;
mod panels;
mod properties;
mod shelf;
mod stage;
mod stage_view;
mod timeline;
mod timeline_view;
mod ui;
mod window;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

pub use editor::Callback;
pub use window::video_editor_window;

/// What the app does for the editor.
#[derive(Clone, Default)]
pub struct VideoEditorServices {
    /// Where projects and videos are saved first.
    pub default_folder: Option<PathBuf>,
    /// The folder media was last imported from.
    pub import_folder: Option<Rc<dyn Fn() -> Option<PathBuf>>>,
    pub save_import_folder: Option<Callback<PathBuf>>,
    /// Where the recorder notes the mouse pointer of its videos.
    pub pointer_folder: Option<PathBuf>,
    pub upload_file: Option<Callback<PathBuf>>,
    /// A video was exported.
    pub on_exported: Option<Callback<PathBuf>>,
    /// Shows a file in its folder.
    pub show_file: Option<Callback<PathBuf>>,
    /// Opens a file with its app.
    pub open_file: Option<Callback<PathBuf>>,
}

/// Whether the editor opens `path` as a project or as media.
pub fn opens(path: &std::path::Path) -> bool {
    use sharex_video_editor::{file, probe};
    let Some(extension) = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()) else { return false };
    extension == file::EXTENSION || [&probe::VIDEO_EXTENSIONS[..], &probe::AUDIO_EXTENSIONS, &probe::IMAGE_EXTENSIONS].iter().any(|list| list.contains(&extension.as_str()))
}
