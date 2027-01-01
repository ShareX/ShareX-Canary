//! ShareX Uploaders & Custom Uploader (`.sxcu`) UI backed by `sharex-uploaders`.

use nsh_core::prelude::*;
use sharex_core::{AfterUploadTasks, settings::TaskSettings};
use sharex_uploaders::{
    DataKind, Destinations, Job, NoInteraction, UploadResult,
    config::UploadersConfig,
};
use std::sync::Arc;

use crate::{capture_service, store::AppStore};

/// `AdvancedSettings.AutoClearClipboard`: an upload job clears the clipboard when it
/// starts, as C# `WorkerTask.DoThreadJob` does, before the after-capture jobs copy
/// their results there. Manual uploads carry no task settings, so they never clear it.
fn should_clear_clipboard(task: Option<&TaskSettings>) -> bool {
    task.is_some_and(|task| task.advanced().auto_clear_clipboard)
}

#[cfg(test)]
thread_local! {
    static CLIPBOARD_EVENTS: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn record_clipboard_event(event: &'static str) {
    CLIPBOARD_EVENTS.with(|events| events.borrow_mut().push(event));
}

#[cfg(test)]
pub(crate) fn take_clipboard_events() -> Vec<&'static str> {
    CLIPBOARD_EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

/// Clears the clipboard for an upload job with `AutoClearClipboard` on. Callers place
/// this at the job start point for their path: captures clear before the after-capture
/// clipboard copies, file, text, shorten and share jobs clear once their input is in
/// memory. Headless mode never touches the real clipboard.
pub(crate) fn clear_clipboard_for_upload_job(task: &TaskSettings) {
    if !should_clear_clipboard(Some(task)) {
        return;
    }
    #[cfg(test)]
    record_clipboard_event("clear");
    if !crate::store_settings::headless() {
        if let Err(err) = sharex_core::clipboard::clear() {
            log::warn!("failed to clear clipboard at upload start: {err}");
        }
    }
}

/// The name a task upload is sent under, as C# `WorkerTask.UploadData` prepares it:
/// bidirectional control characters are always removed, and with
/// `FileUploadReplaceProblematicCharacters` on, every run of characters outside
/// the URL-safe set (alphanumerics and `-._~`) collapses to one underscore.
/// Manual uploads carry no task settings, so their name is sent as-is.
fn upload_file_name_for_task(task: Option<&TaskSettings>, file_name: &str) -> String {
    let Some(task) = task else {
        return file_name.to_owned();
    };
    let name: String = file_name
        .chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'))
        .collect();
    if !task.upload().file_upload_replace_problematic_characters {
        return name;
    }
    let mut replaced = String::with_capacity(name.len());
    let mut last_was_underscore = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~') {
            replaced.push(c);
            last_was_underscore = c == '_';
        } else if !last_was_underscore {
            replaced.push('_');
            last_was_underscore = true;
        }
    }
    replaced
}

/// Routes and executes an upload through `FileTypeRoutes.json` (`DestinationInstance`s + sealed secrets),
/// returning both the upload result and the resolved route destination for task/history host display.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_routed_with_resolution(
    job: &Job,
    cfg: &UploadersConfig,
    dests: &Destinations,
    task: Option<&TaskSettings>,
    kind: DataKind,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn sharex_uploaders::Interaction>,
) -> sharex_uploaders::routes::RoutedUpload {
    upload_routed_with_resolution_as(
        job,
        cfg,
        dests,
        task,
        kind,
        data,
        file_name,
        file_name,
        interaction,
    )
}

/// [`upload_routed_with_resolution`], resolving the destination from `route_file_name` while uploading
/// under `upload_file_name` so pattern-renamed uploads keep the original file's route.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_routed_with_resolution_as(
    job: &Job,
    cfg: &UploadersConfig,
    dests: &Destinations,
    task: Option<&TaskSettings>,
    kind: DataKind,
    data: Arc<[u8]>,
    route_file_name: &str,
    upload_file_name: &str,
    interaction: &Arc<dyn sharex_uploaders::Interaction>,
) -> sharex_uploaders::routes::RoutedUpload {
    let job = &with_app_settings(
        job,
        crate::store_settings::known_hosts_path(),
        crate::store_settings::job_proxy(),
    );
    let routes = crate::store_settings::open_route_store().snapshot();
    let secrets = crate::store_settings::secret_store();
    let overrides = task.map(|t| t.route_overrides.as_slice()).unwrap_or(&[]);
    let filters = task
        .and_then(|t| t.upload_settings.as_ref())
        .map(|u| u.uploader_filters.as_slice())
        .unwrap_or(&[]);
    let upload_file_name = upload_file_name_for_task(task, upload_file_name);
    let app_config = crate::store_settings::load_app_config();
    // `BufferSizePower`: C# `WorkerTask.UploadData` sets `uploader.BufferSize` from it before every upload.
    sharex_uploaders::http::set_buffer_size_power(app_config.buffer_size_power);
    let max_retry = app_config.max_upload_fail_retry;
    retry_failed_upload(
        max_retry,
        job,
        std::time::Duration::from_secs(1),
        |explicit_override| {
            sharex_uploaders::routes::upload_routed_for_task_with_secrets_as(
                job,
                cfg,
                dests,
                &routes,
                secrets.as_deref(),
                overrides,
                filters,
                explicit_override,
                kind,
                data.clone(),
                route_file_name,
                &upload_file_name,
                interaction,
            )
        },
    )
}

/// `job` with what every app upload needs from the settings: the file SFTP remembers host keys in, the one the
/// connection test and the remote storage browser use (without it every SFTP upload is refused), and the proxy
/// (without it the upload goes direct). What the caller set is kept.
fn with_app_settings(
    job: &Job,
    known_hosts: Option<std::path::PathBuf>,
    proxy: Option<sharex_uploaders::http::ProxySettings>,
) -> Job {
    Job {
        progress: job.progress.clone(),
        cancel: job.cancel.clone(),
        proxy: job.proxy.clone().or(proxy),
        known_hosts: job.known_hosts.clone().or(known_hosts),
        early_url: job.early_url.clone(),
        time_limit: job.time_limit,
    }
}

/// `MaxUploadFailRetry`: a failed upload is retried up to that many times, as C#
/// `WorkerTask` does after `DoUpload` reports an error, waiting `retry_delay`
/// (1 second in C#) before each retry and stopping once the user cancels, as C#
/// checks `!StopRequested` before each retry. The settings page limits the count
/// to 0-5, so a hand-edited or imported value is clamped to that range here. The
/// last attempt's result is the one reported. Only an upload that was actually
/// sent is retried: a broken route or a refused destination (no resolution)
/// would fail the same way, and retrying it would reopen the per-upload picker
/// the user just cancelled. A destination the user picked in that picker is
/// passed as the explicit override on retries, so the picker is asked only once
/// and the picked resolution (and its history tags) is the one returned.
fn retry_failed_upload(
    max_retry: i32,
    job: &Job,
    retry_delay: std::time::Duration,
    mut attempt: impl FnMut(
        Option<&sharex_uploaders::routes::RouteTarget>,
    ) -> sharex_uploaders::routes::RoutedUpload,
) -> sharex_uploaders::routes::RoutedUpload {
    let max_retry = max_retry.clamp(0, 5);
    let mut routed = attempt(None);
    let mut picked = picked_resolution(&routed);
    let mut retry = 0;
    while routed.result.is_error() && routed.resolution.is_some() && retry < max_retry {
        if job.is_cancelled() {
            break;
        }
        std::thread::sleep(retry_delay);
        if job.is_cancelled() {
            break;
        }
        retry += 1;
        log::info!("Upload failed. Retrying upload ({retry}/{max_retry}).");
        let target = picked.as_ref().map(|resolution| &resolution.target);
        routed = attempt(target);
        if picked.is_none() {
            picked = picked_resolution(&routed);
        }
        if let Some(resolution) = &picked {
            routed.resolution = Some(resolution.clone());
        }
    }
    routed
}

/// The resolution of an attempt the user picked a destination for, if any.
fn picked_resolution(
    routed: &sharex_uploaders::routes::RoutedUpload,
) -> Option<sharex_uploaders::routes::RouteResolution> {
    routed.resolution.clone().filter(|resolution| {
        matches!(
            resolution.source,
            sharex_uploaders::routes::RouteSource::ExplicitOverride
        )
    })
}

/// Routes and executes an upload through `FileTypeRoutes.json` (`DestinationInstance`s + sealed secrets),
/// respecting task-level route overrides and uploader filters and falling back cleanly to `Destinations`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn upload_routed(
    job: &Job,
    cfg: &UploadersConfig,
    dests: &Destinations,
    task: Option<&TaskSettings>,
    kind: DataKind,
    data: Arc<[u8]>,
    file_name: &str,
    interaction: &Arc<dyn sharex_uploaders::Interaction>,
) -> UploadResult {
    upload_routed_with_resolution(job, cfg, dests, task, kind, data, file_name, interaction).result
}

#[cfg(test)]
const SAMPLE_SXCU: &str = r#"{
  "Version": "18.0.0",
  "Name": "Example Uploader",
  "DestinationType": "ImageUploader",
  "RequestMethod": "POST",
  "RequestURL": "https://example.com/upload",
  "Body": "MultipartFormData",
  "FileFormName": "file",
  "URL": "{json:url}"
}"#;

/// Loads `UploadersConfig.json` from ShareX Canary's data directory.
pub fn load_uploaders_config() -> UploadersConfig {
    let dir = capture_service::history_db_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    sharex_core::settings::load(&dir.join("UploadersConfig.json"), None)
}

/// Saves `UploadersConfig.json` to ShareX Canary's data directory.
pub fn save_uploaders_config(cfg: &UploadersConfig) {
    if crate::store_settings::headless() {
        return;
    }
    if let Some(dir) = capture_service::history_db_path().parent() {
        let _ = std::fs::create_dir_all(dir);
        let _ = sharex_core::settings::save(cfg, &dir.join("UploadersConfig.json"), None);
    }
}

fn current_destinations(store: AppStore) -> Destinations {
    let image = store.image_dest.get_untracked();
    let text = store.text_dest.get_untracked();
    let file = store.file_dest.get_untracked();
    let url_shortener = store.shortener_dest.get_untracked();
    Destinations {
        image,
        image_file: file.clone(),
        text,
        text_file: file.clone(),
        file,
        url_shortener,
    }
}

/// One short line for the status bar and the notification. A failed request's error is a whole report (headers, response
/// text, stack trace), which belongs in the log and the task's Show errors window.
pub(crate) fn upload_error_summary(errors: &[String]) -> String {
    errors
        .iter()
        .find_map(|e| crate::destination_accounts::sanitize_status_text(e))
        .unwrap_or_else(|| sharex_l10n::tr(sharex_l10n::uploaders::Common_Unknown_error).into())
}

/// Applies `URLRegexReplace` to a manual upload result, writing the rewritten link back to
/// `result.url` before any format entry is built from it, matching the task path. Returns the
/// link to show and copy: the shortened link as returned, otherwise the rewritten result URL.
fn rewrite_manual_result_url(
    result: &mut UploadResult,
    upload: &sharex_core::settings::TaskSettingsUpload,
) -> String {
    if upload.url_regex_replace && !result.url.is_empty() {
        result.url = sharex_uploaders::url::regex_replace(
            &result.url,
            &upload.url_regex_replace_pattern,
            &upload.url_regex_replace_replacement,
        );
    }
    if !result.shortened_url.is_empty() {
        result.shortened_url.clone()
    } else {
        result.url.clone()
    }
}

fn apply_upload_result(store: AppStore, label: &str, result: UploadResult) {
    apply_manual_result(store, label, result, false);
}

/// Shorten-only jobs keep the shortener link exactly as returned, matching the task path.
fn apply_shortened_result(store: AppStore, label: &str, result: UploadResult) {
    apply_manual_result(store, label, result, true);
}

fn apply_manual_result(store: AppStore, label: &str, mut result: UploadResult, shorten_only: bool) {
    if !result.errors.is_empty() {
        let summary = upload_error_summary(&result.errors);
        store.status_line.set(format!("{label} failed: {summary}"));
        return;
    }
    // "Replace result URL using a regular expression" (`UploadSettings.URLRegexReplace`), with the default
    // task settings like the other manual upload handling. Only the result URL is rewritten, never a
    // shortened link (as in C# ShareX).
    let upload = store.default_task_settings().upload();
    let url = if shorten_only {
        if !result.shortened_url.is_empty() {
            result.shortened_url.clone()
        } else {
            result.url.clone()
        }
    } else {
        let _ = rewrite_manual_result_url(&mut result, &upload);
        // Same order as the task path: regex first, then ResultForceHTTPS on all four
        // upload result URL fields.
        if store.default_task_settings().advanced().result_force_https {
            result.force_https();
        }
        if !result.shortened_url.is_empty() {
            result.shortened_url.clone()
        } else {
            result.url.clone()
        }
    };
    if url.is_empty() {
        store.status_line.set(format!("{label} completed (no URL returned)."));
        return;
    }
    if store
        .after_upload
        .get_untracked()
        .contains(AfterUploadTasks::CopyURLToClipboard)
        && !crate::store_settings::headless()
    {
        let format = store.default_task_settings().advanced().clipboard_content_format;
        let entry = crate::store::after_upload_format_entry(None, &result, &result.shortened_url, &url);
        let text = crate::store::apply_after_upload_format(&format, &entry);
        if !text.is_empty()
            && let Err(err) = sharex_core::clipboard::copy_text(&text)
        {
            log::warn!("failed to copy upload URL to clipboard: {err}");
        }
    }
    store.status_line.set(format!("{label}: {url}"));
}

/// Uploads the most recent captured file using the configured image uploader.
pub fn upload_latest_capture(store: AppStore) {
    store.active_flyout.set(None);
    let latest_path = store
        .entries
        .with_untracked(|entries| entries.first().and_then(|e| e.path.clone()));
    let Some(path) = latest_path else {
        store.status_line.set("No captured file to upload yet.".to_owned());
        return;
    };
    if crate::store_settings::headless() {
        store.status_line.set(format!(
            "Queued upload for {path} to {}",
            store.image_dest.get_untracked()
        ));
        return;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        store.status_line.set(format!("Could not read {path}"));
        return;
    };
    let file_name = std::path::Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("capture.png")
        .to_owned();
    let cfg = load_uploaders_config();
    let dests = current_destinations(store);
    let job = Job::default();
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let result = upload_routed(
        &job,
        &cfg,
        &dests,
        None,
        DataKind::Image,
        Arc::from(bytes),
        &file_name,
        &interaction,
    );
    apply_upload_result(store, "Image upload", result);
}

/// Uploads clipboard text using the configured text uploader.
pub fn upload_clipboard_text(store: AppStore) {
    store.active_flyout.set(None);
    if crate::store_settings::headless() {
        store.status_line.set(format!(
            "Clipboard text upload target: {}",
            store.text_dest.get_untracked()
        ));
        return;
    }
    let text = arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok())
        .unwrap_or_default();
    if text.trim().is_empty() {
        store.status_line.set("Clipboard has no text to upload.".to_owned());
        return;
    }
    let cfg = load_uploaders_config();
    let dests = current_destinations(store);
    let job = Job::default();
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let bytes: Arc<[u8]> = Arc::from(text.as_bytes().to_vec());
    let result = upload_routed(
        &job,
        &cfg,
        &dests,
        None,
        DataKind::Text,
        bytes,
        "clipboard.txt",
        &interaction,
    );
    apply_upload_result(store, "Text upload", result);
}

/// Shortens a URL from the clipboard using the configured URL shortener.
pub fn shorten_clipboard_url(store: AppStore) {
    store.active_flyout.set(None);
    if crate::store_settings::headless() {
        store.status_line.set(format!(
            "URL shortener target: {}",
            store.shortener_dest.get_untracked()
        ));
        return;
    }
    let url = arboard::Clipboard::new()
        .ok()
        .and_then(|mut cb| cb.get_text().ok())
        .unwrap_or_default();
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        store
            .status_line
            .set("Clipboard does not contain an http(s) URL to shorten.".to_owned());
        return;
    }
    let cfg = load_uploaders_config();
    let dests = current_destinations(store);
    let job = crate::store_settings::network_job();
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let result = sharex_uploaders::shorten_url(&job, &cfg, &dests, url, &interaction);
    apply_shortened_result(store, "URL shortened", result);
}

/// Custom Uploader settings view (`MainView::CustomUploaderSettings`).
pub(crate) fn custom_uploader_settings_view(store: AppStore) -> impl IntoElement {
    crate::custom_uploader_settings::custom_uploader_settings_view(store)
}

#[cfg(test)]
mod tests {
    use sharex_uploaders::CustomUploaderItem;

    use super::*;

    #[test]
    fn a_failed_manual_upload_shows_the_one_line_reason() {
        use std::sync::Mutex;

        static SEEN: Mutex<String> = Mutex::new(String::new());

        #[component]
        fn UploadProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let report = format!(
                "{}\nResponse status code does not indicate success: 429 (Too Many Requests).\n\nHeaders:\nx-header: value\n",
                sharex_l10n::tr(sharex_l10n::uploaders::Uploader_Error_message)
            );
            let result = UploadResult { errors: vec![report], ..Default::default() };
            apply_upload_result(store, "Image upload", result);
            *SEEN.lock().unwrap() = store.status_line.get_untracked();
            text("upload-probe-ready")
        }

        crate::store_settings::set_headless_for_tests(true);
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<UploadProbe>())).unwrap();
        app.wait_for("upload-probe-ready").unwrap();
        assert_eq!(
            *SEEN.lock().unwrap(),
            "Image upload failed: Response status code does not indicate success: 429 (Too Many Requests)."
        );
    }

    #[test]
    fn an_upload_applies_the_buffer_size_setting() {
        crate::store_settings::set_headless_for_tests(true);
        // Headless, the settings are the defaults: buffer size power 5, 32 KiB.
        sharex_uploaders::http::set_buffer_size_power(0);
        // Cancelled, and for a destination nobody has signed in to, so that nothing is sent.
        let job = Job::default();
        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let dropbox = || "Dropbox".to_string();
        let dests = Destinations {
            image: dropbox(),
            image_file: dropbox(),
            text: dropbox(),
            text_file: dropbox(),
            file: dropbox(),
            url_shortener: String::new(),
        };
        let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
        let routed = upload_routed_with_resolution_as(
            &job,
            &UploadersConfig::default(),
            &dests,
            None,
            DataKind::File,
            Arc::from(&b"x"[..]),
            "buffer-size.bin",
            "buffer-size.bin",
            &interaction,
        );
        assert!(routed.result.is_error());
        assert_eq!(sharex_uploaders::http::buffer_size(), 32 * 1024);
    }

    #[test]
    fn auto_clear_clipboard_needs_the_setting() {
        let mut task = TaskSettings::default();
        assert!(!should_clear_clipboard(None));
        assert!(!should_clear_clipboard(Some(&task)));
        task.advanced_settings = Some(sharex_core::settings::TaskSettingsAdvanced {
            auto_clear_clipboard: true,
            ..Default::default()
        });
        assert!(should_clear_clipboard(Some(&task)));
    }

    #[test]
    fn manual_format_entry_sees_the_regex_rewritten_url() {
        let mut upload = sharex_core::settings::TaskSettingsUpload::default();
        upload.url_regex_replace = true;
        let mut result = UploadResult {
            url: "http://example.com/shot.png".into(),
            ..Default::default()
        };
        let url = rewrite_manual_result_url(&mut result, &upload);
        assert_eq!(url, "https://example.com/shot.png");
        assert_eq!(result.url, "https://example.com/shot.png");
        // $url, $result and an empty format all expand from the rewritten link.
        let entry = crate::store::after_upload_format_entry(None, &result, &result.shortened_url, &url);
        assert_eq!(crate::store::apply_after_upload_format("$url", &entry), url);
        assert_eq!(crate::store::apply_after_upload_format("$result", &entry), url);
        assert_eq!(crate::store::apply_after_upload_format("", &entry), url);
    }

    #[test]
    fn problematic_characters_are_replaced_only_with_the_setting() {
        let mut task = TaskSettings::default();
        // Bidi controls are removed for task uploads even with the setting off.
        assert_eq!(
            upload_file_name_for_task(Some(&task), "shot\u{202e} name #1.png"),
            "shot name #1.png"
        );
        // Manual uploads keep the name as-is.
        assert_eq!(
            upload_file_name_for_task(None, "shot\u{202e} name.png"),
            "shot\u{202e} name.png"
        );
        task.upload_settings = Some(sharex_core::settings::TaskSettingsUpload {
            file_upload_replace_problematic_characters: true,
            ..Default::default()
        });
        // A run of problematic characters collapses to one underscore, and a
        // literal underscore before the run absorbs it, as in C#.
        assert_eq!(
            upload_file_name_for_task(Some(&task), "my shot #1 (final).png"),
            "my_shot_1_final_.png"
        );
        assert_eq!(
            upload_file_name_for_task(Some(&task), "a_#b c.png"),
            "a_b_c.png"
        );
        assert_eq!(
            upload_file_name_for_task(Some(&task), "plain-name_1.2~x.png"),
            "plain-name_1.2~x.png"
        );
    }

    #[test]
    fn a_failed_upload_is_retried_up_to_the_configured_limit() {
        use std::cell::Cell;

        let routed = |result: UploadResult| sharex_uploaders::routes::RoutedUpload {
            result,
            resolution: Some(sharex_uploaders::routes::RouteResolution {
                target: sharex_uploaders::routes::RouteTarget::CustomUploader {
                    name: "Example".into(),
                    index: 0,
                    destination_type: sharex_uploaders::CustomUploaderDestinationType::ImageUploader,
                },
                source: sharex_uploaders::routes::RouteSource::ExplicitOverride,
                rule_description: String::new(),
                route_name: None,
                instance_id: None,
            }),
        };
        // Fails twice, then succeeds: with a limit of 2 the success is reported.
        let attempts = Cell::new(0);
        let job = Job::default();
        let result = retry_failed_upload(2, &job, std::time::Duration::ZERO, |_| {
            attempts.set(attempts.get() + 1);
            if attempts.get() < 3 {
                routed(UploadResult::error("boom"))
            } else {
                routed(UploadResult {
                    url: "https://example.com/shot.png".into(),
                    is_success: true,
                    ..Default::default()
                })
            }
        });
        assert_eq!(attempts.get(), 3);
        assert_eq!(result.result.url, "https://example.com/shot.png");
        // A limit of 0 or less never retries.
        for limit in [0, -1] {
            let attempts = Cell::new(0);
            let result = retry_failed_upload(limit, &job, std::time::Duration::ZERO, |_| {
                attempts.set(attempts.get() + 1);
                routed(UploadResult::error("boom"))
            });
            assert_eq!(attempts.get(), 1);
            assert!(result.result.is_error());
        }
        // A success on the first attempt is not retried.
        let attempts = Cell::new(0);
        let result = retry_failed_upload(5, &job, std::time::Duration::ZERO, |_| {
            attempts.set(attempts.get() + 1);
            routed(UploadResult {
                url: "https://example.com/shot.png".into(),
                is_success: true,
                ..Default::default()
            })
        });
        assert_eq!(attempts.get(), 1);
        assert!(!result.result.is_error());
        // A refused destination (nothing sent) is not retried.
        let attempts = Cell::new(0);
        let result = retry_failed_upload(5, &job, std::time::Duration::ZERO, |_| {
            attempts.set(attempts.get() + 1);
            sharex_uploaders::routes::RoutedUpload {
                result: UploadResult::error("refused"),
                resolution: None,
            }
        });
        assert_eq!(attempts.get(), 1);
        assert!(result.result.is_error());
    }

    #[test]
    fn upload_retries_stop_on_cancel_and_keep_the_picked_destination() {
        use std::cell::Cell;

        let resolution = |route_name: Option<&str>| sharex_uploaders::routes::RouteResolution {
            target: sharex_uploaders::routes::RouteTarget::CustomUploader {
                name: "Example".into(),
                index: 0,
                destination_type: sharex_uploaders::CustomUploaderDestinationType::ImageUploader,
            },
            source: sharex_uploaders::routes::RouteSource::ExplicitOverride,
            rule_description: String::new(),
            route_name: route_name.map(str::to_owned),
            instance_id: None,
        };
        let failed = |route_name: Option<&str>| sharex_uploaders::routes::RoutedUpload {
            result: UploadResult::error("boom"),
            resolution: Some(resolution(route_name)),
        };

        // The first attempt fails and the user pressed Stop during it: no retry,
        // and the failed result is kept.
        let job = Job::default();
        let attempts = Cell::new(0);
        let result = retry_failed_upload(5, &job, std::time::Duration::ZERO, |_| {
            attempts.set(attempts.get() + 1);
            job.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            failed(None)
        });
        assert_eq!(attempts.get(), 1);
        assert!(result.result.is_error());

        // The destination picked on the first attempt is passed as the explicit
        // override on retries, so the picker is asked only once, and the first
        // attempt's resolution is the one returned.
        let job = Job::default();
        let attempts = Cell::new(0);
        let picker_asks = Cell::new(0);
        let result = retry_failed_upload(2, &job, std::time::Duration::ZERO, |explicit| {
            attempts.set(attempts.get() + 1);
            if explicit.is_none() {
                picker_asks.set(picker_asks.get() + 1);
                failed(Some("picked-route"))
            } else {
                assert_eq!(explicit.unwrap().display_name(), "Example");
                failed(None)
            }
        });
        assert_eq!(attempts.get(), 3);
        assert_eq!(picker_asks.get(), 1);
        assert_eq!(
            result.resolution.unwrap().route_name.as_deref(),
            Some("picked-route")
        );

        // A hand-edited limit above the settings page range is clamped to 5.
        let job = Job::default();
        let attempts = Cell::new(0);
        let result = retry_failed_upload(99, &job, std::time::Duration::ZERO, |_| {
            attempts.set(attempts.get() + 1);
            failed(None)
        });
        assert_eq!(attempts.get(), 6);
        assert!(result.result.is_error());

        // Each retry waits the given delay first.
        let job = Job::default();
        let started = std::time::Instant::now();
        let attempts = Cell::new(0);
        let _ = retry_failed_upload(1, &job, std::time::Duration::from_millis(30), |_| {
            attempts.set(attempts.get() + 1);
            failed(None)
        });
        assert_eq!(attempts.get(), 2);
        assert!(started.elapsed() >= std::time::Duration::from_millis(30));
    }

    #[test]
    fn an_upload_job_gets_the_known_hosts_file_sftp_needs() {
        let job = Job::default();
        let with = with_app_settings(&job, Some("/settings/known_hosts".into()), None);
        assert_eq!(with.known_hosts, Some("/settings/known_hosts".into()));
        // The same cancel flag, so Stop still reaches the transfer.
        job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(with.is_cancelled());
        // Sandboxed: no file, and SFTP stays refused.
        assert_eq!(with_app_settings(&Job::default(), None, None).known_hosts, None);
    }

    #[test]
    fn an_upload_job_goes_through_the_manual_proxy_from_the_settings() {
        use std::io::{BufRead, BufReader, Write};

        let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = proxy.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut stream, _) = proxy.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            request
        });
        let config: sharex_core::settings::ApplicationConfig = serde_json::from_value(serde_json::json!({
            "ProxySettings": { "ProxyMethod": "Manual", "Host": "127.0.0.1", "Port": port }
        }))
        .unwrap();
        let job = with_app_settings(&Job::default(), None, crate::store_settings::proxy_from(&config));
        // A name that never resolves: only the proxy can answer for it.
        let body = sharex_uploaders::http::download_bytes(&job, "http://upload.invalid/file", 16).unwrap();
        assert_eq!(body, b"ok");
        assert!(seen.join().unwrap().starts_with("GET http://upload.invalid/file "));
    }

    #[test]
    fn sample_sxcu_parses_cleanly() {
        let item = CustomUploaderItem::from_json(SAMPLE_SXCU).expect("sample sxcu parses");
        assert_eq!(item.name, "Example Uploader");
        assert_eq!(item.request_url, "https://example.com/upload");
    }
}
