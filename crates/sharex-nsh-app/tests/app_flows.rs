//! Headless NSH integration tests for ShareX-Canary Main Window & workflows.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

fn start() -> Headless {
    // SAFETY: set once before spawning headless engine in test process.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut app = Headless::start(EngineConfig::new(Root::of::<sharex_nsh_app::App>())).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app
}

#[test]
fn captures_fullscreen_from_start_screen_and_populates_task_list() {
    let mut app = start();
    app.press("role:button[Capture Fullscreen (Shift+Print)]").unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
}

#[test]
fn opens_after_capture_flyout_and_toggles_flags() {
    let mut app = start();
    app.press("role:button[After capture tasks]").unwrap();
    app.wait_for("Copy image to clipboard").unwrap();
    app.press("role:button[Open in image editor]").unwrap();
}

#[test]
fn toggles_theme_and_opens_settings_and_tools_flyout() {
    let mut app = start();
    app.press("role:button[Dark]").unwrap();
    app.wait_for("Light").unwrap();
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(sharex_l10n::tr(sharex_l10n::main::ApplicationSettingsWindow_Application)).unwrap();
    app.press("role:button[Tools]").unwrap();
    app.wait_for("Preview restart effect").unwrap();
    app.press("role:button[Preview restart effect]").unwrap();
    app.wait_for("Dismiss Preview").unwrap();
}

#[test]
fn opens_upload_flyout_and_validates_custom_sxcu_uploader() {
    let mut app = start();
    app.press("role:button[Upload]").unwrap();
    app.wait_for("Upload latest capture").unwrap();
    app.press("role:button[Custom uploader settings...] >> nth=0").unwrap();
    app.wait_for("Validate .sxcu").unwrap();
    app.press("role:button[Validate .sxcu]").unwrap();
    app.wait_for("Valid .sxcu: 'Example Uploader' (POST https://example.com/upload)")
        .unwrap();
}

#[test]
fn opens_image_resizer_and_system_video_tools() {
    let mut app = start();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[Image resizer]").unwrap();
    app.wait_for("Resize (Fit)").unwrap();
    app.press("role:button[Resize (Fit)]").unwrap();
    app.wait_for("Resized sample -> 640x360 (Fit)").unwrap();
    app.press("role:button[Monitor test]").unwrap();
    app.wait_for("Video Converter Args").unwrap();
    app.press("role:button[Video Converter Args]").unwrap();
    app.wait_for("Monitor Test Pattern").unwrap();
}

#[test]
fn destinations_show_display_names_and_store_the_pick() {
    let mut app = start();
    app.press("role:button[Destinations]").unwrap();
    app.wait_for("Text uploader: Pastebin").unwrap();
    app.press("role:button[Text uploader: Pastebin]").unwrap();
    // Display names, not enum names ("Gist", "Paste_ee").
    app.wait_for("Paste.ee").unwrap();
    app.press("role:button[GitHub Gist]").unwrap();
    app.wait_for("Text uploader: GitHub Gist").unwrap();
}

#[test]
fn workflows_list_the_hotkeys_and_link_to_hotkey_settings() {
    let mut app = start();
    app.press("role:button[Workflows]").unwrap();
    app.wait_for("Add workflows from Hotkey settings...").unwrap();
    app.press("role:button[Add workflows from Hotkey settings...]").unwrap();
}

/// A desktop-sized window: the default headless viewport is a 390 point phone, too narrow for the settings pages.
fn start_wide() -> Headless {
    use nsh_core::geometry::{Points, Size};
    // SAFETY: set once before spawning headless engine in test process.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::App>());
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    // The platform the app runs on here: its raw key path is what a key capture needs.
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app
}

fn open_hotkey_settings(app: &mut Headless) {
    app.press("role:button[Hotkey settings...]").unwrap();
    app.wait_for("Reset...").unwrap();
}

#[test]
fn hotkey_editor_adds_picks_a_job_and_captures_a_key() {
    use sharex_core::{HotkeyInfo, InputKey, text::hotkey_type_description};

    let mut app = start_wide();
    open_hotkey_settings(&mut app);
    // The default list is shown with display names and keys, not enum names.
    app.wait_for(hotkey_type_description(sharex_core::HotkeyType::PrintScreen)).unwrap();

    app.press("role:button[Add]").unwrap();
    app.wait_for("Not configured").unwrap();

    // The new row has no job yet; its task button opens the picker, by category.
    let job = hotkey_type_description(sharex_core::HotkeyType::ColorPicker);
    assert!(!app.shows(job));
    app.press("role:button[None]").unwrap();
    let tools = sharex_l10n::tr(sharex_l10n::helpers::HotkeyType_Category_Tools);
    // The nav has a "Tools" button too: the picker's chip comes after it.
    app.press(&format!("role:button[{tools}] >> nth=1")).unwrap();
    app.press(&format!("role:button[{job}]")).unwrap();
    // Close the picker: the row now names the picked job.
    app.press(&format!("role:button[{job}] >> nth=0")).unwrap();
    app.wait_for(job).unwrap();

    // Capture a key on the new row.
    app.press("role:button[Not configured]").unwrap();
    app.wait_for("Press a hotkey...").unwrap();
    app.press_key("ctrl+shift+f5").unwrap();
    let want = HotkeyInfo { hotkey: InputKey::new(116, true, true, false), win: false }.display();
    app.wait_for(&want).unwrap();
    assert!(!app.shows("Press a hotkey..."));
}

#[test]
fn hotkey_editor_escape_clears_and_reset_asks_first() {
    let mut app = start_wide();
    open_hotkey_settings(&mut app);
    app.press("role:button[Add]").unwrap();
    app.press("role:button[Not configured]").unwrap();
    app.wait_for("Press a hotkey...").unwrap();
    app.press_key("escape").unwrap();
    app.wait_for("Not configured").unwrap();
    assert!(!app.shows("Press a hotkey..."));

    app.press("role:button[Reset...]").unwrap();
    app.wait_for("Cancel").unwrap();
    app.press("role:button[Cancel]").unwrap();
    assert!(!app.shows("Cancel"));
}

#[test]
fn hotkey_editor_duplicates_and_removes_the_selected_row() {
    let mut app = start_wide();
    open_hotkey_settings(&mut app);
    app.press("role:button[Add]").unwrap();
    app.press("role:button[Duplicate]").unwrap();
    app.press("role:button[Remove]").unwrap();
    app.press("role:button[Remove]").unwrap();
    app.press("role:button[Move up]").unwrap();
    app.press("role:button[Move down]").unwrap();
}

#[test]
fn tools_page_uses_translated_tool_names_and_real_inputs() {
    let mut app = start();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[Image resizer]").unwrap();
    app.press("role:button[Hash checker]").unwrap();
    app.wait_for("Choose a file or drop it here").unwrap();
    app.wait_for("Calculated hash will appear here").unwrap();
    app.press("role:button[QR code]").unwrap();
    app.wait_for("Enter text or a URL to encode").unwrap();
}

fn open_task_settings(app: &mut Headless) {
    app.press("role:button[Task settings...]").unwrap();
    app.wait_for("After capture tasks").unwrap();
}

#[test]
fn task_settings_tabs_show_localized_pages_not_flat_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    // The first tab keeps the after-capture and after-upload tasks, with localized names.
    assert!(app.shows(sharex_core::text::after_capture_task_description(sharex_core::AfterCaptureTasks::SaveImageToFile)));
    for tab in [
        m::TaskSettingsWindow_General,
        m::TaskSettingsWindow_Notifications,
        m::TaskSettingsWindow_Image,
        m::TaskSettingsWindow_Capture,
        m::TaskSettingsWindow_FileNaming,
        m::TaskSettingsWindow_Advanced,
    ] {
        app.wait_for(&format!("role:button[{}]", tr(tab))).unwrap();
    }

    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_Notifications))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ToastNotification)).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_PlaySoundAfterCaptureIsMade)).unwrap();

    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_FileNaming))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_URLReplacement)).unwrap();

    app.press(&format!("role:button[{}] >> nth=0", tr(m::TaskSettingsWindow_Advanced))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ProcessImagesDuringFileUpload)).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatternMaxLength)).unwrap();
}

#[test]
fn task_settings_image_rows_follow_the_format_and_checks_toggle() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_Image))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ImageQuality)).unwrap();
    // PNG is the default format: its rows, not JPEG's.
    app.wait_for(tr(m::TaskSettingsWindow_PNGFilter)).unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_JPEGQuality)));
    // The automatic JPEG card is there for PNG.
    assert!(app.shows(tr(m::TaskSettingsWindow_AutomaticJPEG)));

    app.press("role:button[JPEG]").unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_JPEGQuality)).unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_PNGFilter)));
    // The automatic JPEG card hides while the format is JPEG itself.
    assert!(!app.shows(tr(m::TaskSettingsWindow_AutomaticJPEG)));

    app.press("role:button[WebP]").unwrap();
    // WebP is lossless by default: the compression effort shows, the quality does not.
    app.wait_for(tr(m::TaskSettingsWindow_WebPCompressionEffort)).unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_WebPQuality)));
    app.press(&format!("role:switch[{}]", tr(m::TaskSettingsWindow_WebPLossless))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_WebPQuality)).unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_WebPCompressionEffort)));
}

#[test]
fn task_settings_numbers_and_text_are_typed_and_kept() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_FileNaming))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatterns)).unwrap();
    app.type_text("text:%ra{10}", "-x").unwrap();
    // Another tab and back: the edit is in the working copy, not lost with the view.
    // The nav has a "Capture" button too: the tab comes after it.
    app.press(&format!("role:button[{}] >> nth=1", tr(m::TaskSettingsWindow_Capture))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_PreconfiguredRegion)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_FileNaming))).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatterns)).unwrap();
    assert_eq!(app.screen().input_text("text:%ra{10}-x").unwrap(), Some("%ra{10}-x"));
}

fn open_app_settings(app: &mut Headless) {
    use sharex_l10n::{main as m, tr};
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application)).unwrap();
}

/// A page's tab. Some titles are also nav buttons, which come first.
fn press_app_tab(app: &mut Headless, title: sharex_l10n::Key) {
    let title = sharex_l10n::tr(title);
    if app.press(&format!("role:button[{title}] >> nth=1")).is_err() {
        app.press(&format!("role:button[{title}]")).unwrap();
    }
}

#[test]
fn application_settings_pages_show_localized_rows_not_two_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    assert!(!app.shows("Use ShareX Dark palette"));
    // General is the first page.
    assert!(app.shows(tr(m::ApplicationSettingsWindow_ShowTrayIcon)));
    assert!(app.shows(tr(m::ApplicationSettingsWindow_AutomaticallyCheckForUpdates)));
    // The update channel is a localized enum, not its names.
    assert!(app.shows(sharex_core::text::enum_description("UpdateChannel", "PreRelease")));
    for (tab, row) in [
        (m::ApplicationSettingsWindow_Theme, m::ApplicationSettingsWindow_FollowSystemTheme),
        (m::ApplicationSettingsWindow_Paths, m::ApplicationSettingsWindow_UseCustomScreenshotsFolder),
        (m::ApplicationSettingsWindow_Upload, m::ApplicationSettingsWindow_SimultaneousUploadLimitLabel),
        (m::ApplicationSettingsWindow_History, m::ApplicationSettingsWindow_SaveRecentTasks),
        (m::ApplicationSettingsWindow_Proxy, m::ApplicationSettingsWindow_HostLabel),
        (m::ApplicationSettingsWindow_Advanced, m::ApplicationSettingsWindow_DisableHotkeys),
    ] {
        press_app_tab(&mut app, tab);
        app.wait_for(tr(row)).unwrap();
    }
}

#[test]
fn application_settings_rows_hide_and_show_with_their_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Theme);
    app.wait_for(tr(m::ApplicationSettingsWindow_FollowSystemAccentColor)).unwrap();
    assert!(app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    app.press(&format!("role:switch[{}]", tr(m::ApplicationSettingsWindow_FollowSystemAccentColor))).unwrap();
    assert!(!app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    app.press(&format!("role:switch[{}]", tr(m::ApplicationSettingsWindow_FollowSystemAccentColor))).unwrap();
    assert!(app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    // The theme choice is the one `Dark` and `Light` the shell has too.
    app.press(&format!("role:button[{}]", tr(m::ApplicationSettingsWindow_Light))).unwrap();
    // The title bar's button now offers the other theme, next to the choice on the page: two `Light`s.
    app.press(&format!("role:button[{}] >> nth=1", tr(m::ApplicationSettingsWindow_Light))).unwrap();
}

#[test]
fn application_settings_text_and_numbers_are_typed_and_kept() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Paths);
    app.wait_for(tr(m::ApplicationSettingsWindow_SubFolderPatternLabel)).unwrap();
    app.type_text("text:%y-%mo", "-x").unwrap();
    // Another page and back: the edit is in the page's document, not lost with the view.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Upload);
    app.wait_for(tr(m::ApplicationSettingsWindow_BufferSizeLabel)).unwrap();
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Paths);
    app.wait_for(tr(m::ApplicationSettingsWindow_SubFolderPatternLabel)).unwrap();
    assert_eq!(app.screen().input_text("text:%y-%mo-x").unwrap(), Some("%y-%mo-x"));
}
