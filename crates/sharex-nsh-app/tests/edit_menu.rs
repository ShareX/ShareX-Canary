//! A text box in NSH has the edit menu of the platform on a right click: the app adds none over it.

use nsh_core::geometry::{Points, Size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{main as m, tr, ui};

#[test]
fn a_right_click_on_a_text_box_is_left_to_the_platform_edit_menu() {
    // SAFETY: set before spawning the headless engine; this process runs one test.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::App>());
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application)).unwrap();

    let search = tr(ui::SettingsNavigation_Search_settings);
    // The platform draws the menu of a text box (Undo, Cut, Copy, Paste, Select All): the right click is taken by it,
    // and the app opens no menu of its own over it.
    app.right_click(search).unwrap();
    assert!(app.menu().is_none(), "the app must leave the edit menu of a text box to the platform");
}
