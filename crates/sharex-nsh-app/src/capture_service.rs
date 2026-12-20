//! Real desktop capture, PNG file saving, clipboard copy and SQLite history persistence.

use anyhow::{Context, Result};
use chrono::Local;
use image::RgbaImage;
use sharex_capture::{PixelRect, Screenshot};
use sharex_history::{History, HistoryItem};
use std::borrow::Cow;
use std::path::PathBuf;

/// Returns ShareX Canary's screenshots folder (`~/Pictures/ShareX-Canary/YYYY-MM`).
pub fn screenshots_dir() -> PathBuf {
    let base = dirs::picture_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ShareX-Canary")
        .join(Local::now().format("%Y-%m").to_string())
}

/// Returns ShareX Canary's history SQLite path (`~/.local/share/sharex-canary/History.db`).
pub fn history_db_path() -> PathBuf {
    let base = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("sharex-canary").join("History.db")
}

/// Loads recent history items from a specific SQLite `path` (most recent first),
/// returning any open or read error instead of silently falling back to an empty list.
pub fn load_history_from(path: &std::path::Path, limit: usize) -> Result<Vec<HistoryItem>, String> {
    let store = History::open(path).map_err(|e| e.to_string())?;
    let mut items = store.load().map_err(|e| e.to_string())?;
    items.reverse();
    items.truncate(limit);
    Ok(items)
}

/// Loads recent history items from `History.db` (most recent first), returning `(path, error)`
/// when the database cannot be opened or read.
pub fn load_history_checked(limit: usize) -> Result<Vec<HistoryItem>, (PathBuf, String)> {
    let path = history_db_path();
    load_history_from(&path, limit).map_err(|e| (path, e))
}

/// Captures the full virtual screen, including the cursor when `include_cursor` is true.
pub fn capture_desktop_with_cursor(include_cursor: bool) -> Result<Screenshot> {
    sharex_capture::capture_all_with_cursor(include_cursor).context("desktop screen capture failed")
}

/// Draws the system cursor into `screenshot` when available (`CursorData.DrawCursor`).
pub fn draw_cursor(screenshot: &mut Screenshot) {
    if let Some((cursor, (x, y))) = sharex_capture::cursor_image(Some(screenshot)) {
        sharex_capture::draw_cursor(
            &mut screenshot.image,
            &cursor,
            (x - screenshot.origin.0) as i64,
            (y - screenshot.origin.1) as i64,
        );
    }
}

/// Crops `rect` out of `screenshot` (clamped to screenshot bounds).
pub fn crop_screenshot(screenshot: &Screenshot, rect: PixelRect) -> Option<RgbaImage> {
    let bounds = screenshot.bounds();
    let shifted = PixelRect {
        x: bounds.x + rect.x,
        y: bounds.y + rect.y,
        width: rect.width,
        height: rect.height,
    };
    screenshot.crop(shifted)
}

/// Saves `image` to PNG in `custom_dir` (or [`screenshots_dir`] when `None`), copies to
/// clipboard when `copy_clipboard`, and appends a `HistoryItem` to `History.db`.
pub fn finalize_capture_in_dir(
    image: &RgbaImage,
    label_prefix: &str,
    copy_clipboard: bool,
    save_file: bool,
    custom_dir: Option<&std::path::Path>,
) -> Result<(Option<PathBuf>, String)> {
    let timestamp = Local::now().format("%Y%m%d_%H%M%S_%3f");
    let file_name = format!("ShareX_{label_prefix}_{timestamp}.png");
    let mut saved_path = None;

    if save_file {
        let dir = custom_dir
            .map(PathBuf::from)
            .unwrap_or_else(screenshots_dir);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(&file_name);
        image.save(&path).with_context(|| format!("failed to save {}", path.display()))?;
        saved_path = Some(path);
    }

    if copy_clipboard {
        let mut clipboard = arboard::Clipboard::new().context("failed to open clipboard")?;
        let data = arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: Cow::Borrowed(image.as_raw()),
        };
        clipboard.set_image(data).context("failed to copy image to clipboard")?;
    }

    if let Some(ref path) = saved_path {
        let db_path = history_db_path();
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut store) = History::open(&db_path) {
            let mut item = HistoryItem {
                id: 0,
                file_name: file_name.clone(),
                file_path: path.to_string_lossy().into_owned(),
                date_time: Some(sharex_history::now()),
                kind: "Image".to_owned(),
                ..HistoryItem::default()
            };
            let _ = store.append(std::slice::from_mut(&mut item));
        }
    }

    Ok((saved_path, file_name))
}

/// Toggles the Favorite tag on `id` in `History.db`.
pub fn set_history_favorite(item: &HistoryItem) {
    let db_path = history_db_path();
    if let Ok(mut store) = History::open(&db_path) {
        let _ = store.edit(item);
    }
}

/// Decodes an image file at `path` into RGBA pixels with guessed format.
pub fn load_rgba_image(path: &std::path::Path) -> Result<RgbaImage> {
    let reader = image::ImageReader::open(path)
        .with_context(|| format!("opening {}", path.display()))?
        .with_guessed_format()?;
    let dyn_img = reader
        .decode()
        .with_context(|| format!("decoding {}", path.display()))?;
    Ok(dyn_img.into_rgba8())
}

/// Deletes `id` from `History.db`.
pub fn delete_history_item(id: i64) {
    let db_path = history_db_path();
    if let Ok(mut store) = History::open(&db_path) {
        let _ = store.delete(&[id]);
    }
}

/// Appends new imported items to `History.db`, returning them with assigned row IDs.
pub fn append_history_items(items: &mut [HistoryItem]) {
    let db_path = history_db_path();
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut store) = History::open(&db_path) {
        let _ = store.append(items);
    }
}

/// Deletes `ids` from `History.db` (and optionally removes their files on disk).
pub fn delete_history_items_with_files(ids: &[i64], paths: &[String], delete_files: bool) {
    if delete_files {
        for p in paths {
            if !p.trim().is_empty() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    let db_path = history_db_path();
    if let Ok(mut store) = History::open(&db_path) {
        let _ = store.delete(ids);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_history_from_corrupted_db_returns_error_for_notice() {
        let dir = std::env::temp_dir().join(format!(
            "sharex-nsh-corrupt-history-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("History.db");
        std::fs::write(&db, b"not a valid sqlite database file").unwrap();

        let err = load_history_from(&db, 50).expect_err("corrupted DB must return an error");
        assert!(!err.is_empty());
        let (title, body) = sharex_nsh_history::history_read_error_notice(&db, &err);
        assert!(title.contains(sharex_l10n::tr(sharex_l10n::history::HistoryManager_Error)));
        assert!(body.contains(&db.display().to_string()));
        assert!(body.contains(&err));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
