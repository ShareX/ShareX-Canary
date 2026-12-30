//! Layout-bounds regression tests for NSH settings and destination views.
//!
//! Catches flexbox overflow bugs where wrapped chip groups (e.g. Amazon S3
//! Storage Class) push left over the sidebar or right past the viewport.

use nsh_core::geometry::{Points, Size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{main as m, tr};

fn start_at(width: f32, height: f32) -> Headless {
    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::App>());
    config.viewport = Size::new(Points(width), Points(height));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app
}

#[test]
fn amazon_s3_storage_class_chips_stay_inside_right_pane_at_960x620() {
    let mut app = start_at(960.0, 620.0);
    app.press("role:button[Destination settings...]").unwrap();
    app.wait_for(tr(m::DestinationWorkspace_AddDestination))
        .unwrap();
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
    app.wait_for("Amazon S3 Standard").unwrap();

    let sidebar_item = app
        .screen()
        .layout("role:button[/^Amazon S3/] >> nth=0")
        .unwrap()
        .expect("Amazon S3 instance list button has layout")
        .bounds;
    let sidebar_right = sidebar_item.origin.x.0 + sidebar_item.size.width.0;

    for class in sharex_uploaders::config::AmazonS3StorageClass::ALL {
        let name = class.name();
        let label = sharex_l10n::enum_description("AmazonS3StorageClass", name, name);
        let sel = format!("role:button[{label}]");
        let bounds = app
            .screen()
            .layout(&sel)
            .unwrap()
            .unwrap_or_else(|| panic!("missing layout for {sel}"))
            .bounds;
        assert!(
            bounds.origin.x.0 >= sidebar_right - 1.0,
            "{label} overflowed left over the sidebar: chip x={} < sidebar_right={sidebar_right} (bounds={bounds:?})",
            bounds.origin.x.0
        );
        assert!(
            bounds.origin.x.0 + bounds.size.width.0 <= 960.0 + 1.0,
            "{label} overflowed right past viewport: right={} > 960.0 (bounds={bounds:?})",
            bounds.origin.x.0 + bounds.size.width.0
        );
    }
}

#[test]
fn task_and_app_settings_keep_widgets_inside_960x620_viewport() {
    let mut app = start_at(960.0, 620.0);
    // Task settings live inside Application settings since the settings restructure:
    // open it, collapse Application so task-only tabs are unambiguous, then pick General.
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application))
        .unwrap();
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
    app.wait_for(tr(m::TaskSettingsWindow_Advanced)).unwrap();

    for node in app.screen().layout_nodes() {
        let b = node.bounds;
        if b.size.width.0 <= 0.0 || b.size.height.0 <= 0.0 {
            continue;
        }
        assert!(
            b.origin.x.0 >= -1.0,
            "task settings node overflowed left edge: {b:?}"
        );
    }
}

#[test]
fn about_window_preview_restart_effect_triggers_full_window_overlay() {
    let mut app = start_at(960.0, 620.0);
    app.press("role:button[About...]").unwrap();
    app.wait_for("id:about-panel").unwrap();
    app.wait_for(tr(m::AboutWindow_Team)).unwrap();

    let panel = app
        .screen()
        .layout("id:about-panel")
        .unwrap()
        .expect("Inline About panel should have layout")
        .bounds;
    assert!(
        panel.origin.x.0 >= 230.0 && panel.size.width.0 > 500.0 && panel.size.height.0 > 450.0,
        "Inline About panel should fill workspace to the right of sidebar: {panel:?}"
    );

    // Triggering the GPU restart FX preview from Debug flyout overlays the full main window.
    app.press(&format!("role:button[{}]", tr(m::MainMenuBuilder_Debug)))
        .unwrap();
    let btn_sel = format!("role:button[{}]", tr(m::AboutWindow_PreviewUpdateEffect));
    app.wait_for(&btn_sel).unwrap();
    app.press(&btn_sel).unwrap();
    app.wait_for("id:update-beam-overlay").unwrap();
}

#[test]
fn about_window_rate_limit_message_fits_and_retry_checks_again() {
    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(
        Root::of::<sharex_nsh_app::AppWithRateLimitedUpdateCheckForTests>()
            .capabilities(sharex_nsh_app::app_capabilities()),
    );
    config.viewport = Size::new(Points(960.0), Points(620.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("id:about-panel").unwrap();

    let time = chrono::DateTime::UNIX_EPOCH
        .with_timezone(&chrono::Local)
        .format("%H:%M");
    let message = tr(m::AboutWindow_UpdateCheckRateLimited).replace("{0}", &time.to_string());
    app.wait_for(&format!("text:{message}")).unwrap();
    let retry = format!(
        "id:about-panel >> role:button[{}]",
        tr(sharex_l10n::ui::MessageBox_Retry)
    );
    let panel = app
        .screen()
        .layout("id:about-panel")
        .unwrap()
        .unwrap()
        .bounds;
    let link = app.screen().layout(&retry).unwrap().unwrap().bounds;
    assert!(
        link.origin.x.0 >= panel.origin.x.0
            && link.origin.x.0 + link.size.width.0 <= panel.origin.x.0 + 300.0
            && link.origin.y.0 + link.size.height.0 <= 620.0,
        "Retry should stay inside the 300px side panel: {link:?}"
    );

    app.press(&retry).unwrap();
    app.wait_for(tr(m::AboutWindow_UpToDate)).unwrap();
}

#[test]
fn destinations_flyout_keeps_long_headers_inside_bounds_without_overlap() {
    let mut app = start_at(960.0, 620.0);
    app.press("role:button[Destination settings...]").unwrap();
    let add = tr(m::DestinationWorkspace_AddDestination);
    app.wait_for(add).unwrap();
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

    // Duplicate several times so the active instance name exceeds the old 280 px flyout width
    // and tests truncation on arbitrarily long names too.
    let dup = format!("role:button[{}]", tr(m::DestinationRoutesWindow_Duplicate));
    let mut long_name = String::from("Amazon S3");
    for _ in 0..3 {
        app.press(&dup).unwrap();
        long_name.push_str(" (copy)");
        app.wait_for(&long_name).unwrap();
    }

    let image_header = |name: &str| {
        tr(m::TaskSettingsForm_UpdateUploaderMenuNames_Image_uploader___0_).replace("{0}", name)
    };
    let not_configured = tr(m::HotkeySettingsWindow_NotConfigured);

    app.press("role:button[Destinations]").unwrap();
    app.wait_for("id:destinations-flyout").unwrap();
    app.press(&format!(
        "id:destinations-flyout >> role:button[{}]",
        image_header(not_configured)
    ))
    .unwrap();
    app.press(&format!(
        "id:destinations-flyout >> role:button[{long_name}]"
    ))
    .unwrap();
    let active_header = image_header(&long_name);
    app.wait_for(&active_header).unwrap();

    let flyout = app
        .screen()
        .layout("id:destinations-flyout")
        .unwrap()
        .expect("destinations flyout should have layout")
        .bounds;
    let flyout_left = flyout.origin.x.0;
    let flyout_right = flyout_left + flyout.size.width.0;
    assert!(
        flyout.size.width.0 >= 340.0,
        "destinations flyout should be widened to fit realistic instance names: {flyout:?}"
    );

    let header_sel = format!("id:destinations-flyout >> role:button[{active_header}]");
    let header_bounds = app
        .screen()
        .layout(&header_sel)
        .unwrap()
        .expect("active image header should have layout")
        .bounds;
    assert!(
        header_bounds.origin.x.0 >= flyout_left - 1.0
            && header_bounds.origin.x.0 + header_bounds.size.width.0 <= flyout_right + 1.0,
        "header button overflowed destinations flyout: header={header_bounds:?}, flyout={flyout:?}"
    );

    // Every section header and expanded destination row inside the flyout must stay within the flyout bounds
    // and never overlap vertically.
    let mut prev_bottom: Option<f32> = None;
    for label in [
        active_header,
        long_name.clone(),
        tr(m::TaskSettingsForm_UpdateUploaderMenuNames_Text_uploader___0_)
            .replace("{0}", not_configured),
        tr(m::TaskSettingsForm_UpdateUploaderMenuNames_File_uploader___0_)
            .replace("{0}", not_configured),
        tr(m::TaskSettingsForm_UpdateUploaderMenuNames_URL_shortener___0_)
            .replace("{0}", not_configured),
        tr(m::MainMenuBuilder_DestinationSettings).to_owned(),
    ] {
        let sel = format!("id:destinations-flyout >> role:button[{label}]");
        let b = app
            .screen()
            .layout(&sel)
            .unwrap()
            .unwrap_or_else(|| panic!("missing flyout button layout for {sel}"))
            .bounds;
        assert!(
            b.origin.x.0 >= flyout_left - 1.0
                && b.origin.x.0 + b.size.width.0 <= flyout_right + 1.0,
            "flyout item overflowed flyout bounds: {label} bounds={b:?}, flyout={flyout:?}"
        );
        if let Some(bottom) = prev_bottom {
            assert!(
                b.origin.y.0 >= bottom - 1.0,
                "flyout item overlapped previous item: {label} top={} < prev_bottom={bottom}",
                b.origin.y.0
            );
        }
        prev_bottom = Some(b.origin.y.0 + b.size.height.0);
    }
}

#[test]
fn about_build_details_stay_inside_the_right_pane_closed_and_open() {
    for (width, height) in [(960.0, 620.0), (760.0, 520.0)] {
        let mut app = start_at(width, height);
        app.press("role:button[About...]").unwrap();
        app.wait_for("id:about-built-with").unwrap();
        let panel = app
            .screen()
            .layout("id:about-panel")
            .unwrap()
            .expect("About panel")
            .bounds;
        let assert_inside = |app: &mut Headless, selector: &str| {
            let b = app
                .screen()
                .layout(selector)
                .unwrap()
                .unwrap_or_else(|| panic!("missing layout for {selector}"))
                .bounds;
            assert!(
                b.size.width.0 > 0.0
                    && b.origin.x.0 >= panel.origin.x.0 - 1.0
                    && b.origin.x.0 + b.size.width.0 <= width + 1.0,
                "{selector} is outside the About panel at {width}x{height}: {b:?}, panel={panel:?}"
            );
        };
        let toggle = "role:button[/All components/]";
        let copy = "role:button[Copy details]";
        for selector in ["id:about-built-with", "id:about-nsh-commit", toggle, copy] {
            assert_inside(&mut app, selector);
        }
        assert!(
            app.screen()
                .layout("id:about-component-list")
                .unwrap()
                .is_none(),
            "the full list starts closed"
        );
        // FFmpeg is not loaded in tests; the look for its files finishes off the UI thread.
        app.wait_for(tr(m::AboutWindow_NotLoaded)).unwrap();

        app.press(toggle).unwrap();
        app.wait_for("id:about-component-list").unwrap();
        assert_inside(&mut app, "id:about-component-list");
        assert_inside(&mut app, "id:about-component-filter");
        app.type_text("id:about-component-filter", "nsh-core")
            .unwrap();
        app.wait_for("nsh-core").unwrap();
    }
}

#[test]
fn about_links_stay_inside_the_right_pane_in_a_narrow_window() {
    for (width, height) in [(900.0, 740.0), (800.0, 740.0), (760.0, 520.0)] {
        let mut app = start_at(width, height);
        app.press("role:button[About...]").unwrap();
        app.wait_for("id:about-built-with").unwrap();
        for url in [
            "https://getsharex.com/privacy-policy",
            "https://store.steampowered.com/app/400040/ShareX/",
            "https://apps.microsoft.com/detail/9nblggh4z1sp",
        ] {
            let selector = format!("role:button[{url}]");
            let b = app
                .screen()
                .layout(&selector)
                .unwrap()
                .unwrap_or_else(|| panic!("missing layout for {url}"))
                .bounds;
            assert!(
                b.origin.x.0 + b.size.width.0 <= width - 14.0,
                "{url} is clipped at {width}x{height}: {b:?}"
            );
        }
    }
}
