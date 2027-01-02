//! `SettingManager.ApplicationConfigBackwardCompatibilityTasks` and `HotkeysConfigBackwardCompatibilityTasks`: what
//! ShareX changes in the settings it has just loaded, for the `DisableUpload` policy and for settings an older ShareX
//! saved.

use super::{ApplicationConfig, HotkeysConfig, OcrOptions, ScrollingCaptureOptions, TaskSettings, SHAREX_VERSION};
use crate::enums::{AfterCaptureTasks, UpdateChannel};
use std::cmp::Ordering;

/// `Helpers.CompareVersion`: `a.b.c.d` versions compared part by part, a missing or unreadable part counting as 0.
pub fn compare_version(a: &str, b: &str) -> Ordering {
    let parse = |v: &str| v.split('.').map(|p| p.trim().parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let (a, b) = (parse(a), parse(b));
    (0..a.len().max(b.len())).map(|i| a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

/// `SettingsBase.IsUpgradeFrom`: the settings were saved by a ShareX older than this one (`IsUpgrade`), at `version`
/// or before. Settings with no `ApplicationVersion` are a first run, not an upgrade.
pub fn is_upgrade_from(saved_version: &str, version: &str) -> bool {
    !saved_version.is_empty() && compare_version(saved_version, SHAREX_VERSION).is_lt() && compare_version(saved_version, version).is_le()
}

/// Previous default `OCROptions_Google_Translate` labels across all shipped locales.
const OLD_GOOGLE_TRANSLATE_LABELS: &[&str] = &[
    "ترجمة Google",
    "Překladač Google",
    "Google Translate",
    "Google Übersetzer",
    "Traductor de Google",
    "مترجم Google",
    "Google Traduction",
    "Google תרגום",
    "Google अनुवाद",
    "Google Fordító",
    "Google Terjemahan",
    "Google Traduttore",
    "Google 翻訳",
    "Google 번역",
    "Google Vertalen",
    "Tłumacz Google",
    "Google Tradutor",
    "Traducere Google",
    "Google Переводчик",
    "Google Översätt",
    "Google แปลภาษา",
    "Google Çeviri",
    "Google Перекладач",
    "Google Dịch",
    "Google 翻译",
];

/// Renames a saved default Google Translate OCR service link when its URL matches
/// [`OcrOptions::GOOGLE_TRANSLATE_URL`] and its name is one of the previous default labels.
/// Leaves custom names, custom URLs, ordering, and selection untouched.
pub fn upgrade_ocr_service_links(task: &mut TaskSettings) {
    let Some(capture) = task.capture_settings.as_mut() else { return };
    let new_label = sharex_l10n::tr(sharex_l10n::tools::OCROptions_Google_Translate);
    for link in &mut capture.ocr_options.service_links {
        if link.url == OcrOptions::GOOGLE_TRANSLATE_URL && OLD_GOOGLE_TRANSLATE_LABELS.contains(&link.name.as_str()) {
            link.name = new_label.to_owned();
        }
    }
}

/// Turns `ShowMostRecentTaskFirst` on in settings saved before the task list followed it: it used to default to off
/// and do nothing, so a saved "off" was not a choice. Settings saved since then keep theirs.
pub fn upgrade_task_order(config: &mut ApplicationConfig) {
    if !config.task_order_upgraded {
        config.show_most_recent_task_first = true;
        config.task_order_upgraded = true;
    }
}

/// `ApplicationConfigBackwardCompatibilityTasks`. `upload_disabled` is the `DisableUpload` system policy
/// (`SystemOptions.DisableUpload`); the upgrades follow the settings' own `ApplicationVersion`.
pub fn application_config(config: &mut ApplicationConfig, upload_disabled: bool) {
    if upload_disabled {
        config.default_task_settings.after_capture_job.set(AfterCaptureTasks::UploadImageToHost, false);
    }
    // 14.1.2 turned on `OverrideCLIPath` for a 32-bit system with an FFmpeg path; this port runs on 64-bit only.
    let saved = config.application_version.clone();
    if is_upgrade_from(&saved, "15.0.1") {
        upgrade_capture_from_15_0_1(&mut config.default_task_settings);
    }
    if is_upgrade_from(&saved, "16.0.2") && config.other_bool("CheckPreReleaseUpdates", false) {
        config.update_channel = UpdateChannel::PreRelease;
    }
    upgrade_ocr_service_links(&mut config.default_task_settings);
}

/// `HotkeysConfigBackwardCompatibilityTasks`, for settings whose application settings were saved by
/// `application_version` (it checks `Settings.IsUpgradeFrom`, not the hotkey file's own version).
pub fn hotkeys_config(hotkeys: &mut HotkeysConfig, application_version: &str, upload_disabled: bool) {
    for task in hotkeys.hotkeys.iter_mut().map(|h| &mut h.task_settings) {
        if upload_disabled {
            task.after_capture_job.set(AfterCaptureTasks::UploadImageToHost, false);
        }
        if is_upgrade_from(application_version, "15.0.1") {
            upgrade_capture_from_15_0_1(task);
        }
        upgrade_ocr_service_links(task);
    }
}

/// 15.0.1: the scrolling capture options start again from their defaults, and the old FFmpeg source names become
/// device values (`FFmpegOptions.FixSources`). Task settings that use the defaults have no capture settings to change.
fn upgrade_capture_from_15_0_1(task: &mut TaskSettings) {
    if let Some(capture) = task.capture_settings.as_mut() {
        capture.scrolling_capture_options = ScrollingCaptureOptions::default();
        capture.ffmpeg_options.fix_sources();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{FFmpegOptions, HotkeySettings, TaskSettingsCapture};

    #[test]
    fn versions_compare_part_by_part() {
        assert_eq!(compare_version("15.0.1", "15.0.1"), Ordering::Equal);
        assert_eq!(compare_version("15.0", "15.0.0.0"), Ordering::Equal);
        assert_eq!(compare_version("9.9.9", "15.0.1"), Ordering::Less);
        assert_eq!(compare_version("16.0.10", "16.0.2"), Ordering::Greater);
    }

    #[test]
    fn an_upgrade_needs_an_older_saved_version() {
        assert!(is_upgrade_from("15.0.0", "15.0.1"));
        assert!(is_upgrade_from("15.0.1", "15.0.1"));
        assert!(!is_upgrade_from("15.0.2", "15.0.1"));
        // A first run, and settings from this version or a newer one, are not upgrades.
        assert!(!is_upgrade_from("", "15.0.1"));
        assert!(!is_upgrade_from(SHAREX_VERSION, "99.0.0"));
        assert!(!is_upgrade_from("99.0.0", "99.0.0"));
    }

    fn old_capture() -> TaskSettingsCapture {
        let mut capture = TaskSettingsCapture::default();
        capture.scrolling_capture_options.scroll_amount = 9;
        capture.ffmpeg_options.video_source = "GDI grab".into();
        capture.ffmpeg_options.audio_source = "None".into();
        capture
    }

    #[test]
    fn settings_from_15_0_1_reset_scrolling_capture_and_fix_the_sources() {
        let mut config = ApplicationConfig { application_version: "15.0.1".into(), ..Default::default() };
        config.default_task_settings.capture_settings = Some(old_capture());
        application_config(&mut config, false);
        let capture = config.default_task_settings.capture_settings.as_ref().unwrap();
        assert_eq!(capture.scrolling_capture_options, ScrollingCaptureOptions::default());
        assert_eq!(capture.ffmpeg_options.video_source, FFmpegOptions::DEVICE_GDI_GRAB);
        assert_eq!(capture.ffmpeg_options.audio_source, FFmpegOptions::DEVICE_NONE);

        let mut hotkey = HotkeySettings::default();
        hotkey.task_settings.capture_settings = Some(old_capture());
        let mut hotkeys = HotkeysConfig { hotkeys: vec![hotkey], ..Default::default() };
        hotkeys_config(&mut hotkeys, "14.0.0", false);
        assert_eq!(hotkeys.hotkeys[0].task_settings.capture_settings.as_ref().unwrap().scrolling_capture_options.scroll_amount, ScrollingCaptureOptions::default().scroll_amount);

        // Newer settings keep theirs.
        let mut config = ApplicationConfig { application_version: "15.0.2".into(), ..Default::default() };
        config.default_task_settings.capture_settings = Some(old_capture());
        application_config(&mut config, false);
        let capture = config.default_task_settings.capture_settings.as_ref().unwrap();
        assert_eq!(capture.scrolling_capture_options.scroll_amount, 9);
        assert_eq!(capture.ffmpeg_options.video_source, "GDI grab");
    }

    #[test]
    fn an_ignored_task_order_becomes_newest_first_once() {
        for saved in [r#"{"ShowMostRecentTaskFirst":false}"#, "{}"] {
            let mut config: ApplicationConfig = serde_json::from_str(saved).unwrap();
            upgrade_task_order(&mut config);
            assert!(config.show_most_recent_task_first);

            // Turned off afterwards, it stays off.
            config.show_most_recent_task_first = false;
            let mut config: ApplicationConfig = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
            upgrade_task_order(&mut config);
            assert!(!config.show_most_recent_task_first);
        }
        assert!(ApplicationConfig::default().show_most_recent_task_first);
    }

    #[test]
    fn pre_release_updates_from_16_0_2_become_the_pre_release_channel() {
        let mut config: ApplicationConfig = serde_json::from_str(r#"{"ApplicationVersion":"16.0.2","CheckPreReleaseUpdates":true}"#).unwrap();
        application_config(&mut config, false);
        assert_eq!(config.update_channel, UpdateChannel::PreRelease);

        let mut config: ApplicationConfig = serde_json::from_str(r#"{"ApplicationVersion":"16.1.0","CheckPreReleaseUpdates":true}"#).unwrap();
        application_config(&mut config, false);
        assert_eq!(config.update_channel, UpdateChannel::Release);
    }

    #[test]
    fn the_disable_upload_policy_takes_upload_out_of_every_after_capture_job() {
        let upload = AfterCaptureTasks::CopyImageToClipboard | AfterCaptureTasks::UploadImageToHost;
        let mut config = ApplicationConfig { application_version: SHAREX_VERSION.into(), ..Default::default() };
        config.default_task_settings.after_capture_job = upload;
        let mut hotkey = HotkeySettings::default();
        hotkey.task_settings.after_capture_job = upload;
        let mut hotkeys = HotkeysConfig { hotkeys: vec![hotkey], ..Default::default() };

        application_config(&mut config.clone(), false);
        hotkeys_config(&mut hotkeys.clone(), SHAREX_VERSION, false);
        assert_eq!(config.default_task_settings.after_capture_job, upload);

        application_config(&mut config, true);
        hotkeys_config(&mut hotkeys, SHAREX_VERSION, true);
        assert_eq!(config.default_task_settings.after_capture_job, AfterCaptureTasks::CopyImageToClipboard);
        assert_eq!(hotkeys.hotkeys[0].task_settings.after_capture_job, AfterCaptureTasks::CopyImageToClipboard);
    }

    #[test]
    fn old_google_translate_ocr_link_is_renamed_without_touching_custom_links() {
        use crate::settings::OcrServiceLink;

        let new_label = sharex_l10n::tr(sharex_l10n::tools::OCROptions_Google_Translate);
        let mut capture = TaskSettingsCapture::default();
        capture.ocr_options.service_links = vec![
            OcrServiceLink::new("Bing", "https://www.bing.com/search?q={0}"),
            OcrServiceLink::new("Google Translate", OcrOptions::GOOGLE_TRANSLATE_URL),
            OcrServiceLink::new("Google Traduction", OcrOptions::GOOGLE_TRANSLATE_URL),
            OcrServiceLink::new("My Translator", OcrOptions::GOOGLE_TRANSLATE_URL),
            OcrServiceLink::new("Google Translate", "https://example.com/?text={0}"),
        ];
        capture.ocr_options.selected_service_link = 2;

        let mut config = ApplicationConfig { application_version: SHAREX_VERSION.into(), ..Default::default() };
        config.default_task_settings.capture_settings = Some(capture.clone());
        application_config(&mut config, false);
        let upgraded = &config.default_task_settings.capture_settings.as_ref().unwrap().ocr_options;
        assert_eq!(upgraded.selected_service_link, 2);
        assert_eq!(
            upgraded.service_links,
            [
                OcrServiceLink::new("Bing", "https://www.bing.com/search?q={0}"),
                OcrServiceLink::new(new_label, OcrOptions::GOOGLE_TRANSLATE_URL),
                OcrServiceLink::new(new_label, OcrOptions::GOOGLE_TRANSLATE_URL),
                OcrServiceLink::new("My Translator", OcrOptions::GOOGLE_TRANSLATE_URL),
                OcrServiceLink::new("Google Translate", "https://example.com/?text={0}"),
            ]
        );

        let mut hotkey = HotkeySettings::default();
        hotkey.task_settings.capture_settings = Some(capture);
        let mut hotkeys = HotkeysConfig { hotkeys: vec![hotkey], ..Default::default() };
        hotkeys_config(&mut hotkeys, SHAREX_VERSION, false);
        let hk_links = &hotkeys.hotkeys[0].task_settings.capture_settings.as_ref().unwrap().ocr_options.service_links;
        assert_eq!(hk_links[1].name, new_label);
        assert_eq!(hk_links[3].name, "My Translator");
        assert_eq!(hk_links[4].name, "Google Translate");

        let mut without_capture = TaskSettings { capture_settings: None, ..Default::default() };
        upgrade_ocr_service_links(&mut without_capture);
        assert!(without_capture.capture_settings.is_none());
    }
}
