//! Debug menu helpers (`crates/sharex-app/src/menus.rs` `debug_menu`, `test_image_upload`, `WEBSITE`)
//! and pure helpers for Debug log and Display diagnostics parity.

use crate::store::AppStore;
use sharex_core::enums::AfterCaptureTasks;
use sharex_core::settings::TaskSettings;
use sharex_l10n::{main as m, tr};

/// `Links.Website`.
pub const WEBSITE: &str = "https://getsharex.com";

/// ShareX application logo PNG used for Debug test image and test file uploads.
pub const LOGO_PNG: &[u8] = include_bytes!("../../sharex-app/assets/ShareX_Logo.png");

/// Items in the Debug flyout menu, in GPUI order (`crates/sharex-app/src/menus.rs` `debug_menu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugMenuItem {
    ShowDebugLog,
    DisplayDiagnostics,
    TestImageUpload,
    TestTextUpload,
    TestFileUpload,
    TestUrlShortener,
    TestUrlSharing,
}

/// Ordered Debug menu entries matching GPUI `debug_menu`: upload tests are hidden when uploads are disabled.
pub fn debug_menu_items(uploads_enabled: bool) -> Vec<DebugMenuItem> {
    let mut items = vec![
        DebugMenuItem::ShowDebugLog,
        DebugMenuItem::DisplayDiagnostics,
    ];
    if uploads_enabled {
        items.extend_from_slice(&[
            DebugMenuItem::TestImageUpload,
            DebugMenuItem::TestTextUpload,
            DebugMenuItem::TestFileUpload,
            DebugMenuItem::TestUrlShortener,
            DebugMenuItem::TestUrlSharing,
        ]);
    }
    items
}

/// Decodes the bundled ShareX logo PNG for `TestImageUpload` and `TestFileUpload`.
pub fn test_image_logo() -> Option<image::RgbaImage> {
    image::load_from_memory_with_format(LOGO_PNG, image::ImageFormat::Png)
        .ok()
        .map(image::DynamicImage::into_rgba8)
}

/// Builds the `TaskSettings` for GPUI's `test_image_upload(as_file)`:
/// uploads the logo and nothing else (`AfterCaptureJob = UploadImageToHost`),
/// routing through `FileUploader` with `file_destination` when `as_file` is true.
pub fn test_image_upload_task(mut task: TaskSettings, as_file: bool) -> TaskSettings {
    task.use_default_after_capture_job = false;
    task.after_capture_job = AfterCaptureTasks::UploadImageToHost;
    if as_file {
        task.use_default_destinations = false;
        task.image_destination = "FileUploader".to_owned();
        task.image_file_destination = task.file_destination.clone();
    }
    task
}

/// Localized payload for `MainForm.tsmiTestTextUpload_Click`.
pub fn test_text_upload_payload() -> String {
    tr(m::MainForm_tsmiTestTextUpload_Click_Text_upload_test).to_owned()
}

/// Shared URL payload for `TestUrlShortener` and `TestUrlSharing`.
pub fn test_url_payload() -> String {
    WEBSITE.to_owned()
}

/// Runs GPUI's `test_image_upload(as_file)` through the normal NSH capture/upload task pipeline.
pub fn run_test_image_upload(store: AppStore, as_file: bool) {
    store.active_flyout.set(None);
    let Some(logo) = test_image_logo() else {
        return;
    };
    let task = test_image_upload_task(store.default_task_settings(), as_file);
    store.record_captured_image_with_task(logo, "Test", task, false);
}

/// Runs GPUI's `TestTextUpload` through `upload_text_value` with the default task.
pub fn run_test_text_upload(store: AppStore) {
    store.active_flyout.set(None);
    let task = store.default_task_settings();
    store.upload_text_value(test_text_upload_payload(), task);
}

/// Runs GPUI's `TestUrlShortener` through `shorten_url_value` with `WEBSITE` and the default task.
pub fn run_test_url_shortener(store: AppStore) {
    store.active_flyout.set(None);
    let task = store.default_task_settings();
    store.shorten_url_value(test_url_payload(), task);
}

/// Runs GPUI's `TestUrlSharing` through `share_url_value` with `WEBSITE` and the default task.
pub fn run_test_url_sharing(store: AppStore) {
    store.active_flyout.set(None);
    let task = store.default_task_settings();
    store.share_url_value(test_url_payload(), task);
}

/// `DebugLogWindow.OnLoadedAssembliesClick`: ShareX's crates are compiled into the executable.
pub fn loaded_assemblies_log_line() -> String {
    let name = std::env::current_exe()
        .map(sharex_core::files::file_name)
        .unwrap_or_default();
    format!("Loaded assemblies:\n{name}")
}

/// Writes the loaded assemblies line into `sharex_core::debug_log` so any open Debug log window receives it live.
pub fn log_loaded_assemblies() {
    sharex_core::debug_log::write_line(&loaded_assemblies_log_line());
}

/// `AppDomain.BaseDirectory` as ShareX shows it: with a trailing path separator.
pub fn display_folder(path: &std::path::Path) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if !text.ends_with(std::path::MAIN_SEPARATOR) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

/// `DebugLogWindow` Copy all payload: trimmed text, or `None` when blank.
pub fn copy_all_payload(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_menu_order_and_upload_visibility_match_gpui() {
        assert_eq!(
            debug_menu_items(true),
            vec![
                DebugMenuItem::ShowDebugLog,
                DebugMenuItem::DisplayDiagnostics,
                DebugMenuItem::TestImageUpload,
                DebugMenuItem::TestTextUpload,
                DebugMenuItem::TestFileUpload,
                DebugMenuItem::TestUrlShortener,
                DebugMenuItem::TestUrlSharing,
            ]
        );
        assert_eq!(
            debug_menu_items(false),
            vec![
                DebugMenuItem::ShowDebugLog,
                DebugMenuItem::DisplayDiagnostics,
            ]
        );
    }

    #[test]
    fn debug_test_image_and_file_upload_use_logo_and_gpui_task_settings() {
        let logo = test_image_logo().expect("bundled ShareX logo PNG must decode");
        assert!(logo.width() > 64 && logo.height() > 64);

        let base = TaskSettings {
            use_default_after_capture_job: true,
            after_capture_job: AfterCaptureTasks::SaveImageToFile
                | AfterCaptureTasks::CopyImageToClipboard,
            use_default_destinations: true,
            image_destination: "Imgur".to_owned(),
            file_destination: "Dropbox".to_owned(),
            image_file_destination: "S3".to_owned(),
            ..TaskSettings::default()
        };

        let img_task = test_image_upload_task(base.clone(), false);
        assert!(!img_task.use_default_after_capture_job);
        assert_eq!(img_task.after_capture_job, AfterCaptureTasks::UploadImageToHost);
        assert!(img_task.use_default_destinations);
        assert_eq!(img_task.image_destination, "Imgur");

        let file_task = test_image_upload_task(base, true);
        assert!(!file_task.use_default_after_capture_job);
        assert_eq!(file_task.after_capture_job, AfterCaptureTasks::UploadImageToHost);
        assert!(!file_task.use_default_destinations);
        assert_eq!(file_task.image_destination, "FileUploader");
        assert_eq!(file_task.image_file_destination, "Dropbox");
    }

    #[test]
    fn debug_test_text_and_url_payloads_match_gpui() {
        assert_eq!(
            test_text_upload_payload(),
            tr(m::MainForm_tsmiTestTextUpload_Click_Text_upload_test)
        );
        assert_ne!(test_text_upload_payload(), "ShareX NSH test text upload");
        assert_eq!(test_url_payload(), "https://getsharex.com");
    }

    #[test]
    fn debug_log_helpers_match_gpui_formatting_and_live_subscription() {
        let line = loaded_assemblies_log_line();
        assert!(line.starts_with("Loaded assemblies:\n"));
        assert!(line.len() > "Loaded assemblies:\n".len());

        let folder = display_folder(std::path::Path::new("/tmp/sharex-startup"));
        assert!(folder.ends_with(std::path::MAIN_SEPARATOR));
        assert_eq!(display_folder(std::path::Path::new(&folder)), folder);

        assert_eq!(copy_all_payload("   \n\t "), None);
        assert_eq!(copy_all_payload("  hello\n"), Some("hello"));

        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let sub_id = {
            let mut log = sharex_core::debug_log::get();
            let (_initial, id) = log.subscribe(Box::new(move |entry| {
                let _ = tx.send(entry.to_owned());
            }));
            id
        };
        log_loaded_assemblies();
        sharex_core::debug_log::get().unsubscribe(sub_id);

        let mut received = String::new();
        while let Ok(chunk) = rx.try_recv() {
            received.push_str(&chunk);
        }
        assert!(received.contains("Loaded assemblies:\n"));
    }
}
