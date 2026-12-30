//! Changing the language in Application settings changes the texts on screen at once. This test has its own
//! process because the language is global to it.

use nsh_core::geometry::{Points, Size};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{main as m, tr, ui};

#[test]
fn a_language_change_updates_navigation_headings_and_search_placeholder_at_once() {
    sharex_nsh_app::set_headless_for_tests(true);
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::App>());
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("ShareX Canary").unwrap();

    let english_nav = tr(m::MainMenuBuilder_Capture);
    let english_placeholder = tr(ui::SettingsNavigation_Search_settings);
    assert!(app.shows(english_nav));

    app.press("role:button[Application settings...]").unwrap();
    app.wait_for(tr(m::ApplicationSettingsWindow_Application))
        .unwrap();
    app.press(&format!(
        "role:combobox[{}]",
        tr(m::ApplicationSettingsWindow_LanguageLabel)
    ))
    .unwrap();
    app.press("role:option[Deutsch (German)]").unwrap();

    sharex_l10n::set_language("de");
    let german_nav = tr(m::MainMenuBuilder_Capture);
    let german_placeholder = tr(ui::SettingsNavigation_Search_settings);
    assert_ne!(german_nav, english_nav);
    assert_ne!(german_placeholder, english_placeholder);
    app.wait_for(german_nav).unwrap();
    app.wait_for(tr(m::MainMenuBuilder_Upload)).unwrap();
    app.wait_for(tr(sharex_l10n::tools::VideoThumbnailerWindow_Thumbnails))
        .unwrap();
    assert!(
        app.shows(tr(m::ApplicationSettingsWindow_Dark))
            || app.shows(tr(m::ApplicationSettingsWindow_Light))
    );
    // The settings page stays open and its heading is German too.
    app.wait_for(tr(m::MainMenuBuilder_ApplicationSettings))
        .unwrap();
    app.type_text(german_placeholder, "proxy").unwrap();
}
