//! `StartScreen`: shown in the canvas area while no document is open. Quick actions on the left (New file, Open, new
//! from the clipboard or a screenshot), the recent files on the right as a list or as tiles.

use std::path::{Path, PathBuf};

/// How many recent files the start screen lists (`Take(12)`).
pub const SHOWN_RECENT_FILES: usize = 12;

/// The recent files the start screen lists: the first twelve that still exist.
pub fn shown_recent_files(recent: &[String], exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    recent
        .iter()
        .map(PathBuf::from)
        .filter(|p| exists(p))
        .take(SHOWN_RECENT_FILES)
        .collect()
}

/// Whether `LoadThumbnail` decodes a thumbnail for the file: PNG, JPEG, BMP, GIF and WebP only.
pub fn has_thumbnail(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp"))
}

/// `File.GetLastWriteTime(path).ToString("g")`.
fn modified(path: &Path) -> String {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| sharex_core::locale::short_date_time(&chrono::DateTime::<chrono::Local>::from(t).naive_local()))
        .unwrap_or_default()
}

/// `Refresh`: the first twelve recent files that exist, with their last write times.
pub fn read_recent(recent: &[String]) -> Vec<(PathBuf, String)> {
    shown_recent_files(recent, Path::is_file)
        .into_iter()
        .map(|p| {
            let date = modified(&p);
            (p, date)
        })
        .collect()
}
