//! Saving from the exit question, with the save ShareX runs: in the background, not the direct one of the other tests.

use image::{Rgba, RgbaImage};
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_annotate::{EditorOptions, EditorTool, Modifiers, Point};
use sharex_nsh_editor::{EditorConfig, EditorSession, editor_window};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const EDITOR: &str = "sharex-nsh-editor";

fn image_path() -> PathBuf {
    std::env::temp_dir().join(format!("sharex-save-on-exit-{}.png", std::process::id()))
}

#[component]
fn EditedImage() -> impl IntoElement {
    let open = signal(true);
    let image = RgbaImage::from_pixel(64, 48, Rgba([20, 40, 200, 255]));
    let mut session =
        EditorSession::with_options(image, Some(image_path()), EditorOptions::default(), EditorConfig::default());
    session.editor.set_tool(EditorTool::Rectangle);
    session.editor.press(Point::new(10.0, 10.0), Modifiers::default());
    session.editor.drag(Point::new(50.0, 40.0), Modifiers::default());
    session.editor.release(Point::new(50.0, 40.0), Modifiers::default());
    view().flex_1().child(editor_window(
        ShareXTheme::new(true),
        open,
        stored(RefCell::new(Some(session))),
        signal(None),
        signal(EditorTool::Rectangle),
        |_| {},
        move || open.set(false),
    ))
}

#[test]
fn yes_saves_the_image_and_then_closes_the_editor() {
    sharex_nsh_editor::set_headless_for_tests(false);
    let path = image_path();
    let _ = std::fs::remove_file(&path);
    let mut config = EngineConfig::new(Root::of::<EditedImage>());
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("id:editor-canvas").unwrap();
    app.settle();
    app.press_window_close(EDITOR).unwrap();
    app.press("role:button[Yes]").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.window_ids().unwrap().iter().any(|id| id == EDITOR) {
        assert!(Instant::now() < deadline, "the editor never closed");
        app.wait(Duration::from_millis(20)).unwrap();
    }
    let saved = image::open(&path).expect("the saved image").to_rgba8();
    std::fs::remove_file(&path).unwrap();
    assert!(saved.pixels().any(|p| p.0 != [20, 40, 200, 255]), "with the edit");
}
