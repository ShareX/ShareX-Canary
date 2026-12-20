use crate::{editor::PhotoEditor, replace_color::{self as replace, SampleMode}};
use sharex_photo_editor::color::Color;

fn editor() -> PhotoEditor {
    let mut e = PhotoEditor::new(Default::default());
    let img = image::RgbaImage::from_fn(20, 20, |x, _| if x < 10 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) });
    e.open_image(img, None);
    e.execute("image.adjust.ReplaceColor");
    e
}

#[test]
fn sample_modes_mask_preview_cancel_apply_and_undo() {
    let mut e = editor();
    let original = e.flattened().unwrap();
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.sample(1., 1., false, false)));
    assert_eq!(replace::get(&e.form().unwrap().values).unwrap().samples, [Color::rgb(255, 0, 0)]);
    let mask = replace::get(&e.form().unwrap().values).unwrap().picture();
    assert_eq!(&mask.data()[0..4], &[255, 255, 255, 255]);
    assert_eq!(&mask.data()[19 * 4..20 * 4], &[0, 0, 0, 255]);
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.sample(19., 1., true, true)));
    assert_eq!(replace::get(&e.form().unwrap().values).unwrap().samples.len(), 2, "Shift takes precedence over Alt");
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.sample(19., 1., false, true)));
    let p = replace::get(&e.form().unwrap().values).unwrap();
    assert_eq!(p.samples, [Color::rgb(255, 0, 0)]);
    assert_eq!(p.excluded, [Color::rgb(0, 0, 255)]);
    e.form_edit("hue", |v| v.set_num("hue", 120.));
    assert_eq!(e.flattened().unwrap(), original, "preview does not mutate export pixels");
    e.form_close(false);
    assert_eq!(e.flattened().unwrap(), original);
    e.execute("image.adjust.ReplaceColor");
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.sample(1., 1., false, false)));
    e.form_edit("hue", |v| v.set_num("hue", 120.));
    e.form_close(true);
    let applied = e.flattened().unwrap();
    assert_eq!(applied.get_pixel(0, 0).0, [0, 255, 0, 255]);
    assert_eq!(applied.get_pixel(19, 0).0, [0, 0, 255, 255]);
    e.execute("edit.undo");
    assert_eq!(e.flattened().unwrap(), original);
}

#[test]
fn picker_resets_samples_and_selected_mode_is_used_without_modifiers() {
    let mut e = editor();
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| {
        p.mode = SampleMode::Add;
        p.sample(-1., 999., false, false);
        p.apply_sample(Color::BLACK, SampleMode::Subtract);
    }));
    e.form_edit("sample", |v| v.set_color("sample", Color::rgb(0, 0, 255)));
    let p = replace::get(&e.form().unwrap().values).unwrap();
    assert_eq!(p.samples, [Color::rgb(0, 0, 255)]);
    assert!(p.excluded.is_empty());
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.show_image = true));
    let p = replace::get(&e.form().unwrap().values).unwrap();
    assert_eq!(p.picture(), *p.thumbnail);
    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.apply_sample(Color::rgb(0, 0, 255), SampleMode::Subtract)));
    assert_eq!(replace::get(&e.form().unwrap().values).unwrap().samples.len(), 1, "subtracting the only sample keeps it");
}

#[test]
fn gradient_and_pattern_fill_create_localized_layers_show_properties_and_undo() {
    use sharex_l10n::{photo_editor as s, tr};
    use sharex_photo_editor::{kinds::FillKind, layer::LayerContent};
    for (command, key, kind) in [("layer.fill.gradient", s::EditorCommands_GradientFill, FillKind::Gradient), ("layer.fill.pattern", s::EditorCommands_PatternFill, FillKind::Pattern)] {
        let mut e = PhotoEditor::new(Default::default());
        e.open_image(image::RgbaImage::from_pixel(20, 20, image::Rgba([0, 0, 0, 255])), None);
        for g in &mut e.dock.layout { g.collapsed = true; }
        e.execute(command);
        if kind == FillKind::Gradient { e.form_close(true); }
        let l = e.active_doc().unwrap().active().unwrap();
        assert_eq!(l.name, tr(key));
        assert!(matches!(&l.content, LayerContent::Fill(f) if f.fill_kind == kind));
        assert!(e.dock.layout.iter().any(|g| !g.collapsed && g.selected.as_deref() == Some("properties")));
        e.execute("edit.undo");
        assert!(!matches!(&e.active_doc().unwrap().active().unwrap().content, LayerContent::Fill(_)));
    }
}

#[test]
fn replace_color_adjustment_layer_samples_without_itself_and_preserves_visibility() {
    use sharex_photo_editor::{adjustment::{AdjustmentKind, AdjustmentSettings}, layer::LayerContent};
    let mut e = PhotoEditor::new(Default::default());
    e.open_image(image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255])), None);
    let mut settings = AdjustmentSettings::new(AdjustmentKind::ReplaceColor);
    settings.sample_colors = vec![Color::rgb(255, 0, 0)];
    settings.set("fuzziness", 40.);
    settings.set("hue", 120.);
    let d = e.active_doc_mut().unwrap();
    d.new_adjustment_layer(AdjustmentKind::ReplaceColor, Color::rgb(255, 0, 0), Color::BLACK);
    let adj_id = d.active().unwrap().id();
    if let LayerContent::Adjustment(adj) = &mut d.active_mut().unwrap().content {
        adj.settings = settings;
    }
    let with_adj = sharex_photo_editor::compositor::flatten(d);
    assert_eq!(&with_adj.data()[0..4], &[0, 255, 0, 255], "flattened doc shows shifted green");

    let source = replace::sample_source_without(d, adj_id);
    assert_eq!(&source.data()[0..4], &[255, 0, 0, 255], "sample source excludes active Replace Color layer");
    assert!(d.find_layer(adj_id).unwrap().visible, "layer visibility is restored");
}

#[test]
fn replace_color_result_row_is_live_swatch_and_read_skips_ui_rows() {
    use crate::dialog::Control;
    use sharex_photo_editor::adjustment::{AdjustmentKind, AdjustmentSettings};
    let mut e = editor();
    let initial = e.form().unwrap().values.get("ui.result").unwrap().control.clone();
    assert!(matches!(initial, Control::Swatch(_)), "ui.result should be a Control::Swatch, got {initial:?}");

    e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.sample(1., 1., false, false)));
    e.form_edit("hue", |v| v.set_num("hue", 120.));
    let updated = e.form().unwrap().values.get("ui.result").unwrap().control.clone();
    assert_eq!(updated, Control::Swatch(Color::rgb(0, 255, 0)));

    let mut a = AdjustmentSettings::new(AdjustmentKind::ReplaceColor);
    crate::adjustments::read(&mut a, &e.form().unwrap().values);
    assert!(!a.values.iter().any(|(k, _)| k == "ui.result" || k == "ui.replace"), "ui rows must not pollute AdjustmentSettings::values");
}
