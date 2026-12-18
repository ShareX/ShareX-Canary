//! ShareX Uploaders & Custom Uploader (`.sxcu`) UI backed by `sharex-uploaders`.

use nsh_base::input;
use nsh_core::{geometry::px, prelude::*};
use sharex_core::AfterUploadTasks;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, action_button, card, section_heading};
use sharex_uploaders::{
    DataKind, Destinations, Job, NoInteraction, UploadResult,
    config::UploadersConfig,
    custom::CustomUploaderItem,
};
use std::sync::Arc;

use crate::{capture_service, store::AppStore};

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
    if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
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

fn apply_upload_result(store: AppStore, label: &str, result: UploadResult) {
    if !result.errors.is_empty() {
        let msg = result.errors.join("; ");
        store.status_line.set(format!("{label} failed: {msg}"));
        return;
    }
    let url = if !result.shortened_url.is_empty() {
        result.shortened_url.clone()
    } else {
        result.url.clone()
    };
    if url.is_empty() {
        store.status_line.set(format!("{label} completed (no URL returned)."));
        return;
    }
    if store
        .after_upload
        .get_untracked()
        .contains(AfterUploadTasks::CopyURLToClipboard)
        && std::env::var_os("SHAREX_NSH_HEADLESS").is_none()
        && let Ok(mut cb) = arboard::Clipboard::new()
    {
        let _ = cb.set_text(url.clone());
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
    if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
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
    let result = sharex_uploaders::upload(
        &job,
        &cfg,
        &dests,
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
    if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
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
    let result = sharex_uploaders::upload(
        &job,
        &cfg,
        &dests,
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
    if std::env::var_os("SHAREX_NSH_HEADLESS").is_some() {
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
    let job = Job::default();
    let interaction: Arc<dyn sharex_uploaders::Interaction> = Arc::new(NoInteraction);
    let result = sharex_uploaders::shorten_url(&job, &cfg, &dests, url, &interaction);
    apply_upload_result(store, "URL shortened", result);
}

/// Custom Uploader (`.sxcu`) editor & validator view.
pub(crate) fn custom_uploader_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let draft_json = signal(SAMPLE_SXCU.to_owned());
    let validation = signal("Paste or edit a .sxcu JSON definition and click Validate.".to_owned());
    let saved_names = signal(
        load_uploaders_config()
            .custom_uploaders_list
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>(),
    );

    scroll().flex_1().child(
        view()
            .gap_4()
            .child(section_heading(t, tr(m::MainMenuBuilder_CustomUploaderSettings)))
            .child(
                card(t)
                    .child(section_heading(t, "Custom Uploader (.sxcu) Editor"))
                    .child(
                        input()
                            .value(move || draft_json.get())
                            .on_change(move |v: &str| draft_json.set(v.to_owned()))
                            .multiline(true)
                            .h(px(210.0))
                            .p_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_color(move || t.text()),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap_2()
                            .child(action_button(t, "Validate .sxcu", ActionVariant::Secondary, move || {
                                let raw = draft_json.get_untracked();
                                match CustomUploaderItem::from_json(&raw) {
                                    Ok(item) => {
                                        validation.set(format!(
                                            "Valid .sxcu: '{}' ({:?} {})",
                                            item.name, item.request_method, item.request_url
                                        ));
                                    }
                                    Err(err) => {
                                        validation.set(format!("Invalid .sxcu JSON: {err}"));
                                    }
                                }
                            }))
                            .child(action_button(t, "Add to UploadersConfig", ActionVariant::Primary, move || {
                                let raw = draft_json.get_untracked();
                                match CustomUploaderItem::from_json(&raw) {
                                    Ok(item) => {
                                        let name = item.name.clone();
                                        let mut cfg = load_uploaders_config();
                                        cfg.custom_uploaders_list.push(item);
                                        save_uploaders_config(&cfg);
                                        saved_names.set(
                                            cfg.custom_uploaders_list
                                                .iter()
                                                .map(|c| c.name.clone())
                                                .collect(),
                                        );
                                        validation.set(format!("Saved custom uploader '{name}'."));
                                    }
                                    Err(err) => {
                                        validation.set(format!("Cannot save — invalid .sxcu: {err}"));
                                    }
                                }
                            })),
                    )
                    .child(
                        text(move || validation.get())
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    ),
            )
            .child(
                card(t)
                    .child(section_heading(t, move || {
                        format!("Saved Custom Uploaders ({})", saved_names.with(Vec::len))
                    }))
                    .child(
                        text(move || {
                            saved_names.with(|names| {
                                if names.is_empty() {
                                    "None saved yet — validate and add one above.".to_owned()
                                } else {
                                    names.join("\n")
                                }
                            })
                        })
                        .text_size(px(12.0))
                        .text_color(move || t.text()),
                    ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_sxcu_parses_cleanly() {
        let item = CustomUploaderItem::from_json(SAMPLE_SXCU).expect("sample sxcu parses");
        assert_eq!(item.name, "Example Uploader");
        assert_eq!(item.request_url, "https://example.com/upload");
    }
}
