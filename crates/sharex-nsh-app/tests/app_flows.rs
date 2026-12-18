//! Headless NSH integration tests for ShareX-Canary.

use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

fn start() -> Headless {
    // SAFETY: set once before spawning headless engine in test process.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut app = Headless::start(EngineConfig::new(Root::of::<sharex_nsh_app::App>())).unwrap();
    app.wait_for("Capture Fullscreen").unwrap();
    app
}

#[test]
fn captures_fullscreen_and_populates_history() {
    let mut app = start();
    app.press("role:button[Capture Fullscreen]").unwrap();
    app.wait_for("Fullscreen Capture #1").unwrap();
}

#[test]
fn switches_sections_and_toggles_settings() {
    let mut app = start();
    app.press("role:button[Application settings...]").unwrap();
    app.wait_for("Copy image to clipboard").unwrap();
    app.press("role:button[Tools]").unwrap();
    app.wait_for("Preview restart effect").unwrap();
}

#[test]
fn previews_and_dismisses_restart_fx() {
    let mut app = start();
    app.press("role:button[Tools]").unwrap();
    app.wait_for("Preview restart effect").unwrap();
    app.press("role:button[Preview restart effect]").unwrap();
    app.wait_for("Dismiss Preview").unwrap();
    app.press("role:button[Dismiss Preview]").unwrap();
    assert!(app.screen().shows("Preview restart effect"));
}
