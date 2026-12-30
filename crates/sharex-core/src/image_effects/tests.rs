//! Checked against `testdata/`, written by the C# classes of `legacy/ShareX.ImageEffectsLib`.

use super::*;

const DEFAULTS: &str = include_str!("testdata/defaults.json");
const NAMES: &str = include_str!("testdata/names.txt");

fn presets() -> Vec<ImageEffectPreset> {
    serde_json::from_str(DEFAULTS).unwrap()
}

/// The `Glow` and `DrawTextEx` gradients are random in C# too.
fn without_glow_gradient(mut effect: PresetEffect) -> PresetEffect {
    let random: &[&str] = match effect.type_name() {
        "Glow" => &["Gradient"],
        "DrawTextEx" => &["Gradient", "OutlineGradient", "ShadowGradient"],
        _ => &[],
    };
    for name in random {
        effect.set_raw(name, Value::Null);
    }
    effect
}

#[test]
fn presets_save_back_as_the_csharp_app_saved_them() {
    let saved = serde_json::to_string_pretty(&presets()).unwrap();
    // A Windows checkout may have turned the fixture's line ends into CRLF.
    assert_eq!(saved, DEFAULTS.replace("\r\n", "\n").trim_end());
}

#[test]
fn the_schema_lists_every_effect_once_in_the_add_menus_order() {
    assert_eq!(EFFECTS.len(), 51);
    let all = &presets()[0];
    assert_eq!(all.effects.len(), EFFECTS.len());
    for def in EFFECTS {
        assert_eq!(
            EFFECTS
                .iter()
                .filter(|d| d.type_name == def.type_name)
                .count(),
            1,
            "{}",
            def.type_name
        );
        assert!(
            all.effects.iter().any(|e| e.type_name() == def.type_name),
            "{}",
            def.type_name
        );
    }
    let groups: Vec<EffectGroup> = EFFECTS.iter().map(|d| d.group).collect();
    let mut sorted = groups;
    sorted.dedup();
    assert_eq!(sorted, EffectGroup::ALL);
}

#[test]
fn a_new_effect_is_what_the_csharp_constructor_saves() {
    for saved in &presets()[0].effects {
        let def = saved
            .def()
            .unwrap_or_else(|| panic!("unknown {}", saved.type_name()));
        assert_eq!(
            without_glow_gradient(PresetEffect::new(def)),
            without_glow_gradient(saved.clone()),
            "{}",
            def.type_name
        );
    }
}

#[test]
fn new_gradients_take_one_of_the_three_defaults() {
    let starts = [
        Rgba8::rgb(0x00BB8A),
        Rgba8::rgb(0xFF0387),
        Rgba8::rgb(0xB80BC3),
    ];
    let g = PresetEffect::new(effect_def("Glow").unwrap()).gradient("Gradient");
    assert_eq!(g.mode, GradientMode::ForwardDiagonal);
    assert!(starts.contains(&g.stops[0].color));
    let shadow = PresetEffect::new(effect_def("DrawTextEx").unwrap()).gradient("ShadowGradient");
    assert_eq!(shadow.mode, GradientMode::Horizontal);
    assert!(starts.contains(&shadow.stops[0].color));
}

#[test]
fn the_default_preset_is_get_default_preset() {
    assert_eq!(
        serde_json::to_value(default_presets()).unwrap(),
        serde_json::to_value(&presets()[1..]).unwrap()
    );
    assert_eq!(ImageEffectPreset::default_preset().display_name(), "Name");
}

#[test]
fn effects_show_the_names_the_csharp_list_shows() {
    let all = &presets()[0];
    for line in NAMES.lines() {
        let (type_name, shown) = line.split_once('\t').unwrap();
        let effect = all
            .effects
            .iter()
            .find(|e| e.type_name() == type_name)
            .unwrap();
        assert_eq!(effect.display_name(), shown, "{type_name}");
    }
}

#[test]
fn summaries_follow_the_values() {
    let mut resize = PresetEffect::new(effect_def("Resize").unwrap());
    resize.set_int("Height", 100);
    resize.set_int("Width", 0);
    assert_eq!(resize.display_name(), "Resize: 0, 100px");
    let mut depth = PresetEffect::new(effect_def("ColorDepth").unwrap());
    depth.set_int("BitsPerChannel", 1);
    assert_eq!(depth.display_name(), "Color depth: 1 bit");
    let mut text = PresetEffect::new(effect_def("DrawText").unwrap());
    text.set_text("Text", "A watermark longer than twenty");
    assert_eq!(text.display_name(), "Text watermark: A watermark longe...");
    let mut image = PresetEffect::new(effect_def("DrawImage").unwrap());
    image.set_text("ImageLocation", r"C:\Pictures\logo.png");
    assert_eq!(image.display_name(), "Image: logo.png");
    image.set_custom_name("Logo");
    assert_eq!(image.display_name(), "Logo");
}

#[test]
fn setters_clamp_as_the_csharp_setters_do() {
    let mut blur = PresetEffect::new(effect_def("Blur").unwrap());
    blur.set_int("Radius", 1);
    assert_eq!(blur.int("Radius"), 3);
    assert_eq!(blur.raw("Radius"), Some(&Value::from(3)));
    let mut shadow = PresetEffect::new(effect_def("Shadow").unwrap());
    shadow.set_float("Opacity", 5.0);
    assert_eq!(shadow.float("Opacity"), 1.0);
    // A value saved out of range reads clamped, as Json.NET sets it through the setter.
    shadow.set_raw("Opacity", Value::from(0.0));
    assert_eq!(shadow.float("Opacity"), 0.1);
}

#[test]
fn blur_radius_is_odd_and_crop_margins_are_not_negative() {
    let mut blur = PresetEffect::new(effect_def("Blur").unwrap());
    blur.set_int("Radius", 4);
    assert_eq!(blur.int("Radius"), 5);
    blur.set_raw("Radius", Value::from(6));
    assert_eq!(blur.int("Radius"), 7);
    let mut crop = PresetEffect::new(effect_def("Crop").unwrap());
    crop.set_margins(
        "Margin",
        Margins {
            left: -10,
            top: 0,
            right: 0,
            bottom: 0,
        },
    );
    assert_eq!(crop.margins("Margin"), Margins::all(0));
    crop.set_raw("Margin", Value::from("-10, 0, 0, 0"));
    assert_eq!(crop.margins("Margin"), Margins::all(0));
    // A canvas takes negative margins.
    let mut canvas = PresetEffect::new(effect_def("Canvas").unwrap());
    canvas.set_margins("Margin", Margins::all(-5));
    assert_eq!(canvas.margins("Margin"), Margins::all(-5));
}

#[test]
fn a_byte_stays_in_its_range() {
    let mut conv = PresetEffect::new(effect_def("MatrixConvolution").unwrap());
    conv.set_int("Offset", 300);
    assert_eq!(conv.raw("Offset"), Some(&Value::from(255)));
    conv.set_raw("Offset", Value::from(-1));
    assert_eq!(conv.int("Offset"), 0);
}

#[test]
fn null_presets_do_not_fail_the_settings() {
    use crate::settings::task::TaskSettingsImage;
    let none: TaskSettingsImage = serde_json::from_str(r#"{"ImageEffectPresets":null}"#).unwrap();
    assert!(none.image_effect_presets.is_empty());
    let some: TaskSettingsImage =
        serde_json::from_str(r#"{"ImageEffectPresets":[null,{"Name":"a","Effects":[]}]}"#).unwrap();
    assert_eq!(some.image_effect_presets.len(), 1);
    let missing: TaskSettingsImage = serde_json::from_str("{}").unwrap();
    assert_eq!(missing.image_effect_presets, default_presets());
}

#[test]
fn missing_or_unreadable_values_read_as_their_defaults() {
    let mut glow = PresetEffect::new(effect_def("Glow").unwrap());
    glow.set_raw("Size", Value::from("big"));
    assert_eq!(glow.int("Size"), 20);
    glow.set_raw("Color", Value::from("not a color"));
    assert_eq!(glow.color("Color"), Rgba8::WHITE);
    let bare: PresetEffect = serde_json::from_str(r#"{"$type":"Canvas"}"#).unwrap();
    assert_eq!(bare.type_name(), "Canvas");
    assert!(bare.enabled());
    assert_eq!(bare.enum_name("MarginMode"), "AbsoluteSize");
    assert_eq!(bare.color("Color").a, 0);
}

#[test]
fn flags_and_enums_read_and_write_their_names() {
    let mut edge = PresetEffect::new(effect_def("TornEdge").unwrap());
    assert_eq!(edge.enum_value("Sides"), 15);
    edge.set_enum_value("Sides", 1 | 8);
    assert_eq!(edge.raw("Sides"), Some(&Value::from("Top, Right")));
    let mut border = PresetEffect::new(effect_def("DrawBorder").unwrap());
    border.set_enum_value("DashStyle", 1);
    assert_eq!(border.enum_name("DashStyle"), "Dash");
}

#[test]
fn unknown_effects_and_keys_are_kept() {
    let json = r#"[{"Name":"x","Effects":[{"$type":"ShareX.ImageEffectsLib.Future, ShareX.ImageEffectsLib","Power":9,"Enabled":false}],"Extra":1}]"#;
    let presets: Vec<ImageEffectPreset> = serde_json::from_str(json).unwrap();
    let effect = &presets[0].effects[0];
    assert_eq!(
        (effect.type_name(), effect.def(), effect.enabled()),
        ("Future", None, false)
    );
    assert_eq!(effect.display_name(), "Future");
    assert_eq!(serde_json::to_string(&presets).unwrap(), json);
}

#[test]
fn custom_names_are_left_out_when_empty() {
    let mut canvas = PresetEffect::new(effect_def("Canvas").unwrap());
    canvas.set_custom_name("Frame");
    assert_eq!(
        canvas.raw_props().last().map(|(k, _)| k.as_str()),
        Some("Name")
    );
    canvas.set_custom_name("");
    assert_eq!(canvas.raw("Name"), None);
    // A null name, as a new Black & white has, stays null.
    let mut bw = PresetEffect::new(effect_def("BlackWhite").unwrap());
    bw.set_custom_name("");
    assert_eq!(bw.raw("Name"), Some(&Value::Null));
}

#[test]
fn labels_fall_back_to_the_english_names() {
    let def = effect_def("Reflection").unwrap();
    assert_eq!(effect_name(def), "Reflection");
    let max_alpha = def.prop("MaxAlpha").unwrap();
    assert!(!prop_label(max_alpha).is_empty());
    assert!(!prop_description(def, max_alpha).is_empty());
    let blur = effect_def("Blur").unwrap();
    assert_eq!(prop_description(blur, blur.prop("Radius").unwrap()), "");
}
