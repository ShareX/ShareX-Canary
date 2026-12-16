//! The Layer menu's commands and the document's layer operations against the C# ones: every case is compared with
//! `tests/golden/commands.txt`, which the C# core wrote (the layer tree, names, flags, masks and pixel hashes, the
//! active and selected layers, the history and messages).

mod common;

use common::*;
use sharex_photo_editor::{
    AdjustmentKind, GradientDefinition, GradientStop, GradientType, LayerStyle,
    Color, CommandOutcome, DropPosition, LayerAlignment, LayerBlendMode, LayerId, Mask, MaskMode, PhotoDocument,
};

struct Host {
    doc: PhotoDocument,
    message: Option<String>,
}

impl Host {
    fn run(&mut self, outcome: CommandOutcome) {
        if let CommandOutcome::Message(key) = outcome {
            self.message = Some(sharex_l10n::tr(key).to_string());
        }
    }

    fn find(&self, name: &str) -> LayerId {
        self.doc.all_layers().into_iter().find(|l| l.name == name).unwrap_or_else(|| panic!("no layer {name}")).id()
    }

    fn select(&mut self, names: &[&str]) {
        let ids: Vec<LayerId> = names.iter().map(|n| self.find(n)).collect();
        self.doc.selected_layer_ids = ids.iter().copied().collect();
        self.doc.active_layer = ids.last().copied();
    }

    fn active_name(&self) -> String {
        self.doc.active().unwrap().name.clone()
    }
}

fn radial_gradient() -> GradientDefinition {
    GradientDefinition {
        name: "Test".into(),
        gradient_type: GradientType::Radial,
        angle: 0.0,
        stops: vec![
            GradientStop::new(0.0, Color::rgb(255, 0, 0)),
            GradientStop::new(0.4, Color::rgba(0, 200, 50, 128)),
            GradientStop::new(1.0, Color::rgb(20, 40, 255)),
        ],
        ..GradientDefinition::default()
    }
}

fn sample() -> Host {
    let mut doc = PhotoDocument::with_options(SIZE, SIZE, 72.0, true, None);
    doc.title = "Test".into();
    let mut one = raster_at("One", 1, 12, 10, 2, 3);
    one.blend_mode = LayerBlendMode::Multiply;
    one.opacity = 0.75;
    doc.add_layer(one, None);
    let mut two = raster("Two", 2);
    two.mask = Some(mask(0));
    doc.add_layer(two, None);
    doc.init_history("Open");
    Host { doc, message: None }
}

fn step(h: &Host, label: &str) -> String {
    let mut s = format!("## {label}\n");
    if let Some(m) = &h.message {
        s += &format!("message: {m}\n");
    }
    let names: Vec<&str> = h.doc.history().entries().iter().map(|e| e.name.as_str()).collect();
    s += &format!("history: [{}] index={}\n", names.join(", "), h.doc.history().index());
    s += &dump_document(&h.doc);
    s
}

fn produce() -> String {
    let mut out = String::new();
    let mut run = |label: &str, action: &dyn Fn(&mut Host, &mut String)| {
        let mut h = sample();
        let mut extra = String::new();
        action(&mut h, &mut extra);
        out += &extra;
        out += &step(&h, label);
    };

    run("sample", &|_, _| {});
    run("new_layer", &|h, _| {
        h.doc.new_layer();
        h.doc.new_layer();
    });
    run("new_group", &|h, _| {
        h.doc.new_group();
        h.doc.new_layer();
    });
    run("new_group_collapsed", &|h, _| {
        h.doc.new_group();
        h.doc.active_mut().unwrap().as_group_mut().unwrap().expanded = false;
        h.doc.new_layer();
    });
    run("duplicate", &|h, _| {
        h.select(&["Background", "Two"]);
        h.doc.duplicate_layers();
    });
    run("delete_one", &|h, _| {
        h.doc.delete_layers();
    });
    run("delete_two", &|h, _| {
        h.select(&["One", "Two"]);
        h.doc.delete_layers();
    });
    run("delete_mask_when_editing", &|h, _| {
        h.doc.editing_mask = true;
        h.doc.delete_layers();
    });
    run("group_ungroup", &|h, extra| {
        h.select(&["One", "Two"]);
        h.doc.group_layers();
        *extra += &step(h, "group_ungroup/grouped");
        h.doc.ungroup();
    });
    run("arrange_down", &|h, _| {
        h.doc.arrange(-1);
    });
    run("arrange_bottom", &|h, _| {
        h.doc.arrange(i32::MIN);
    });
    run("arrange_top", &|h, _| {
        h.select(&["One"]);
        h.doc.arrange(i32::MAX);
    });
    run("arrange_background", &|h, _| {
        h.select(&["Background"]);
        h.doc.arrange(1);
    });
    run("move_into_group", &|h, _| {
        h.doc.new_group();
        let group = h.doc.active_layer.unwrap();
        h.doc.active_mut().unwrap().as_group_mut().unwrap().expanded = false;
        let (one, two, background) = (h.find("One"), h.find("Two"), h.find("Background"));
        h.doc.move_layer(one, group, DropPosition::Inside);
        h.doc.move_layer(two, one, DropPosition::Below);
        h.doc.move_layer(background, group, DropPosition::Above);
        h.doc.move_layer(group, two, DropPosition::Above);
    });
    run("move_below_background", &|h, _| {
        let (two, background) = (h.find("Two"), h.find("Background"));
        h.doc.move_layer(two, background, DropPosition::Below);
    });
    run("merge_down", &|h, _| {
        let o = h.doc.merge_down();
        h.run(o);
    });
    run("merge_down_twice", &|h, _| {
        h.doc.merge_down();
        h.doc.merge_down();
    });
    run("merge_down_bottom", &|h, _| {
        h.select(&["Background"]);
        let o = h.doc.merge_down();
        h.run(o);
    });
    run("merge_group", &|h, _| {
        h.select(&["One", "Two"]);
        h.doc.group_layers();
        h.doc.active_mut().unwrap().opacity = 0.5;
        h.doc.merge_down();
    });
    run("merge_visible", &|h, _| {
        let one = h.find("One");
        h.doc.find_layer_mut(one).unwrap().visible = false;
        h.doc.merge_visible();
    });
    run("merge_visible_no_background", &|h, _| {
        h.select(&["Background"]);
        h.doc.layer_from_background();
        h.doc.merge_visible();
    });
    run("stamp_visible", &|h, _| {
        h.doc.stamp_visible();
    });
    run("flatten", &|h, _| {
        h.doc.flatten_image();
    });
    run("background_from_layer", &|h, _| {
        h.select(&["One"]);
        h.doc.background_from_layer(Color::rgb(20, 40, 60));
    });
    run("layer_from_background", &|h, _| {
        h.select(&["Background"]);
        h.doc.layer_from_background();
    });
    run("link", &|h, extra| {
        let o = h.doc.toggle_link_layers();
        h.run(o);
        *extra += &step(h, "link/one_selected");
        h.select(&["One", "Two"]);
        let o = h.doc.toggle_link_layers();
        h.run(o);
        *extra += &step(h, "link/linked");
        h.doc.new_layer();
        let name = h.active_name();
        h.select(&[&name, "Two"]);
        let o = h.doc.toggle_link_layers();
        h.run(o);
        *extra += &step(h, "link/joined");
        h.select(&["One"]);
        let o = h.doc.toggle_link_layers();
        h.run(o);
    });
    for (mode, label) in [
        (MaskMode::RevealAll, "RevealAll"),
        (MaskMode::HideAll, "HideAll"),
        (MaskMode::RevealSelection, "RevealSelection"),
        (MaskMode::HideSelection, "HideSelection"),
        (MaskMode::FromTransparency, "FromTransparency"),
    ] {
        run(&format!("add_mask/{label}"), &|h, _| {
            h.select(&["One"]);
            h.doc.set_selection_live(Some(mask(1)));
            let o = h.doc.add_mask(mode);
            h.run(o);
        });
    }
    run("add_mask_background", &|h, _| {
        h.select(&["Background"]);
        let o = h.doc.add_mask(MaskMode::RevealAll);
        h.run(o);
    });
    run("add_mask_existing", &|h, _| {
        h.doc.add_mask(MaskMode::HideAll);
    });
    run("apply_mask", &|h, _| {
        h.doc.apply_mask();
    });
    run("apply_mask_offset", &|h, _| {
        h.select(&["One"]);
        h.doc.active_mut().unwrap().mask = Some(mask(1));
        h.doc.apply_mask();
    });
    run("layer_via_copy", &|h, _| {
        h.select(&["One"]);
        h.doc.set_selection_live(Some(mask(0)));
        h.doc.layer_via(false, Color::WHITE);
    });
    run("layer_via_copy_all", &|h, _| {
        h.doc.layer_via(false, Color::WHITE);
    });
    run("layer_via_cut", &|h, _| {
        h.doc.set_selection_live(Some(mask(1)));
        h.doc.layer_via(true, Color::WHITE);
    });
    run("layer_via_cut_background", &|h, _| {
        h.select(&["Background"]);
        h.doc.set_selection_live(Some(mask(1)));
        h.doc.layer_via(true, Color::rgb(9, 99, 199));
    });
    run("layer_via_cut_locked", &|h, _| {
        h.doc.active_mut().unwrap().lock_pixels = true;
        h.doc.set_selection_live(Some(mask(1)));
        let o = h.doc.layer_via(true, Color::WHITE);
        h.run(o);
    });
    run("select_adjacent", &|h, extra| {
        h.doc.select_adjacent(1);
        *extra += &step(h, "select_adjacent/down");
        h.doc.select_adjacent(1);
        h.doc.select_adjacent(1);
        *extra += &step(h, "select_adjacent/bottom");
        h.doc.select_adjacent(-1);
    });
    for (alignment, label) in [
        (LayerAlignment::Left, "Left"),
        (LayerAlignment::HorizontalCenter, "HorizontalCenter"),
        (LayerAlignment::Right, "Right"),
        (LayerAlignment::Top, "Top"),
        (LayerAlignment::VerticalCenter, "VerticalCenter"),
        (LayerAlignment::Bottom, "Bottom"),
    ] {
        run(&format!("align/{label}"), &|h, _| {
            h.select(&["One"]);
            h.doc.align_layers(alignment);
        });
        run(&format!("align_two/{label}"), &|h, _| {
            h.doc.new_layer();
            let three = h.doc.active_layer.unwrap();
            let r = h.doc.find_layer_mut(three).unwrap().as_raster_mut().unwrap();
            r.surface = surface(2, 5, 4);
            r.offset = sharex_photo_editor::PointI::new(9, 1);
            let name = h.active_name();
            h.select(&["One", &name]);
            h.doc.align_layers(alignment);
        });
    }
    run("align_selection", &|h, _| {
        h.select(&["One"]);
        let data = (0..SIZE * SIZE).map(|i| if (3..9).contains(&(i % SIZE)) && (4..11).contains(&(i / SIZE)) { 255 } else { 0 }).collect();
        h.doc.set_selection_live(Some(Mask::from_data(SIZE, SIZE, data)));
        h.doc.align_layers(LayerAlignment::Right);
    });
    run("toggle_mask", &|h, extra| {
        h.doc.toggle_mask_enabled();
        *extra += &step(h, "toggle_mask/off");
        h.doc.toggle_mask_enabled();
    });
    run("edit_mask", &|h, extra| {
        h.doc.toggle_edit_mask();
        *extra += &step(h, "edit_mask/on");
        h.doc.toggle_edit_mask();
    });
    run("clipping", &|h, extra| {
        h.doc.toggle_clipping();
        *extra += &step(h, "clipping/on");
        h.doc.toggle_clipping();
    });
    run("lock_all", &|h, extra| {
        h.doc.toggle_lock_all();
        *extra += &step(h, "lock_all/on");
        h.doc.toggle_lock_all();
    });
    run("hide_layers", &|h, extra| {
        h.select(&["One", "Two"]);
        h.doc.toggle_hide_layers();
        *extra += &step(h, "hide_layers/hidden");
        h.select(&["Background", "Two"]);
        h.doc.toggle_hide_layers();
    });
    run("fill_layer", &|h, _| {
        h.doc.set_selection_live(Some(mask(1)));
        h.doc.new_fill_layer(PhotoDocument::solid_fill(Color::rgb(10, 200, 90)));
    });
    run("fill_layer_gradient", &|h, _| {
        h.doc.new_fill_layer(PhotoDocument::gradient_fill(radial_gradient()));
    });
    run("adjustment_layer", &|h, _| {
        h.doc.new_adjustment_layer(AdjustmentKind::Levels, Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
    });
    run("adjustment_layer_masked", &|h, _| {
        h.doc.set_selection_live(Some(mask(0)));
        h.doc.new_adjustment_layer(AdjustmentKind::GradientMap, Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
    });
    run("smart_object", &|h, _| {
        h.select(&["One"]);
        let o = h.doc.convert_to_smart_object();
        h.run(o);
    });
    run("smart_object_masked", &|h, _| {
        let o = h.doc.convert_to_smart_object();
        h.run(o);
    });
    run("smart_object_empty", &|h, _| {
        h.doc.new_layer();
        let o = h.doc.convert_to_smart_object();
        h.run(o);
    });
    run("rasterize_fill", &|h, _| {
        h.doc.new_fill_layer(PhotoDocument::solid_fill(Color::rgba(200, 30, 30, 200)));
        let layer = h.doc.active_mut().unwrap();
        layer.fill_opacity = 0.6;
        layer.style = Some(LayerStyle { stroke: true, ..LayerStyle::default() });
        h.doc.rasterize(false);
    });
    run("rasterize_style", &|h, _| {
        h.select(&["One"]);
        let layer = h.doc.active_mut().unwrap();
        layer.style = Some(LayerStyle { stroke: true, stroke_size: 2.0, ..LayerStyle::default() });
        layer.fill_opacity = 0.5;
        h.doc.rasterize(true);
    });
    run("style_paste_clear", &|h, extra| {
        h.select(&["One", "Two"]);
        h.doc.paste_layer_style(&LayerStyle { drop_shadow: true, ..LayerStyle::default() });
        *extra += &step(h, "style_paste_clear/pasted");
        h.doc.clear_layer_style();
    });
    run("merge_down_adjustment", &|h, _| {
        h.doc.new_adjustment_layer(AdjustmentKind::Invert, Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
        h.doc.new_layer();
        let o = h.doc.merge_down();
        h.run(o);
    });
    run("delete_group_and_child", &|h, extra| {
        h.select(&["One", "Two"]);
        h.doc.group_layers();
        let group = h.active_name();
        h.select(&[&group, "Two"]);
        h.doc.delete_layers();
        *extra += &format!("## delete_group_and_child/ids\nselected ids left: {}\n", h.doc.selected_layer_ids.len());
    });
    run("remove_layer_in_group", &|h, extra| {
        h.select(&["One", "Two"]);
        h.doc.group_layers();
        h.select(&["One"]);
        let one = h.find("One");
        h.doc.remove_layer(one);
        *extra += &step(h, "remove_layer_in_group/one");
        h.select(&["Two"]);
        let two = h.find("Two");
        h.doc.remove_layer(two);
    });
    out
}

#[test]
fn commands_match_csharp() {
    let expected = sections(&read_text("commands.txt"));
    let actual = sections(&produce());
    assert_eq!(actual.len(), expected.len(), "number of cases");
    let mut failures = Vec::new();
    for ((label, a), (expected_label, e)) in actual.iter().zip(&expected) {
        assert_eq!(label, expected_label, "case order");
        if a != e {
            failures.push(format!("## {label}\nC#:\n{e}Rust:\n{a}"));
        }
    }
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), expected.len(), failures.join("\n"));
}
