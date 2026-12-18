//! Headless NSH layout checks for the Image Editor's dialogs: the text is on screen, and also has room.

use nsh_core::{
    geometry::{Points, Size},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_nsh_editor::{EditorSession, editor_window};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;

fn editor_host(start_screen: bool, background: bool) -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let img = image::RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
    let config = sharex_nsh_editor::EditorConfig {
        show_start_screen: start_screen,
        open_background_panel: background,
        ..Default::default()
    };
    let session = stored(RefCell::new(Some(EditorSession::with_options(
        img,
        None,
        sharex_annotate::EditorOptions::default(),
        config,
    ))));
    let rendered = signal(None);
    let tool = signal(sharex_annotate::EditorTool::Rectangle);
    view().flex_1().child(editor_window(theme, open, session, rendered, tool, |_| {}, || {}))
}

#[component]
pub fn Host() -> impl IntoElement {
    editor_host(false, false)
}

#[component]
pub fn HostStart() -> impl IntoElement {
    editor_host(true, false)
}

#[component]
pub fn HostBackground() -> impl IntoElement {
    editor_host(false, true)
}

fn start() -> Headless {
    start_root(Root::of::<Host>())
}

fn start_root(root: Root) -> Headless {
    // SAFETY: set once before the headless engine starts.
    unsafe { std::env::set_var("SHAREX_NSH_HEADLESS", "1") };
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("Image Editor").ok();
    app
}

/// The view `selector` names is placed with room, and a view around it does not cut it.
fn assert_room(app: &Headless, selector: &str) {
    let l = app
        .screen()
        .layout(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    assert!(l.bounds.size.width.0 > 1.0 && l.bounds.size.height.0 > 1.0, "{selector} has no room: {:?}", l.bounds);
    assert!(!l.clipped, "{selector} is cut off: {:?}", l.bounds);
}

/// Every text on screen that a clipping view around it cuts part of, or that has no room.
fn cut_texts(app: &Headless) -> Vec<String> {
    use std::collections::HashMap;
    let nodes = app.screen().layout_nodes();
    let by_id: HashMap<_, _> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut out = Vec::new();
    for n in &nodes {
        let Some(t) = &n.text else { continue };
        if n.hidden {
            continue;
        }
        let mut bad = n.bounds.size.height.0 < 1.0 || n.bounds.size.width.0 < 1.0;
        let mut parent = n.parent;
        while let Some(p) = by_id.get(&parent) {
            if (p.clips || p.scroll.is_some()) && p.bounds.intersect(&n.bounds) != n.bounds {
                bad = true;
            }
            parent = p.parent;
        }
        if bad {
            out.push(format!("{:?} {:?}", t.text.text, n.bounds));
        }
    }
    out
}

#[test]
fn customize_toolbar_dialog_shows_its_tool_rows_with_room() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start();
    app.press(&format!("role:button[{}]", tr(ie::ToolbarCustomizationDialogView_CustomizeToolbar))).unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_AvailableItems)).unwrap();
    assert_room(&app, &format!("text:{}", tr(ie::ToolbarCustomizationDialogView_AvailableItems)));
    assert_room(&app, &format!("text:{}", tr(ie::ToolbarCustomizationDialogView_DragHint)));
}

#[test]
fn effects_browser_lists_favorites_and_categories_with_room() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start();
    app.press("role:button[/Favorite image effects/]").unwrap();
    app.wait_for("text:/^Favorites \\(/").unwrap();
    app.wait_for(tr(ie::EffectBrowserPanel_FavoritesHint)).unwrap();
    assert_room(&app, "text:/^Favorites \\(/");
    let first = app.screen().texts().into_iter().filter(|t| t.starts_with("Favorites (")).count();
    assert_eq!(first, 1);
    assert_room(&app, "role:button[Resize image...] >> nth=0");
    assert!(app.screen().shows("Manipulations (33)") || app.screen().texts().iter().any(|t| t.starts_with("Manipulations (")));
}

#[test]
fn background_color_can_be_picked_from_the_screen() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start_root(Root::of::<HostBackground>());
    app.on_screen_color(Some(nsh_core::Hsla::from(nsh_core::Rgba { r: 0.2, g: 0.4, b: 0.6, a: 1.0 }))).unwrap();
    app.press("id:bg-mode").unwrap();
    app.press("role:button[Color]").unwrap();
    app.press(&format!("role:button[{}]", tr(ie::EditorView_Editbackgroundcolor))).unwrap();
    app.press(&format!("role:button[{}]", tr(ie::ColorPickerPanel_Pickcolorfromscreen))).unwrap();
    app.settle();
    assert_eq!(app.screen().input_text("text:/^#[0-9A-F]{6}/").unwrap(), Some("#336699"));
}

#[test]
fn start_screen_and_background_panel_have_no_cut_texts() {
    let app = start_root(Root::of::<HostStart>());
    assert!(app.screen().shows("Recent files"), "the Start Screen is not shown");
    assert_eq!(cut_texts(&app), Vec::<String>::new());
    let app = start_root(Root::of::<HostBackground>());
    assert_eq!(cut_texts(&app), Vec::<String>::new());
}

#[test]
fn background_mode_is_a_dropdown_and_smart_padding_starts_off() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start_root(Root::of::<HostBackground>());
    // The modes are a list behind one box, not a row of chips.
    assert!(app.screen().layout("role:button[Gradient]").unwrap().is_none(), "the mode list starts closed");
    app.press("id:bg-mode").unwrap();
    for mode in ["Gradient", "Color", "Transparent", "Image"] {
        assert_room(&app, &format!("role:button[{mode}]"));
    }
    app.press("role:button[Gradient]").unwrap();
    assert!(app.screen().layout("role:button[Image]").unwrap().is_none(), "picking a mode closes the list");
    // A plain image has no border to smart pad: the switch is off.
    let smart = app.screen().accessibility_state(&format!("role:switch[{}]", tr(ie::EditorView_SmartPadding))).unwrap();
    assert!(!format!("{:?}", smart.checked).contains("True"), "smart padding is on: {:?}", smart.checked);
}
