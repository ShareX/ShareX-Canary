//! The task settings sidebar on a short screen: the last entry (Advanced) can be reached.

use nsh_core::geometry::{Points, Size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{main as m, tr};

fn start(height: f32) -> Headless {
    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::App>());
    config.viewport = Size::new(Points(1280.0), Points(height));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();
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
    app.wait_for("After capture tasks").unwrap();
    app
}

/// The sidebar keeps the height of all its entries (it is not squeezed) and is inside the page's scroll view, so the
/// last entry is reachable by scrolling on a short screen, and shows in full on an 800 px high one.
#[test]
fn the_last_task_settings_page_is_reachable_on_a_short_screen() {
    let advanced = tr(m::TaskSettingsWindow_Advanced);
    for height in [800.0_f32, 480.0] {
        let mut app = start(height);
        let selector = format!("role:button[{advanced}]");
        app.press(&selector)
            .unwrap_or_else(|e| panic!("{height} px: {e:?}"));
        app.wait_for(tr(m::TaskSettingsWindow_ProcessImagesDuringFileUpload))
            .unwrap();
        let entry = app.screen().layout(&selector).unwrap().unwrap().bounds;
        assert!(
            entry.size.height.0 >= 30.0,
            "{height} px: the Advanced entry is squeezed: {entry:?}"
        );
        // The scroll view around it, and how far down its content reaches.
        let nodes = app.screen().layout_nodes();
        let scroll = nodes
            .iter()
            .rfind(|n| {
                n.scroll.as_ref().is_some_and(|s| !s.horizontal)
                    && n.bounds.origin.x.0 <= entry.origin.x.0
                    && n.bounds.origin.x.0 + n.bounds.size.width.0
                        >= entry.origin.x.0 + entry.size.width.0
            })
            .unwrap_or_else(|| panic!("{height} px: the Advanced entry is not in a scroll view"));
        let content = scroll
            .scroll
            .as_ref()
            .and_then(|s| s.content_size)
            .expect("the scroll view has a content size");
        let needed = entry.origin.y.0 + entry.size.height.0 - scroll.bounds.origin.y.0;
        assert!(
            content.height.0 + 1.0 >= needed,
            "{height} px: the scroll content ({}) stops above the last entry ({needed})",
            content.height.0
        );
    }
}
