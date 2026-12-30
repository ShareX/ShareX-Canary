//! Debug menu helpers (`crates/sharex-app/src/menus.rs` `debug_menu`, `test_image_upload`, `WEBSITE`)
//! and pure helpers for Debug log and Display diagnostics parity.

use crate::store::AppStore;
use sharex_core::enums::AfterCaptureTasks;
use sharex_core::settings::TaskSettings;
pub(crate) use sharex_core::upload_policy::disabled_upload_message_for as upload_refusal_message;
use sharex_l10n::{main as m, tr};

/// `Links.Website`.
pub const WEBSITE: &str = "https://getsharex.com";

/// ShareX application logo PNG used for Debug test image and test file uploads.
pub const LOGO_PNG: &[u8] = include_bytes!("../assets/ShareX_Logo.png");

/// Items in the Debug flyout menu, in GPUI order (`crates/sharex-app/src/menus.rs` `debug_menu`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugMenuItem {
    ShowDebugLog,
    ShareLogs,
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
        DebugMenuItem::ShareLogs,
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

#[cfg(test)]
thread_local! {
    static TEST_DISABLE_UPLOAD_POLICY: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the `DisableUpload` system policy is active (with a thread-local test hook, matching GPUI `upload.rs`).
pub(crate) fn disable_upload_policy() -> bool {
    #[cfg(test)]
    if let Some(policy) = TEST_DISABLE_UPLOAD_POLICY.with(std::cell::Cell::get) {
        return policy;
    }
    sharex_core::sys::disable_upload_policy()
}

#[cfg(test)]
pub(crate) fn with_disable_upload_policy_for_test<R>(policy: bool, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<bool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_DISABLE_UPLOAD_POLICY.with(|c| c.set(self.0));
        }
    }
    let prev = TEST_DISABLE_UPLOAD_POLICY.with(|c| c.replace(Some(policy)));
    let _reset = Reset(prev);
    f()
}

/// Runs GPUI's `test_image_upload(as_file)` through the normal NSH capture/upload task pipeline.
pub fn run_test_image_upload(store: AppStore, as_file: bool) {
    store.active_flyout.set(None);
    if !store.ensure_upload_allowed() {
        return;
    }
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

/// Confirms uploading the Debug log after the sensitive-info prompt, rechecking DisableUpload + system policy
/// so stale confirmation prompts cannot bypass a newly enabled disable flag or policy.
pub fn confirm_debug_log_upload(store: AppStore) -> bool {
    let q = store.quick;
    q.debug_log_confirm_upload.set(false);
    if !store.ensure_upload_allowed() {
        return false;
    }
    let txt = q.debug_log_text.get_untracked();
    if txt.is_empty() {
        return false;
    }
    store.upload_text_value(txt, store.default_task_settings());
    true
}

/// Console logger sink wrapped by [`DebugForwardingLogger`] so `sharex-nsh` can pass `env_logger::Logger`
/// without duplicating `guard_record` or `debug_log` forwarding.
pub trait ConsoleLog: Send + Sync + 'static {
    fn enabled(&self, metadata: &log::Metadata) -> bool;
    fn matches(&self, record: &log::Record) -> bool;
    fn log(&self, record: &log::Record);
    fn flush(&self);
}

/// What may be logged of a record: `None` drops it, `Some` is the text to log.
/// Mirrors GPUI `crates/sharex/src/main.rs` `guard_record`: drops `suppaftp` below info, drops known
/// `libwayshot` Wayland noise, and redacts FTP `PASS` / `ACCT` lines.
pub fn guard_record(target: &str, level: log::Level, message: &str) -> Option<String> {
    if target.starts_with("suppaftp") && level > log::Level::Info {
        return None;
    }
    let is_libwayshot = target == "libwayshot_xcap"
        || target.starts_with("libwayshot_xcap::")
        || target == "libwayshot"
        || target.starts_with("libwayshot::");
    if is_libwayshot
        && matches!(level, log::Level::Error | log::Level::Warn)
        && matches!(
            message,
            "Ignoring a wl_output with version < 4."
                | "Ignoring a wl_output with version < 4"
                | "No suitable frame format found"
        )
    {
        return None;
    }
    let (prefix, line) = match message.find("OUT: ") {
        Some(i)
            if message[..i]
                .trim_start_matches(|c: char| c.is_ascii_uppercase() || c == ' ')
                .is_empty() =>
        {
            message.split_at(i + 5)
        }
        _ => ("", message),
    };
    for command in ["PASS ", "ACCT "] {
        if line.trim_start().to_ascii_uppercase().starts_with(command) {
            return Some(format!("{prefix}{command}***"));
        }
    }
    Some(message.to_string())
}

/// Whether NSH already logged this SVG warning. NSH repeats it each time it reads the same icon, several times per
/// start; the first one says all there is.
fn is_repeated_svg_warning(target: &str, message: &str) -> bool {
    use std::collections::HashSet;
    use std::sync::{LazyLock, Mutex};
    static SEEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
    if !target.starts_with("nsh_core::svg") {
        return false;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    !seen.insert(message.to_string())
}

/// Logs to the console sink and to `sharex_core::debug_log` (matching GPUI `crates/sharex/src/main.rs` `init_logger`).
pub struct DebugForwardingLogger<L>(pub L);

impl<L: ConsoleLog> log::Log for DebugForwardingLogger<L> {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        self.0.enabled(metadata)
    }

    fn log(&self, record: &log::Record) {
        if !self.0.matches(record) {
            return;
        }
        let message = record.args().to_string();
        if is_repeated_svg_warning(record.target(), &message) {
            return;
        }
        match guard_record(record.target(), record.level(), &message) {
            None => {}
            Some(text) if text == message => {
                self.0.log(record);
                sharex_core::debug_log::write_line(&sharex_core::debug_log::record_message(record));
            }
            Some(text) => {
                let args = format_args!("{text}");
                let safe = log::Record::builder()
                    .args(args)
                    .level(record.level())
                    .target(record.target())
                    .build();
                self.0.log(&safe);
                sharex_core::debug_log::write_line(&sharex_core::debug_log::record_message(&safe));
            }
        }
    }

    fn flush(&self) {
        self.0.flush();
    }
}

/// Installs the filtered console + `sharex_core::debug_log` forwarding logger.
pub fn install_logger<L: ConsoleLog>(console: L, max_level: log::LevelFilter) {
    log::set_max_level(max_level);
    if let Err(e) = log::set_boxed_logger(Box::new(DebugForwardingLogger(console))) {
        eprintln!("cannot start logging: {e}");
    }
}

/// Connects `sharex_core::debug_log` to the configured monthly log file (matching GPUI `crates/sharex-app/src/lib.rs:785`).
pub fn configure_debug_log_file(paths: &sharex_core::paths::AppPaths) {
    let Some(file) = paths.log_file() else { return };
    // Release the log lock before reporting an error through the same logger.
    let result = sharex_core::debug_log::get().set_file(&file);
    if let Err(e) = result {
        log::warn!("cannot write the log file {}: {e}", file.display());
    }
}

/// `DebugLogWindow.OnLoadedAssembliesClick`: ShareX's crates are compiled into the executable.
pub fn loaded_assemblies_log_line() -> String {
    let name = std::env::current_exe()
        .map(sharex_core::files::file_name)
        .unwrap_or_default();
    format!("Loaded assemblies:\n{name}")
}

/// Logs the loaded assemblies line so any open Debug log window receives it live.
pub fn log_loaded_assemblies() {
    let line = loaded_assemblies_log_line();
    if log::max_level() >= log::LevelFilter::Info {
        log::info!("{line}");
    } else {
        sharex_core::debug_log::write_line(&line);
    }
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

/// `GetUrlAtCaret`: the word around `offset` (between white space, without quotes, brackets, commas and semicolons
/// around it) when it is an absolute `http://` or `https://` address (matching GPUI `debug_log_window::url_at`).
pub fn url_at(text: &str, offset: usize) -> Option<&str> {
    let mut index = offset.min(text.len());
    if index == text.len() {
        index = text.char_indices().next_back()?.0;
    }
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    let start = text[..index].rfind(char::is_whitespace).map_or(0, |i| {
        i + text[i..].chars().next().map_or(1, char::len_utf8)
    });
    let end = text[index..]
        .find(char::is_whitespace)
        .map_or(text.len(), |i| index + i);
    let candidate =
        text[start..end].trim_matches(['"', '\'', '(', ')', '[', ']', '{', '}', ',', ';']);
    let lower = candidate.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!host.is_empty()).then_some(candidate)
}

/// Converts a UTF-16 code-unit offset (from `nsh_core::element::Selection`) into a UTF-8 byte offset in `text`.
pub fn utf16_offset_to_byte(text: &str, utf16_offset: u32) -> usize {
    let target = utf16_offset as usize;
    let mut units = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if units >= target {
            return byte_idx;
        }
        units += ch.len_utf16();
    }
    text.len()
}

/// Pure double-click detector for left `MouseUp` events (within 400 ms and 6 pt).
#[derive(Clone, Copy, Debug, Default)]
pub struct DoubleClickDetector {
    last: Option<(std::time::Instant, f32, f32)>,
}

impl DoubleClickDetector {
    pub fn record_left_up(&mut self, at: std::time::Instant, x: f32, y: f32) -> bool {
        let is_double = self.last.is_some_and(|(prev, px, py)| {
            at.saturating_duration_since(prev) <= std::time::Duration::from_millis(400)
                && (x - px).hypot(y - py) <= 6.0
        });
        if is_double {
            self.last = None;
            true
        } else {
            self.last = Some((at, x, y));
            false
        }
    }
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
        Self {
            x,
            y,
            width,
            height,
        }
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

/// A UI display (from `nsh_core::element::desktop::displays()`) used to map real working areas into capture pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct UiDisplay {
    pub id: u64,
    pub name: String,
    pub primary: bool,
    /// `(x, y, width, height)` in screen points.
    pub bounds: (f32, f32, f32, f32),
    /// `(x, y, width, height)` of the usable working area (`visible_bounds`) in screen points.
    pub working_area: (f32, f32, f32, f32),
    pub scale_factor: f32,
}

fn ui_display_from_nsh(d: &nsh_core::desktop::Display) -> UiDisplay {
    UiDisplay {
        id: d.id.0,
        name: d.name.clone(),
        primary: d.primary,
        bounds: (
            d.bounds.origin.x.0,
            d.bounds.origin.y.0,
            d.bounds.size.width.0,
            d.bounds.size.height.0,
        ),
        working_area: (
            d.visible_bounds.origin.x.0,
            d.visible_bounds.origin.y.0,
            d.visible_bounds.size.width.0,
            d.visible_bounds.size.height.0,
        ),
        scale_factor: d.scale_factor,
    }
}

fn match_ui_display(
    logical: (f32, f32, f32, f32),
    name: &str,
    displays: &[UiDisplay],
) -> Option<usize> {
    let (x, y, w, h) = logical;
    let near = |a: f32, b: f32| (a - b).abs() < 2.0;
    let same_size = |d: &UiDisplay| near(d.bounds.2, w) && near(d.bounds.3, h);
    if let Some(i) = displays
        .iter()
        .position(|d| same_size(d) && near(d.bounds.0, x) && near(d.bounds.1, y))
    {
        return Some(i);
    }
    let mut local = displays
        .iter()
        .enumerate()
        .filter(|(_, d)| same_size(d) && near(d.bounds.0, 0.0) && near(d.bounds.1, 0.0));
    if let (Some((i, _)), None) = (local.next(), local.next()) {
        return Some(i);
    }
    if !name.is_empty() {
        let mut by_name = displays.iter().enumerate().filter(|(_, d)| d.name == name);
        if let (Some((i, _)), None) = (by_name.next(), by_name.next()) {
            return Some(i);
        }
    }
    None
}

/// Maps captured monitors with available UI display working areas (matching GPUI `display_diagnostics_window::other_monitors`
/// and `display_other::collect`). Returns an empty list when neither capture nor UI displays are available instead of
/// inventing a fake monitor.
pub fn map_monitors_with_work_areas(
    captured: &[sharex_capture::MonitorInfo],
    ui_displays: &[UiDisplay],
    display_ids_are_capture_ids: bool,
) -> Vec<DiagMonitor> {
    if !captured.is_empty() {
        return captured
            .iter()
            .enumerate()
            .map(|(i, mon)| {
                let rect = DiagRect::new(
                    mon.bounds.x,
                    mon.bounds.y,
                    mon.bounds.width as i32,
                    mon.bounds.height as i32,
                );
                let matched = if display_ids_are_capture_ids && mon.id != 0 {
                    ui_displays.iter().position(|d| d.id == u64::from(mon.id))
                } else {
                    None
                }
                .or_else(|| match_ui_display(mon.logical, &mon.name, ui_displays));

                let working_area = matched
                    .map(|idx| &ui_displays[idx])
                    .filter(|d| d.bounds.2 > 0.0 && d.bounds.3 > 0.0)
                    .map_or(rect, |d| {
                        let (kx, ky) = (
                            rect.width as f32 / d.bounds.2,
                            rect.height as f32 / d.bounds.3,
                        );
                        let w = d.working_area;
                        DiagRect::new(
                            rect.x + ((w.0 - d.bounds.0) * kx).round() as i32,
                            rect.y + ((w.1 - d.bounds.1) * ky).round() as i32,
                            (w.2 * kx).round() as i32,
                            (w.3 * ky).round() as i32,
                        )
                    });

                DiagMonitor {
                    number: i as i32 + 1,
                    name: mon.name.clone(),
                    primary: mon.primary,
                    bounds: rect,
                    working_area,
                    scale_percent: (mon.scale_factor * 100.0).round() as i32,
                }
            })
            .collect();
    }

    // Capture returned no monitors (e.g. portal-only Wayland): fall back to real UI displays if present.
    ui_displays
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let to_rect = |r: (f32, f32, f32, f32)| {
                DiagRect::new(
                    r.0.round() as i32,
                    r.1.round() as i32,
                    r.2.round() as i32,
                    r.3.round() as i32,
                )
            };
            DiagMonitor {
                number: i as i32 + 1,
                name: d.name.clone(),
                primary: d.primary,
                bounds: to_rect(d.bounds),
                working_area: to_rect(d.working_area),
                scale_percent: (d.scale_factor.max(0.1) * 100.0).round() as i32,
            }
        })
        .collect()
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
    pub monitor_error: Option<String>,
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
    line(
        &mut out,
        "Elevated",
        if snapshot.elevated { "Yes" } else { "No" },
    );
    line(&mut out, "UI", "NSH");
    line(
        &mut out,
        "Process architecture",
        &snapshot.process_architecture,
    );
    line(&mut out, "Language", &snapshot.language);
    out.push_str(NL);

    out.push_str("Operating system");
    out.push_str(NL);
    line(&mut out, "Description", &snapshot.os_description);
    line(
        &mut out,
        "Session",
        snapshot.session.as_deref().unwrap_or("Unknown"),
    );
    line(
        &mut out,
        "Desktop",
        snapshot.desktop.as_deref().unwrap_or("Unknown"),
    );
    out.push_str(NL);

    if snapshot.monitors.is_empty() {
        out.push_str("Monitors");
        out.push_str(NL);
        line(&mut out, "Status", "Unavailable");
        if let Some(err) = snapshot.monitor_error.as_deref()
            && !err.is_empty()
        {
            line(&mut out, "Details", err);
        }
        out.push_str(NL);
    } else {
        for m in &snapshot.monitors {
            let _ = write!(
                out,
                "Monitor {}{}{NL}",
                m.number,
                if m.primary { " (primary)" } else { "" }
            );
            line(
                &mut out,
                "Name",
                if m.name.is_empty() {
                    "Unknown"
                } else {
                    &m.name
                },
            );
            line(&mut out, "Bounds", &format_diag_rect(m.bounds));
            line(&mut out, "Working area", &format_diag_rect(m.working_area));
            line(&mut out, "Scale", &format!("{}%", m.scale_percent));
            out.push_str(NL);
        }
    }

    let text = format!("{}{NL}", out.trim_end());
    DisplayDiagReport {
        monitors: snapshot.monitors.clone(),
        cursor: snapshot.cursor,
        text,
    }
}

/// Collects a live Display diagnostics report via `sharex_capture::monitors()` and `nsh_core::element::desktop::displays()`.
pub fn collect_display_diagnostics(is_headless: bool) -> DisplayDiagReport {
    let generated = chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string();
    let ui_displays: Vec<UiDisplay> = if is_headless {
        Vec::new()
    } else {
        nsh_core::element::desktop::displays()
            .iter()
            .map(ui_display_from_nsh)
            .collect()
    };
    let (captured, monitor_error) = if is_headless {
        (
            Vec::new(),
            Some("Display enumeration unavailable (headless)".to_owned()),
        )
    } else {
        match sharex_capture::monitors() {
            Ok(list) => (list, None),
            Err(e) => {
                log::warn!("listing monitors for display diagnostics failed: {e:#}");
                (Vec::new(), Some(format!("{e:#}")))
            }
        }
    };

    let monitors = map_monitors_with_work_areas(&captured, &ui_displays, cfg!(target_os = "macos"));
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
        monitor_error: if monitors.is_empty() {
            monitor_error
        } else {
            None
        },
        monitors,
        cursor: None,
    };
    build_display_diagnostics_report(&snapshot)
}

/// Writes the Display diagnostics report to `path`, adding `.txt` when a new file has no extension (matching GPUI).
pub fn write_diagnostics_report(
    path: std::path::PathBuf,
    text: &str,
) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write as _;
    let create = |p: std::path::PathBuf| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)?;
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
    fn an_svg_warning_is_logged_once() {
        let target = "nsh_core::svg::drawing";
        assert!(!is_repeated_svg_warning(target, "svg: test warning"));
        assert!(is_repeated_svg_warning(target, "svg: test warning"));
        assert!(!is_repeated_svg_warning(
            target,
            "svg: another test warning"
        ));
        assert!(!is_repeated_svg_warning(
            "sharex_nsh_app",
            "svg: test warning"
        ));
    }

    #[test]
    fn debug_menu_order_and_upload_visibility_match_gpui() {
        assert_eq!(
            debug_menu_items(true),
            vec![
                DebugMenuItem::ShowDebugLog,
                DebugMenuItem::ShareLogs,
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
                DebugMenuItem::ShareLogs,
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
        assert_eq!(
            img_task.after_capture_job,
            AfterCaptureTasks::UploadImageToHost
        );
        assert!(img_task.use_default_destinations);
        assert_eq!(img_task.image_destination, "Imgur");

        let file_task = test_image_upload_task(base, true);
        assert!(!file_task.use_default_after_capture_job);
        assert_eq!(
            file_task.after_capture_job,
            AfterCaptureTasks::UploadImageToHost
        );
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
            monitor_error: None,
            cursor: None,
        };

        let report = build_display_diagnostics_report(&snap);
        assert_eq!(report.monitors.len(), 2);
        #[cfg(windows)]
        assert!(report.text.contains("\r\n"));
        let normalized = report.text.replace("\r\n", "\n");
        assert!(normalized.starts_with("ShareX display diagnostics\n=========================="));
        assert!(normalized.contains("ShareX\n"));
        assert!(normalized.contains("Operating system\n"));
        assert!(normalized.contains("Arch Linux"));
        assert!(normalized.contains("wayland"));
        assert!(normalized.contains("Hyprland"));
        assert!(normalized.contains("Monitor 1 (primary)\n"));
        assert!(normalized.contains("(0, 0) 3840 x 2160"));
        assert!(normalized.contains("(0, 32) 3840 x 2128"));
        assert!(normalized.contains("125%"));
        assert!(normalized.contains("Monitor 2\n"));
        assert!(normalized.contains("(3840, 0) 2560 x 1440"));
        assert!(normalized.contains("100%"));

        let dir = std::env::temp_dir().join(format!("sharex-diag-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let saved = write_diagnostics_report(dir.join("report"), &report.text).unwrap();
        assert_eq!(saved.extension().and_then(|e| e.to_str()), Some("txt"));
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), report.text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_diagnostics_maps_reserved_panel_work_area_and_reports_unavailable_on_failure() {
        let captured = vec![sharex_capture::MonitorInfo {
            name: "eDP-1".to_owned(),
            primary: true,
            bounds: sharex_capture::PixelRect {
                x: 0,
                y: 0,
                width: 3840,
                height: 2160,
            },
            scale_factor: 2.0,
            logical: (0.0, 0.0, 1920.0, 1080.0),
            id: 1,
        }];
        let ui_displays = vec![UiDisplay {
            id: 1,
            name: "eDP-1".to_owned(),
            primary: true,
            bounds: (0.0, 0.0, 1920.0, 1080.0),
            // Top 28 pt reserved panel (56 px at 2x scale).
            working_area: (0.0, 28.0, 1920.0, 1052.0),
            scale_factor: 2.0,
        }];

        let mapped = map_monitors_with_work_areas(&captured, &ui_displays, false);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].bounds, DiagRect::new(0, 0, 3840, 2160));
        assert_eq!(mapped[0].working_area, DiagRect::new(0, 56, 3840, 2104));
        assert_eq!(mapped[0].scale_percent, 200);

        // Enumeration failure: neither capture nor UI displays available -> no fake 1920x1080 monitor.
        let empty = map_monitors_with_work_areas(&[], &[], false);
        assert!(empty.is_empty());

        let failed_snap = DisplayDiagSnapshot {
            generated: "2026-12-19 09:00:00 +08:00".to_owned(),
            version: "ShareX 0.4.0".to_owned(),
            build: "Debug".to_owned(),
            elevated: false,
            process_architecture: "X64".to_owned(),
            language: "English".to_owned(),
            os_description: "Arch Linux".to_owned(),
            session: Some("wayland".to_owned()),
            desktop: Some("Hyprland".to_owned()),
            monitors: empty,
            monitor_error: Some("portal denied".to_owned()),
            cursor: None,
        };
        let report = build_display_diagnostics_report(&failed_snap);
        assert!(report.monitors.is_empty());
        let normalized = report.text.replace("\r\n", "\n");
        assert!(!normalized.contains("1920 x 1080"));
        assert!(normalized.contains("Monitors\n"));
        assert!(normalized.contains("Unavailable"));
        assert!(normalized.contains("portal denied"));
    }

    #[test]
    fn guard_record_filters_suppaftp_wayshot_and_redacts_secrets() {
        assert_eq!(
            guard_record("suppaftp::sync_ftp", log::Level::Trace, "PASS hunter2"),
            None
        );
        assert_eq!(
            guard_record("suppaftp::sync_ftp", log::Level::Debug, "debug line"),
            None
        );
        assert_eq!(
            guard_record(
                "libwayshot_xcap::capturer",
                log::Level::Error,
                "Ignoring a wl_output with version < 4."
            ),
            None
        );
        assert_eq!(
            guard_record(
                "libwayshot",
                log::Level::Warn,
                "No suitable frame format found"
            ),
            None
        );
        assert_eq!(
            guard_record(
                "sharex_uploaders::ftp",
                log::Level::Info,
                "OUT: PASS s3cr3t"
            ),
            Some("OUT: PASS ***".to_owned())
        );
        assert_eq!(
            guard_record("sharex_uploaders::ftp", log::Level::Info, "ACCT myacct"),
            Some("ACCT ***".to_owned())
        );
        assert_eq!(
            guard_record("sharex_nsh_app", log::Level::Warn, "ordinary warning"),
            Some("ordinary warning".to_owned())
        );
    }

    #[test]
    fn debug_log_url_at_utf16_and_double_click_detector() {
        let line = "2026-12-19 🔔 Uploaded to (https://getsharex.com/docs?a=1), done";
        let url_start_byte = line.find("https://").unwrap();
        let utf16_pos: u32 = line[..url_start_byte + 10]
            .chars()
            .map(|c| c.len_utf16() as u32)
            .sum();
        let byte_off = utf16_offset_to_byte(line, utf16_pos);
        assert_eq!(
            url_at(line, byte_off),
            Some("https://getsharex.com/docs?a=1")
        );
        assert_eq!(
            url_at("see http://example.org/path;", 6),
            Some("http://example.org/path")
        );
        assert_eq!(url_at("file:///etc/passwd", 4), None);
        assert_eq!(url_at("javascript:alert(1)", 4), None);
        assert_eq!(url_at("plain word", 3), None);

        let t0 = std::time::Instant::now();
        let mut det = DoubleClickDetector::default();
        assert!(!det.record_left_up(t0, 100.0, 200.0));
        assert!(det.record_left_up(t0 + std::time::Duration::from_millis(150), 102.0, 201.0));
        // Third click starts a fresh pair.
        assert!(!det.record_left_up(t0 + std::time::Duration::from_millis(200), 102.0, 201.0));
        // Too far away is not a double-click.
        assert!(!det.record_left_up(t0 + std::time::Duration::from_millis(250), 150.0, 201.0));
    }

    #[test]
    fn disable_upload_setting_and_policy_block_all_five_tests_and_stale_log_confirmation() {
        use nsh_core::prelude::*;

        #[component]
        fn DisableUploadProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);

            // 1. Disabling via user setting while Debug menu & Debug log confirmation are already open.
            store.disable_upload.set(false);
            store
                .quick
                .debug_log_text
                .set("2026-12-19 test log line".to_owned());
            store.quick.debug_log_confirm_upload.set(true);

            // Toggle DisableUpload ON while windows/menus are open.
            store.disable_upload.set(true);
            assert!(store.uploads_disabled());
            assert_eq!(
                debug_menu_items(!store.uploads_disabled()),
                vec![
                    DebugMenuItem::ShowDebugLog,
                    DebugMenuItem::ShareLogs,
                    DebugMenuItem::DisplayDiagnostics,
                ]
            );

            let setting_msg = tr(m::ThisFeatureWillNotWorkWhenDisableUploadOptionIsEnabled);

            run_test_image_upload(store, false);
            assert_eq!(store.status_line.get_untracked(), setting_msg);
            assert!(store.entries.with_untracked(|e| e.is_empty()));

            run_test_text_upload(store);
            assert_eq!(store.status_line.get_untracked(), setting_msg);
            assert!(store.entries.with_untracked(|e| e.is_empty()));

            run_test_image_upload(store, true);
            assert_eq!(store.status_line.get_untracked(), setting_msg);
            assert!(store.entries.with_untracked(|e| e.is_empty()));

            run_test_url_shortener(store);
            assert_eq!(store.status_line.get_untracked(), setting_msg);

            run_test_url_sharing(store);
            assert_eq!(store.status_line.get_untracked(), setting_msg);

            // Stale Debug log confirmation prompt cannot bypass DisableUpload.
            assert!(!confirm_debug_log_upload(store));
            assert!(!store.quick.debug_log_confirm_upload.get_untracked());
            assert_eq!(store.status_line.get_untracked(), setting_msg);
            assert!(store.entries.with_untracked(|e| e.is_empty()));

            // 2. System policy DisableUpload overrides even when user setting is false.
            store.disable_upload.set(false);
            store.quick.debug_log_confirm_upload.set(true);
            let policy_msg = tr(m::YourSystemAdminDisabledTheUploadFeature);
            with_disable_upload_policy_for_test(true, || {
                assert!(store.uploads_disabled());
                assert_eq!(
                    debug_menu_items(!store.uploads_disabled()),
                    vec![
                        DebugMenuItem::ShowDebugLog,
                        DebugMenuItem::ShareLogs,
                        DebugMenuItem::DisplayDiagnostics,
                    ]
                );

                run_test_image_upload(store, false);
                assert_eq!(store.status_line.get_untracked(), policy_msg);
                run_test_text_upload(store);
                assert_eq!(store.status_line.get_untracked(), policy_msg);
                run_test_image_upload(store, true);
                assert_eq!(store.status_line.get_untracked(), policy_msg);
                run_test_url_shortener(store);
                assert_eq!(store.status_line.get_untracked(), policy_msg);
                run_test_url_sharing(store);
                assert_eq!(store.status_line.get_untracked(), policy_msg);

                assert!(!confirm_debug_log_upload(store));
                assert!(!store.quick.debug_log_confirm_upload.get_untracked());
                assert_eq!(store.status_line.get_untracked(), policy_msg);
                assert!(store.entries.with_untracked(|e| e.is_empty()));
            });

            text("disable-upload-probe-ok")
        }

        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                DisableUploadProbe,
            >()))
            .unwrap();
        app.wait_for("disable-upload-probe-ok").unwrap();
    }
}
