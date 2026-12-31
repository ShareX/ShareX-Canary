//! The longest takeover question and failure message have to leave their buttons inside the window. A file of its
//! own: the language is set for the whole process.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_l10n::{helpers, main as m, tr};

fn assert_inside_window(app: &mut Headless, label: &str) {
    let selector = format!("role:button[{label}]");
    app.wait_for(&selector).unwrap();
    let window = app.window_state("csharp-takeover").unwrap().unwrap().content_bounds.size;
    let button = app.screen().layout(&selector).unwrap().expect("button has layout").bounds;
    println!("{label}: bottom {} of {}", button.origin.y.0 + button.size.height.0, window.height.0);
    assert!(
        button.origin.y.0 >= 0.0 && button.origin.y.0 + button.size.height.0 <= window.height.0,
        "{label} is outside the {window:?} window: {button:?}"
    );
}

#[test]
fn takeover_buttons_stay_inside_the_window_with_every_item_in_german() {
    sharex_nsh_app::set_headless_for_tests(true);
    sharex_l10n::set_language("de");
    let mut config = EngineConfig::new(Root::of::<sharex_nsh_app::TakeoverPromptForTests>());
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    let yes = tr(m::TaskSettingsWindow_Yes);

    assert_inside_window(&mut app, yes);
    assert_inside_window(&mut app, tr(m::TaskSettingsWindow_No));

    // Nothing can be moved headless, so Yes leads to the failure message with the same seven items.
    app.press(&format!("role:button[{yes}]")).unwrap();
    assert_inside_window(&mut app, tr(helpers::ErrorWindow_OK));
}
