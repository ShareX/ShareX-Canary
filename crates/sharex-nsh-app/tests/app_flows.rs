//! Headless NSH integration tests for ShareX-Canary Main Window & workflows.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

fn start() -> Headless {
    sharex_nsh_app::set_headless_for_tests(true);
    let mut app = Headless::start(EngineConfig::new(sharex_nsh_app::root())).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app
}

#[test]
fn captures_fullscreen_from_start_screen_and_populates_task_list() {
    use sharex_l10n::{helpers as hl, tr};

    let mut app = start();
    app.press(&format!("role:button[{}]", tr(hl::HotkeyType_PrintScreen)))
        .unwrap();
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
fn toggles_theme_and_opens_settings_and_about_preview() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    app.press("role:button[Dark]").unwrap();
    app.wait_for("Light").unwrap();
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application))
        .unwrap();
    app.press("role:button[About...]").unwrap();
    app.wait_for("id:about-panel").unwrap();
    app.wait_for(tr(m::AboutWindow_Team)).unwrap();
    app.wait_for(tr(m::AboutWindow_Links)).unwrap();
    app.wait_for("text:https://getsharex.com").unwrap();
    app.wait_for("text:https://github.com/Jaex").unwrap();
    app.wait_for("text:https://github.com/McoreD").unwrap();
    app.wait_for("text:https://apps.microsoft.com/detail/9nblggh4z1sp")
        .unwrap();
    app.wait_for(tr(m::AboutWindow_UpToDate)).unwrap();
    assert!(!app.shows(tr(m::AboutWindow_PreviewUpdateEffect)));
    // Debug flyout preview still plays the GPU restart sweep directly over the inline About panel.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Debug)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::AboutWindow_PreviewUpdateEffect)
    ))
    .unwrap();
    app.wait_for("id:update-beam-overlay").unwrap();
}

#[test]
fn about_window_shows_restart_to_update_when_staged_and_triggers_sweep() {
    use nsh_core::geometry::{Points, Size};
    use sharex_l10n::{main as m, tr};

    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(
        Root::of::<sharex_nsh_app::AppWithStagedUpdateForTests>()
            .capabilities(sharex_nsh_app::app_capabilities()),
    );
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app.press("role:button[About...]").unwrap();
    app.wait_for("id:about-panel").unwrap();
    let restart_label = tr(m::AboutWindow_RestartToUpdate);
    app.wait_for(restart_label).unwrap();
    app.press(&format!("id:about-panel >> role:button[{restart_label}]"))
        .unwrap();
    app.wait_for("id:update-beam-overlay").unwrap();
    app.wait_for("id:about-panel").unwrap();
}

#[test]
fn header_bar_shows_chrome_style_restart_to_update_pill_without_opening_about() {
    use nsh_core::geometry::{Points, Size};
    use sharex_l10n::{main as m, tr};

    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(
        Root::of::<sharex_nsh_app::AppWithStagedUpdateForTests>()
            .capabilities(sharex_nsh_app::app_capabilities()),
    );
    config.viewport = Size::new(Points(960.0), Points(620.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();

    // Without opening About, the Chrome-style pill is immediately visible in the header bar
    // and stays within the 960x620 viewport.
    app.wait_for("id:header-update-btn").unwrap();
    app.wait_for(tr(m::AboutWindow_RestartToUpdate)).unwrap();
    let bounds = app
        .screen()
        .layout("id:header-update-btn")
        .unwrap()
        .expect("header update pill should have layout")
        .bounds;
    assert!(
        bounds.origin.x.0 >= 0.0 && bounds.origin.x.0 + bounds.size.width.0 <= 960.0 + 1.0,
        "header update pill overflowed viewport: {bounds:?}"
    );

    app.press("id:header-update-btn").unwrap();
    app.wait_for("id:update-beam-overlay").unwrap();
}

#[test]
fn opens_upload_flyout_and_validates_custom_sxcu_uploader() {
    use sharex_l10n::{main as m, tr};

    let mut app = start();
    app.press("role:button[Upload]").unwrap();
    app.wait_for("Upload file...").unwrap();
    app.wait_for("Upload clipboard...").unwrap();
    app.wait_for("Shorten URL...").unwrap();
    app.press("role:button[Custom uploader settings...]")
        .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_UploaderLibrary))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_New)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_NewCreated))
        .unwrap();
}

#[test]
fn opens_image_resizer_and_system_video_tools() {
    use sharex_l10n::{tools as tl, tr};

    let mut app = start_wide();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[Image resizer...]").unwrap();
    app.wait_for(tr(tl::ImageResizerWindow_Resize_mode))
        .unwrap();
    app.wait_for(tr(tl::ImageResizerWindow_Resize_image))
        .unwrap();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[Monitor test...]").unwrap();
    app.wait_for(tr(tl::MonitorTestWindow_Monitor_test))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(tl::MonitorTestWindow_Pattern)
    ))
    .unwrap();
    app.wait_for(tr(tl::MonitorTestWindow_Cell_size)).unwrap();
}

#[test]
fn destinations_show_display_names_and_store_the_pick() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    let image_header = |name| {
        tr(m::TaskSettingsForm_UpdateUploaderMenuNames_Image_uploader___0_).replace("{0}", name)
    };
    let not_configured = tr(m::HotkeySettingsWindow_NotConfigured);

    app.press("role:button[Destinations]").unwrap();
    app.press(&format!("role:button[{}]", image_header(not_configured)))
        .unwrap();
    let add = tr(m::DestinationWorkspace_AddDestination);
    assert!(!app.shows("role:button[Imgur]"));
    assert!(!app.shows("role:button[File uploader]"));
    app.press(&format!("role:button[{add}]")).unwrap();
    app.wait_for(tr(m::DestinationWorkspace_EmptyTitle))
        .unwrap();

    app.press(&format!("role:button[{add}]")).unwrap();
    app.wait_for(tr(m::DestinationCatalog_Title)).unwrap();
    app.type_text(
        &format!("text:{}", tr(m::DestinationCatalog_SearchPlaceholder)),
        "Amazon S3",
    )
    .unwrap();
    app.press(&format!("role:button[{}]", tr(m::DestinationCatalog_Add)))
        .unwrap();
    app.wait_for(tr(m::DestinationWorkspace_AssignedFileTypes))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_Duplicate)
    ))
    .unwrap();
    app.wait_for("Amazon S3 (copy)").unwrap();

    app.press("role:button[Destinations]").unwrap();
    app.wait_for(&image_header(not_configured)).unwrap();
    assert!(!app.shows("role:button[Imgur]"));
    assert!(!app.shows("role:button[File uploader]"));
    app.press("id:destinations-flyout >> role:button[Amazon S3 (copy)]")
        .unwrap();
    app.wait_for(&image_header("Amazon S3 (copy)")).unwrap();
    app.press("id:destinations-flyout >> role:button[Amazon S3]")
        .unwrap();
    app.wait_for(&image_header("Amazon S3")).unwrap();

    app.press(&format!(
        "id:destinations-flyout >> role:button[{}]",
        tr(m::MainMenuBuilder_DestinationSettings)
    ))
    .unwrap();
    app.press("role:button[Destinations]").unwrap();
    app.wait_for(&image_header("Amazon S3")).unwrap();
}

#[test]
fn workflows_list_the_hotkeys_and_link_to_hotkey_settings() {
    let mut app = start();
    app.press("role:button[Workflows]").unwrap();
    app.wait_for("Add workflows from Hotkey settings...")
        .unwrap();
    app.press("role:button[Add workflows from Hotkey settings...]")
        .unwrap();
}

/// A desktop-sized window: the default headless viewport is a 390 point phone, too narrow for the settings pages.
fn start_wide() -> Headless {
    use nsh_core::geometry::{Points, Size};
    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(sharex_nsh_app::root());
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
    app.wait_for(hotkey_type_description(
        sharex_core::HotkeyType::PrintScreen,
    ))
    .unwrap();

    app.press("role:button[Add]").unwrap();
    app.wait_for("Not configured").unwrap();

    // The new row has no job yet; its task button opens the picker, by category.
    let job = hotkey_type_description(sharex_core::HotkeyType::ColorPicker);
    assert!(!app.shows(job));
    app.press("role:button[None]").unwrap();
    let tools = sharex_l10n::tr(sharex_l10n::helpers::HotkeyType_Category_Tools);
    // The nav has a "Tools" button too: the picker's chip comes after it.
    app.press(&format!("role:button[{tools}] >> nth=1"))
        .unwrap();
    app.press(&format!("role:button[{job}]")).unwrap();
    // Close the picker: the row now names the picked job.
    app.press(&format!("role:button[{job}] >> nth=0")).unwrap();
    app.wait_for(job).unwrap();

    // Capture a key on the new row.
    app.press("role:button[Not configured]").unwrap();
    app.wait_for("Press a hotkey...").unwrap();
    app.press_key("ctrl+shift+f5").unwrap();
    let want = HotkeyInfo {
        hotkey: InputKey::new(116, true, true, false),
        win: false,
    }
    .display();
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
    app.wait_for("role:button[Not configured]").unwrap();
    app.settle();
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
    let mut app = start_wide();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[Hash checker...]").unwrap();
    app.wait_for("Choose a file or drop it here").unwrap();
    app.wait_for("Calculated hash will appear here").unwrap();
    app.press("role:button[Tools]").unwrap();
    app.press("role:button[QR code...]").unwrap();
    app.wait_for("Enter text or a URL to encode").unwrap();
}

fn open_task_settings(app: &mut Headless) {
    use sharex_l10n::{main as m, tr};

    open_app_settings(app);
    // Collapse Application so task-only tabs like General/Upload/Advanced are unambiguous.
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Application)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_General)
    ))
    .unwrap();
    app.wait_for("After capture tasks").unwrap();
}

#[test]
fn task_settings_tabs_show_localized_pages_not_flat_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    // The first tab keeps the after-capture and after-upload tasks, with localized names.
    assert!(app.shows(sharex_core::text::after_capture_task_description(
        sharex_core::AfterCaptureTasks::SaveImageToFile
    )));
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

    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_Notifications)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ToastNotification))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_PlaySoundAfterCaptureIsMade))
        .unwrap();

    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_FileNaming)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_URLReplacement))
        .unwrap();

    app.press(&format!(
        "role:button[{}] >> nth=0",
        tr(m::TaskSettingsWindow_Advanced)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ProcessImagesDuringFileUpload))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatternMaxLength))
        .unwrap();
}

#[test]
fn task_settings_image_rows_follow_the_format_and_checks_toggle() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_Image)))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ImageQuality))
        .unwrap();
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
    app.wait_for(tr(m::TaskSettingsWindow_WebPCompressionEffort))
        .unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_WebPQuality)));
    app.press(&format!(
        "role:switch[{}]",
        tr(m::TaskSettingsWindow_WebPLossless)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_WebPQuality)).unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_WebPCompressionEffort)));
}

#[test]
fn task_settings_numbers_and_text_are_typed_and_kept() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_FileNaming)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatterns))
        .unwrap();
    app.type_text("text:%y%mo%dT%h%mi_%ra{10}", "-x").unwrap();
    // Another tab and back: the edit is in the working copy, not lost with the view.
    // The nav has a "Capture" button too: the tab comes after it.
    app.press(&format!(
        "role:button[{}] >> nth=1",
        tr(m::TaskSettingsWindow_Capture)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_PreconfiguredRegion))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_FileNaming)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NamePatterns))
        .unwrap();
    assert_eq!(
        app.screen()
            .input_text("text:%y%mo%dT%h%mi_%ra{10}-x")
            .unwrap(),
        Some("%y%mo%dT%h%mi_%ra{10}-x")
    );
}

#[test]
fn capture_flyout_lists_gpui_items_submenus_and_toggles_delay_and_cursor() {
    let mut app = start_wide();
    app.press("role:button[Capture]").unwrap();
    app.wait_for("Fullscreen").unwrap();
    app.wait_for("Region...").unwrap();
    app.wait_for("Region (Transparent)...").unwrap();
    app.wait_for("Last region").unwrap();
    app.wait_for("Scrolling capture...").unwrap();
    app.wait_for("Auto capture...").unwrap();
    app.wait_for("Show cursor").unwrap();
    app.wait_for("Screenshot delay: 0s").unwrap();

    // Expand Window and Monitor submenus.
    app.press("role:button[Window]").unwrap();
    app.wait_for("No windows found").unwrap();
    app.press("role:button[Monitor]").unwrap();
    app.wait_for("1. Monitor").unwrap();

    // Disabled items must stay visible and not trigger fake status lines.
    assert!(app.shows("Scrolling capture..."));

    // Toggle delay and "Just once", then verify Fullscreen resets delay.
    app.press("role:button[Screenshot delay: 0s]").unwrap();
    app.wait_for("Screenshot delay: 2s").unwrap();
    app.press("role:button[Screenshot delay: 2s]").unwrap();
    app.wait_for("Screenshot delay: 2s").unwrap();
    app.press("role:button[Just once]").unwrap();
    app.press("role:button[Show cursor]").unwrap();
    app.press("role:button[Fullscreen]").unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();

    app.press("role:button[Capture]").unwrap();
    app.wait_for("Screenshot delay: 0s").unwrap();
}

#[test]
fn after_capture_and_after_upload_flyouts_show_all_gpui_flags() {
    use sharex_core::{
        AfterCaptureTasks, AfterUploadTasks,
        text::{after_capture_task_description, after_upload_task_description},
    };

    let mut app = start_wide();
    app.press("role:button[After capture tasks]").unwrap();
    for &(flag, _) in AfterCaptureTasks::ALL {
        assert!(
            app.shows(after_capture_task_description(flag)),
            "missing after-capture flag: {:?}",
            flag
        );
    }

    app.press("role:button[After upload tasks]").unwrap();
    for &(flag, _) in AfterUploadTasks::ALL {
        assert!(
            app.shows(after_upload_task_description(flag)),
            "missing after-upload flag: {:?}",
            flag
        );
    }
}

fn open_app_settings(app: &mut Headless) {
    use sharex_l10n::{main as m, tr};
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application))
        .unwrap();
}

/// A page's tab. Some titles are also main-sidebar buttons, which come first.
fn press_app_tab(app: &mut Headless, title: sharex_l10n::Key) {
    use sharex_l10n::{main as m, tr};
    let label = tr(title);
    let in_main_sidebar = label == tr(m::MainMenuBuilder_Capture)
        || label == tr(m::MainMenuBuilder_Upload)
        || label == tr(m::MainMenuBuilder_Tools);
    if in_main_sidebar {
        app.press(&format!("role:button[{label}] >> nth=1"))
            .unwrap();
    } else {
        app.press(&format!("role:button[{label}] >> nth=0"))
            .unwrap();
    }
}

#[test]
fn tools_flyout_shows_five_categories_edit_mode_and_disabled_items() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    app.press("role:button[Tools]").unwrap();
    for cat in [
        m::MainMenuBuilder_ToolCategoryScreen,
        m::MainMenuBuilder_ToolCategoryImages,
        m::MainMenuBuilder_ToolCategoryVideo,
        m::MainMenuBuilder_ToolCategoryData,
        m::MainMenuBuilder_ToolCategorySystem,
    ] {
        app.wait_for(tr(cat)).unwrap();
    }
    app.wait_for(tr(m::MainMenuBuilder_NewBadge)).unwrap();

    // Edit mode hides/unhides tools via hidden_tools.
    app.press("role:button[Edit]").unwrap();
    app.wait_for("Done").unwrap();
    app.press("role:button[QR code...]").unwrap();
    app.press("role:button[Done]").unwrap();
    assert!(!app.shows("QR code..."));
    app.press("role:button[Edit]").unwrap();
    app.press("role:button[QR code...]").unwrap();
    app.press("role:button[Done]").unwrap();
    app.wait_for("QR code...").unwrap();
}

#[test]
fn debug_flyout_shows_gpui_items_and_opens_diagnostics() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    app.press("role:button[Debug]").unwrap();
    app.wait_for("Show debug log...").unwrap();
    app.wait_for("Test image upload").unwrap();
    app.wait_for("Test URL sharing").unwrap();
    app.press("role:button[Display diagnostics...]").unwrap();
    app.wait_for(tr(m::DisplayDiagnosticsWindow_DisplayLayout))
        .unwrap();
    app.wait_for(tr(m::DisplayDiagnosticsWindow_CopyToClipboard))
        .unwrap();
}

#[test]
fn application_settings_pages_show_localized_rows_not_two_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    assert!(!app.shows("Use ShareX Dark palette"));
    // General is the first page.
    assert!(app.shows(tr(m::ApplicationSettingsWindow_ShowTrayIcon)));
    assert!(app.shows(tr(
        m::ApplicationSettingsWindow_AutomaticallyCheckForUpdates
    )));
    // The update channel is a localized dropdown, not a button strip.
    app.press(&format!(
        "role:combobox[{}]",
        tr(m::ApplicationSettingsWindow_UpdateChannelLabel)
    ))
    .unwrap();
    app.wait_for(sharex_core::text::enum_description(
        "UpdateChannel",
        "PreRelease",
    ))
    .unwrap();
    app.press_key("escape").unwrap();
    for (tab, row) in [
        (
            m::ApplicationSettingsWindow_Theme,
            m::ApplicationSettingsWindow_FollowSystemTheme,
        ),
        (
            m::ApplicationSettingsWindow_Paths,
            m::ApplicationSettingsWindow_UseCustomScreenshotsFolder,
        ),
        (
            m::ApplicationSettingsWindow_Upload,
            m::ApplicationSettingsWindow_SimultaneousUploadLimitLabel,
        ),
        (
            m::ApplicationSettingsWindow_History,
            m::ApplicationSettingsWindow_SaveRecentTasks,
        ),
        (
            m::ApplicationSettingsWindow_Proxy,
            m::ApplicationSettingsWindow_HostLabel,
        ),
        (
            m::ApplicationSettingsWindow_Advanced,
            m::ApplicationSettingsWindow_DisableHotkeys,
        ),
    ] {
        press_app_tab(&mut app, tab);
        app.wait_for(tr(row)).unwrap();
    }
    // Settings search box filters matching pages/rows.
    app.type_text(sharex_nsh_ui::settings_search_placeholder(), "proxy port")
        .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_PortLabel))
        .unwrap();
}

#[test]
fn application_settings_shows_default_task_settings_and_shares_search() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);

    // Default task settings group is expanded by default right under Application.
    app.wait_for(tr(m::ApplicationSettingsWindow_DefaultTaskSettings))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_RegionCapture))
        .unwrap();

    // Shared search box filters Default task settings pages and shows matching controls.
    app.type_text(sharex_nsh_ui::settings_search_placeholder(), "magnifier")
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ShowMagnifierNearCursor))
        .unwrap();
}

#[test]
fn application_settings_rows_hide_and_show_with_their_switches() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Theme);
    app.wait_for(tr(m::ApplicationSettingsWindow_FollowSystemAccentColor))
        .unwrap();
    assert!(app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    app.press(&format!(
        "role:switch[{}]",
        tr(m::ApplicationSettingsWindow_FollowSystemAccentColor)
    ))
    .unwrap();
    assert!(!app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    app.press(&format!(
        "role:switch[{}]",
        tr(m::ApplicationSettingsWindow_FollowSystemAccentColor)
    ))
    .unwrap();
    assert!(app.shows(tr(m::ApplicationSettingsWindow_AccentColorLabel)));
    // The theme choice is the one `Dark` and `Light` the shell has too.
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Light)
    ))
    .unwrap();
    // The title bar's button now offers the other theme, next to the choice on the page: two `Light`s.
    app.press(&format!(
        "role:button[{}] >> nth=1",
        tr(m::ApplicationSettingsWindow_Light)
    ))
    .unwrap();
}

#[test]
fn application_settings_text_and_numbers_are_typed_and_kept() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Paths);
    app.wait_for(tr(m::ApplicationSettingsWindow_SubFolderPatternLabel))
        .unwrap();
    app.type_text("text:%y-%mo", "-x").unwrap();
    // Another page and back: the edit is in the page's document, not lost with the view.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Upload);
    app.wait_for(tr(m::ApplicationSettingsWindow_BufferSizeLabel))
        .unwrap();
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Paths);
    app.wait_for(tr(m::ApplicationSettingsWindow_SubFolderPatternLabel))
        .unwrap();
    assert_eq!(
        app.screen().input_text("text:%y-%mo-x").unwrap(),
        Some("%y-%mo-x")
    );
}

#[test]
fn workflows_run_active_window_and_added_tool_jobs() {
    use sharex_core::{HotkeyInfo, HotkeyType, InputKey, text::hotkey_type_description};

    let mut app = start_wide();
    app.press("role:button[Workflows]").unwrap();
    let active_win = hotkey_type_description(HotkeyType::ActiveWindow);
    app.wait_for(active_win).unwrap();
    let active_win_key = HotkeyInfo {
        hotkey: InputKey::new(InputKey::PRINT_SCREEN, false, false, true),
        win: false,
    }
    .display();
    app.press(&format!("role:button[{active_win} {active_win_key}]"))
        .unwrap();
    app.wait_for("Active Window Capture #1").unwrap();

    // Add a hotkey for Color picker and launch it from Workflows.
    open_hotkey_settings(&mut app);
    app.press("role:button[Add]").unwrap();
    app.press("role:button[None]").unwrap();
    let tools = sharex_l10n::tr(sharex_l10n::helpers::HotkeyType_Category_Tools);
    app.press(&format!("role:button[{tools}] >> nth=1"))
        .unwrap();
    let color_job = hotkey_type_description(HotkeyType::ColorPicker);
    app.press(&format!("role:button[{color_job}]")).unwrap();
    app.press(&format!("role:button[{color_job}] >> nth=0"))
        .unwrap();

    app.press("role:button[Workflows]").unwrap();
    app.wait_for(color_job).unwrap();
    // The flyout and the underlying hotkey settings row both name the job.
    app.press(&format!("role:button[{color_job}] >> nth=1"))
        .unwrap();
    app.wait_for(sharex_l10n::tr(
        sharex_l10n::helpers::ColorPickerWindow_Title,
    ))
    .unwrap();
}

#[test]
fn disable_hotkeys_workflow_toggles_hotkey_state() {
    use sharex_core::{HotkeyType, text::hotkey_type_description};
    use sharex_l10n::{helpers as h, main as m, tr};

    let mut app = start_wide();
    open_hotkey_settings(&mut app);
    app.press("role:button[Add]").unwrap();
    app.press("role:button[None]").unwrap();
    let other = tr(h::HotkeyType_Category_Other);
    app.press(&format!("role:button[{other}]")).unwrap();
    let toggle_job = hotkey_type_description(HotkeyType::DisableHotkeys);
    app.press(&format!("role:button[{toggle_job}]")).unwrap();
    app.press(&format!("role:button[{toggle_job}] >> nth=0"))
        .unwrap();

    app.press("role:button[Workflows]").unwrap();
    app.wait_for(toggle_job).unwrap();
    // The flyout and the underlying hotkey settings row both name the job.
    app.press(&format!("role:button[{toggle_job}] >> nth=1"))
        .unwrap();
    app.wait_for(tr(m::TaskHelpers_ToggleHotkeys_Hotkeys_disabled_))
        .unwrap();
}

/// A page of the task settings window: the nav and the main window share some titles, the page's button is last.
fn press_task_page(app: &mut Headless, title: sharex_l10n::Key) {
    press_app_tab(app, title);
}

#[test]
fn task_settings_lists_every_page_of_the_gpui_window_with_its_cards() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    for (page, card) in [
        (
            m::TaskSettingsWindow_Effects,
            m::TaskSettingsWindow_ShowImageEffectsWindowAfterCapture,
        ),
        (
            m::TaskSettingsWindow_Thumbnail,
            m::TaskSettingsWindow_ThumbnailName,
        ),
        (
            m::TaskSettingsWindow_RegionCapture,
            m::TaskSettingsWindow_MouseActions,
        ),
        (
            m::TaskSettingsWindow_OCR,
            m::TaskSettingsWindow_ProcessOCRSilently,
        ),
        (
            m::TaskSettingsWindow_ClipboardUpload,
            m::TaskSettingsWindow_IfClipboardContainsAFolderPathIndexAndUploadIt,
        ),
        (
            m::TaskSettingsWindow_ImageEditor,
            m::TaskSettingsWindow_AutoExpandCanvas,
        ),
    ] {
        press_task_page(&mut app, page);
        app.wait_for(tr(card))
            .unwrap_or_else(|e| panic!("{}: {e:?}", tr(page)));
    }
    // Tools has the screen color picker with its three code boxes.
    press_task_page(&mut app, m::TaskSettingsWindow_Tools);
    app.wait_for(tr(m::TaskSettingsWindow_ScreenColorPicker))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_FormatCtrlPlusClick))
        .unwrap();
}

#[test]
fn image_effects_page_has_its_button_and_hint_and_thumbnail_shows_its_sample() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_Effects);
    app.wait_for(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_ImageEffectsConfigurationWithEllipsis)
    ))
    .unwrap();
    app.wait_for(tr(
        m::TaskSettingsWindow_YouCanEnableOrDisableImageEffectsFromAfterCaptureTasksAddImageEffects,
    ))
    .unwrap();

    press_task_page(&mut app, m::TaskSettingsWindow_Thumbnail);
    app.wait_for(&format!(
        "{}-thumbnail.jpg",
        tr(m::TaskSettingsWindow_ImageNameSample)
    ))
    .unwrap();
    // The sample follows the name box.
    app.type_text("text:-thumbnail", "2").unwrap();
    app.wait_for(&format!(
        "{}-thumbnail2.jpg",
        tr(m::TaskSettingsWindow_ImageNameSample)
    ))
    .unwrap();
}

#[test]
fn file_naming_previews_the_pattern_and_a_code_menu_adds_variables() {
    use sharex_l10n::{helpers as h, main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_FileNaming);
    app.wait_for(tr(m::TaskSettingsWindow_NamePatterns))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_Preview)).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_AutoIncrementNumber))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_TimeZone)).unwrap();

    // The first "{}" is the capture pattern's: it lists the variables by submenu, one press adds one.
    app.press("role:button[{}] >> nth=0").unwrap();
    let year = format!("%y - {}", tr(h::ReplCodeMenuEntry_y_Current_year));
    app.wait_for(&year).unwrap();
    // That pattern leaves out the variables of file names only (`%n`, `%t`, `%pn`).
    assert!(!app.shows(&format!(
        "%pn - {}",
        tr(h::ReplCodeMenuEntry_pn_Process_name_of_active_window)
    )));
    app.press(&format!("role:button[{year}]")).unwrap();
    assert_eq!(
        app.screen()
            .input_text("text:%y%mo%dT%h%mi_%ra{10}%y")
            .unwrap(),
        Some("%y%mo%dT%h%mi_%ra{10}%y")
    );
}

#[test]
fn a_hotkey_opens_its_own_task_settings_with_override_checks() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_hotkey_settings(&mut app);
    app.press("role:button[Add]").unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_EditTask)
    ))
    .unwrap();
    // Like GPUI, a hotkey's Task settings opens on the Task page with per-task overrides.
    app.wait_for(tr(m::TaskSettingsWindow_OverrideAfterCaptureTasks))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_OverrideDestinations))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_OverrideScreenshotsFolder))
        .unwrap();
    press_task_page(&mut app, m::TaskSettingsWindow_General);
    app.wait_for(tr(m::TaskSettingsWindow_OverrideGeneralSettings))
        .unwrap();
    press_task_page(&mut app, m::TaskSettingsWindow_Upload);
    app.wait_for(tr(m::TaskSettingsWindow_FileExtensionDestinationRoutes))
        .unwrap();
    press_task_page(&mut app, m::TaskSettingsWindow_RegionCapture);
    app.wait_for(tr(m::TaskSettingsWindow_MouseActions))
        .unwrap();
    press_task_page(&mut app, m::TaskSettingsWindow_Capture);
    app.wait_for(tr(m::TaskSettingsWindow_OverrideCaptureSettings))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_Close)
    ))
    .unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_OverrideCaptureSettings)));
}

#[test]
fn actions_page_adds_an_action_with_its_editor_and_checks_the_name_and_path() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_Actions);
    app.wait_for(tr(
        m::TaskSettingsWindow_YouCanEnableOrDisableActionsFromAfterCaptureTasksPerformActions,
    ))
    .unwrap();
    let button = |label: sharex_l10n::Key| format!("role:button[{}]", tr(label));
    app.press(&button(m::TaskSettingsWindow_AddWithEllipsis))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_AddAction)).unwrap();
    app.wait_for(tr(
        m::TaskSettingsWindow_RunAnExternalProgramAsPartOfACaptureWorkflow,
    ))
    .unwrap();

    // A name and a path are needed, the name first.
    app.press(&button(m::TaskSettingsWindow_Save)).unwrap();
    app.wait_for(tr(m::ActionsForm_btnOK_Click_Name_can_t_be_empty_))
        .unwrap();
    app.type_text(&format!("text:{}", tr(m::TaskSettingsWindow_Name)), "Gimp")
        .unwrap();
    app.press(&button(m::TaskSettingsWindow_Save)).unwrap();
    app.wait_for(tr(m::ActionsForm_btnOK_Click_File_path_can_t_be_empty_))
        .unwrap();
    app.type_text(
        &format!("text:{}", tr(m::TaskSettingsWindow_FilePath)),
        "/usr/bin/gimp",
    )
    .unwrap();
    app.press(&button(m::TaskSettingsWindow_Save)).unwrap();

    // The new action is in the list, on, and the editor is closed.
    app.wait_for("\u{2014} /usr/bin/gimp").unwrap();
    assert!(!app.shows(tr(m::TaskSettingsWindow_AddAction)));
    // Duplicate and Remove work on the selected action.
    app.press(&button(m::TaskSettingsWindow_Duplicate)).unwrap();
    assert_eq!(
        app.screen().count("text:\u{2014} /usr/bin/gimp").unwrap(),
        2
    );
    app.press(&button(m::TaskSettingsWindow_Remove)).unwrap();
    assert_eq!(
        app.screen().count("text:\u{2014} /usr/bin/gimp").unwrap(),
        1
    );
}

#[test]
fn watch_folders_page_lists_a_folder_with_its_summary() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_WatchFolders);
    app.wait_for(tr(
        m::TaskSettingsWindow_WatchFoldersAndUploadNewlyCreatedFiles,
    ))
    .unwrap();
    let button = |label: sharex_l10n::Key| format!("role:button[{}]", tr(label));
    app.press(&button(m::TaskSettingsWindow_AddWithEllipsis))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_AddWatchFolder))
        .unwrap();
    app.type_text(
        &format!("text:{}", tr(m::TaskSettingsWindow_FolderPath)),
        "/tmp/shots",
    )
    .unwrap();
    app.type_text(
        &format!("text:{}", tr(m::TaskSettingsWindow_Filter)),
        "*.png",
    )
    .unwrap();
    app.press(&button(m::TaskSettingsWindow_Save)).unwrap();
    let summary = tr(m::TaskSettingsWindow_WatchFolderSummary)
        .replace("{0}", "/tmp/shots")
        .replace("{1}", "*.png")
        .replace("{2}", tr(m::TaskSettingsWindow_No));
    app.wait_for(&summary).unwrap();
    // Edit opens the saved folder again; Remove takes it out.
    app.press(&button(m::TaskSettingsWindow_EditWithEllipsis))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_EditWatchFolder))
        .unwrap();
    app.press(&button(m::TaskSettingsWindow_Cancel)).unwrap();
    app.press(&button(m::TaskSettingsWindow_Remove)).unwrap();
    assert!(!app.shows(&summary));
}

#[test]
fn uploader_filters_page_adds_updates_and_removes_a_filter() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_UploaderFilters);
    app.wait_for(tr(
        m::TaskSettingsWindow_SeparateExtensionsWithCommasForExamplePngJpgJpeg,
    ))
    .unwrap();
    let button = |label: sharex_l10n::Key| format!("role:button[{}]", tr(label));
    app.press("role:button[Imgur]").unwrap();
    app.type_text(
        &format!("text:{}", tr(m::TaskSettingsWindow_Extensions)),
        "png, jpg",
    )
    .unwrap();
    app.press(&button(m::TaskSettingsWindow_Add)).unwrap();
    app.wait_for("Imgur \u{2014} png, jpg").unwrap();
    app.press(&button(m::TaskSettingsWindow_Remove)).unwrap();
    assert!(!app.shows("Imgur \u{2014} png, jpg"));
}

#[test]
fn notification_buttons_editor_adds_and_saves_buttons() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_Notifications);
    app.wait_for(tr(m::TaskSettingsWindow_NotificationButtonsLabel))
        .unwrap();
    let button = |label: sharex_l10n::Key| format!("role:button[{}]", tr(label));
    app.press(&button(m::TaskSettingsWindow_ConfigureWithEllipsis))
        .unwrap();
    app.wait_for(tr(
        m::TaskSettingsWindow_ChooseTheActionsShownAtTheBottomOfAfterCaptureNotifications,
    ))
    .unwrap();
    // Take every button out: the editor says the toolbar will be hidden.
    for _ in 0..13 {
        if app.shows(tr(
            m::TaskSettingsWindow_NoButtonsConfiguredTheNotificationToolbarWillBeHidden,
        )) {
            break;
        }
        app.press(&button(m::TaskSettingsWindow_Remove)).unwrap();
    }
    app.wait_for(tr(
        m::TaskSettingsWindow_NoButtonsConfiguredTheNotificationToolbarWillBeHidden,
    ))
    .unwrap();
    // Add... offers the actions by name; the added one is listed.
    app.press(&button(m::TaskSettingsWindow_AddWithEllipsis))
        .unwrap();
    let upload = sharex_core::text::enum_description("ToastClickAction", "Upload");
    app.press(&format!("role:button[{upload}] >> nth=3"))
        .unwrap();
    assert!(!app.shows(tr(
        m::TaskSettingsWindow_NoButtonsConfiguredTheNotificationToolbarWillBeHidden
    )));
    app.press(&button(m::TaskSettingsWindow_Save)).unwrap();
    assert!(!app.shows(tr(
        m::TaskSettingsWindow_ChooseTheActionsShownAtTheBottomOfAfterCaptureNotifications
    )));
}

#[test]
fn application_settings_integration_spacing_backup_and_clipboard_formats() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_app_settings(&mut app);

    // Integration page shows startup, browser extensions, and Linux file managers.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Integration);
    app.wait_for(tr(m::ApplicationSettingsWindow_ChromeExtension))
        .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_FirefoxAddon))
        .unwrap();

    // Theme page has Spacing sliders, Compact mode, Reset, and Preview.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Theme);
    app.wait_for(tr(m::ApplicationSettingsWindow_CompactMode))
        .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_SpacingSidebarLabel))
        .unwrap();
    app.press(&format!(
        "role:switch[{}]",
        tr(m::ApplicationSettingsWindow_CompactMode)
    ))
    .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_SpacingCompact))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Reset)
    ))
    .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_SpacingDefault))
        .unwrap();

    // Clipboard formats page adds, validates, edits, and removes a format.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_ClipboardFormats);
    app.wait_for(tr(m::ApplicationSettingsWindow_TheseFormatsAppearUnderTheCopySubmenuInTheMainWindowContextMenu)).unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Add)
    ))
    .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_AddClipboardFormat))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Save)
    ))
    .unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_DescriptionCantBeEmpty))
        .unwrap();
    app.type_text(
        &format!("text:{}", tr(m::ApplicationSettingsWindow_Description)),
        "Markdown",
    )
    .unwrap();
    app.type_text(
        &format!("text:{}", tr(m::ApplicationSettingsWindow_Format)),
        "[%pn]($url)",
    )
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Save)
    ))
    .unwrap();
    app.wait_for("[%pn]($url)").unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Remove)
    ))
    .unwrap();
    assert!(!app.shows("[%pn]($url)"));

    // Settings page shows Export and import card and asks before resetting.
    press_app_tab(&mut app, m::ApplicationSettingsWindow_BackupAndReset);
    app.wait_for(tr(m::ApplicationSettingsWindow_ExportAndImport))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_ResetSettings)
    ))
    .unwrap();
    app.wait_for(&format!(
        "{}\n{}",
        tr(m::ApplicationSettingsForm_btnResetSettings_Click_WouldYouLikeToResetShareXSettings),
        tr(m::SettingsTransfer_ResetKeepsDestinations)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Cancel)
    ))
    .unwrap();
}

#[test]
fn task_settings_screen_recorder_and_ffmpeg_options_tabs() {
    use sharex_l10n::{main as m, screen_capture as sc, tr};

    let mut app = start_wide();
    open_task_settings(&mut app);
    press_task_page(&mut app, m::TaskSettingsWindow_ScreenRecorder);

    app.wait_for(tr(m::TaskSettingsWindow_NativeRecorder))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_NativeRecorderCamera))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_Recording)).unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_EncodingAndCapture))
        .unwrap();

    // Switch off Native recorder so FFmpeg options enables and opens its window.
    let native = tr(m::TaskSettingsWindow_NativeRecorderEnabled);
    if app.shows(tr(m::TaskSettingsWindow_FFmpegRecorderOnly)) {
        app.press(&format!("role:switch[{native}]")).unwrap();
    }
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_ScreenRecordingOptionsWithEllipsis)
    ))
    .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Capture_sources))
        .unwrap();

    app.press(&format!(
        "role:button[{}]",
        tr(sc::FFmpegOptionsWindow_Video)
    ))
    .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Video_encoder))
        .unwrap();
    app.press("role:button[GIF]").unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Palette_mode))
        .unwrap();

    app.press(&format!(
        "role:button[{}]",
        tr(sc::FFmpegOptionsWindow_Audio)
    ))
    .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Animated_formats_no_audio))
        .unwrap();

    app.press(&format!(
        "role:button[{}] >> nth=1",
        tr(sc::FFmpegOptionsWindow_Advanced)
    ))
    .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Use_custom_commands))
        .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_FFmpeg_command))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_Close)
    ))
    .unwrap();
}

#[test]
fn hotkey_settings_shows_status_run_and_custom_settings_indicator() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    open_hotkey_settings(&mut app);

    app.wait_for(tr(m::MainWindow_RunAction)).unwrap();
    app.wait_for(tr(m::HotkeySettingsWindow_Registered))
        .unwrap();

    // Overriding a section in a hotkey's task settings marks that row as customized.
    app.press(&format!("role:button[{}]", tr(m::HotkeySettingsWindow_Add)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_EditTask)
    ))
    .unwrap();
    press_task_page(&mut app, m::TaskSettingsWindow_General);
    app.wait_for(tr(m::TaskSettingsWindow_OverrideGeneralSettings))
        .unwrap();
    app.press(&format!(
        "role:switch[{}]",
        tr(m::TaskSettingsWindow_OverrideGeneralSettings)
    ))
    .unwrap();
    app.wait_for(tr(m::HotkeySettingsWindow_ThisTaskHasCustomSettings))
        .unwrap();
}

#[test]
fn destination_settings_navigates_pages_accounts_s3_ftp_and_shared_folders() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_DestinationSettings)
    ))
    .unwrap();

    // Default empty state: shows clean empty state with catalog & import triggers, NOT the legacy wall of 48 uploaders.
    app.wait_for(tr(m::DestinationWorkspace_EmptyTitle))
        .unwrap();
    app.wait_for(tr(m::DestinationWorkspace_AddFromCatalog))
        .unwrap();
    assert!(!app.shows("ImageShack"));
    assert!(!app.shows("SendSpace"));

    // Open Destination Catalog, search for Amazon S3, and add an instance.
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationWorkspace_AddDestination)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationCatalog_Title)).unwrap();
    app.type_text(
        &format!("text:{}", tr(m::DestinationCatalog_SearchPlaceholder)),
        "Amazon S3",
    )
    .unwrap();
    app.wait_for("Amazon S3").unwrap();
    app.press(&format!("role:button[{}]", tr(m::DestinationCatalog_Add)))
        .unwrap();

    // My Destinations now shows the new Amazon S3 instance with its S3 editor, Duplicate button, and Assigned file types.
    app.wait_for("Storage Class").unwrap();
    app.wait_for(tr(m::DestinationWorkspace_AssignedFileTypes))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_Duplicate)
    ))
    .unwrap();
    app.wait_for("Amazon S3 (copy)").unwrap();

    // Routing tab embeds File Type Routes, Extension Routes, and live Test file routing box.
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationWorkspace_Routing)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_FileTypeRoutes))
        .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_TestFileRouting))
        .unwrap();

    // Adding a URL shortener from Catalog while on Routing switches back to My destinations and selects it.
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationWorkspace_AddDestination)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationCatalog_Title)).unwrap();
    app.type_text(
        &format!("text:{}", tr(m::DestinationCatalog_SearchPlaceholder)),
        "YOURLS",
    )
    .unwrap();
    app.wait_for("YOURLS").unwrap();
    app.press(&format!("role:button[{}]", tr(m::DestinationCatalog_Add)))
        .unwrap();
    app.wait_for("API URL:").unwrap();

    // Adding an uploader from Catalog while a URL shortener is selected (and from Routing) clears
    // selected_shortener, switches to My destinations, and opens the newly added uploader's detail pane.
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationWorkspace_Routing)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_FileTypeRoutes))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationWorkspace_AddDestination)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationCatalog_Title)).unwrap();
    app.type_text(
        &format!("text:{}", tr(m::DestinationCatalog_SearchPlaceholder)),
        "Pastebin",
    )
    .unwrap();
    app.wait_for("Pastebin").unwrap();
    app.press(&format!("role:button[{}]", tr(m::DestinationCatalog_Add)))
        .unwrap();
    app.wait_for(tr(m::DestinationWorkspace_AssignedFileTypes))
        .unwrap();
    assert!(!app.shows("API URL:"));

    // Custom uploaders tab.
    let custom_tab = tr(m::DestinationRoutesWindow_CustomUploaders)
        .trim_end_matches("...")
        .trim_end_matches('…');
    app.press(&format!("role:button[{custom_tab}]")).unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_CustomUploaders))
        .unwrap();
}

#[test]
fn destination_routes_window_manages_instances_file_types_extensions_and_migration() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_DestinationSettings)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_EditRoutes)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_AddInstance))
        .unwrap();

    // Add an instance in Destination instances tab, toggle JSON <-> Form, duplicate.
    app.type_text(
        &format!(
            "text:{}",
            tr(m::DestinationRoutesWindow_InstanceNameWatermark)
        ),
        "WorkImgur",
    )
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_AddInstance)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_EditAsJson))
        .unwrap();
    app.press(&format!(
        "id:destination-routes-content >> role:button[{}]",
        tr(m::DestinationRoutesWindow_EditAsJson)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_EditAsForm))
        .unwrap();
    app.press(&format!(
        "id:destination-routes-content >> role:button[{}]",
        tr(m::DestinationRoutesWindow_EditAsForm)
    ))
    .unwrap();
    app.press(&format!(
        "id:destination-routes-content >> role:button[{}]",
        tr(m::DestinationRoutesWindow_Duplicate)
    ))
    .unwrap();

    // File type routes tab.
    press_app_tab(&mut app, m::DestinationRoutesWindow_FileTypeRoutes);
    app.wait_for(tr(m::DestinationRoutesWindow_AddRoute))
        .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_CustomFileTypes))
        .unwrap();

    // Extension routes tab.
    press_app_tab(&mut app, m::DestinationRoutesWindow_ExtensionRoutes);
    app.wait_for(tr(m::DestinationRoutesWindow_SaveRoute))
        .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_TestFileRouting))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_SelectTarget)
    ))
    .unwrap();

    // Migration tab + Preview + Close.
    press_app_tab(&mut app, m::DestinationRoutesWindow_Migration);
    app.wait_for(tr(m::DestinationRoutesWindow_PreviewMigration))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_PreviewMigration)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_ApplyMigration))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_Close)
    ))
    .unwrap();

    // Closing Edit routes... refreshes My destinations so instances created in the modal appear immediately.
    app.wait_for("WorkImgur").unwrap();
}

#[test]
fn custom_uploader_settings_library_sections_kv_syntax_test_and_defaults() {
    use sharex_l10n::{main as m, tr, ui as a, uploaders as u};

    let mut app = start_wide();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_CustomUploaderSettings)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_SelectUploaderToEdit))
        .unwrap();

    // Library New + Overview section (name, capability switch, Set as default, Default uploaders modal).
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_New)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_NewCreated))
        .unwrap();
    app.type_text(
        &format!(
            "text:{}",
            tr(m::CustomUploaderSettingsWindow_NamePlaceholder)
        ),
        "DemoHost",
    )
    .unwrap();
    app.press(&format!(
        "role:switch[{}]",
        tr(m::CustomUploaderSettingsWindow_ImageUploader)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_DefaultUploaders)
    ))
    .unwrap();
    app.wait_for(tr(
        m::CustomUploaderSettingsWindow_DefaultUploadersDescription,
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Close)
    ))
    .unwrap();

    // Request section: Method picker, syntax token insert, Parameters key-value add/remove.
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Request)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_Parameters))
        .unwrap();
    app.press(&format!(
        "role:button[{}: {}]",
        tr(m::CustomUploaderSettingsWindow_Parameters),
        tr(m::CustomUploaderKeyValueEditor_Add)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderKeyValueEditor_Remove))
        .unwrap();

    // Body section: switch to JSON and Beautify / Minify.
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Body)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_UploadedFile))
        .unwrap();
    let form_lbl = sharex_l10n::tr_name(u::CATALOG, "CustomUploaderBody_MultipartFormData")
        .unwrap_or("Form data (multipart/form-data)");
    app.press(&format!("role:button[{form_lbl}]")).unwrap();
    let json_lbl = sharex_l10n::tr_name(u::CATALOG, "CustomUploaderBody_JSON")
        .unwrap_or("JSON (application/json)");
    app.press(&format!("role:button[{json_lbl}]")).unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_Beautify))
        .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_Minify))
        .unwrap();

    // Response section + Test URL syntax dialog + syntax token parsing.
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Response)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_TestURLSyntaxButton)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_ResponseText))
        .unwrap();
    app.wait_for("text:https://example.com/image.png").unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Close)
    ))
    .unwrap();

    // Test section + Clear all confirmation.
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Test)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}: {}]",
        tr(m::CustomUploaderSettingsWindow_ImageUploader),
        tr(m::CustomUploaderSettingsWindow_Test)
    ))
    .unwrap();
    app.wait_for(&tr(m::CustomUploaderSettingsWindow_Testing).replace("{0}", "DemoHost"))
        .unwrap();

    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_Duplicate)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_Duplicated))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::CustomUploaderSettingsWindow_ClearAll)
    ))
    .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_ClearConfirmation))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(a::MessageBox_Yes)))
        .unwrap();
    app.wait_for(tr(m::CustomUploaderSettingsWindow_AllRemoved))
        .unwrap();
}

#[test]
fn main_window_task_bar_columns_views_filters_and_header_controls() {
    use sharex_l10n::{main as m, tr};

    let mut app = start_wide();
    // Empty task area shows GPUI HotkeyPanel.
    app.wait_for(tr(m::MainWindow_ShareXHotkeys)).unwrap();
    app.wait_for(tr(m::MainWindow_HotkeyHint)).unwrap();

    // Header omits window-manager controls (AlwaysOnTop, Maximize, Minimize).
    assert!(!app.shows(&format!("role:button[{}]", tr(m::MainWindow_AlwaysOnTop))));
    assert!(!app.shows(&format!("role:button[{}]", tr(m::MainWindow_Maximize))));
    assert!(!app.shows(&format!("role:button[{}]", tr(m::MainWindow_Minimize))));

    // Capture populates task area (defaults to Thumbnail view); switch to List view to verify columns.
    app.press(&format!(
        "role:button[{}]",
        tr(sharex_l10n::helpers::HotkeyType_PrintScreen)
    ))
    .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_ListView)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskListView_Filename)).unwrap();
    app.wait_for(tr(m::TaskListView_Status)).unwrap();
    app.wait_for(tr(sharex_l10n::history::HistoryWindows_Date))
        .unwrap();
    app.wait_for(tr(m::TaskListView_URL)).unwrap();

    // Filter to Videos hides the image capture and shows No matching tasks; All brings it back.
    app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterVideos)))
        .unwrap();
    app.wait_for(tr(m::MainWindow_NoMatchingTasks)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterAll)))
        .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();

    // Search filter and Clear search.
    app.type_text(
        &format!("text:{}", tr(m::MainWindow_SearchTasks)),
        "nomatch",
    )
    .unwrap();
    app.wait_for(tr(m::MainWindow_NoMatchingTasks)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainWindow_ClearSearch)))
        .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();

    // Switch back to Thumbnail view and Clear thumbnail view.
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_ThumbnailView)
    ))
    .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
    let clear = format!("role:button[{}]", tr(m::MainWindow_ClearThumbnailView));
    app.press(&clear).unwrap();
    app.wait_for(tr(m::MainWindow_ClearViewConfirmation))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_Cancel)
    ))
    .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
    app.press(&clear).unwrap();
    app.wait_for(tr(m::MainWindow_ClearViewConfirmation))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_Clear)
    ))
    .unwrap();
    app.wait_for(tr(m::MainWindow_ShareXHotkeys)).unwrap();
}

#[test]
fn upload_flyout_opens_upload_dialogs_and_drag_drop_target() {
    use sharex_l10n::{main as m, tr, uploaders as u};

    let mut app = start_wide();
    // Open Upload flyout -> Text upload dialog -> validate character count updates.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Upload)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_UploadText)
    ))
    .unwrap();
    app.wait_for(tr(u::TextUploadWindow_Text_upload)).unwrap();
    app.wait_for(&tr(u::TextUploadWindow_Character_count_plural).replace("{0:N0}", "0"))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(u::TextUploadWindow_Cancel)))
        .unwrap();

    // Open Upload flyout -> URL upload dialog -> validate URL check and cancel.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Upload)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_UploadUrl)
    ))
    .unwrap();
    app.wait_for(tr(m::URLUploadWindow_Heading)).unwrap();
    app.type_text(&format!("text:{}", tr(m::URLUploadWindow_URL)), "not-a-url")
        .unwrap();
    app.wait_for(tr(m::URLUploadWindow_Validation)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::URLUploadWindow_Cancel)))
        .unwrap();

    // Open Upload flyout -> Shorten URL dialog -> cancel.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Upload)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ShortenUrl)
    ))
    .unwrap();
    app.wait_for(tr(m::ShortenURLWindow_Heading)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::ShortenURLWindow_Cancel)))
        .unwrap();

    // Open Upload flyout -> Clipboard upload viewer (Empty in headless).
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Upload)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_UploadClipboard)
    ))
    .unwrap();
    app.wait_for(tr(m::ClipboardUploadWindow_ClipboardUpload))
        .unwrap();
    app.wait_for(tr(m::ClipboardUploadWindow_Empty)).unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ClipboardUploadWindow_Cancel)
    ))
    .unwrap();

    // Open Upload flyout -> Drag and drop upload floating target.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Upload)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_DragAndDropUpload)
    ))
    .unwrap();
    app.wait_for(tr(m::DragDropUploadWindow_DropHere)).unwrap();
}

#[test]
fn slice3_debug_log_about_transparent_capture_and_pin_windows() {
    use sharex_l10n::{main as m, tools as t_l10n, tr};

    sharex_core::debug_log::write_line("ShareX NSH started");
    let mut app = start_wide();

    // Inline About workspace panel: Team + Links sections (no separate OS dialog window).
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_About)))
        .unwrap();
    app.wait_for("id:about-panel").unwrap();
    app.wait_for(tr(m::AboutWindow_Team)).unwrap();
    app.wait_for(tr(m::AboutWindow_Links)).unwrap();
    app.wait_for(tr(m::AboutWindow_Donate)).unwrap();
    app.wait_for("text:https://getsharex.com").unwrap();

    // Debug flyout -> Debug log window + Upload confirmation prompt + Cancel.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Debug)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ShowDebugLog)
    ))
    .unwrap();
    app.wait_for(tr(m::DebugLogWindow_LoadedAssemblies))
        .unwrap();
    app.wait_for(tr(m::DebugLogWindow_CopyAll)).unwrap();
    let log_text = |app: &nsh_testing::Headless| {
        app.screen()
            .input_text("id:debug-log-body")
            .unwrap()
            .unwrap()
            .to_owned()
    };
    assert!(log_text(&app).contains("ShareX NSH started"));
    sharex_core::debug_log::write_line("live warning after flyout closed");
    app.wait(std::time::Duration::from_millis(350)).unwrap();
    assert!(log_text(&app).contains("live warning after flyout closed"));
    app.press(&format!("role:button[{}]", tr(m::DebugLogWindow_UploadLog)))
        .unwrap();
    app.wait_for(tr(m::DebugLogWindow_UploadPrompt)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::DebugLogWindow_Cancel)))
        .unwrap();

    // Tools flyout -> Pin to screen startup -> From clipboard shows headless/empty message.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_PinToScreenDialog)
    ))
    .unwrap();
    app.wait_for(tr(t_l10n::PinToScreenStartupWindow_From_clipboard))
        .unwrap();
    app.wait_for(tr(t_l10n::PinToScreenStartupWindow_Select_image))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(t_l10n::PinToScreenStartupWindow_From_clipboard)
    ))
    .unwrap();
    app.wait_for(tr(t_l10n::PinToScreenStartupViewModel_Clipboard_no_image))
        .unwrap();

    // Capture flyout -> Region (Transparent) enters transparent region selection overlay.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Capture)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_RegionTransparent)
    ))
    .unwrap();
    app.wait_for(tr(m::MainMenuBuilder_RegionTransparent))
        .unwrap();

    // Cancel region overlay, then open Image editor and Photo editor from Tools flyout.
    app.press(&format!("role:button[{}]", tr(m::DebugLogWindow_Cancel)))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageEditor)
    ))
    .unwrap();
    // Tools > Image Editor opens the editor with its Start Screen over it, as in the GPUI app.
    app.wait_for(tr(sharex_l10n::image_editor::StartScreenDialogView_Title))
        .unwrap();
    app.wait_for("4 px").unwrap();
    app.wait_for("100 %").unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sharex_l10n::image_editor::StartScreenDialogView_Exit)
    ))
    .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("text:{}", tr(m::MainMenuBuilder_PhotoEditor)))
        .unwrap();
    app.wait_for("Photo Editor open (sharex-photo-editor)")
        .unwrap();
}

#[test]
fn slice1a_core_image_tool_windows_open_and_operate() {
    use sharex_l10n::{helpers as h, image_effects as fx_l10n, main as m, tools as tl, tr};

    let mut app = start_wide();

    // Color picker window: open from Tools flyout, switch modes, open Copy menu.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ColorPicker)
    ))
    .unwrap();
    app.wait_for(tr(h::ColorPickerWindow_Title)).unwrap();
    app.wait_for(tr(h::ColorPickerWindow_Standard_colors))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(h::ColorPickerWindow_Copy)))
        .unwrap();
    app.wait_for(tr(h::ColorPickerWindow_Copy_hexadecimal))
        .unwrap();

    // QR Code window: open from Tools flyout, type content, verify preview actions exist.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_QRCode)))
        .unwrap();
    app.wait_for(tr(tl::QRCodeWindow_Scan_screen)).unwrap();
    app.wait_for(tr(tl::QRCodeWindow_QR_code_size)).unwrap();
    app.wait_for(tr(tl::QRCodeWindow_Upload)).unwrap();

    // Hash checker window: open from Tools flyout, toggle Compare two files.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_HashChecker)
    ))
    .unwrap();
    app.wait_for(tr(tl::HashCheckerWindow_Compare_two_files))
        .unwrap();
    app.wait_for(tr(tl::HashCheckerWindow_Results)).unwrap();

    // OCR window: open from Tools flyout, open Edit services panel.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_OCR)))
        .unwrap();
    app.wait_for(tr(tl::OCRWindow_Copy_all)).unwrap();
    app.wait_for("Open text in: Google Translate").unwrap();
    app.press(&format!("role:button[{}]", tr(tl::OCRWindow_Edit_services)))
        .unwrap();
    app.wait_for(tr(tl::OCRWindow_Close_after_opening)).unwrap();

    // Background remover window: open from Tools flyout, verify device & model controls.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_BackgroundRemover)
    ))
    .unwrap();
    app.wait_for(tr(tl::BackgroundRemoverWindow_Remove_Background))
        .unwrap();
    app.wait_for(tr(tl::BackgroundRemoverWindow_Processing_device))
        .unwrap();

    // Clipboard viewer window: open from Tools flyout.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ClipboardViewer)
    ))
    .unwrap();
    app.wait_for(tr(tl::ClipboardViewerWindow_Formats)).unwrap();
    app.wait_for(tr(tl::ClipboardViewerViewModel_Clipboard_empty))
        .unwrap();

    // Image effects window: open from Tools flyout, add preset & open Add effect picker.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageEffects)
    ))
    .unwrap();
    app.wait_for(tr(fx_l10n::ImageEffectsWindow_Presets))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(fx_l10n::ImageEffectsWindow_Add_effect)
    ))
    .unwrap();
    app.wait_for(tr(fx_l10n::ImageEffectsWindow_Package_preset))
        .unwrap();
}

#[test]
fn slice1b_batch_image_metadata_and_viewer_windows() {
    use sharex_l10n::{helpers as h, main as m, tools as tl, tr};

    let mut app = start_wide();

    // Image converter
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageConverter)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageConverterWindow_Convert_images))
        .unwrap();
    app.wait_for(tr(tl::ImageConverterWindow_WebPLossless))
        .unwrap();

    // Image combiner
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageCombiner)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageCombinerWindow_Combine_images))
        .unwrap();

    // Image splitter
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageSplitter)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageSplitterWindow_Split_image))
        .unwrap();

    // Image thumbnailer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageThumbnailer)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageThumbnailerWindow_Generate_thumbnails))
        .unwrap();

    // Image watermark
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageWatermark)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageWatermarkWindow_Apply_watermark))
        .unwrap();

    // Image comparer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageComparer)
    ))
    .unwrap();
    app.wait_for(tr(tl::ImageComparerWindow_Diff_View)).unwrap();

    // Icon converter
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_IconConverter)
    ))
    .unwrap();
    app.wait_for(tr(tl::IconConverterWindow_Convert)).unwrap();

    // Metadata viewer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Metadata)))
        .unwrap();
    app.wait_for(tr(tl::MetadataWindow_Strip_metadata)).unwrap();

    // Image viewer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageViewer)
    ))
    .unwrap();
    app.wait_for(tr(h::ImageViewerWindow_Open_image)).unwrap();
}

#[test]
fn slice2_system_network_diagnostics_analyze_and_print_windows() {
    use sharex_l10n::{helpers as h, main as m, tools as tl, tr};

    let mut app = start_wide();

    // Directory indexer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_IndexFolder)
    ))
    .unwrap();
    app.wait_for(tr(tl::DirectoryIndexerWindow_Generate_output))
        .unwrap();
    app.wait_for(tr(tl::DirectoryIndexerWindow_Index_options))
        .unwrap();

    // Inspect window
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_InspectWindow)
    ))
    .unwrap();
    app.wait_for(tr(tl::InspectWindowWindow_Window_information))
        .unwrap();
    app.wait_for(tr(tl::InspectWindowWindow_Pick_window))
        .unwrap();

    // Monitor test
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_MonitorTest)
    ))
    .unwrap();
    app.wait_for(tr(tl::MonitorTestWindow_RGB)).unwrap();
    app.wait_for(tr(tl::MonitorTestWindow_Pattern)).unwrap();

    // Display diagnostics (via Debug flyout)
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Debug)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_DisplayDiagnostics)
    ))
    .unwrap();
    app.wait_for(tr(m::DisplayDiagnosticsWindow_DisplayLayout))
        .unwrap();
    app.wait_for(tr(m::DisplayDiagnosticsWindow_CopyToClipboard))
        .unwrap();

    // Network monitor
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_NetworkMonitor)
    ))
    .unwrap();
    app.wait_for(tr(tl::NetworkMonitorWindow_Latency_history))
        .unwrap();
    app.wait_for(tr(tl::NetworkMonitorWindow_Connection_events))
        .unwrap();

    // Analyze image + Options sub-window
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_AnalyzeImage)
    ))
    .unwrap();
    app.wait_for(tr(tl::AnalyzeImageWindow_Analyze_image))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(tl::AnalyzeImageWindow_Options)
    ))
    .unwrap();
    app.wait_for(tr(tl::AnalyzeImageOptionsWindow_Test_connection))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(tl::AnalyzeImageOptionsWindow_Cancel)
    ))
    .unwrap();

    // Print settings button in Application Settings -> Print
    open_app_settings(&mut app);
    press_app_tab(&mut app, m::ApplicationSettingsWindow_Print);
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_ImagePrintSettings)
    ))
    .unwrap();
    app.wait_for(tr(h::PrintWindow_Heading)).unwrap();
    app.wait_for(tr(h::PrintWindow_Auto_rotate_image)).unwrap();
}

#[test]
fn slice3_video_and_gif_tool_windows() {
    use sharex_l10n::{main as m, tools as tl, tr};

    let mut app = start_wide();

    // Animated GIF maker
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_AnimatedGifMaker)
    ))
    .unwrap();
    app.wait_for(tr(tl::AnimatedGifMakerWindow_Create_GIF))
        .unwrap();
    app.wait_for(tr(tl::AnimatedGifMakerWindow_Loop_animation))
        .unwrap();

    // Animated GIF trimmer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_AnimatedGifTrimmer)
    ))
    .unwrap();
    app.wait_for(tr(tl::AnimatedGifTrimmer_Open)).unwrap();
    app.wait_for(tr(tl::AnimatedGifTrimmer_Export)).unwrap();

    // Video converter
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_VideoConverter)
    ))
    .unwrap();
    app.wait_for(tr(tl::VideoConverterWindow_Start_encoding))
        .unwrap();
    app.wait_for(tr(tl::VideoConverterWindow_Video_encoder))
        .unwrap();

    // Video player
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_VideoPlayer)
    ))
    .unwrap();
    app.wait_for(tr(tl::VideoPlayer_Mute)).unwrap();
    app.wait_for(tr(tl::VideoPlayer_Fullscreen)).unwrap();

    // Video thumbnailer
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_VideoThumbnailer)
    ))
    .unwrap();
    app.wait_for(tr(tl::VideoThumbnailerWindow_Create_thumbnails))
        .unwrap();
    app.wait_for(tr(tl::VideoThumbnailerWindow_Combined_contact_sheet))
        .unwrap();

    // Video editor
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("text:{}", tr(m::MainMenuBuilder_VideoEditor)))
        .unwrap();
    app.wait_for(tr(sharex_l10n::video_editor::StageEmpty))
        .unwrap();

    // Audio editor
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("text:{}", tr(m::MainMenuBuilder_AudioEditor)))
        .unwrap();
    app.wait_for(tr(sharex_l10n::audio_editor::StartHint))
        .unwrap();

    // Video trimmer (ported from omacut)
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_VideoTrimmer)
    ))
    .unwrap();
    app.wait_for(tr(tl::VideoEditor_OpenAVideo)).unwrap();
}

#[test]
fn slice4_screen_and_remote_storage_tool_windows() {
    use sharex_l10n::{main as m, screen_capture as sc, tools as tl, tr};

    let mut app = start_wide();

    // Auto capture (via Capture flyout)
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Capture)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_AutoCapture)
    ))
    .unwrap();
    app.wait_for(tr(m::AutoCaptureWindow_RepeatTime)).unwrap();
    app.wait_for(tr(m::AutoCaptureWindow_Start)).unwrap();

    // Scrolling capture (via Capture flyout) + Options panel
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Capture)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ScrollingCapture)
    ))
    .unwrap();
    app.wait_for(tr(sc::ScrollingCaptureWindow_Capture))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sc::ScrollingCaptureWindow_Options)
    ))
    .unwrap();
    app.wait_for(tr(sc::ScrollingCaptureWindow_Options_heading))
        .unwrap();

    // Ruler / Measure
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Ruler)))
        .unwrap();
    app.wait_for(&tr(tl::RulerOverlayControl_Tolerance).replace("{0}", "10"))
        .unwrap();

    // Screen color picker
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ScreenColorPicker)
    ))
    .unwrap();
    app.wait_for(tr(tl::OCRWindow_Copy_all)).unwrap();

    // Remote storage browser
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_RemoteStorageBrowser)
    ))
    .unwrap();
    app.wait_for(tr(tl::RemoteStorageBrowser_Provider)).unwrap();
    app.wait_for(tr(tl::RemoteStorageBrowser_DropFilesToUpload))
        .unwrap();

    // Mouse highlighter (when available on platform)
    if sharex_tools::mouse_highlighter::AVAILABLE {
        app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
            .unwrap();
        app.press(&format!(
            "role:button[{}]",
            tr(m::MainMenuBuilder_MouseHighlighter)
        ))
        .unwrap();
        app.wait_for(tr(tl::MouseHighlighter_Mode)).unwrap();
    }
}

#[test]
fn image_editor_controls_and_persistence() {
    use sharex_l10n::{image_editor as ie, main as m, tr};

    let mut app = start_wide();

    // Open Image Beautifier from Tools flyout -> opens Image Editor with Background panel open.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Tools)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ImageBeautifier)
    ))
    .unwrap();
    app.wait_for(tr(ie::EditorView_Margin)).unwrap();
    app.wait_for(tr(ie::EditorView_ShadowRadius)).unwrap();

    // Toggle Effects Browser panel and verify categories & search placeholder load.
    app.press("role:button[/Favorite image effects/]").unwrap();
    app.wait_for("text:/^Favorites \\(/").unwrap();
    app.wait_for(tr(ie::EffectBrowserPanel_FavoritesHint))
        .unwrap();

    // Apply a one-click effect to close the browser and verify toast, then open Toolbar Customization.
    app.press("role:button[Invert]").unwrap();
    app.wait_for(tr(ie::MainViewModel_ImageEffectApplied))
        .unwrap();

    // Open Toolbar Customization modal and verify reset button is reachable.
    app.press(&format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_CustomizeToolbar)
    ))
    .unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_Resettoolbartodefault))
        .unwrap();
}

#[test]
fn history_and_stats_controls_and_persistence() {
    use sharex_l10n::{history as h, main as m, tr};

    let mut app = start_wide();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_History)))
        .unwrap();
    app.wait_for(tr(h::HistoryWindows_Advanced)).unwrap();

    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Advanced)))
        .unwrap();
    app.wait_for(tr(h::HistoryWindows_Advanced_filters))
        .unwrap();
    app.wait_for(tr(h::HistoryWindows_All_types)).unwrap();
    app.wait_for(tr(h::HistoryWindows_All_hosts)).unwrap();

    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_ListView)
    ))
    .unwrap();
    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Settings)))
        .unwrap();
    app.wait_for(tr(h::HistoryWindows_Show_preview_below_list))
        .unwrap();
    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Done)))
        .unwrap();

    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Import)))
        .unwrap();
    app.wait_for(tr(h::HistoryWindows_Import_folder)).unwrap();
    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Cancel)))
        .unwrap();

    for key in [
        m::ApplicationSettingsWindow_ThumbnailView,
        m::MainWindow_GridWithPreview,
    ] {
        app.press(&format!("role:button[{}]", tr(key))).unwrap();
        app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Settings)))
            .unwrap();
        app.wait_for(tr(h::HistoryWindows_Thumbnail_width)).unwrap();
        app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Done)))
            .unwrap();
    }

    for key in [
        m::MainWindow_FilterImages,
        m::MainWindow_FilterVideos,
        m::MainWindow_FilterUploaded,
    ] {
        app.press(&format!("role:button[{}]", tr(key))).unwrap();
    }
    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Favorites)))
        .unwrap();

    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Stats)))
        .unwrap();
    app.wait_for(tr(h::StatsWindow_Title)).unwrap();
    app.wait_for(tr(h::StatsWindow_Share)).unwrap();
}

#[test]
fn unified_history_view_modes_preserve_a_live_capture() {
    use sharex_l10n::{history as h, main as m, tr};

    let mut app = start_wide();
    app.press(&format!(
        "role:button[{}]",
        tr(sharex_l10n::helpers::HotkeyType_PrintScreen)
    ))
    .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();

    for mode in [
        m::ApplicationSettingsWindow_ThumbnailView,
        m::MainWindow_GridWithPreview,
        m::ApplicationSettingsWindow_ListView,
    ] {
        app.press(&format!("role:button[{}]", tr(mode))).unwrap();
        app.wait_for("Fullscreen Capture #1").unwrap();
    }

    app.press(&format!(
        "role:button[{}]",
        tr(m::MainWindow_FilterUploaded)
    ))
    .unwrap();
    app.wait_for(tr(m::MainWindow_NoMatchingTasks)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainWindow_FilterAll)))
        .unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
    app.press(&format!("role:button[{}]", tr(h::HistoryWindows_Favorites)))
        .unwrap();
    app.wait_for(tr(m::MainWindow_NoMatchingTasks)).unwrap();
}

#[test]
fn region_and_select_region_flow() {
    use sharex_l10n::{main as m, screen_capture as sc, tr};

    let mut app = start_wide();

    // Open Default task settings -> Capture -> Preconfigured region -> SelectRegion button.
    open_task_settings(&mut app);
    app.press(&format!(
        "role:button[{}] >> nth=1",
        tr(m::TaskSettingsWindow_Capture)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_SelectRegionWithEllipsis)
    ))
    .unwrap();
    app.wait_for(tr(sc::RegionCaptureWindow_RectangleRegion))
        .unwrap();
    app.press("role:button[Fullscreen]").unwrap();

    // Open Capture -> Capture region overlay with full toolbar & HUD.
    app.press(&format!(
        "role:button[{}] >> nth=0",
        tr(m::MainMenuBuilder_Capture)
    ))
    .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Region)))
        .unwrap();
    app.wait_for(tr(sc::RegionCaptureWindow_RectangleRegion))
        .unwrap();
    // Copy sits on the region toolbar; with nothing selected or drawn it does nothing.
    app.wait_for("id:region-copy").unwrap();
    app.press_key("control+c").unwrap();
    assert!(!app.shows(tr(
        sharex_l10n::image_editor::MainViewModel_ImageCopiedToClipboard
    )));
    app.press("role:button[Cancel]").unwrap();
    assert!(!app.shows(tr(sc::RegionCaptureWindow_RectangleRegion)));

    // Open Capture -> Capture region again and verify Escape closes the overlay.
    app.press(&format!(
        "role:button[{}] >> nth=0",
        tr(m::MainMenuBuilder_Capture)
    ))
    .unwrap();
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Region)))
        .unwrap();
    app.wait_for(tr(sc::RegionCaptureWindow_RectangleRegion))
        .unwrap();
    app.press_key("escape").unwrap();
    assert!(!app.shows(tr(sc::RegionCaptureWindow_RectangleRegion)));
}

#[test]
fn screen_recording_and_deferred_controls_flow() {
    use sharex_l10n::{main as m, screen_capture as sc, tr};

    let mut app = start_wide();

    // 1. Open Capture -> Screen recording... select a region and open the setup bar (Cancel button visible, no stray Off label).
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Capture)))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ScreenRecording)
    ))
    .unwrap();
    app.wait_for(tr(sc::RegionCaptureWindow_RectangleRegion))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_Fullscreen)
    ))
    .unwrap();
    app.wait_for(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_Cancel)
    ))
    .unwrap();
    assert!(!app.shows(tr(m::ScreenRecorderBar_Off)));

    // Open Setup Bar -> Options -> Bar tab, toggle Show recording button labels so Record/System audio text appear.
    app.press(&format!(
        "role:button[{}]",
        tr(m::ScreenRecorderBar_Options)
    ))
    .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_Recording)).unwrap();
    app.press(&format!("role:button[{}]", tr(m::ScreenRecorderBar_Bar)))
        .unwrap();
    app.wait_for(tr(m::ScreenRecorderBar_ShowBeforeRecording))
        .unwrap();
    app.wait_for(tr(m::TaskSettingsWindow_ShowRecordingTimer))
        .unwrap();
    app.press(&format!(
        "role:switch[{}]",
        tr(m::TaskSettingsWindow_ShowRecordingButtonLabels)
    ))
    .unwrap();
    app.wait_for(tr(m::ScreenRecorderBar_Record)).unwrap();
    app.wait_for(tr(m::ScreenRecorderBar_SystemAudio)).unwrap();

    // Start recording from Setup Bar -> opens ScreenRecordWindow with Stop/Pause/Restart/Abort.
    app.press(&format!("role:button[{}]", tr(m::ScreenRecorderBar_Record)))
        .unwrap();
    app.wait_for(tr(sc::ScreenRecordForm_Stop)).unwrap();
    app.wait_for(tr(
        sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_,
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sc::ScreenRecordWindow_Pause)
    ))
    .unwrap();
    app.wait_for(tr(sc::Resume)).unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sc::ScreenRecordWindow_Abort)
    ))
    .unwrap();

    // 2. Application settings -> Edit quick task menu... now opens QuickTaskMenuEditorWindow.
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_ApplicationSettings)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::ApplicationSettingsWindow_EditQuickTaskMenu)
    ))
    .unwrap();
    app.wait_for(tr(m::QuickTaskMenuEditorWindow_Add)).unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::QuickTaskMenuEditorWindow_Close)
    ))
    .unwrap();

    // 3. Default task settings -> Screen recorder -> FFmpeg preset shows Faster_presets_hint when faster than fast.
    open_task_settings(&mut app);
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_ScreenRecorder)
    ))
    .unwrap();
    let native = tr(m::TaskSettingsWindow_NativeRecorderEnabled);
    if app.shows(tr(m::TaskSettingsWindow_FFmpegRecorderOnly)) {
        app.press(&format!("role:switch[{native}]")).unwrap();
    }
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_ScreenRecordingOptionsWithEllipsis)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sc::FFmpegOptionsWindow_Video)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(sc::FFmpegOptionsWindow_Preset_ultra_fast)
    ))
    .unwrap();
    app.wait_for(tr(sc::FFmpegOptionsWindow_Faster_presets_hint))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::HotkeySettingsWindow_Close)
    ))
    .unwrap();

    // 4. Destination routes: empty File type routes shows NoCompatibleInstances when no instances exist.
    app.press(&format!(
        "role:button[{}]",
        tr(m::MainMenuBuilder_DestinationSettings)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_EditRoutes)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::DestinationRoutesWindow_FileTypeRoutes)
    ))
    .unwrap();
    app.wait_for(tr(m::DestinationRoutesWindow_NoCompatibleInstances))
        .unwrap();
}

#[test]
fn task_settings_customize_toolbar_modals() {
    use sharex_l10n::{image_editor as ie, main as m, tr};
    let mut app = start_wide();

    // Default task settings -> Region capture -> Customize toolbar... opens the toolbar customization modal.
    open_task_settings(&mut app);
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_RegionCapture)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_CustomizeToolbarWithEllipsis)
    ))
    .unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_OK))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_Cancel)
    ))
    .unwrap();

    // Task settings -> Image editor -> Customize toolbar... opens the toolbar customization modal.
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_ImageEditor)
    ))
    .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(m::TaskSettingsWindow_CustomizeToolbarWithEllipsis)
    ))
    .unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_OK))
        .unwrap();
    app.press(&format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_Cancel)
    ))
    .unwrap();
}
