//! Real desktop capture, PNG file saving, clipboard copy and SQLite history persistence.

use anyhow::{Context, Result};
use chrono::Local;
use image::RgbaImage;
use sharex_capture::{PixelRect, Screenshot};
use sharex_history::{History, HistoryItem, HistoryPage, HistoryPageQuery};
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

pub fn query_history_at(
    path: &std::path::Path,
    query: &HistoryPageQuery,
) -> Result<HistoryPage, String> {
    History::open(path)
        .and_then(|history| history.query_page(query))
        .map_err(|error| error.to_string())
}

pub fn query_history_page(
    path: PathBuf,
    query: &HistoryPageQuery,
) -> Result<HistoryPage, (PathBuf, String)> {
    query_history_at(&path, query).map_err(|error| (path, error))
}

pub fn load_all_history_for_stats() -> Result<Vec<HistoryItem>> {
    History::open(&history_db_path())?.load()
}

pub fn update_history_upload_result(item: &HistoryItem) -> Result<()> {
    History::open(&history_db_path())?.update_upload_result(item)
}

pub fn restore_history_items(items: &[HistoryItem]) -> Result<Vec<HistoryItem>> {
    History::open(&history_db_path())?.restore_items(items)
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
) -> Result<(Option<PathBuf>, String, Option<HistoryItem>)> {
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

    let item = saved_path
        .as_deref()
        .and_then(|path| append_history_item(path, &file_name));
    Ok((saved_path, file_name, item))
}

pub fn append_history_item(path: &std::path::Path, file_name: &str) -> Option<HistoryItem> {
    if crate::store_settings::headless() {
        return None;
    }
    let mut item = HistoryItem {
        file_name: file_name.to_owned(),
        file_path: path.to_string_lossy().into_owned(),
        date_time: Some(sharex_history::now()),
        kind: "Image".to_owned(),
        ..Default::default()
    };
    match History::open(&history_db_path())
        .and_then(|mut history| history.append(std::slice::from_mut(&mut item)))
    {
        Ok(()) => Some(item),
        Err(error) => {
            log::warn!("could not record capture in history: {error}");
            None
        }
    }
}

pub fn toggle_history_favorite(id: i64) -> Result<bool> {
    History::open(&history_db_path())?.toggle_favorite(id)
}

pub fn edit_history_item(item: &HistoryItem) -> Result<()> {
    History::open(&history_db_path())?.edit(item)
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

/// Appends new imported items to `History.db`, returning them with assigned row IDs.
pub fn append_history_items(items: &mut [HistoryItem]) -> Result<()> {
    History::open(&history_db_path())?.append(items)
}

/// Deletes `ids` from `History.db` (and optionally removes their files on disk).
pub fn take_history_items(ids: &[i64]) -> Result<Vec<HistoryItem>> {
    History::open(&history_db_path())?.take_items(ids)
}

pub fn delete_history_items_with_files(ids: &[i64], delete_files: bool) -> Result<()> {
    let mut history = History::open(&history_db_path())?;
    if delete_files {
        for id in ids {
            history.delete_entry_and_file(*id)?;
        }
        Ok(())
    } else {
        history.delete(ids)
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

        let err = query_history_at(&db, &HistoryPageQuery::default())
            .expect_err("corrupted DB must return an error");
        assert!(!err.is_empty());
        let (title, body) = sharex_nsh_history::history_read_error_notice(&db, &err);
        assert!(title.contains(sharex_l10n::tr(sharex_l10n::history::HistoryManager_Error)));
        assert!(body.contains(&db.display().to_string()));
        assert!(body.contains(&err));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
