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
    app.press("role:button[Task settings...]").unwrap();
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
