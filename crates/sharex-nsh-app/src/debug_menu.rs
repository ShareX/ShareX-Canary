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

/// Rectangle in desktop pixels for Display diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiagRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl DiagRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }

    pub fn right(self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(self) -> i32 {
        self.y + self.height
    }
}

/// One monitor in the Display diagnostics report and layout diagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagMonitor {
    pub number: i32,
    pub name: String,
    pub primary: bool,
    pub bounds: DiagRect,
    pub working_area: DiagRect,
    pub scale_percent: i32,
}

/// Pure input snapshot for `build_display_diagnostics_report`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayDiagSnapshot {
    pub generated: String,
    pub version: String,
    pub build: String,
    pub elevated: bool,
    pub process_architecture: String,
    pub language: String,
    pub os_description: String,
    pub session: Option<String>,
    pub desktop: Option<String>,
    pub monitors: Vec<DiagMonitor>,
    pub cursor: Option<(i32, i32)>,
}

/// Formatted Display diagnostics report and monitors to render in the layout diagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayDiagReport {
    pub monitors: Vec<DiagMonitor>,
    pub cursor: Option<(i32, i32)>,
    pub text: String,
}

fn diag_arch_name(arch: &str) -> String {
    match arch {
        "x86_64" => "X64".to_owned(),
        "aarch64" => "Arm64".to_owned(),
        "x86" => "X86".to_owned(),
        other => other.to_owned(),
    }
}

/// Extracts `PRETTY_NAME` from Linux `/etc/os-release` text (matching GPUI `display_diagnostics::pretty_name`).
pub fn os_pretty_name(os_release: &str) -> Option<String> {
    for line in os_release.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("PRETTY_NAME=") {
            let value = rest.trim().trim_matches('"').trim_matches('\'').trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn current_os_description() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/etc/os-release")
        && let Some(name) = os_pretty_name(&text)
    {
        return name;
    }
    format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

fn is_elevated() -> bool {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        // SAFETY: `geteuid` is a POSIX libc function with no arguments or preconditions.
        unsafe { geteuid() == 0 }
    }
    #[cfg(not(unix))]
    false
}

/// Formats a rectangle the same way GPUI `display_diagnostics::format_rect` does: `(x, y) w x h`.
pub fn format_diag_rect(r: DiagRect) -> String {
    format!("({}, {}) {} x {}", r.x, r.y, r.width, r.height)
}

/// Builds the plain-text Display diagnostics report matching GPUI `display_diagnostics::build_other`.
pub fn build_display_diagnostics_report(snapshot: &DisplayDiagSnapshot) -> DisplayDiagReport {
    use std::fmt::Write as _;

    const LABEL_WIDTH: usize = 30;
    #[cfg(windows)]
    const NL: &str = "\r\n";
    #[cfg(not(windows))]
    const NL: &str = "\n";

    let mut out = String::new();
    let line = |buf: &mut String, label: &str, value: &str| {
        let _ = write!(buf, "  {:<LABEL_WIDTH$}{value}{NL}", format!("{label}:"));
    };

    out.push_str("ShareX display diagnostics");
    out.push_str(NL);
    out.push_str(&"=".repeat(26));
    out.push_str(NL);
    line(&mut out, "Generated", &snapshot.generated);
    out.push_str(NL);

    out.push_str("ShareX");
    out.push_str(NL);
    line(&mut out, "Version", &snapshot.version);
    line(&mut out, "Build", &snapshot.build);
    line(&mut out, "Elevated", if snapshot.elevated { "Yes" } else { "No" });
    line(&mut out, "UI", "NSH");
    line(&mut out, "Process architecture", &snapshot.process_architecture);
    line(&mut out, "Language", &snapshot.language);
    out.push_str(NL);

    out.push_str("Operating system");
    out.push_str(NL);
    line(&mut out, "Description", &snapshot.os_description);
    line(&mut out, "Session", snapshot.session.as_deref().unwrap_or("Unknown"));
    line(&mut out, "Desktop", snapshot.desktop.as_deref().unwrap_or("Unknown"));
    out.push_str(NL);

    for m in &snapshot.monitors {
        let _ = write!(
            out,
            "Monitor {}{}{NL}",
            m.number,
            if m.primary { " (primary)" } else { "" }
        );
        line(&mut out, "Name", if m.name.is_empty() { "Unknown" } else { &m.name });
        line(&mut out, "Bounds", &format_diag_rect(m.bounds));
        line(&mut out, "Working area", &format_diag_rect(m.working_area));
        line(&mut out, "Scale", &format!("{}%", m.scale_percent));
        out.push_str(NL);
    }

    let text = format!("{}{NL}", out.trim_end());
    DisplayDiagReport {
        monitors: snapshot.monitors.clone(),
        cursor: snapshot.cursor,
        text,
    }
}

/// Collects a live Display diagnostics report via `sharex_capture::monitors()` (matching GPUI).
pub fn collect_display_diagnostics(is_headless: bool) -> DisplayDiagReport {
    let generated = chrono::Local::now().format("%Y-%m-%d %H:%M:%S %:z").to_string();
    let captured = if is_headless {
        Vec::new()
    } else {
        sharex_capture::monitors().unwrap_or_else(|e| {
            log::warn!("listing monitors for display diagnostics failed: {e:#}");
            Vec::new()
        })
    };

    let mut monitors: Vec<DiagMonitor> = captured
        .iter()
        .enumerate()
        .map(|(i, mon)| {
            let bounds = DiagRect::new(
                mon.bounds.x,
                mon.bounds.y,
                mon.bounds.width as i32,
                mon.bounds.height as i32,
            );
            DiagMonitor {
                number: i as i32 + 1,
                name: mon.name.clone(),
                primary: mon.primary,
                bounds,
                working_area: bounds,
                scale_percent: (mon.scale_factor * 100.0).round() as i32,
            }
        })
        .collect();

    if monitors.is_empty() {
        let fallback = DiagRect::new(0, 0, 1920, 1080);
        monitors.push(DiagMonitor {
            number: 1,
            name: "Primary".to_owned(),
            primary: true,
            bounds: fallback,
            working_area: fallback,
            scale_percent: 100,
        });
    }

    let language = sharex_l10n::language().to_owned();

    let snapshot = DisplayDiagSnapshot {
        generated,
        version: format!("ShareX {}", env!("CARGO_PKG_VERSION")),
        build: if cfg!(debug_assertions) {
            "Debug".to_owned()
        } else {
            "Release".to_owned()
        },
        elevated: is_elevated(),
        process_architecture: diag_arch_name(std::env::consts::ARCH),
        language,
        os_description: current_os_description(),
        session: std::env::var("XDG_SESSION_TYPE").ok(),
        desktop: std::env::var("XDG_CURRENT_DESKTOP").ok(),
        monitors,
        cursor: None,
    };
    build_display_diagnostics_report(&snapshot)
}

/// Writes the Display diagnostics report to `path`, adding `.txt` when a new file has no extension (matching GPUI).
pub fn write_diagnostics_report(path: std::path::PathBuf, text: &str) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write as _;
    let create = |p: std::path::PathBuf| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&p)?;
        file.write_all(text.as_bytes()).map(|()| p)
    };
    if path.extension().is_none() && !path.exists() {
        return match create(path.with_extension("txt")) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => create(path),
            result => result,
        };
    }
    std::fs::write(&path, text).map(|()| path)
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

    #[test]
    fn display_diagnostics_report_matches_gpui_sections_and_save_extension() {
        assert_eq!(
            os_pretty_name("NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\n"),
            Some("Arch Linux".to_owned())
        );

        let snap = DisplayDiagSnapshot {
            generated: "2026-12-19 08:45:00 +08:00".to_owned(),
            version: "ShareX 0.4.0".to_owned(),
            build: "Debug".to_owned(),
            elevated: false,
            process_architecture: "X64".to_owned(),
            language: "English".to_owned(),
            os_description: "Arch Linux".to_owned(),
            session: Some("wayland".to_owned()),
            desktop: Some("Hyprland".to_owned()),
            monitors: vec![
                DiagMonitor {
                    number: 1,
                    name: "eDP-1".to_owned(),
                    primary: true,
                    bounds: DiagRect::new(0, 0, 3840, 2160),
                    working_area: DiagRect::new(0, 32, 3840, 2128),
                    scale_percent: 125,
                },
                DiagMonitor {
                    number: 2,
                    name: "DP-1".to_owned(),
                    primary: false,
                    bounds: DiagRect::new(3840, 0, 2560, 1440),
                    working_area: DiagRect::new(3840, 0, 2560, 1440),
                    scale_percent: 100,
                },
            ],
            cursor: None,
        };

        let report = build_display_diagnostics_report(&snap);
        assert_eq!(report.monitors.len(), 2);
        assert!(report.text.starts_with("ShareX display diagnostics\n=========================="));
        assert!(report.text.contains("ShareX\n"));
        assert!(report.text.contains("Operating system\n"));
        assert!(report.text.contains("Arch Linux"));
        assert!(report.text.contains("wayland"));
        assert!(report.text.contains("Hyprland"));
        assert!(report.text.contains("Monitor 1 (primary)\n"));
        assert!(report.text.contains("(0, 0) 3840 x 2160"));
        assert!(report.text.contains("(0, 32) 3840 x 2128"));
        assert!(report.text.contains("125%"));
        assert!(report.text.contains("Monitor 2\n"));
        assert!(report.text.contains("(3840, 0) 2560 x 1440"));
        assert!(report.text.contains("100%"));

        let dir = std::env::temp_dir().join(format!("sharex-diag-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let saved = write_diagnostics_report(dir.join("report"), &report.text).unwrap();
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("txt"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), report.text);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
