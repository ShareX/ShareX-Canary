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
    app.wait_for("Dark theme").unwrap();
    app.press("role:button[Tools]").unwrap();
    app.wait_for("Preview restart effect").unwrap();
    app.press("role:button[Preview restart effect]").unwrap();
    app.wait_for("Dismiss Preview").unwrap();
}
