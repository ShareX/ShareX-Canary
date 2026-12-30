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
    view().flex_1().child(editor_window(
        theme,
        open,
        session,
        rendered,
        tool,
        |_| {},
        || {},
    ))
}

#[component]
pub fn Host() -> impl IntoElement {
    editor_host(false, false)
}

#[component]
pub fn HostWithRect() -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let img = image::RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
    let config = sharex_nsh_editor::EditorConfig::default();
    let mut sess =
        EditorSession::with_options(img, None, sharex_annotate::EditorOptions::default(), config);
    let mods = sharex_annotate::Modifiers::default();
    sess.editor.set_tool(sharex_annotate::EditorTool::Rectangle);
    sess.editor
        .press(sharex_annotate::Point::new(100.0, 100.0), mods);
    sess.editor
        .drag(sharex_annotate::Point::new(240.0, 200.0), mods);
    sess.editor
        .release(sharex_annotate::Point::new(240.0, 200.0), mods);
    let session = stored(RefCell::new(Some(sess)));
    let rendered = signal(None);
    let tool = signal(sharex_annotate::EditorTool::Rectangle);
    view().flex_1().child(editor_window(
        theme,
        open,
        session,
        rendered,
        tool,
        |_| {},
        || {},
    ))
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

fn start_root_sized(root: Root, width: f32, height: f32) -> Headless {
    sharex_nsh_editor::set_headless_for_tests(true);
    let mut config = EngineConfig::new(root);
    config.viewport = Size::new(Points(width), Points(height));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("Image Editor").ok();
    app
}

fn start_root(root: Root) -> Headless {
    start_root_sized(root, 1280.0, 820.0)
}

/// The view `selector` names is placed with room, and a view around it does not cut it.
fn assert_room(app: &Headless, selector: &str) {
    let l = app
        .screen()
        .layout(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    assert!(
        l.bounds.size.width.0 > 1.0 && l.bounds.size.height.0 > 1.0,
        "{selector} has no room: {:?}",
        l.bounds
    );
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
    app.press(&format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_CustomizeToolbar)
    ))
    .unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_AvailableItems))
        .unwrap();
    assert_room(
        &app,
        &format!(
            "text:{}",
            tr(ie::ToolbarCustomizationDialogView_AvailableItems)
        ),
    );
    assert_room(
        &app,
        &format!("text:{}", tr(ie::ToolbarCustomizationDialogView_DragHint)),
    );
}

#[test]
fn effects_browser_lists_favorites_and_categories_with_room() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start();
    app.press("role:button[/Favorite image effects/]").unwrap();
    app.wait_for("text:/^Favorites \\(/").unwrap();
    app.wait_for(tr(ie::EffectBrowserPanel_FavoritesHint))
        .unwrap();
    assert_room(&app, "text:/^Favorites \\(/");
    let first = app
        .screen()
        .texts()
        .into_iter()
        .filter(|t| t.starts_with("Favorites ("))
        .count();
    assert_eq!(first, 1);
    assert_room(&app, "role:button[Resize image...] >> nth=0");
    assert!(
        app.screen().shows("Manipulations (33)")
            || app
                .screen()
                .texts()
                .iter()
                .any(|t| t.starts_with("Manipulations ("))
    );
}

#[test]
fn background_color_can_be_picked_from_the_screen() {
    use sharex_l10n::{image_editor as ie, tr};
    use std::time::Duration;
    let mut app = start_root(Root::of::<HostBackground>());
    app.on_screen_color(Some(nsh_core::Hsla::from(nsh_core::Rgba {
        r: 0.2,
        g: 0.4,
        b: 0.6,
        a: 1.0,
    })))
    .unwrap();
    app.press("id:bg-mode").unwrap();
    app.wait_for_within("role:button[Color]", Duration::from_secs(10))
        .unwrap();
    app.press("role:button[Color]").unwrap();
    let edit_bg = format!("role:button[{}]", tr(ie::EditorView_Editbackgroundcolor));
    app.wait_for_within(&edit_bg, Duration::from_secs(10))
        .unwrap();
    app.press(&edit_bg).unwrap();
    let pick_screen = format!(
        "role:button[{}]",
        tr(ie::ColorPickerPanel_Pickcolorfromscreen)
    );
    app.wait_for_within(&pick_screen, Duration::from_secs(10))
        .unwrap();
    app.press(&pick_screen).unwrap();
    app.wait_for_within("text:/^#336699$/", Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        app.screen().input_text("text:/^#[0-9A-F]{6}/").unwrap(),
        Some("#336699")
    );
}

#[test]
fn start_screen_and_background_panel_have_no_cut_texts() {
    let app = start_root(Root::of::<HostStart>());
    assert!(
        app.screen().shows("Recent files"),
        "the Start Screen is not shown"
    );
    assert_eq!(cut_texts(&app), Vec::<String>::new());
    let app = start_root(Root::of::<HostBackground>());
    assert_eq!(cut_texts(&app), Vec::<String>::new());
}

#[test]
fn background_mode_is_a_dropdown_and_smart_padding_starts_off() {
    use sharex_l10n::{image_editor as ie, tr};
    use std::time::Duration;
    let mut app = start_root(Root::of::<HostBackground>());
    // The modes are a list behind one box, not a row of chips.
    assert!(
        app.screen()
            .layout("role:button[Gradient]")
            .unwrap()
            .is_none(),
        "the mode list starts closed"
    );
    app.press("id:bg-mode").unwrap();
    app.wait_for_within("role:button[Gradient]", Duration::from_secs(10))
        .unwrap();
    for mode in ["Gradient", "Color", "Transparent", "Image"] {
        assert_room(&app, &format!("role:button[{mode}]"));
    }
    app.press("role:button[Gradient]").unwrap();
    app.wait_for_gone("role:button[Image]", Duration::from_secs(10))
        .expect("picking a mode closes the list");
    // A plain image has no border to smart pad: the switch is off.
    let smart = app
        .screen()
        .accessibility_state(&format!("role:switch[{}]", tr(ie::EditorView_SmartPadding)))
        .unwrap();
    assert!(
        !format!("{:?}", smart.checked).contains("True"),
        "smart padding is on: {:?}",
        smart.checked
    );
}

#[test]
fn background_gradient_edit_color_2_and_color_picker_fit_on_800px_screen() {
    use sharex_l10n::{image_editor as ie, tr};
    use std::time::Duration;
    let mut app = start_root_sized(Root::of::<HostBackground>(), 1280.0, 800.0);
    app.press("id:bg-mode").unwrap();
    app.wait_for_within("role:button[Gradient]", Duration::from_secs(10))
        .unwrap();
    app.press("role:button[Gradient]").unwrap();
    let edit_g1 = format!("role:button[{}]", tr(ie::EditorView_Editgradientcolor1));
    let edit_g2 = format!("role:button[{}]", tr(ie::EditorView_Editgradientcolor2));
    app.wait_for_within(&edit_g2, Duration::from_secs(10))
        .unwrap();
    assert_room(&app, &edit_g1);
    assert_room(&app, &edit_g2);
    assert_eq!(cut_texts(&app), Vec::<String>::new());

    // Open color picker overlay at 800px height and verify its bottom controls are not clipped.
    app.on_screen_color(Some(nsh_core::Hsla::from(nsh_core::Rgba {
        r: 0.2,
        g: 0.4,
        b: 0.6,
        a: 1.0,
    })))
    .unwrap();
    app.press("id:bg-mode").unwrap();
    app.wait_for_within("role:button[Color]", Duration::from_secs(10))
        .unwrap();
    app.press("role:button[Color]").unwrap();
    let edit_bg = format!("role:button[{}]", tr(ie::EditorView_Editbackgroundcolor));
    app.wait_for_within(&edit_bg, Duration::from_secs(10))
        .unwrap();
    app.press(&edit_bg).unwrap();
    let pick_sel = format!(
        "role:button[{}]",
        tr(ie::ColorPickerPanel_Pickcolorfromscreen)
    );
    app.wait_for_within(&pick_sel, Duration::from_secs(10))
        .unwrap();
    assert_room(&app, &pick_sel);
    let pick_rect = app.screen().layout(&pick_sel).unwrap().unwrap().bounds;
    assert!(
        pick_rect.origin.y.0 + pick_rect.size.height.0 <= 800.0,
        "Color picker clips below 800px viewport: {pick_rect:?}"
    );
    assert_eq!(cut_texts(&app), Vec::<String>::new());
}

#[test]
fn undo_and_redo_controls_are_reachable_and_ctrl_z_y_work() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start_root(Root::of::<HostWithRect>());
    let undo = format!("role:button[{}]", tr(ie::EditorView_Undo));
    let redo = format!("role:button[{}]", tr(ie::EditorView_Redo));
    assert_eq!(
        app.screen().count(&undo).unwrap(),
        1,
        "Undo button must be reachable"
    );
    assert_eq!(
        app.screen().count(&redo).unwrap(),
        1,
        "Redo button must be reachable"
    );
    assert!(
        app.screen().enabled(&undo).unwrap(),
        "Undo enabled with a drawn rectangle"
    );
    assert!(
        !app.screen().enabled(&redo).unwrap(),
        "Redo starts disabled"
    );

    // Ctrl+Z undoes without requiring focus on a specific child.
    app.press_key("ctrl+z").unwrap();
    app.settle();
    assert!(
        !app.screen().enabled(&undo).unwrap(),
        "Ctrl+Z undid the rectangle"
    );
    assert!(
        app.screen().enabled(&redo).unwrap(),
        "Redo enabled after Ctrl+Z"
    );

    // Ctrl+Y redoes.
    app.press_key("ctrl+y").unwrap();
    app.settle();
    assert!(
        app.screen().enabled(&undo).unwrap(),
        "Ctrl+Y redid the rectangle"
    );
    assert!(
        !app.screen().enabled(&redo).unwrap(),
        "Redo disabled after Ctrl+Y"
    );

    // Click Undo button, then Ctrl+Shift+Z redoes.
    app.press(&undo).unwrap();
    app.settle();
    assert!(!app.screen().enabled(&undo).unwrap());
    app.press_key("ctrl+shift+z").unwrap();
    app.settle();
    assert!(
        app.screen().enabled(&undo).unwrap(),
        "Ctrl+Shift+Z redid the rectangle"
    );
}

#[test]
fn customize_toolbar_shows_empty_caption_and_clicking_available_chip_adds_it() {
    use sharex_l10n::{image_editor as ie, tr};
    let mut app = start();
    app.press(&format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_CustomizeToolbar)
    ))
    .unwrap();
    app.wait_for(tr(ie::ToolbarCustomizationDialogView_AvailableItems))
        .unwrap();

    // All items start on the toolbar, so the empty-hidden caption must appear.
    assert!(
        app.screen()
            .shows(tr(ie::ToolbarCustomizationDialogView_AllItemsOnToolbar)),
        "Expected 'Every item is on the toolbar.' caption when no items are hidden"
    );

    // Click Spacer chip in Available items -> adds a spacer to the mock toolbar and selects it.
    let spacer_btn = format!(
        "role:button[{}]",
        tr(ie::ToolbarCustomizationDialogView_Spacer)
    );
    assert_eq!(app.screen().count(&spacer_btn).unwrap(), 1);
    app.press(&spacer_btn).unwrap();
    app.settle();
    assert!(
        app.screen()
            .shows(tr(ie::ToolbarCustomizationDialogView_SpacerWidth)),
        "Clicking Spacer chip in Available items should add and select it"
    );
}

#[test]
fn every_builtin_toolbar_entry_is_present_and_tool_buttons_activate_at_default_size() {
    use sharex_annotate::EditorTool;
    use sharex_nsh_editor::{toolbar_items::ToolbarLayout, tools::ToolbarItem};
    let layout = ToolbarLayout::editor(&[]);
    let mut app = start_root_sized(Root::of::<Host>(), 1120., 740.);
    // The shared definitions (including localized names) are compiled into NSH.
    for item in &layout.items {
        assert_room(&app, &format!("role:button[{}]", item.tooltip()));
    }
    for item in &layout.items {
        if let sharex_nsh_editor::toolbar_items::ItemKind::Builtin(ToolbarItem::Tool(tool)) =
            item.kind
        {
            // Image and Emoji open pickers instead of changing the active tool.
            if matches!(tool, EditorTool::Image | EditorTool::Emoji) {
                continue;
            }
            let selector = format!("role:button[{}]", item.tooltip());
            app.press(&selector).unwrap();
            assert!(
                app.screen().selected(&selector).unwrap(),
                "{tool:?} did not become active"
            );
        }
    }
    assert_eq!(cut_texts(&app), Vec::<String>::new());
}

#[test]
fn file_path_notification_and_toolbar_grip_match_gpui() {
    use sharex_l10n::{image_editor as ie, tr};
    let msg = sharex_nsh_editor::format_file_path_notification(
        tr(ie::MainViewModel_ImageSavedToFile),
        std::path::Path::new("/tmp/shot.png"),
    );
    assert!(msg.contains(tr(ie::MainViewModel_ImageSavedToFile)));
    assert!(msg.contains(&tr(ie::MainViewModel_FilePathFormat).replace("{0}", "/tmp/shot.png")));

    let clamped =
        sharex_nsh_editor::clamp_toolbar_offset((-5000.0, 3000.0), (1280.0, 800.0), (200.0, 40.0));
    assert_eq!(clamped, (-540.0, 752.0));
    assert_eq!(
        sharex_nsh_editor::clamp_toolbar_offset((f32::NAN, -10.0), (1280.0, 800.0), (200.0, 40.0)),
        (0.0, 0.0)
    );
    // A wide toolbar has less room to move: its ends stay inside the view.
    assert_eq!(
        sharex_nsh_editor::clamp_toolbar_offset((-500.0, 0.0), (1000.0, 600.0), (900.0, 40.0)),
        (-50.0, 0.0)
    );
    // A toolbar wider than the view is centred.
    assert_eq!(
        sharex_nsh_editor::clamp_toolbar_offset((300.0, 0.0), (600.0, 600.0), (900.0, 40.0)),
        (0.0, 0.0)
    );

    let app = start();
    assert!(
        app.screen()
            .layout("id:top-toolbar-drag-handle")
            .unwrap()
            .is_some(),
        "Top toolbar drag grip must be rendered"
    );
}

/// An editor whose saved toolbar offset was set in a much wider window than this one.
fn editor_with_saved_toolbar_offset(x: f64, y: f64) -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let img = image::RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
    let options = sharex_annotate::EditorOptions {
        top_toolbar_offset_x: x,
        top_toolbar_offset_y: y,
        ..Default::default()
    };
    let config = sharex_nsh_editor::EditorConfig {
        show_start_screen: false,
        ..Default::default()
    };
    let session = stored(RefCell::new(Some(EditorSession::with_options(
        img, None, options, config,
    ))));
    let rendered = signal(None);
    let tool = signal(sharex_annotate::EditorTool::Rectangle);
    view().flex_1().child(editor_window(
        theme,
        open,
        session,
        rendered,
        tool,
        |_| {},
        || {},
    ))
}

#[component]
pub fn HostWithFarLeftToolbar() -> impl IntoElement {
    editor_with_saved_toolbar_offset(-900.0, 5000.0)
}

#[component]
pub fn HostWithFarRightToolbar() -> impl IntoElement {
    editor_with_saved_toolbar_offset(900.0, 0.0)
}

#[test]
fn a_wide_toolbar_saved_in_a_big_window_stays_on_screen_when_reopened_in_a_smaller_one() {
    let width = 1280.0;
    for root in [
        Root::of::<HostWithFarLeftToolbar>(),
        Root::of::<HostWithFarRightToolbar>(),
    ] {
        let app = start_root_sized(root, width, 700.0);
        let nodes = app.screen().layout_nodes();
        let grip = app
            .screen()
            .layout("id:top-toolbar-drag-handle")
            .unwrap()
            .expect("the toolbar grip is on screen");
        assert!(
            grip.bounds.origin.x.0 >= 0.0,
            "the grip is off the left edge: {:?}",
            grip.bounds
        );
        // Everything of the toolbar row is inside the window: the buttons that sit in the same row as the grip.
        let top = grip.bounds.origin.y.0;
        let row: Vec<_> = nodes
            .iter()
            .filter(|n| (n.bounds.origin.y.0 - top).abs() < 12.0 && n.bounds.size.height.0 < 80.0)
            .filter(|n| n.bounds.size.width.0 > 0.0)
            .collect();
        assert!(!row.is_empty());
        let right_most = row
            .iter()
            .filter(|n| n.bounds.size.width.0 < width)
            .map(|n| n.bounds.origin.x.0 + n.bounds.size.width.0)
            .fold(0.0f32, f32::max);
        assert!(
            right_most <= width + 1.0,
            "the toolbar runs off the right edge: {right_most}"
        );
        let y = grip.bounds.origin.y.0;
        assert!(
            y >= 0.0 && y + grip.bounds.size.height.0 <= 700.0,
            "the grip is off the top or bottom: {y}"
        );
    }
}
