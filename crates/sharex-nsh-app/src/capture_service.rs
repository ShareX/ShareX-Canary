//! Real desktop capture, PNG file saving, clipboard copy and SQLite history persistence.

use anyhow::{Context, Result};
use chrono::Local;
use image::RgbaImage;
use sharex_capture::{PixelRect, Screenshot};
use sharex_core::paths::AppPaths;
use sharex_history::{History, HistoryItem, HistoryPage, HistoryPageQuery};
use std::path::PathBuf;

/// Returns the resolved [`AppPaths`] for this process (`-sandbox` > `-portable`/`-p` or `Portable` file > local data dir).
pub(crate) fn process_app_settings() -> &'static AppPaths {
    static SETTINGS: std::sync::OnceLock<AppPaths> = std::sync::OnceLock::new();
    SETTINGS.get_or_init(|| {
        let args: Vec<_> = std::env::args().skip(1).collect();
        AppPaths::app_settings(&args)
    })
}

fn screenshots_dir_for(settings: &AppPaths) -> PathBuf {
    let base = if settings.portable || settings.sandbox {
        settings.personal_folder.join("Screenshots")
    } else {
        dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ShareX-Canary")
    };
    base.join(Local::now().format("%Y-%m").to_string())
}

/// Returns ShareX Canary's screenshots folder (`~/Pictures/ShareX-Canary/YYYY-MM`, or
/// `<personal_folder>/Screenshots/YYYY-MM` in portable and sandbox mode, so a sandboxed
/// run writes no data files outside its temp folder).
pub fn screenshots_dir() -> PathBuf {
    screenshots_dir_for(process_app_settings())
}

pub(crate) fn history_is_sandboxed() -> bool {
    process_app_settings().sandbox
}

#[cfg(test)]
fn history_db_path_for(args: &[String], data_local_dir: Option<PathBuf>) -> PathBuf {
    AppPaths::app_settings_in(args, data_local_dir).history_file()
}

/// Returns ShareX Canary's history SQLite path (`<settings_dir>/History.db`):
/// `~/.local/share/sharex-canary/History.db` when installed, `<portable_base>/ShareX/History.db`
/// in portable mode, or a process-local temp folder in sandbox mode.
pub fn history_db_path() -> PathBuf {
    process_app_settings().history_file()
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

    if copy_clipboard && !crate::store_settings::headless() {
        sharex_core::clipboard::copy_image(image).context("failed to copy image to clipboard")?;
    }

    let item = saved_path
        .as_deref()
        .and_then(|path| append_history_item(path, &file_name));
    Ok((saved_path, file_name, item))
}

/// Whether a task belongs in history under `HistorySaveTasks` and
/// `HistoryCheckURL` ("Only save if URL is not empty"). A capture has no URL
/// yet, so with the URL check on its row is created by the upload instead.
pub(crate) fn should_save_task_history(
    config: &sharex_core::settings::ApplicationConfig,
    url: Option<&str>,
) -> bool {
    config.history_save_tasks
        && (!config.history_check_url || url.is_some_and(|url| !url.is_empty()))
}

pub fn append_history_item(path: &std::path::Path, file_name: &str) -> Option<HistoryItem> {
    let config = crate::store_settings::load_app_config();
    if crate::store_settings::headless()
        || history_is_sandboxed()
        || !should_save_task_history(&config, None)
    {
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
        Ok(()) => {
            if config.history_save_ocr_text {
                save_history_ocr_text_in_background(item.id, path.to_path_buf());
            }
            Some(item)
        }
        Err(error) => {
            log::warn!("could not record capture in history: {error}");
            None
        }
    }
}

/// `HistorySaveOCRText`: recognize the saved capture off the UI thread and store
/// the text on its history row, so history search finds it, like C#
/// `WorkerTask.StartHistoryOCR`. The text is kept on one line, so it stays one
/// line in the history tag editor.
fn save_history_ocr_text_in_background(id: i64, image_path: PathBuf) {
    let db_path = history_db_path();
    std::thread::spawn(move || {
        let result = load_rgba_image(&image_path)
            .and_then(|image| sharex_ocr::recognize(&image))
            .map(|result| result.text(true, false, "\n"))
            .and_then(|text| apply_history_ocr_text(&db_path, id, &text));
        if let Err(error) = result {
            log::warn!("could not save OCR text to history: {error}");
        }
    });
}

/// Writes `text` as the OCR tag of history row `id`. Empty text and a row that
/// is already gone are not errors; both report `false`.
fn apply_history_ocr_text(db_path: &std::path::Path, id: i64, text: &str) -> Result<bool> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(false);
    }
    let mut history = History::open(db_path)?;
    let Some(mut item) = history.get(id)? else {
        return Ok(false);
    };
    item.set_ocr_text(text);
    history.edit(&item)?;
    Ok(true)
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
    fn history_save_settings_gate_task_rows() {
        let mut config = sharex_core::settings::ApplicationConfig::default();
        assert!(should_save_task_history(&config, None));
        assert!(should_save_task_history(&config, Some("https://a.b/c.png")));

        config.history_check_url = true;
        assert!(!should_save_task_history(&config, None));
        assert!(!should_save_task_history(&config, Some("")));
        assert!(should_save_task_history(&config, Some("https://a.b/c.png")));

        config.history_save_tasks = false;
        config.history_check_url = false;
        assert!(!should_save_task_history(&config, Some("https://a.b/c.png")));
    }

    #[test]
    fn ocr_text_is_saved_on_the_history_row() {
        let dir = std::env::temp_dir().join(format!(
            "sharex-nsh-history-ocr-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("History.db");
        let mut item = HistoryItem {
            file_name: "capture.png".to_owned(),
            kind: "Image".to_owned(),
            ..Default::default()
        };
        History::open(&db)
            .unwrap()
            .append(std::slice::from_mut(&mut item))
            .unwrap();

        assert!(apply_history_ocr_text(&db, item.id, "  hello history  ").unwrap());
        let saved = History::open(&db).unwrap().get(item.id).unwrap().unwrap();
        assert_eq!(saved.ocr_text(), Some("hello history"));

        assert!(!apply_history_ocr_text(&db, item.id, "   ").unwrap());
        assert!(!apply_history_ocr_text(&db, item.id + 1, "gone").unwrap());
        let saved = History::open(&db).unwrap().get(item.id).unwrap().unwrap();
        assert_eq!(saved.ocr_text(), Some("hello history"));

        let _ = std::fs::remove_dir_all(&dir);
    }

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
    fn the_app_keeps_its_files_in_the_folder_sharexcli_reads() {
        let local = Some(PathBuf::from("/tmp/sharex-live-data-dir-test"));
        for args in [Vec::new(), vec!["-portable".to_owned()]] {
            let shared = AppPaths::app_settings_in(&args, local.clone());
            assert_eq!(history_db_path_for(&args, local.clone()).parent(), Some(shared.personal_folder.as_path()));
        }
    }

    #[test]
    fn portable_and_sandbox_settings_isolate_history_and_screenshots() {
        let dir = std::env::temp_dir().join(format!(
            "sharex-nsh-portable-paths-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let base = dir.join("app");
        let local = dir.join("local");
        std::fs::create_dir_all(&base).unwrap();

        let installed = AppPaths::app_settings_with_base(&[], Some(local.clone()), &base);
        assert_eq!(installed.history_file(), local.join("sharex-canary").join("History.db"));
        assert!(!installed.portable);

        let via_flag = AppPaths::app_settings_with_base(&["-portable".to_owned()], Some(local.clone()), &base);
        assert_eq!(via_flag.history_file(), base.join("ShareX").join("History.db"));
        assert!(via_flag.portable);
        assert_eq!(
            screenshots_dir_for(&via_flag),
            base.join("ShareX")
                .join("Screenshots")
                .join(Local::now().format("%Y-%m").to_string())
        );

        std::fs::write(base.join("Portable"), b"").unwrap();
        let via_marker = AppPaths::app_settings_with_base(&[], Some(local.clone()), &base);
        assert_eq!(via_marker.history_file(), base.join("ShareX").join("History.db"));
        assert!(via_marker.portable);

        let sandboxed = AppPaths::app_settings_with_base(&["-sandbox".to_owned()], Some(local.clone()), &base);
        assert!(sandboxed.sandbox);
        assert!(!sandboxed.portable);
        assert!(sandboxed.history_file().starts_with(std::env::temp_dir()));
        assert!(sandboxed.history_file().to_string_lossy().contains("sharex-canary-sandbox-"));
        assert_eq!(
            screenshots_dir_for(&sandboxed),
            sandboxed
                .personal_folder
                .join("Screenshots")
                .join(Local::now().format("%Y-%m").to_string())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sandbox_flag_isolates_history_db_path_from_live_data_dir() {
        let live_local = PathBuf::from("/tmp/sharex-live-data-dir-test");
        let normal = history_db_path_for(&[], Some(live_local.clone()));
        let expected_normal = AppPaths::app_settings_in(&[], Some(live_local.clone())).history_file();
        assert_eq!(normal, expected_normal);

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
