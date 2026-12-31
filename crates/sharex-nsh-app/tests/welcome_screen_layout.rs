//! The welcome screen has to fit a 768 pixel high screen with a taskbar, with its button inside the window. A file
//! of its own: the language is set for the whole process.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{enum_description, main as m, tr};

/// 768, less a 48 pixel taskbar and a 31 pixel title bar, which Windows adds around the window's content.
const TALLEST_CONTENT: f32 = 689.0;

#[test]
fn welcome_screen_and_its_button_fit_a_768_pixel_high_screen_in_german() {
    sharex_nsh_app::set_headless_for_tests(true);
    sharex_l10n::set_language("de");
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::WelcomeScreenForTests>());
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    let selector = format!("role:button[{}]", tr(m::StartScreen_GetStarted));

    app.wait_for(&selector).unwrap();
    assert_button_fits(&mut app, &selector);

    // The open language list makes the content taller than the window: it scrolls, and the button stays.
    app.press(&format!("role:button[{}]", enum_description("SupportedLanguage", "Automatic", "Automatic"))).unwrap();
    app.wait_for("role:button[English]").unwrap();
    assert_button_fits(&mut app, &selector);
}

fn assert_button_fits(app: &mut Headless, selector: &str) {
    let window = app.window_state("start-screen").unwrap().unwrap().content_bounds.size;
    let button = app.screen().layout(selector).unwrap().expect("button has layout").bounds;
    println!("button bottom {} of {}", button.origin.y.0 + button.size.height.0, window.height.0);
    assert!(window.height.0 <= TALLEST_CONTENT, "{window:?} does not fit the screen");
    assert!(
        button.origin.y.0 >= 0.0 && button.origin.y.0 + button.size.height.0 <= window.height.0,
        "the button is outside the {window:?} window: {button:?}"
    );
}
