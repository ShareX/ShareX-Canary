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

pub(crate) fn history_is_sandboxed() -> bool {
    static SANDBOX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SANDBOX.get_or_init(|| {
        let args: Vec<_> = std::env::args().skip(1).collect();
        args_enable_sandbox(&args)
    })
}

fn args_enable_sandbox(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.trim_start_matches(['-', '/']).eq_ignore_ascii_case("sandbox"))
        && sharex_core::paths::AppPaths::detect_startup(args)
            .paths
            .sandbox
}

fn history_db_path_for(args: &[String], data_local_dir: Option<PathBuf>) -> PathBuf {
    if args_enable_sandbox(args) {
        return std::env::temp_dir()
            .join(format!("sharex-canary-sandbox-{}", std::process::id()))
            .join("History.db");
    }
    let base = data_local_dir
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("sharex-canary").join("History.db")
}

/// Uses a process-local path in sandbox so diagnostics and settings paths also stay isolated.
/// Returns ShareX Canary's history SQLite path (`~/.local/share/sharex-canary/History.db`).
pub fn history_db_path() -> PathBuf {
    if history_is_sandboxed() {
        return std::env::temp_dir()
            .join(format!("sharex-canary-sandbox-{}", std::process::id()))
            .join("History.db");
    }
    history_db_path_for(&[], dirs::data_local_dir())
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
    if crate::store_settings::headless() || history_is_sandboxed() {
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

    #[test]
    fn sandbox_flag_isolates_history_db_path_from_live_data_dir() {
        let live_local = PathBuf::from("/tmp/sharex-live-data-dir-test");
        let normal = history_db_path_for(&[], Some(live_local.clone()));
        assert_eq!(normal, live_local.join("sharex-canary").join("History.db"));

        let sandboxed = history_db_path_for(&["-sandbox".to_owned()], Some(live_local.clone()));
        assert_ne!(sandboxed, normal);
        assert!(sandboxed.starts_with(std::env::temp_dir()));
        assert!(
            sandboxed
                .to_string_lossy()
                .contains("sharex-canary-sandbox-")
        );
        assert!(sandboxed.ends_with("History.db"));
    }
}
