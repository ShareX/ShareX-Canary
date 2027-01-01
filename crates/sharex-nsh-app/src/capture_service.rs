//! Real desktop capture, PNG file saving, clipboard copy and SQLite history persistence.

use anyhow::{Context, Result};
use chrono::Local;
use image::RgbaImage;
use sharex_capture::{PixelRect, Screenshot};
use sharex_core::paths::AppPaths;
use sharex_core::settings::{ApplicationConfig, TaskSettings};
use sharex_core::task_helpers::{TaskMetadata, get_screenshots_folder};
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

/// Where screenshots go without a custom folder: `~/Pictures/ShareX-Canary`, or `<personal_folder>/Screenshots` in
/// portable and sandbox mode, so a sandboxed run writes no data files outside its temp folder.
fn default_screenshots_parent(settings: &AppPaths) -> PathBuf {
    if settings.portable || settings.sandbox {
        settings.personal_folder.join("Screenshots")
    } else {
        dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ShareX-Canary")
    }
}

fn screenshots_dir_in(settings: &AppPaths, config: &ApplicationConfig, task: &TaskSettings, image_size: Option<(u32, u32)>) -> PathBuf {
    let (title, process) = task.captured_window.as_ref().map(|(title, process)| (folder_part(title), folder_part(process))).unwrap_or_default();
    let metadata = TaskMetadata { image_size, window_title: title, process_name: process };
    get_screenshots_folder(&default_screenshots_parent(settings), config, task, &metadata)
}

/// A window's title or process as part of a folder name: short enough for a file system, and never `..`.
fn folder_part(text: &str) -> Option<String> {
    let text = sharex_core::name_parser::sanitize_file_name(text);
    let mut end = text.len().min(200);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let part = text[..end].trim_matches(|c: char| c == '.' || c.is_whitespace());
    (!part.is_empty()).then(|| part.to_owned())
}

/// The folder `task` saves to, as C# `TaskHelpers.GetScreenshotsFolder`: the task's own folder, or the sub folder
/// pattern inside the custom screenshots folder or the default one. `image_size` is for `%width` and `%height`.
pub(crate) fn screenshots_dir_for(config: &ApplicationConfig, task: &TaskSettings, image_size: Option<(u32, u32)>) -> PathBuf {
    screenshots_dir_in(process_app_settings(), config, task, image_size)
}

/// [`screenshots_dir_for`] with the saved settings.
pub(crate) fn task_screenshots_dir(task: &TaskSettings, image_size: Option<(u32, u32)>) -> PathBuf {
    screenshots_dir_for(&crate::store_settings::load_app_config(), task, image_size)
}

/// The app's screenshots folder, for what runs without a task of its own.
pub fn screenshots_dir() -> PathBuf {
    task_screenshots_dir(&TaskSettings::default(), None)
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

/// The file name of a capture that the user gave no name.
pub fn automatic_file_name(prefix: &str) -> String {
    format!("ShareX_{prefix}_{}.png", Local::now().format("%Y%m%d_%H%M%S_%3f"))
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
    // Tags only: a full-row edit here could overwrite the upload result
    // written while recognition was running.
    History::open(db_path)?.update_ocr_text(id, text)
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
    fn screenshots_follow_the_folder_settings() {
        let root = std::env::temp_dir().join(format!("sharex-screenshots-folder-{}", uuid::Uuid::new_v4()));
        let (first, second) = (root.join("first"), root.join("second"));
        let settings = AppPaths { personal_folder: root.join("personal"), portable: true, sandbox: false };
        let default = settings.personal_folder.join("Screenshots");
        let month = Local::now().format("%Y-%m").to_string();
        let mut task = TaskSettings::default();
        let mut config = ApplicationConfig { save_image_sub_folder_pattern_window: "%pn".into(), ..Default::default() };
        config.custom_screenshots_path = first.to_string_lossy().into_owned();
        let dir = |config: &ApplicationConfig, task: &TaskSettings| screenshots_dir_in(&settings, config, task, Some((800, 600)));

        assert_eq!(dir(&config, &task), default.join(&month), "a folder that is not turned on");
        config.use_custom_screenshots_path = true;
        assert_eq!(dir(&config, &task), first.join(&month), "created by the save");
        config.custom_screenshots_path2 = Some(second.to_string_lossy().into_owned());
        assert_eq!(dir(&config, &task), default.join(&month), "neither folder exists");
        std::fs::create_dir_all(&second).unwrap();
        assert_eq!(dir(&config, &task), second.join(&month));
        std::fs::create_dir_all(&first).unwrap();
        assert_eq!(dir(&config, &task), first.join(&month));

        config.save_image_sub_folder_pattern = "shots/%width".into();
        assert_eq!(dir(&config, &task), first.join("shots").join("800"));
        task.captured_window = Some(("Page".into(), "firefox".into()));
        assert_eq!(dir(&config, &task), first.join("firefox"));
        task.captured_window = Some(("Page".into(), String::new()));
        assert_eq!(dir(&config, &task), first.join("shots").join("800"), "a window with no known process");

        // A window's title never leads out of the folder, and is never too long for one.
        config.save_image_sub_folder_pattern_window = "%t".into();
        task.captured_window = Some(("../..".into(), String::new()));
        assert_eq!(dir(&config, &task).parent(), Some(first.join("shots").as_path()));
        task.captured_window = Some(("é".repeat(300), String::new()));
        assert_eq!(dir(&config, &task), first.join("é".repeat(100)));

        task.override_screenshots_folder = true;
        task.screenshots_folder = format!(" {} ", root.join("own").join("%y").join("%height").display());
        assert_eq!(dir(&config, &task), root.join("own").join(&month[..4]).join("600"));
        #[cfg(not(windows))]
        {
            task.screenshots_folder = "%UserProfile%/own".into();
            assert_eq!(dir(&config, &task), dirs::home_dir().unwrap().join("own"));
        }
        let _ = std::fs::remove_dir_all(&root);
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
        let default_dir = |settings| screenshots_dir_in(settings, &ApplicationConfig::default(), &TaskSettings::default(), None);
        let pictures = dirs::picture_dir().or_else(dirs::home_dir).unwrap();
        assert_eq!(
            default_dir(&installed),
            pictures.join("ShareX-Canary").join(Local::now().format("%Y-%m").to_string())
        );
        assert_eq!(
            default_dir(&via_flag),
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
            default_dir(&sandboxed),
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
