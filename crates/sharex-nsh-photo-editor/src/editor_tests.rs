//! The editor model driven as the view drives it: pointer, keys and commands, no window.

use crate::editor::{CanvasGeometry, PhotoEditor, PhotoEditorServices};
use sharex_photo_editor::tools::{Modifiers, ToolId};

pub(crate) fn editor_with_image(w: u32, h: u32) -> PhotoEditor {
    let mut ed = PhotoEditor::new(PhotoEditorServices::default());
    ed.canvas = CanvasGeometry {
        x: 0.0,
        y: 0.0,
        width: 800.0,
        height: 600.0,
        scale: 1.0,
    };
    ed.open_image(
        image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255])),
        Some("Test".into()),
    );
    ed.update_active();
    ed.execute("view.100");
    ed.update_active();
    ed
}

fn none() -> Modifiers {
    Modifiers::default()
}

/// Window coordinates of a document point at the editor's current view.
pub(crate) fn at(ed: &PhotoEditor, x: f32, y: f32) -> (f32, f32) {
    let s = ed.docs[ed.active.unwrap()].view.doc_to_screen_point((x as f64, y as f64));
    (s.0 as f32 + ed.canvas.x, s.1 as f32 + ed.canvas.y)
}

pub(crate) fn drag(ed: &mut PhotoEditor, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (at(ed, from.0, from.1), at(ed, to.0, to.1));
    ed.left_press(a.0, a.1, none(), 1);
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    ed.pointer_move(mid.0, mid.1, true, false, true, none());
    ed.pointer_move(b.0, b.1, true, false, true, none());
    ed.pointer_release(b.0, b.1, none());
}

#[test]
fn a_document_opens_with_a_tool_manager_and_the_default_tool() {
    let mut ed = editor_with_image(200, 100);
    assert_eq!(ed.docs.len(), 1);
    ed.ensure_tools();
    assert_eq!(ed.active_tool(), ToolId::Move);
    let (groups, active) = ed.tool_groups();
    assert_eq!(active, ToolId::Move);
    assert_eq!(groups.len(), 21);
}

#[test]
fn the_brush_paints_on_the_canvas_and_undo_takes_it_back() {
    let mut ed = editor_with_image(200, 100);
    ed.set_foreground(sharex_photo_editor::color::Color::rgba(255, 0, 0, 255));
    ed.select_tool(ToolId::Brush);
    assert_eq!(ed.active_tool(), ToolId::Brush);
    ed.execute("layer.new");
    let before = ed.docs[0].doc.history().index();
    drag(&mut ed, (20.0, 50.0), (150.0, 50.0));
    ed.update_active();
    assert!(ed.docs[0].doc.history().index() > before, "the stroke is a history state");
    let flat = ed.flattened().unwrap();
    assert!(
        flat.get_pixel(80, 50).0[0] > 200 && flat.get_pixel(80, 50).0[1] < 60,
        "red under the stroke: {:?}",
        flat.get_pixel(80, 50)
    );
    assert_eq!(flat.get_pixel(80, 5).0, [255, 255, 255, 255]);
    assert!(ed.can_execute("edit.undo"));
    ed.execute("edit.undo");
    let flat = ed.flattened().unwrap();
    assert_eq!(flat.get_pixel(80, 50).0, [255, 255, 255, 255]);
    assert!(ed.can_execute("edit.redo"));
}

#[test]
fn a_tools_letter_selects_it_and_shift_cycles_its_group() {
    let mut ed = editor_with_image(100, 100);
    assert!(ed.tool_shortcut(crate::host::tool_key("b"), none()));
    assert_eq!(ed.active_tool(), ToolId::Brush);
    assert!(ed.tool_shortcut(crate::host::tool_key("b"), Modifiers { shift: true, ..none() }));
    assert_eq!(ed.active_tool(), ToolId::Pencil);
    assert!(ed.tool_shortcut(crate::host::tool_key("m"), none()));
    assert_eq!(ed.active_tool(), ToolId::RectangularMarquee);
}

#[test]
fn the_marquee_selects_and_select_commands_work() {
    let mut ed = editor_with_image(200, 100);
    ed.select_tool(ToolId::RectangularMarquee);
    drag(&mut ed, (10.0, 10.0), (60.0, 40.0));
    assert!(ed.docs[0].doc.has_selection());
    assert!(ed.can_execute("select.deselect"));
    ed.execute("select.inverse");
    assert!(
        ed.docs[0]
            .doc
            .selection()
            .is_some_and(|m| m.get(100, 80) > 200 && m.get(30, 20) < 50)
    );
    ed.execute("select.deselect");
    assert!(!ed.docs[0].doc.has_selection());
    ed.execute("select.all");
    assert!(ed.docs[0].doc.has_selection());
}

#[test]
fn layer_commands_run_and_view_commands_zoom() {
    let mut ed = editor_with_image(200, 100);
    let layers = |ed: &PhotoEditor| ed.docs[0].doc.all_layers().len();
    assert_eq!(layers(&ed), 1);
    ed.execute("layer.new");
    ed.execute("layer.duplicate");
    assert_eq!(layers(&ed), 3);
    ed.execute("layer.mergeDown");
    assert_eq!(layers(&ed), 2);
    ed.execute("layer.flatten");
    assert_eq!(layers(&ed), 1);
    let z = ed.docs[0].view.zoom;
    ed.execute("view.zoomIn");
    assert!(ed.docs[0].view.zoom > z);
    ed.execute("view.fit");
    assert!(ed.docs[0].view.zoom > 0.0);
    assert_eq!(ed.is_checked("view.rulers"), Some(ed.settings.show_rulers));
    ed.execute("view.rulers");
    assert_eq!(ed.is_checked("view.rulers"), Some(ed.settings.show_rulers));
}

#[test]
fn wheel_zooms_with_control_and_pans_otherwise() {
    let mut ed = editor_with_image(200, 100);
    let z = ed.docs[0].view.zoom;
    ed.wheel(100.0, 100.0, (0.0, 1.0), true, false);
    assert!((ed.docs[0].view.zoom - z * 1.2).abs() < 1e-9);
    let p = ed.docs[0].view.pan;
    ed.wheel(100.0, 100.0, (0.0, 1.0), false, false);
    assert_eq!(ed.docs[0].view.pan.1, p.1 + 60.0);
}

#[test]
fn closing_a_changed_document_asks_and_dont_save_closes_it() {
    let mut ed = editor_with_image(50, 50);
    ed.execute("layer.new");
    assert!(ed.docs[0].doc.is_dirty);
    ed.execute("file.close");
    assert!(matches!(ed.dialogs.last(), Some(crate::dialog::Dialog::Confirm { .. })));
    ed.confirm_answer(None);
    assert_eq!(ed.docs.len(), 1, "Cancel keeps it");
    ed.execute("file.close");
    ed.confirm_answer(Some(false));
    assert_eq!(ed.docs.len(), 0);
    assert!(ed.active.is_none());
}

#[test]
fn every_registered_command_has_a_port() {
    let missing: Vec<&str> = crate::commands::all()
        .iter()
        .map(|c| c.id.as_str())
        .filter(|id| !crate::exec::ported(id))
        .collect();
    assert!(missing.is_empty(), "not ported: {missing:?}");
}

#[test]
fn pixel_pencil_and_file_round_trip() {
    let mut ed = editor_with_image(24, 16);
    ed.execute("layer.new");
    ed.pixel_mode();
    assert!(ed.settings.show_pixel_grid);
    assert_eq!(ed.active_tool(), ToolId::Pencil);
    assert_eq!(ed.docs[0].view.zoom, 16.);
    ed.set_foreground(sharex_photo_editor::color::Color::rgb(255, 0, 0));
    drag(&mut ed, (5.5, 6.5), (12.5, 6.5));
    let im = ed.flattened().unwrap();
    assert_eq!(im.get_pixel(8, 6).0, [255, 0, 0, 255]);
    assert_eq!(im.get_pixel(8, 7).0, [255; 4]);
    let dir = std::env::temp_dir().join(format!(
        "sx-photo-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let project = dir.join("test.sxpe");
    let png = dir.join("flat.png");
    ed.execute("file.saveAs");
    let req = ed.take_file_request().unwrap();
    ed.answer_file_request(req, vec![project.clone()]);
    assert!(!ed.active_doc().unwrap().is_dirty);
    ed.execute("file.quickExport");
    let req = ed.take_file_request().unwrap();
    ed.answer_file_request(req, vec![png.clone()]);
    let mut other = PhotoEditor::new(Default::default());
    other.execute("file.open");
    let req = other.take_file_request().unwrap();
    other.answer_file_request(req, vec![project.clone()]);
    let loaded = image::open(&png).unwrap().to_rgba8();
    std::fs::remove_file(png).unwrap();
    std::fs::remove_file(project).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(im, loaded);
    assert_eq!(other.active_doc().unwrap().all_layers().len(), 2);
    assert_eq!(im, other.flattened().unwrap());
}
#[test]
fn adjustments_and_preferences_apply_only_on_accept() {
    let mut ed = PhotoEditor::new(Default::default());
    ed.open_image(image::RgbaImage::from_pixel(20, 20, image::Rgba([128, 128, 128, 255])), None);
    for accept in [false, true] {
        ed.execute("image.adjust.BrightnessContrast");
        assert!(ed.form().is_some());
        ed.form_edit("brightness", |v| v.set_num("brightness", -100.));
        ed.update_active();
        assert!(ed.docs[0].display.composite().unwrap().data()[0]<128);
        assert_eq!(ed.flattened().unwrap().get_pixel(5,5)[0],128);
        ed.form_close(accept);
        ed.update_active();
        assert_eq!(ed.docs[0].display.composite().unwrap().data()[0]<128,accept);
        assert_eq!(ed.flattened().unwrap().get_pixel(5, 5)[0] < 128, accept);
    }
    ed.execute("edit.undo");
    assert_eq!(ed.flattened().unwrap().get_pixel(5, 5).0, [128, 128, 128, 255]);
    ed.preferences();
    ed.form_edit("history", |v| v.set_num("history", 35.));
    ed.form_close(true);
    assert_eq!(ed.active_doc().unwrap().history().max_states, 35);
    ed.customize_toolbar();
    ed.form_button("hide");
    assert_eq!(ed.form().unwrap().values.index("tool"), 0);
    ed.form_edit("tool", |v| v.set_index("tool", 1));
    ed.form_button("hide");
    ed.form_close(true);
    assert_eq!(ed.settings.hidden_tools.len(), 1);
    ed.keyboard_shortcuts();
    ed.form_edit("search", |v| v.set_text("search", "file.open"));
    ed.form_edit("key", |v| v.set_text("key", "Ctrl+F8"));
    ed.form_button("set");
    ed.form_close(true);
    assert_eq!(ed.settings.shortcuts.get("file.open").map(String::as_str), Some("Ctrl+F8"));
}

#[test]
fn adjustment_forms_group_rows_and_run_their_buttons() {
    let mut ed = PhotoEditor::new(Default::default());
    // A dark image with a bright corner so Auto Levels has a range to stretch.
    let mut img = image::RgbaImage::from_pixel(20, 20, image::Rgba([60, 60, 60, 255]));
    for x in 0..10 {
        img.put_pixel(x, 0, image::Rgba([200, 200, 200, 255]));
    }
    ed.open_image(img, Some("A".into()));
    // Color Balance: only the chosen tone's rows are visible.
    ed.execute("image.adjust.ColorBalance");
    let visible = |ed: &PhotoEditor, id: &str| ed.form().unwrap().values.get(id).unwrap().visible;
    assert!(visible(&ed, "midtones.cr") && !visible(&ed, "shadows.cr"));
    ed.form_edit("ui.tone", |v| v.set_index("ui.tone", 0));
    assert!(visible(&ed, "shadows.cr") && !visible(&ed, "midtones.cr"));
    ed.form_close(false);
    // Levels: Auto stretches every channel and shows the channel's histogram.
    ed.execute("image.adjust.Levels");
    assert!(ed.form().unwrap().values.get("ui.hist").is_some());
    ed.form_button("auto");
    let form = ed.form().unwrap();
    assert!(form.values.num("r.inBlack") > 0.0, "Auto Levels raised the black point");
    assert!(form.values.num("r.inWhite") < 255.0, "Auto Levels lowered the white point");
    ed.form_close(true);
    assert!(ed.flattened().unwrap().get_pixel(15, 15)[0] < 60, "the dark pixels went darker");
    ed.execute("edit.undo");
    // Curves: reset puts the chosen channel back on the diagonal.
    ed.execute("image.adjust.Curves");
    ed.form_edit("RGB", |v| v.get_mut("RGB").unwrap().control = crate::dialog::Control::Curve { points: vec![(0., 0.), (128., 200.), (255., 255.)], selected: None });
    ed.form_button("reset");
    match &ed.form().unwrap().values.get("RGB").unwrap().control {
        crate::dialog::Control::Curve { points, .. } => assert_eq!(points.len(), 2),
        other => panic!("{other:?}"),
    }
    ed.form_close(false);
    // HDR Toning: rows follow the method and a preset fills the sliders.
    ed.execute("image.adjust.HdrToning");
    assert!(visible(&ed, "radius") && !visible(&ed, "globalGamma"));
    ed.form_edit("ui.method", |v| v.set_index("ui.method", 2));
    assert!(!visible(&ed, "radius") && visible(&ed, "globalGamma"));
    ed.form_edit("ui.method", |v| v.set_index("ui.method", 0));
    ed.form_edit("ui.preset", |v| v.set_index("ui.preset", 1));
    assert!(ed.form().unwrap().values.check("smoothEdges"), "the Flat preset smooths edges");
    ed.form_close(false);
    // Replace Color: the Result row shows the sample shifted by the sliders.
    ed.execute("image.adjust.ReplaceColor");
    ed.form_edit("hue", |v| v.set_num("hue", 120.));
    assert!(ed.form().unwrap().values.get("ui.result").is_some_and(|r| matches!(&r.control, crate::dialog::Control::Note(t) if t.starts_with('#'))));
    ed.form_close(false);
    // Match Color: the source list is None plus the open documents, and a source is needed.
    ed.open_image(image::RgbaImage::from_pixel(8, 8, image::Rgba([220, 40, 40, 255])), Some("B".into()));
    ed.execute("image.adjust.MatchColor");
    match &ed.form().unwrap().values.get("ui.source").unwrap().control {
        crate::dialog::Control::Combo { items, .. } => assert_eq!(items.len(), 3),
        other => panic!("{other:?}"),
    }
    ed.form_edit("ui.source", |v| v.set_index("ui.source", 1));
    ed.form_close(true);
    assert_ne!(ed.flattened().unwrap().get_pixel(4, 4).0, [220, 40, 40, 255].map(|c| c));
}
#[test]
fn window_menu_toggles_each_dock_panel() {
    let mut e = editor_with_image(8, 8);
    for &(panel, _) in crate::dock::PANELS {
        let id = format!("window.panel.{panel}");
        assert!(e.can_execute(&id), "{id}");
        let before = e.dock.layout.iter().any(|g| !g.collapsed && g.selected.as_deref() == Some(panel));
        e.execute(&id);
        assert_eq!(e.is_checked(&id), Some(!before), "{id}");
        e.execute(&id);
        assert_eq!(e.is_checked(&id), Some(before), "{id}");
    }
}

#[test]
fn view_commands_change_their_checked_state_and_channels() {
    let mut e = editor_with_image(10, 10);
    for id in [
        "view.extras",
        "view.show.selection",
        "view.show.grid",
        "view.show.guides",
        "view.show.slices",
        "view.show.notes",
        "view.show.count",
        "view.show.pixelGrid",
        "view.rulers",
        "view.snap",
        "view.snap.guides",
        "view.snap.grid",
        "view.snap.document",
        "view.lockGuides",
        "window.tools",
        "window.toolsTwoColumns",
        "window.options",
        "window.dock",
    ] {
        let prior = e.is_checked(id).unwrap();
        e.execute(id);
        assert_eq!(e.is_checked(id), Some(!prior), "{id}");
        e.execute(id);
        assert_eq!(e.is_checked(id), Some(prior), "{id}");
    }
    for ch in ["red", "green", "blue", "rgb"] {
        let id = format!("view.channel.{ch}");
        e.execute(&id);
        assert_eq!(e.is_checked(&id), Some(true));
    }
}
#[test]
fn create_and_style_a_layer_and_restore_history() {
    let mut e = PhotoEditor::new(Default::default());
    e.execute("file.new");
    for (k, n) in [("w", 17.), ("h", 13.), ("dpi", 144.)] {
        e.form_edit(k, |v| v.set_num(k, n))
    }
    e.form_edit("name", |v| v.set_text("name", "Example"));
    e.form_edit("fill", |v| v.set_index("fill", 1));
    e.form_close(true);
    assert_eq!(e.flattened().unwrap().dimensions(), (17, 13));
    assert_eq!(e.flattened().unwrap().get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(e.active_doc().unwrap().title, "Example");
    e.execute("layer.new");
    e.execute("layer.style");
    e.form_edit("section", |v| v.set_list_check("section", 5, true));
    e.form_edit("section", |v| v.set_index("section", 5));
    e.form_edit("shadow_distance", |v| v.set_num("shadow_distance", 17.));
    e.form_close(true);
    let style = e.active_doc().unwrap().active().unwrap().style.as_ref().unwrap();
    assert!(style.drop_shadow);
    assert_eq!(style.shadow_distance, 17.);
    e.execute("edit.undo");
    assert!(e.active_doc().unwrap().active().unwrap().style.is_none());
    e.execute("edit.redo");
    assert!(e.active_doc().unwrap().active().unwrap().style.is_some());
}

#[test]
fn pixel_session_selects_pencil_and_enables_grid() {
    let mut e = PhotoEditor::new(Default::default());
    e.open_session(crate::PhotoSession::new(32, 32).with_pixel_mode());
    assert_eq!(e.active_tool(), ToolId::Pencil);
    assert!(e.settings.show_pixel_grid);
    assert_eq!(e.with_active_brush(|_, _, b| b.size), Some(1.));
    assert_eq!(e.docs[0].view.zoom, 16.);
}

#[test]
fn picker_and_gradient_round_trip(){
use sharex_photo_editor::color::Color;
let mut e=editor_with_image(12,12);
e.pick_color(Color::BLACK,"Ink",Box::new(|e,c|e.set_foreground(c)));
e.form_edit("hex",|v|v.set_text("hex","ed1305"));e.form_edit("web",|v|v.set_check("web",true));
assert_eq!(e.form().unwrap().values.int("R"),255);
e.form_button("reset");assert_eq!(e.form().unwrap().values.int("R"),0);
e.form_edit("C",|v|v.set_num("C",0.));e.form_edit("R",|v|v.set_num("R",255.));e.form_edit("Alpha",|v|v.set_num("Alpha",50.));
e.form_button("add");e.form_close(true);
assert_eq!(e.foreground,Color::rgba(255,0,0,128));
e.edit_tool_gradient();e.form_edit("name",|v|v.set_text("name","Sunset"));e.form_button("add");
e.form_edit("pos",|v|v.set_num("pos",40.));e.form_edit("color",|v|v.set_color("color",Color::BLACK));
e.form_close(true);
let g=e.tools_gradient();assert_eq!(g.name,"Sunset");assert!(g.stops.iter().any(|s|s.position==0.4&&s.color==Color::BLACK));
}

#[test]
fn image_and_canvas_dialogs_follow_the_reference_forms() {
    use sharex_l10n::{photo_editor as s, tr};
    let mut e = editor_with_image(200, 100);
    // Image Size: the percent box and the constrained boxes set each other.
    e.execute("image.imageSize");
    assert_eq!(e.form().unwrap().title, tr(s::EditorCommands_ImageSize));
    e.form_edit("p", |v| v.set_num("p", 50.));
    assert_eq!(e.form().unwrap().values.num("w"), 100.);
    assert_eq!(e.form().unwrap().values.num("h"), 50.);
    e.form_edit("w", |v| v.set_num("w", 40.));
    assert_eq!(e.form().unwrap().values.num("h"), 20.);
    assert_eq!(e.form().unwrap().values.num("p"), 20.);
    e.form_close(true);
    assert_eq!((e.active_doc().unwrap().width(), e.active_doc().unwrap().height()), (40, 20));
    // Canvas Size: relative growth, anchor arrows follow the direction, new area uses the extension color.
    e.execute("image.canvasSize");
    e.form_edit("rel", |v| v.set_check("rel", true));
    assert_eq!(e.form().unwrap().values.num("w"), 0.);
    e.form_edit("w", |v| v.set_num("w", 10.));
    e.form_edit("anchor", |v| v.set_index("anchor", 0));
    let arrows = match &e.form().unwrap().values.get("anchor").unwrap().control {
        crate::dialog::Control::Anchor { arrows, .. } => *arrows,
        _ => panic!("anchor"),
    };
    assert_eq!(arrows[0], None);
    assert_eq!(arrows[1], Some(0.));
    e.form_close(true);
    assert_eq!(e.active_doc().unwrap().width(), 50);
    // Export As: the format decides which rows show.
    e.execute("file.exportAs");
    e.form_edit("format", |v| v.set_index("format", 1));
    let v = &e.form().unwrap().values;
    assert!(v.get("jq").unwrap().visible && !v.get("wq").unwrap().visible && !v.get("lossless").unwrap().visible);
    e.form_edit("format", |v| v.set_index("format", 2));
    let v = &e.form().unwrap().values;
    assert!(v.get("wq").unwrap().visible && v.get("lossless").unwrap().visible && !v.get("jq").unwrap().visible);
    e.form_close(false);
}

#[test]
fn layer_style_dialog_shows_one_section_and_edits_live() {
    use sharex_l10n::{photo_editor as s, tr};
    let mut e = editor_with_image(40, 40);
    e.execute("layer.new");
    e.execute("layer.style");
    assert_eq!(e.form().unwrap().title, tr(s::EditorCommands_LayerStyle));
    // Blending Options first: only its rows show.
    let visible = |e: &PhotoEditor, id: &str| e.form().unwrap().values.get(id).map(|r| r.visible).unwrap_or(false);
    assert!(visible(&e, "opacity") && !visible(&e, "shadow_size") && !visible(&e, "stroke_size"));
    // Picking Drop Shadow swaps the rows, ticking its check turns the effect on live.
    e.form_edit("section", |v| v.set_index("section", 5));
    assert!(visible(&e, "shadow_size") && !visible(&e, "opacity"));
    e.form_edit("section", |v| v.set_list_check("section", 5, true));
    assert!(e.active_doc().unwrap().active().unwrap().style.as_ref().is_some_and(|s| s.drop_shadow));
    // Cancel restores the layer.
    e.form_close(false);
    assert!(e.active_doc().unwrap().active().unwrap().style.as_ref().is_none_or(|s| !s.drop_shadow));
    // OK keeps it as one history step.
    e.execute("layer.style");
    e.form_edit("section", |v| v.set_list_check("section", 1, true));
    e.form_close(true);
    assert!(e.active_doc().unwrap().active().unwrap().style.as_ref().is_some_and(|s| s.stroke));
}

#[test]
fn stroke_filter_preview_and_select_subject_follow_the_reference() {
    use sharex_l10n::{photo_editor as s, tr};
    let mut e = editor_with_image(30, 30);
    // Stroke: Width 3, Location Center, Opacity 100, no blend row; it needs a selection and a pixel layer.
    e.execute("select.all");
    e.execute("edit.stroke");
    let f = e.form().unwrap();
    assert_eq!(f.title, tr(s::EditorCommands_Stroke));
    assert_eq!(f.values.num("w"), 3.);
    assert_eq!(f.values.index("pos"), 1);
    assert_eq!(f.values.num("opacity"), 100.);
    assert!(f.values.get("mode").is_none());
    e.form_edit("c", |v| v.set_color("c", sharex_photo_editor::color::Color::rgba(255, 0, 0, 255)));
    e.form_close(true);
    assert_eq!(e.active_doc().unwrap().history().entries().last().map(|h| h.name.to_string()), Some(tr(s::EditorCommands_Stroke).to_string()));
    // A filter form ends with the Preview check, on, and switching it off drops the preview.
    let blur = sharex_photo_editor::imaging::filters::all().iter().find(|f| !f.parameters.is_empty()).expect("a filter with parameters");
    e.run_filter(blur, None);
    assert!(e.form().unwrap().values.check("ui.preview"));
    e.form_edit("ui.preview", |v| v.set_check("ui.preview", false));
    assert!(!e.form().unwrap().values.check("ui.preview"));
    e.form_close(false);
    // Select Subject commits its own history step.
    e.execute("select.subject");
    assert_eq!(e.active_doc().unwrap().history().entries().last().map(|h| h.name.to_string()), Some(tr(s::EditorCommands_SelectSubject).to_string()));
    assert!(!e.tools.busy, "the busy state ends with the work");
    // The brush picker's Size and Hardness numbers go to the tool.
    e.select_tool(ToolId::Brush);
    e.set_tool_option("brushsize", sharex_photo_editor::tools::OptionValue::Number(40.));
    e.set_tool_option("brushhardness", sharex_photo_editor::tools::OptionValue::Number(25.));
    let (size, hardness) = e.with_active_brush(|_, _, b| (b.size, b.tip.hardness)).unwrap();
    assert_eq!(size, 40.);
    assert!((hardness - 0.25).abs() < 1e-6);
}

#[test]
fn fill_layers_get_the_reference_names_and_adjusting_a_locked_layer_says_why() {
    use sharex_l10n::{photo_editor as s, tr};
    use sharex_photo_editor::PhotoDocument as D;
    let mut e = editor_with_image(20, 20);
    e.run_panel(|d| Ok(d.new_fill_layer(D::solid_fill(sharex_photo_editor::color::Color::rgba(1, 2, 3, 255)))));
    assert_eq!(e.active_doc().unwrap().active().unwrap().name, tr(s::EditorCommands_ColorFill));
    // A layer that takes no pixels refuses an adjustment with the action named.
    e.execute("layer.lock");
    e.execute("image.adjust.Invert");
    let text = e.dialogs.iter().find_map(|d| if let crate::dialog::Dialog::Message { text, .. } = d { Some(text.clone()) } else { None });
    assert!(text.is_some(), "a message explains why nothing changed");
}
