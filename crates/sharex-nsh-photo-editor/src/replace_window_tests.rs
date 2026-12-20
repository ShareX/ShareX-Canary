//! Headless control/layout checks. These exercise NSH events, not a desktop GUI.
use super::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;

#[component]
pub fn ReplaceHost() -> impl IntoElement {
    let mut e = PhotoEditor::new(Default::default());
    e.open_image(image::RgbaImage::from_fn(240, 135, |x, _| if x < 120 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) }), None);
    e.execute("image.adjust.ReplaceColor");
    let h = Handle { ed: stored(RefCell::new(e)), rev: signal(0), paint: signal(0), t: ShareXTheme::new(true), close: stored(Box::new(|| {}) as Box<dyn Fn()>) };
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
