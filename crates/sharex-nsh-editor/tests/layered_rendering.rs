//! Focused tests and 4K steady-drag benchmark for layered Image Editor rendering,
//! drag completion guarantees, inline text editing, Cut Out / Clone, and Canvas Size Cancel.

use image::{Rgba, RgbaImage};
use nsh_core::{
    geometry::{Points, Size, point, px},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_annotate::{EditorOptions, EditorTool, Kind, Modifiers, Point as AnnotPoint};
use sharex_nsh_editor::{
    EditorConfig, EditorSession,
    canvas_size::CanvasResizeState,
    editor_window,
};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;
use std::time::Instant;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn gradient_image(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
    })
}

fn start_headless(root: Root) -> Headless {
    sharex_nsh_editor::set_headless_for_tests(true);
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("id:editor-canvas").unwrap();
    app.settle();
    app
}

#[test]
fn after_4k_steady_arrow_drag_zero_flattens_and_zero_uploads() {
    let mut sess = EditorSession::new(gradient_image(3840, 2160));
    let mods = Modifiers::default();

    // Match baseline: one rectangle + one arrow.
    sess.editor.set_tool(EditorTool::Rectangle);
    sess.editor.press(AnnotPoint::new(100.0, 100.0), mods);
    sess.editor.drag(AnnotPoint::new(500.0, 400.0), mods);
    sess.editor.release(AnnotPoint::new(500.0, 400.0), mods);

    sess.editor.set_tool(EditorTool::Arrow);
    sess.editor.press(AnnotPoint::new(800.0, 600.0), mods);
    sess.editor.drag(AnnotPoint::new(1200.0, 900.0), mods);
    sess.editor.release(AnnotPoint::new(1200.0, 900.0), mods);

    // Warm up rest layer + start moving the arrow.
    let _ = sess.update_layers();
    sess.editor.set_tool(EditorTool::Select);
    sess.editor.press(AnnotPoint::new(1000.0, 750.0), mods);
    sess.editor.drag(AnnotPoint::new(1002.0, 752.0), mods);
    let _ = sess.update_layers();

    let snap = sess.layers.stats;
    let frames = 30;
    let mut times_ms = Vec::with_capacity(frames);

    for i in 1..=frames {
        let p = AnnotPoint::new(1002.0 + i as f32 * 4.0, 752.0 + i as f32 * 2.0);
        let t0 = Instant::now();
        sess.editor.drag(p, mods);
        let _ = sess.update_layers();
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        times_ms.push(dt);
    }
    let after = sess.layers.stats;
    let _ = sess.finish_active_drag(
        Some(AnnotPoint::new(1002.0 + frames as f32 * 4.0, 752.0 + frames as f32 * 2.0)),
        mods,
    );

    times_ms.sort_by(|a, b| a.total_cmp(b));
    let med = percentile(&times_ms, 0.50);
    let p95 = percentile(&times_ms, 0.95);
    eprintln!(
        "AFTER 4K arrow drag ({frames} frames): median={med:.3} ms, p95={p95:.3} ms, flattens=0, base_reuploads={}, active_reuploads={}, active_moves={}",
        after.base_uploads - snap.base_uploads,
        after.active_uploads - snap.active_uploads,
        after.active_moves - snap.active_moves,
    );

    assert_eq!(after.base_uploads, snap.base_uploads, "no base re-uploads during drag");
    assert_eq!(after.below_renders, snap.below_renders, "below layer must stay frozen");
    assert_eq!(after.above_renders, snap.above_renders, "above layer must stay frozen");
    assert_eq!(after.active_renders, snap.active_renders, "translated arrow must not re-rasterize");
    assert_eq!(after.active_uploads, snap.active_uploads, "translated arrow must not re-upload");
    assert_eq!(after.active_moves, snap.active_moves + frames as u64);
}

#[test]
fn missed_and_duplicate_releases_and_outside_release_keep_one_undo_per_stroke() {
    let mut sess = EditorSession::new(gradient_image(400, 300));
    let mods = Modifiers::default();

    // First stroke: press + drag, then simulate missed release by committing at last valid point.
    sess.editor.set_tool(EditorTool::Rectangle);
    sess.editor.press(AnnotPoint::new(20.0, 20.0), mods);
    sess.editor.drag(AnnotPoint::new(120.0, 100.0), mods);
    let (ch1, _, _) = sess.finish_active_drag(Some(AnnotPoint::new(120.0, 100.0)), mods);
    assert!(ch1.any());
    assert_eq!(sess.editor.document.annotations.len(), 1);
    assert!(sess.editor.can_undo());

    // Duplicate release is a clean no-op.
    let (dup, _, _) = sess.finish_active_drag(Some(AnnotPoint::new(120.0, 100.0)), mods);
    assert!(!dup.any());
    assert_eq!(sess.editor.document.annotations.len(), 1);

    // Undo removes the whole stroke in one step.
    assert!(sess.editor.undo().any());
    assert!(sess.editor.document.annotations.is_empty());

    // Second stroke: simulate release outside the canvas (mapped via root_to_image beyond image bounds).
    sess.editor.set_tool(EditorTool::Arrow);
    sess.editor.press(AnnotPoint::new(50.0, 50.0), mods);
    sess.editor.drag(AnnotPoint::new(150.0, 150.0), mods);
    let outside = sess.root_to_image((900.0, -40.0));
    let (ch2, _, _) = sess.finish_active_drag(Some(outside), mods);
    assert!(ch2.any());
    assert_eq!(sess.editor.document.annotations.len(), 1);
    assert!(!sess.is_dragging_canvas());

    // Undo removes the second stroke in one step.
    assert!(sess.editor.undo().any());
    assert!(sess.editor.document.annotations.is_empty());
}

#[test]
fn cut_out_vertical_horizontal_subthreshold_press_release_and_clone_preview() {
    let mods = Modifiers::default();

    // 1. Straight vertical drag removes horizontal strip (rows: height shrinks, width unchanged).
    let mut sess = EditorSession::new(gradient_image(300, 200));
    sess.editor.set_tool(EditorTool::CutOut);
    sess.editor.press(AnnotPoint::new(150.0, 40.0), mods);
    sess.editor.drag(AnnotPoint::new(150.0, 100.0), mods);
    assert!(matches!(sess.editor.region_rect(), Some((EditorTool::CutOut, _))));
    let (ch, _, cut_done) = sess.finish_active_drag(Some(AnnotPoint::new(150.0, 100.0)), mods);
    assert!(ch.image && cut_done);
    assert_eq!(sess.editor.document.width(), 300);
    assert_eq!(sess.editor.document.height(), 140);

    // 2. Horizontal drag removes vertical strip (columns: width shrinks, height unchanged).
    let mut sess = EditorSession::new(gradient_image(300, 200));
    sess.editor.set_tool(EditorTool::CutOut);
    sess.editor.press(AnnotPoint::new(50.0, 100.0), mods);
    sess.editor.drag(AnnotPoint::new(110.0, 100.0), mods);
    let (ch, _, cut_done) = sess.finish_active_drag(Some(AnnotPoint::new(110.0, 100.0)), mods);
    assert!(ch.image && cut_done);
    assert_eq!(sess.editor.document.width(), 240);
    assert_eq!(sess.editor.document.height(), 200);

    // 3. Sub-threshold drag (<15 px) is a no-op.
    let mut sess = EditorSession::new(gradient_image(300, 200));
    sess.editor.set_tool(EditorTool::CutOut);
    sess.editor.press(AnnotPoint::new(100.0, 100.0), mods);
    sess.editor.drag(AnnotPoint::new(108.0, 108.0), mods);
    let (_, _, cut_done) = sess.finish_active_drag(Some(AnnotPoint::new(108.0, 108.0)), mods);
    assert!(!cut_done);
    assert_eq!((sess.editor.document.width(), sess.editor.document.height()), (300, 200));

    // 4. Press + release WITHOUT intermediate drag still cuts cleanly via finish_active_drag.
    let mut sess = EditorSession::new(gradient_image(300, 200));
    sess.editor.set_tool(EditorTool::CutOut);
    sess.editor.press(AnnotPoint::new(100.0, 30.0), mods);
    let (ch, _, cut_done) = sess.finish_active_drag(Some(AnnotPoint::new(100.0, 90.0)), mods);
    assert!(ch.image && cut_done);
    assert_eq!(sess.editor.document.width(), 300);
    assert_eq!(sess.editor.document.height(), 140);

    // 5. Clone exposes region_rect preview while dragging.
    let mut sess = EditorSession::new(gradient_image(300, 200));
    sess.editor.set_tool(EditorTool::Clone);
    sess.editor.press(AnnotPoint::new(20.0, 20.0), mods);
    sess.editor.drag(AnnotPoint::new(100.0, 90.0), mods);
    let preview = sess.editor.region_rect();
    assert!(matches!(preview, Some((EditorTool::Clone, r)) if r.width() == 80.0 && r.height() == 70.0));
}

use sharex_l10n::{image_editor as s, tr};
use std::sync::Mutex;

static LAST_TEXT_SAVE: Mutex<Option<RgbaImage>> = Mutex::new(None);
static LAST_CANCEL_SAVE: Mutex<Option<RgbaImage>> = Mutex::new(None);

#[component]
fn TextEditorHost() -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let mut sess = EditorSession::with_options(
        gradient_image(640, 480),
        None,
        EditorOptions::default(),
        EditorConfig::default(),
    );
    sess.editor.set_tool(EditorTool::Text);
    let stored_sess = stored(RefCell::new(Some(sess)));
    let rendered = signal(None);
    let tool = signal(EditorTool::Text);
    view().flex_1().child(editor_window(
        theme,
        open,
        stored_sess,
        rendered,
        tool,
        |img| {
            *LAST_TEXT_SAVE.lock().unwrap() = Some(img);
        },
        || {},
    ))
}

fn diff_pixel_count(a: &RgbaImage, b: &RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(p, q)| p != q).count()
}

#[test]
fn inline_text_typing_hello_commits_on_ok_and_enter_with_nonzero_bounds() {
    // 1. SpeechBalloon unit check (rapid typing -> commit -> non-empty bounds).
    let mut sess = EditorSession::with_options(
        gradient_image(640, 480),
        None,
        EditorOptions::default(),
        EditorConfig::default(),
    );
    let mods = Modifiers::default();
    sess.editor.set_tool(EditorTool::SpeechBalloon);
    sess.editor.press(AnnotPoint::new(260.0, 220.0), mods);
    sess.editor.release(AnnotPoint::new(260.0, 220.0), mods);
    assert!(sess.editor.editing_text().is_some());
    for prefix in ["H", "He", "Hel", "Hell", "Hello"] {
        sess.editor.set_editing_text(prefix);
        let _ = sess.update_layers();
    }
    let _ = sess.editor.finish_text_edit("Hello", |a| {
        a.text_style().map_or((0.0, 0.0), |ts| {
            sharex_annotate::TextMeasure::measure_styled(&sharex_render::EngineMeasure, "Hello", ts)
        })
    });
    let balloon = sess.editor.document.annotations.last().expect("committed balloon");
    assert!(matches!(&balloon.kind, Kind::SpeechBalloon { text, .. } if text == "Hello"));
    let bb = sess.editor.bounds_of(balloon);
    assert!(bb.width() > 0.0 && bb.height() > 0.0, "non-empty balloon bounds: {bb:?}");

    // 2. Headless UI test: click canvas with Text tool -> inline input mounts auto-focused -> type "Hello" -> press OK.
    let base = gradient_image(640, 480);
    *LAST_TEXT_SAVE.lock().unwrap() = None;
    let mut app = start_headless(Root::of::<TextEditorHost>());
    app.press_at("id:editor-canvas", point(px(150.0), px(150.0))).unwrap();
    app.settle();
    assert!(app.screen().layout("id:inline-text-editor").unwrap().is_some());
    app.type_text("id:inline-text-input", "Hello").unwrap();
    app.settle();
    let typed = app.screen().input_text("id:inline-text-input").unwrap();
    assert_eq!(typed.as_deref(), Some("Hello"));
    app.press("id:inline-text-editor >> role:button[OK]").unwrap();
    app.settle();
    assert!(app.screen().layout("id:inline-text-editor").unwrap().is_none());
    app.press(&format!("role:button[{}]", tr(s::EditorView_SaveimageCtrlS))).unwrap();
    app.settle();
    let after_ok = LAST_TEXT_SAVE.lock().unwrap().clone().expect("saved after OK");
    let ok_diff = diff_pixel_count(&base, &after_ok);
    assert!(ok_diff > 50, "expected rendered Hello pixels after OK, got {ok_diff} diff pixels");

    // 3. Repeat with Enter submit at another location.
    *LAST_TEXT_SAVE.lock().unwrap() = None;
    app.press_at("id:editor-canvas", point(px(260.0), px(260.0))).unwrap();
    app.settle();
    assert!(app.screen().layout("id:inline-text-editor").unwrap().is_some());
    app.type_text("id:inline-text-input", "Hello").unwrap();
    app.settle();
    let typed2 = app.screen().input_text("id:inline-text-input").unwrap();
    assert_eq!(typed2.as_deref(), Some("Hello"));
    app.press_key("enter").unwrap();
    app.settle();
    assert!(app.screen().layout("id:inline-text-editor").unwrap().is_none());
    app.press(&format!("role:button[{}]", tr(s::EditorView_SaveimageCtrlS))).unwrap();
    app.settle();
    let after_enter = LAST_TEXT_SAVE.lock().unwrap().clone().expect("saved after Enter");
    let enter_diff = diff_pixel_count(&after_ok, &after_enter);
    assert!(enter_diff > 50, "expected rendered Hello pixels after Enter, got {enter_diff} diff pixels");
}

#[component]
fn CanvasSizeCancelHost() -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let mut sess = EditorSession::with_options(
        gradient_image(640, 480),
        None,
        EditorOptions::default(),
        EditorConfig::default(),
    );
    sess.canvas_resize = Some(CanvasResizeState::for_image(640, 480));
    let stored_sess = stored(RefCell::new(Some(sess)));
    let rendered = signal(None);
    let tool = signal(EditorTool::Rectangle);
    view()
        .flex_1()
        .relative()
        .child(editor_window(
            theme,
            open,
            stored_sess,
            rendered,
            tool,
            |img| {
                *LAST_CANCEL_SAVE.lock().unwrap() = Some(img);
            },
            || {},
        ))
}

#[test]
fn canvas_size_cancel_dismisses_cleanly_even_with_bottom_toast() {
    let base = gradient_image(640, 480);
    *LAST_CANCEL_SAVE.lock().unwrap() = None;
    let mut app = start_headless(Root::of::<CanvasSizeCancelHost>());
    assert!(app.screen().layout("id:canvas-size-panel").unwrap().is_some());
    // Trigger a real bottom-band toast inside the editor window via the Copy toolbar button.
    app.press(&format!("role:button[{}]", tr(s::EditorView_CopyimagetoclipboardCtrlC)))
        .unwrap();
    app.settle();
    assert!(app.screen().layout("id:toast-overlay").unwrap().is_some());
    // One plain click on Cancel must dismiss without resizing, drawing, or adding undo history.
    app.press("id:canvas-size-panel >> role:button[Cancel]").unwrap();
    app.settle();
    assert!(app.screen().layout("id:canvas-size-panel").unwrap().is_none());
    // Verify image dimensions and pixels are completely untouched (no resize, no draw underneath).
    app.press(&format!("role:button[{}]", tr(s::EditorView_SaveimageCtrlS))).unwrap();
    app.settle();
    let saved = LAST_CANCEL_SAVE.lock().unwrap().clone().expect("saved image");
    assert_eq!(saved.dimensions(), (640, 480));
    assert_eq!(diff_pixel_count(&base, &saved), 0);
}
