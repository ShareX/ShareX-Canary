//! Headless control/layout checks. These exercise NSH events, not a desktop GUI.
use super::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

#[component]
pub fn ReplaceHost() -> impl IntoElement {
    let mut e = PhotoEditor::new(Default::default());
    e.open_image(image::RgbaImage::from_fn(240, 135, |x, _| if x < 120 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) }), None);
    e.execute("image.adjust.ReplaceColor");
    let h = Handle { ed: stored(RefCell::new(e)), rev: signal(0), paint: signal(0), t: ShareXTheme::new(true), close: stored(Box::new(|| {}) as Box<dyn Fn()>), owner: Owner::current() };
    // The dialog is drawn in a row inside a column, as the window draws it, so its scroll has the window's height.
    view()
        .flex_1()
        .flex_col()
        .child(
            view().flex_1().flex_row().child(h.region(dialog)).child(h.region(|h, e| {
                let p = e.form().and_then(|f| crate::replace_color::get(&f.values));
                view().child(h.label(format!("samples:{} excluded:{}", p.map_or(0, |p| p.samples.len()), p.map_or(0, |p| p.excluded.len()))))
            })),
        )
}

fn start_of(root: Root) -> Headless {
    let mut config = EngineConfig::new(root);
    config.viewport = size(px(1180.), px(760.));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.settle();
    app
}

#[test]
fn replace_color_controls_sample_switch_modes_and_fit_default_window() {
    let mut app = start_of(nsh_testing::windowed_root::<ReplaceHost>());
    for label in [s::ReplaceColorEditor_EyedropperTip, s::ReplaceColorEditor_AddToSampleTip, s::ReplaceColorEditor_SubtractFromSampleTip, s::ReplaceColorEditor_Selection, s::ReplaceColorEditor_Image] {
        let selector = format!("role:button[{}]", tr(label));
        let layout = app.screen().layout(&selector).unwrap().unwrap_or_else(|| panic!("missing {selector}; texts={:?}", app.screen().texts()));
        assert!(!layout.clipped && layout.bounds.size.width.0 > 1. && layout.bounds.size.height.0 > 1., "{selector}: {layout:?}");
    }
    app.press("id:replace-preview").unwrap();
    assert!(app.screen().shows("samples:1 excluded:0"));
    app.press(&format!("role:button[{}]", tr(s::ReplaceColorEditor_AddToSampleTip))).unwrap();
    assert!(app.screen().selected(&format!("role:button[{}]", tr(s::ReplaceColorEditor_AddToSampleTip))).unwrap());
    app.press_at("id:replace-preview", point(px(10.), px(10.))).unwrap();
    assert!(app.screen().shows("samples:2 excluded:0"));
    app.press(&format!("role:button[{}]", tr(s::ReplaceColorEditor_SubtractFromSampleTip))).unwrap();
    app.press_at("id:replace-preview", point(px(10.), px(10.))).unwrap();
    assert!(app.screen().shows("samples:1 excluded:1"));
    app.press(&format!("role:button[{}]", tr(s::ReplaceColorEditor_Image))).unwrap();
    assert!(app.screen().selected(&format!("role:button[{}]", tr(s::ReplaceColorEditor_Image))).unwrap());
    app.press(&format!("role:button[{}]", tr(s::ReplaceColorEditor_Selection))).unwrap();
    assert!(app.screen().selected(&format!("role:button[{}]", tr(s::ReplaceColorEditor_Selection))).unwrap());
    let swatch = app.screen().layout("id:ui.result").unwrap().expect("result swatch should be rendered");
    assert!(!swatch.clipped && swatch.bounds.size.width.0 >= 40. && swatch.bounds.size.height.0 >= 18., "swatch layout: {swatch:?}");
    let nodes = app.screen().layout_nodes();
    for node in nodes.iter().filter(|n| n.text.is_some() && !n.hidden) {
        assert!(node.bounds.origin.x.0 >= 0. && node.bounds.origin.y.0 >= 0. && node.bounds.origin.x.0 + node.bounds.size.width.0 <= 1180. && node.bounds.origin.y.0 + node.bounds.size.height.0 <= 760., "text outside default viewport: {node:?}");
    }
}

#[component]
fn LockedLayerHost() -> impl IntoElement {
    let mut editor = PhotoEditor::new(Default::default());
    editor.open_image(RgbaImage::from_pixel(80, 60, image::Rgba([64, 64, 64, 255])), None);
    editor.execute("layer.lock");
    let h = Handle {
        ed: stored(RefCell::new(editor)),
        rev: signal(0),
        paint: signal(0),
        t: ShareXTheme::new(true),
        close: stored(Box::new(|| {}) as Box<dyn Fn()>),
        owner: Owner::current(),
    };
    workspace(h, |_| {})
}

#[test]
fn locked_layer_notice_overlays_the_workspace_and_dismisses() {
    let mut app = start_of(nsh_testing::windowed_root::<LockedLayerHost>());
    let chrome = ["menu", "tools", "options", "inspector"].map(|part| format!("id:photo-editor-{part}"));
    let notice = "id:photo-editor-notice";
    let ok = format!("role:button[{}]", tr(s::DialogBuilder_OK));
    for dismiss in ["Escape", "Enter", "click"] {
        app.drag("id:photo-editor-canvas", point(px(5.), px(0.)), Default::default()).unwrap();
        app.settle();
        assert!(app.screen().shows(tr(s::TransformTools_LayerLocked)));
        let card = app.screen().layout(notice).unwrap().expect("notice card");
        assert!(!card.clipped);
        let style = app.screen().view_style(notice).unwrap().unwrap();
        assert_eq!(style.background_color.unwrap() & 0xff, 0xff);
        assert!(style.border_widths.iter().all(|width| width.0 > 0.));
        assert!((card.bounds.center().x.0 - 590.).abs() < 2., "{card:?}");
        assert!((card.bounds.center().y.0 - 380.).abs() < 2., "{card:?}");
        for area in &chrome {
            let layout = app.screen().layout(area).unwrap().expect(area);
            assert!(layout.bounds.size.width.0 > 0. && layout.bounds.size.height.0 > 0., "{area}: {layout:?}");
        }
        if dismiss == "click" {
            app.press(&ok).unwrap();
        } else {
            app.press_key(dismiss).unwrap();
        }
        app.settle();
        assert!(!app.screen().shows(tr(s::TransformTools_LayerLocked)), "{dismiss}");
    }
}

#[test]
fn photo_chrome_icons_use_distinct_light_and_dark_foregrounds() {
    let dark = sharex_theme::Palette::get(sharex_theme::ThemeKind::Dark);
    let light = sharex_theme::Palette::get(sharex_theme::ThemeKind::Light);
    assert!(dark.text.r > dark.control_background.r);
    assert!(light.text.r < light.control_background.r);
    for key in [icons::MOVE, icons::LOCK, icons::PANEL_MENU, icons::HISTORY_BRUSH] {
        assert_ne!(themed_icon_source(key, dark.text), themed_icon_source(key, light.text), "{key}");
    }
}

#[test]
fn inspector_panels_and_full_value_sliders_fit_at_1280_by_800() {
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<LockedLayerHost>());
    config.viewport = size(px(1280.), px(800.));
    let mut app = Headless::start(config).unwrap();
    app.settle();

    let layout = |app: &Headless, selector: &str| {
        app.screen().layout(selector).unwrap().unwrap_or_else(|| panic!("missing {selector}"))
    };
    let dock = layout(&app, "id:photo-editor-inspector").bounds;
    let mut previous_bottom = dock.origin.y.0;
    for panel in ["color", "properties", "layers", "history"] {
        let region = layout(&app, &format!("id:photo-editor-inspector-{panel}"));
        let top = region.bounds.origin.y.0;
        assert!(!region.clipped && top >= previous_bottom + 35., "{panel}: {region:?}");
        previous_bottom = top + region.bounds.size.height.0;
    }
    assert!(previous_bottom <= 800. && dock.origin.x.0 + dock.size.width.0 <= 1280.);

    let layers = layout(&app, "id:photo-editor-inspector-layers").bounds;
    let lock = layout(&app, &format!("role:button[{}]", tr(s::LayersPanel_FullyLockedTip)));
    assert!(!lock.clipped, "{lock:?}");
    assert!(lock.bounds.origin.x.0 + lock.bounds.size.width.0 <= layers.origin.x.0 + layers.size.width.0 - 12.);

    for (panel, label) in [
        ("color", tr(s::EditorCommands_Red)),
        ("layers", tr(s::EditorCommands_OpacityColon)),
        ("layers", tr(s::PropertiesPanel_FillColon)),
    ] {
        let panel = format!("id:photo-editor-inspector-{panel}");
        let slider = format!("role:adjustable[{}]", label.trim_end_matches(':'));
        if label == tr(s::EditorCommands_Red) {
            app.scroll(&panel, px(180.)).unwrap();
            app.settle();
        }
        let slider = layout(&app, &slider);
        let panel = layout(&app, &panel).bounds;
        assert!(!slider.clipped, "{label}: {slider:?}");
        assert!(slider.bounds.origin.x.0 + slider.bounds.size.width.0 <= panel.origin.x.0 + panel.size.width.0 - 12., "{label}: slider={slider:?}, panel={panel:?}");
    }
}

#[component]
fn ChangedDocumentHost() -> impl IntoElement {
    let mut editor = PhotoEditor::new(Default::default());
    editor.open_image(RgbaImage::from_pixel(40, 30, image::Rgba([64, 64, 64, 255])), None);
    editor.execute("image.adjust.Invert");
    editor.request_window_close();
    let h = Handle {
        ed: stored(RefCell::new(editor)),
        rev: signal(0),
        paint: signal(0),
        t: ShareXTheme::new(true),
        close: stored(Box::new(|| {}) as Box<dyn Fn()>),
        owner: Owner::current(),
    };
    workspace(h, |_| {})
}

#[test]
fn save_in_the_unsaved_changes_question_writes_the_file() {
    let path = std::env::temp_dir().join(format!("sharex-photo-save-{}.png", std::process::id()));
    let mut config = EngineConfig::new(nsh_testing::windowed_root::<ChangedDocumentHost>());
    config.viewport = size(px(1180.), px(760.));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.on_save_dialog(Some(path.clone())).unwrap();
    app.settle();
    app.press(&format!("role:button[{}]", tr(s::EditorCommands_Save))).unwrap();
    app.wait(std::time::Duration::from_millis(200)).unwrap();
    assert_eq!(app.screen().file_requests().len(), 1);
    assert!(path.exists(), "texts={:?}", app.screen().texts());
    std::fs::remove_file(&path).unwrap();
}
