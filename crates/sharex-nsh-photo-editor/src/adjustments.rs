use crate::{
    dialog::{Control, FileKind, FormDialog as F, NumberSpec as N, Values},
    doc_commands::{can_cover, editable_raster},
    editor::PhotoEditor,
};
pub use filters::FilterValues;
use sharex_l10n::{Key, photo_editor as s, tr};
use sharex_photo_editor::{
    AdjustmentKind as K, AdjustmentSettings,
    color::{self, Color},
    geometry::{Point, RectI},
    imaging::{
        adjustments, color_match,
        filters::{self, FilterContext, FilterDefinition},
        library_effects::{self, EffectDefinition, LibraryType, ParamKind, Value},
        smart_filters,
    },
    layer::LayerContent,
};
use tiny_skia::Pixmap;
pub fn dialog_kind(id: &str) -> Option<K> {
    let k = K::from_id(id.strip_prefix("image.adjust.")?)?;
    (!matches!(k, K::Invert | K::Desaturate)).then_some(k)
}
pub fn filter_for_id(id: &str) -> Option<&'static FilterDefinition> {
    filters::all()
        .iter()
        .find(|f| format!("filter.{}.{}", f.category, f.name) == id)
}
fn intern(s: String) -> &'static str {
    use std::{collections::HashSet, sync::Mutex};
    static POOL: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut guard = POOL.lock().unwrap();
    let set = guard.get_or_insert_with(HashSet::new);
    if let Some(found) = set.get(s.as_str()) {
        return found;
    }
    let leaked: &'static str = Box::leak(s.into_boxed_str());
    set.insert(leaked);
    leaked
}
fn slider_row(
    f: F,
    a: &AdjustmentSettings,
    id: &'static str,
    label: Key,
    min: f64,
    max: f64,
    default: f64,
    step: f64,
    format: &'static str,
) -> F {
    f.slider(
        id,
        tr(label),
        N::decimal(min, max, a.get(id, default as f32) as f64, step, format),
    )
}
fn header(f: F, id: &'static str, key: Key) -> F {
    f.note(id, tr(key))
}
/// The combo that picks the group of rows shown (`grouped` in the GPUI editor) and the groups it picks from.
fn group_combo(kind: K) -> Option<(&'static str, &'static [&'static str])> {
    Some(match kind {
        K::ColorBalance => ("ui.tone", &["shadows", "midtones", "highlights"]),
        K::ChannelMixer => ("ui.output", &["r", "g", "b"]),
        K::SelectiveColor => ("ui.colors", &SELECTIVE),
        K::Levels => ("ui.channel", &["rgb", "r", "g", "b"]),
        K::Curves => ("ui.curve", &["RGB", "Red", "Green", "Blue"]),
        _ => return None,
    })
}
const SELECTIVE: [&str; 9] = [
    "reds", "yellows", "greens", "cyans", "blues", "magentas", "whites", "neutrals", "blacks",
];
/// Shows the rows of the chosen group and hides the other groups' rows (`show_groups`).
pub(crate) fn show_groups(kind: K, v: &mut Values) {
    if kind == K::HdrToning {
        let method = v.index("ui.method");
        for r in &mut v.rows {
            let group: Option<&[usize]> = match r.id {
                "radius" | "strength" | "smoothEdges" | "gamma" | "exposure" | "detail"
                | "shadow" | "highlight" | "vibrance" | "saturation" | "ui.edge" | "ui.tone"
                | "ui.advanced" | "RGB" => Some(&[0]),
                "globalExposure" | "globalGamma" => Some(&[2]),
                "ui.none" => Some(&[1, 3]),
                _ => None,
            };
            if let Some(g) = group {
                r.visible = g.contains(&method);
            }
        }
        return;
    }
    let Some((combo, names)) = group_combo(kind) else {
        return;
    };
    let chosen = names.get(v.index(combo)).copied().unwrap_or("");
    for r in &mut v.rows {
        let owner = if kind == K::Curves {
            Some(r.id)
        } else {
            r.id.split_once('.').map(|(p, _)| p)
        };
        if let Some(owner) = owner.filter(|o| names.contains(o) && !r.id.starts_with("ui.")) {
            r.visible = owner == chosen;
        }
    }
}
pub fn adjustment_values(kind: K, a: &AdjustmentSettings) -> Values {
    let mut f = F::new(kind.name(), 400.);
    match kind {
        K::BrightnessContrast => {
            f = slider_row(
                f,
                a,
                "brightness",
                s::AdjustmentEditor_BrightnessColon,
                -150.,
                150.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "contrast",
                s::AdjustmentEditor_ContrastColon,
                -50.,
                100.,
                0.,
                1.,
                "0",
            );
            f = f.check(
                "legacy",
                tr(s::AdjustmentEditor_UseLegacy),
                a.get("legacy", 0.) > 0.,
            );
        }
        K::Exposure => {
            f = slider_row(
                f,
                a,
                "exposure",
                s::AdjustmentEditor_ExposureColon,
                -20.,
                20.,
                0.,
                0.01,
                "0.00",
            );
            f = slider_row(
                f,
                a,
                "offset",
                s::AdjustmentEditor_OffsetColon,
                -0.5,
                0.5,
                0.,
                0.0001,
                "0.0000",
            );
            f = slider_row(
                f,
                a,
                "gamma",
                s::AdjustmentEditor_GammaCorrectionColon,
                0.01,
                9.99,
                1.,
                0.01,
                "0.00",
            );
        }
        K::Vibrance => {
            f = slider_row(
                f,
                a,
                "vibrance",
                s::AdjustmentEditor_VibranceColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "saturation",
                s::AdjustmentEditor_SaturationColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
        }
        K::HueSaturation => {
            f = slider_row(
                f,
                a,
                "hue",
                s::AdjustmentEditor_HueColon,
                -180.,
                180.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "saturation",
                s::AdjustmentEditor_SaturationColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "lightness",
                s::AdjustmentEditor_LightnessColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = f.check(
                "colorize",
                tr(s::AdjustmentEditor_Colorize),
                a.get("colorize", 0.) > 0.,
            );
        }
        K::ColorBalance => {
            let names = [
                s::AdjustmentEditor_Shadows,
                s::AdjustmentEditor_Midtones,
                s::AdjustmentEditor_Highlights,
            ]
            .map(|k| tr(k).to_string());
            f = f.combo(
                "ui.tone",
                tr(s::AdjustmentEditor_ToneColon),
                names.to_vec(),
                1,
            );
            for range in ["shadows", "midtones", "highlights"] {
                for (suffix, label) in [
                    ("cr", s::AdjustmentEditor_CyanRedColon),
                    ("mg", s::AdjustmentEditor_MagentaGreenColon),
                    ("yb", s::AdjustmentEditor_YellowBlueColon),
                ] {
                    f = slider_row(
                        f,
                        a,
                        intern(format!("{range}.{suffix}")),
                        label,
                        -100.,
                        100.,
                        0.,
                        1.,
                        "0",
                    );
                }
            }
            f = f.check(
                "preserve",
                tr(s::AdjustmentEditor_PreserveLuminosity),
                a.get("preserve", 0.) > 0.,
            );
        }
        K::BlackAndWhite => {
            for (id, label, d) in [
                ("reds", s::AdjustmentEditor_RedsColon, 40.),
                ("yellows", s::AdjustmentEditor_YellowsColon, 60.),
                ("greens", s::AdjustmentEditor_GreensColon, 40.),
                ("cyans", s::AdjustmentEditor_CyansColon, 60.),
                ("blues", s::AdjustmentEditor_BluesColon, 20.),
                ("magentas", s::AdjustmentEditor_MagentasColon, 80.),
            ] {
                f = slider_row(f, a, id, label, -200., 300., d, 1., "0");
            }
            f = f.check("tint", tr(s::AdjustmentEditor_Tint), a.get("tint", 0.) > 0.);
            f = f.color(
                "color",
                tr(s::AdjustmentEditor_TintColorColon),
                a.color,
                tr(s::AdjustmentEditor_TintColorColon),
            );
        }
        K::PhotoFilter => {
            f = f.color(
                "color",
                tr(s::AdjustmentEditor_FilterColorColon),
                a.color,
                tr(s::AdjustmentEditor_FilterColorColon),
            );
            f = slider_row(
                f,
                a,
                "density",
                s::AdjustmentEditor_DensityColon,
                1.,
                100.,
                25.,
                1.,
                "0",
            );
            f = f.check(
                "preserve",
                tr(s::AdjustmentEditor_PreserveLuminosity),
                a.get("preserve", 0.) > 0.,
            );
        }
        K::ChannelMixer => {
            let names = [
                s::AdjustmentEditor_Red,
                s::AdjustmentEditor_Green,
                s::AdjustmentEditor_Blue,
            ]
            .map(|k| tr(k).to_string());
            f = f.combo(
                "ui.output",
                tr(s::AdjustmentEditor_OutputChannelColon),
                names.to_vec(),
                0,
            );
            for output in ["r", "g", "b"] {
                for (source, label) in [
                    ("r", s::AdjustmentEditor_RedColon),
                    ("g", s::AdjustmentEditor_GreenColon),
                    ("b", s::AdjustmentEditor_BlueColon),
                    ("c", s::AdjustmentEditor_ConstantColon),
                ] {
                    let d = if output == source { 100. } else { 0. };
                    f = slider_row(
                        f,
                        a,
                        intern(format!("{output}.{source}")),
                        label,
                        -200.,
                        200.,
                        d,
                        1.,
                        "0",
                    );
                }
            }
            f = f.check(
                "monochrome",
                tr(s::AdjustmentEditor_Monochrome),
                a.get("monochrome", 0.) > 0.,
            );
        }
        K::Posterize => {
            f = slider_row(
                f,
                a,
                "levels",
                s::AdjustmentEditor_LevelsColon,
                2.,
                255.,
                4.,
                1.,
                "0",
            )
        }
        K::Threshold => {
            f = slider_row(
                f,
                a,
                "level",
                s::AdjustmentEditor_ThresholdLevelColon,
                1.,
                255.,
                128.,
                1.,
                "0",
            )
        }
        K::GradientMap => {
            f = f.row(
                "gradient",
                tr(s::AdjustmentEditor_EditGradientEllipsis),
                Control::Gradient(Box::new(a.gradient.clone().unwrap_or_default())),
            );
            f = f.check(
                "reverse",
                tr(s::AdjustmentEditor_Reverse),
                a.gradient.as_ref().is_some_and(|g| g.reverse),
            );
        }
        K::SelectiveColor => {
            let names = [
                s::AdjustmentEditor_Reds,
                s::AdjustmentEditor_Yellows,
                s::AdjustmentEditor_Greens,
                s::AdjustmentEditor_Cyans,
                s::AdjustmentEditor_Blues,
                s::AdjustmentEditor_Magentas,
                s::AdjustmentEditor_Whites,
                s::AdjustmentEditor_Neutrals,
                s::AdjustmentEditor_Blacks,
            ]
            .map(|k| tr(k).to_string());
            f = f.combo(
                "ui.colors",
                tr(s::AdjustmentEditor_ColorsColon),
                names.to_vec(),
                0,
            );
            for group in SELECTIVE {
                for (c, label) in [
                    ("c", s::AdjustmentEditor_CyanColon),
                    ("m", s::AdjustmentEditor_MagentaColon),
                    ("y", s::AdjustmentEditor_YellowColon),
                    ("k", s::AdjustmentEditor_BlackColon),
                ] {
                    f = slider_row(
                        f,
                        a,
                        intern(format!("{group}.{c}")),
                        label,
                        -100.,
                        100.,
                        0.,
                        1.,
                        "0",
                    );
                }
            }
        }
        K::Levels => {
            let names = [
                "RGB".to_string(),
                tr(s::AdjustmentEditor_Red).into(),
                tr(s::AdjustmentEditor_Green).into(),
                tr(s::AdjustmentEditor_Blue).into(),
            ];
            f = f.combo(
                "ui.channel",
                tr(s::AdjustmentEditor_ChannelColon),
                names.to_vec(),
                0,
            );
            for channel in ["rgb", "r", "g", "b"] {
                for (key, label, min, max, d, step, fmt) in [
                    (
                        "inBlack",
                        s::AdjustmentEditor_InputBlackColon,
                        0.,
                        253.,
                        0.,
                        1.,
                        "0",
                    ),
                    (
                        "gamma",
                        s::AdjustmentEditor_GammaColon,
                        0.1,
                        9.99,
                        1.,
                        0.01,
                        "0.00",
                    ),
                    (
                        "inWhite",
                        s::AdjustmentEditor_InputWhiteColon,
                        2.,
                        255.,
                        255.,
                        1.,
                        "0",
                    ),
                    (
                        "outBlack",
                        s::AdjustmentEditor_OutputBlackColon,
                        0.,
                        255.,
                        0.,
                        1.,
                        "0",
                    ),
                    (
                        "outWhite",
                        s::AdjustmentEditor_OutputWhiteColon,
                        0.,
                        255.,
                        255.,
                        1.,
                        "0",
                    ),
                ] {
                    f = slider_row(
                        f,
                        a,
                        intern(format!("{channel}.{key}")),
                        label,
                        min,
                        max,
                        d,
                        step,
                        fmt,
                    );
                }
            }
            f = f.extra_button("auto", tr(s::AdjustmentEditor_Auto));
        }
        K::Curves => {
            let names = [
                "RGB".to_string(),
                tr(s::AdjustmentEditor_Red).into(),
                tr(s::AdjustmentEditor_Green).into(),
                tr(s::AdjustmentEditor_Blue).into(),
            ];
            f = f.combo(
                "ui.curve",
                tr(s::AdjustmentEditor_ChannelColon),
                names.to_vec(),
                0,
            );
            for (i, id) in ["RGB", "Red", "Green", "Blue"].into_iter().enumerate() {
                let points = match &a.curves[i] {
                    Some(p) if p.len() >= 2 => p.iter().map(|p| (p.x, p.y)).collect(),
                    _ => vec![(0., 0.), (255., 255.)],
                };
                f = f.full(
                    id,
                    Control::Curve {
                        points,
                        selected: None,
                    },
                );
            }
            f = f.note("ui.hint", tr(s::AdjustmentEditor_CurvesHint));
            f = f.extra_button("reset", tr(s::AdjustmentEditor_ResetChannel));
        }
        K::ColorLookup => {
            let name = a
                .lut
                .as_ref()
                .map(|l| l.name.clone())
                .unwrap_or_else(|| tr(s::PropertiesPanel_None).to_string());
            f = f.row(
                "ui.lut",
                tr(s::ColorLookupEditor_LutFileColon),
                Control::Note(name),
            );
            f = f.extra_button("load", tr(s::ColorLookupEditor_LoadLutEllipsis));
        }
        K::ReplaceColor => {
            f = header(f, "ui.selection", s::ReplaceColorEditor_Selection);
            f = f.color(
                "sample",
                tr(s::EditorCommands_ColorColon),
                a.color,
                tr(s::EditorCommands_Color),
            );
            // The swatch's hint (`ReplaceColorEditor.SelectColorTip`), as the reference's swatch button has.
            if let Some(r) = f.values.get_mut("sample") {
                r.tip = Some(tr(s::ReplaceColorEditor_SelectColorTip).to_string());
            }
            f = slider_row(
                f,
                a,
                "fuzziness",
                s::EditorCommands_FuzzinessColon,
                0.,
                200.,
                40.,
                1.,
                "0",
            );
            f = header(f, "ui.replacement", s::ReplaceColorEditor_Replacement);
            f = slider_row(
                f,
                a,
                "hue",
                s::AdjustmentEditor_HueColon,
                -180.,
                180.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "saturation",
                s::AdjustmentEditor_SaturationColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "lightness",
                s::AdjustmentEditor_LightnessColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = f.row(
                "ui.result",
                tr(s::ReplaceColorEditor_ResultColon),
                Control::Swatch(replace_result(a)),
            );
        }
        K::MatchColor => {
            f = header(f, "ui.destination", s::MatchColorEditor_DestinationImage);
            f = f.row(
                "ui.target",
                tr(s::MatchColorEditor_TargetColon),
                Control::Note(String::new()),
            );
            f = header(f, "ui.options", s::EditorCommands_ImageOptions);
            f = slider_row(
                f,
                a,
                "luminance",
                s::MatchColorEditor_LuminanceColon,
                1.,
                200.,
                100.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "intensity",
                s::MatchColorEditor_ColorIntensityColon,
                1.,
                200.,
                100.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "fade",
                s::MatchColorEditor_FadeColon,
                0.,
                100.,
                0.,
                1.,
                "0",
            );
            f = f.check(
                "neutralize",
                tr(s::MatchColorEditor_Neutralize),
                a.get("neutralize", 0.) > 0.,
            );
            f = header(f, "ui.statistics", s::MatchColorEditor_ImageStatistics);
            f = f.check(
                "ui.usesrc",
                tr(s::MatchColorEditor_UseSourceSelection),
                false,
            );
            f = f.check(
                "ui.usetgt",
                tr(s::MatchColorEditor_UseTargetSelection),
                false,
            );
            f = f.combo(
                "ui.source",
                tr(s::MatchColorEditor_SourceColon),
                vec![tr(s::PropertiesPanel_None).to_string()],
                0,
            );
            f = f.combo(
                "ui.layer",
                tr(s::MatchColorEditor_LayerColon),
                vec![tr(s::EditorCommands_Merged).to_string()],
                0,
            );
        }
        K::HdrToning => {
            let presets = sharex_photo_editor::imaging::hdr_toning::PRESETS
                .iter()
                .map(|p| p.name().to_string())
                .collect();
            f = f.combo("ui.preset", tr(s::HdrToningEditor_PresetColon), presets, 0);
            let methods = [
                s::HdrToningEditor_LocalAdaptation,
                s::HdrToningEditor_EqualizeHistogram,
                s::HdrToningEditor_ExposureAndGamma,
                s::HdrToningEditor_HighlightCompression,
            ]
            .map(|k| tr(k).to_string());
            let raw = a.get("method", 0.) as i32;
            f = f.combo(
                "ui.method",
                tr(s::HdrToningEditor_MethodColon),
                methods.to_vec(),
                if (0..4).contains(&raw) {
                    raw as usize
                } else {
                    0
                },
            );
            f = header(f, "ui.edge", s::HdrToningEditor_EdgeGlow);
            f = slider_row(
                f,
                a,
                "radius",
                s::HdrToningEditor_RadiusColon,
                1.,
                500.,
                300.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "strength",
                s::HdrToningEditor_StrengthColon,
                0.1,
                4.,
                0.52,
                0.01,
                "0.00",
            );
            f = f.check(
                "smoothEdges",
                tr(s::HdrToningEditor_SmoothEdges),
                a.get("smoothEdges", 0.) > 0.,
            );
            f = header(f, "ui.tone", s::HdrToningEditor_ToneAndDetail);
            f = slider_row(
                f,
                a,
                "gamma",
                s::AdjustmentEditor_GammaColon,
                0.1,
                2.,
                1.,
                0.01,
                "0.00",
            );
            f = slider_row(
                f,
                a,
                "exposure",
                s::AdjustmentEditor_ExposureColon,
                -5.,
                5.,
                0.,
                0.01,
                "0.00",
            );
            f = slider_row(
                f,
                a,
                "detail",
                s::HdrToningEditor_DetailColon,
                -100.,
                300.,
                30.,
                1.,
                "0",
            );
            f = header(f, "ui.advanced", s::HdrToningEditor_Advanced);
            f = slider_row(
                f,
                a,
                "shadow",
                s::HdrToningEditor_ShadowColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "highlight",
                s::HdrToningEditor_HighlightColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "vibrance",
                s::AdjustmentEditor_VibranceColon,
                -100.,
                100.,
                0.,
                1.,
                "0",
            );
            f = slider_row(
                f,
                a,
                "saturation",
                s::AdjustmentEditor_SaturationColon,
                -100.,
                100.,
                20.,
                1.,
                "0",
            );
            let points = match &a.curves[0] {
                Some(p) if p.len() >= 2 => p.iter().map(|p| (p.x, p.y)).collect(),
                _ => vec![(0., 0.), (255., 255.)],
            };
            f = f.row(
                "RGB",
                tr(s::HdrToningEditor_ToningCurveAndHistogram),
                Control::Curve {
                    points,
                    selected: None,
                },
            );
            f = f.extra_button("resetcurve", tr(s::HdrToningEditor_ResetCurve));
            f = slider_row(
                f,
                a,
                "globalExposure",
                s::AdjustmentEditor_ExposureColon,
                -20.,
                20.,
                0.,
                0.01,
                "0.00",
            );
            f = slider_row(
                f,
                a,
                "globalGamma",
                s::AdjustmentEditor_GammaColon,
                0.01,
                9.99,
                1.,
                0.01,
                "0.00",
            );
            f = f.note("ui.none", tr(s::HdrToningEditor_NoOptions));
        }
        _ => f = f.note("ui.nooptions", tr(s::AdjustmentEditor_NoOptions)),
    }
    let mut values = f.values;
    show_groups(kind, &mut values);
    values
}
pub(crate) fn read(a: &mut AdjustmentSettings, v: &Values) {
    for row in &v.rows {
        if row.id == "ui.method" {
            a.set("method", v.index("ui.method") as f32);
            continue;
        }
        if row.id.starts_with("ui.") {
            continue;
        }
        match &row.control {
            Control::Combo { selected, .. } | Control::List { selected, .. } => {
                a.set(row.id, *selected as f32)
            }
            Control::Check(b) if row.id == "reverse" => {
                if let Some(g) = a.gradient.as_mut() {
                    g.reverse = *b
                }
            }
            Control::Check(b) => a.set(row.id, if *b { 1. } else { 0. }),
            Control::Color { value, .. } => {
                a.color = *value;
                if a.kind == K::ReplaceColor {
                    a.sample_colors = vec![*value]
                }
            }
            Control::Gradient(g) => a.gradient = Some(*g.clone()),
            Control::Note(_) | Control::Swatch(_) | Control::ReplacePreview(_) => {}
            Control::Curve { points, .. } => {
                let index = match row.id {
                    "RGB" => Some(0),
                    "Red" => Some(1),
                    "Green" => Some(2),
                    "Blue" => Some(3),
                    _ => None,
                };
                if let Some(i) = index {
                    a.curves[i] = Some(points.iter().map(|&(x, y)| Point::new(x, y)).collect())
                }
            }
            _ => a.set(row.id, v.num(row.id) as f32),
        }
    }
    crate::replace_color::read(v, a);
}
#[derive(Default)]
struct Last(Option<(&'static FilterDefinition, FilterValues)>);
pub fn library_effects() -> Vec<(&'static LibraryType, &'static EffectDefinition)> {
    let mut all: Vec<_> = LibraryType::all()
        .iter()
        .filter_map(|t| t.definition().map(|d| (t, d)))
        .collect();
    all.sort_by(|(_, a), (_, b)| {
        a.category
            .cmp(&b.category)
            .then_with(|| ordinal_ignore_case(a.name, b.name))
    });
    all
}

/// `StringComparer.OrdinalIgnoreCase`: the UTF-16 units compared after upper-casing each.
fn ordinal_ignore_case(a: &str, b: &str) -> std::cmp::Ordering {
    let upper = |s: &str| {
        s.encode_utf16()
            .map(|u| {
                char::from_u32(u as u32).map_or(u, |c| {
                    c.to_uppercase().next().map_or(u, |c| c as u32 as u16)
                })
            })
            .collect::<Vec<u16>>()
    };
    upper(a).cmp(&upper(b))
}

/// `BrowserLabel`: the name, with "..." when the effect opens its panel first (not `Immediate`).
pub fn browser_label(definition: &EffectDefinition) -> String {
    if definition.immediate {
        definition.name.to_string()
    } else {
        format!("{}...", definition.name)
    }
}

/// `LibraryEffectAsync(w, "ShadowsHighlights")`: the first effect whose type name contains it, ignoring case.
pub fn library_effect_named(part: &str) -> Option<&'static LibraryType> {
    let part = part.to_lowercase();
    library_effects()
        .into_iter()
        .map(|(t, _)| t)
        .find(|t| t.name.to_lowercase().contains(&part))
}

/// transparency lock.
pub fn blend(original: u32, value: u32, weight: f32, lock_alpha: bool) -> u32 {
    let value = if lock_alpha {
        let (r, g, b, _) = color::unpack(value);
        color::pack_unpremul(r, g, b, (original >> 24) as f32 / 255.0)
    } else {
        value
    };
    if weight >= 1.0 {
        value
    } else {
        color::lerp_premul(original, value, weight)
    }
}

fn filter_raster(
    r: &mut sharex_photo_editor::layer::RasterContent,
    bounds: RectI,
    sel: Option<&sharex_photo_editor::surface::Mask>,
    lock: bool,
    apply: impl FnOnce(&Pixmap) -> Pixmap,
) -> bool {
    r.ensure_covers(bounds);
    let p = r.surface.make_mut();
    let result = apply(p);
    if p.width() != result.width() || p.height() != result.height() {
        return false;
    }
    let width = p.width() as i32;
    for (i, (dst, src)) in p
        .data_mut()
        .chunks_exact_mut(4)
        .zip(result.data().chunks_exact(4))
        .enumerate()
    {
        let (x, y) = (i as i32 % width + r.offset.x, i as i32 / width + r.offset.y);
        if x < 0 || y < 0 || x >= bounds.right || y >= bounds.bottom {
            continue;
        }
        let w = sel.as_ref().map_or(1., |m| m.get(x, y) as f32 / 255.);
        let c = blend(color::load(dst), color::load(src), w, lock);
        color::store(dst, c);
    }
    true
}

fn filter_values(f: &FilterDefinition, v: &Values) -> FilterValues {
    f.parameters
        .iter()
        .map(|p| {
            (
                p.key.into(),
                if p.options.is_some() {
                    v.index(p.key) as f32
                } else {
                    v.num(p.key) as f32
                },
            )
        })
        .collect()
}

#[derive(Default)]
struct PendingLut(Option<sharex_photo_editor::adjustment::ColorLut>);
/// A histogram as the picture the Levels, Threshold, Curves and HDR dialogs show (`histogram` in the GPUI editor).
fn histogram_picture(values: &[i32; 256], height: u32) -> Control {
    let mut sorted = *values;
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let max = sorted[2].max(1) as f32;
    let (width, h) = (256u32, height);
    let mut rgba = vec![0u8; (width * h * 4) as usize];
    for px in rgba.chunks_exact_mut(4) {
        px.copy_from_slice(&[0x20, 0x20, 0x20, 0xff]);
    }
    for (x, v) in values.iter().enumerate() {
        let bar = ((*v as f32 / max).min(1.0) * h as f32).round() as u32;
        for y in 0..bar {
            let i = (((h - 1 - y) * width + x as u32) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[0xa8, 0xa8, 0xa8, 0xff]);
        }
    }
    Control::Picture {
        width,
        height: h,
        rgba: std::rc::Rc::new(rgba),
    }
}
/// The Result swatch: the sample shifted by the hue, saturation and lightness (`replace_result`).
pub(crate) fn replace_result(a: &AdjustmentSettings) -> Color {
    let sample = a.sample_colors.last().copied().unwrap_or(Color::BLACK);
    let (r, g, b) = adjustments::shift_hsl(
        sample.r as f32 / 255.0,
        sample.g as f32 / 255.0,
        sample.b as f32 / 255.0,
        a.get("hue", 0.0),
        a.get("saturation", 0.0) / 100.0,
        a.get("lightness", 0.0) / 100.0,
    );
    let byte = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    Color::rgb(byte(r), byte(g), byte(b))
}
/// The layers a Match Color source can use: every one but groups, adjustment layers and (in the target) the layer
/// the adjustment sits on.
fn match_layers(e: &PhotoEditor, doc: usize) -> Vec<(sharex_photo_editor::layer::LayerId, String)> {
    let Some(entry) = e.docs.get(doc) else {
        return vec![];
    };
    let skip = e
        .active
        .filter(|&i| i == doc)
        .and_then(|i| e.docs[i].doc.active().map(|l| l.id()));
    entry
        .doc
        .all_layers()
        .into_iter()
        .filter(|l| {
            !l.is_group()
                && !matches!(l.content, LayerContent::Adjustment(_))
                && Some(l.id()) != skip
        })
        .rev()
        .map(|l| (l.id(), l.name.clone()))
        .collect()
}
/// `MatchColorEditor.MeasureSource` and `MeasureTarget` into the settings.
fn measure_match(e: &PhotoEditor, v: &Values, a: &mut AdjustmentSettings) {
    use sharex_photo_editor::compositor::{flatten, render_layer};
    a.set("hasSource", 0.);
    let source = v.index("ui.source");
    if source > 0
        && let Some(entry) = e.docs.get(source - 1)
    {
        let doc = &entry.doc;
        let layers = match_layers(e, source - 1);
        let layer = v
            .index("ui.layer")
            .checked_sub(1)
            .and_then(|i| layers.get(i))
            .map(|l| l.0);
        let bitmap = match layer.and_then(|id| doc.find_layer(id)) {
            Some(l) => render_layer(doc, l, true),
            None => flatten(doc),
        };
        let mask = doc.selection().filter(|_| v.check("ui.usesrc"));
        let weight = |x: i32, y: i32| mask.map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
        if let Some(stats) =
            color_match::measure(&bitmap, mask.map(|_| &weight as adjustments::Weight))
        {
            color_match::store(a, "source", stats);
            a.set("hasSource", 1.);
        }
    }
    if let Some(d) = e.active_doc() {
        let bitmap = flatten(d);
        let mask = d.selection().filter(|_| {
            v.check("ui.usetgt")
                && (bitmap.width() as i32, bitmap.height() as i32) == (d.width(), d.height())
        });
        let weight = |x: i32, y: i32| mask.map_or(1.0, |m| m.get(x, y) as f32 / 255.0);
        if let Some(stats) =
            color_match::measure(&bitmap, mask.map(|_| &weight as adjustments::Weight))
        {
            color_match::store(a, "target", stats);
        }
    }
}

impl PhotoEditor {
    // Compose into the display only. The document, export and undo stack retain the original.
    fn preview_pixels(&mut self, apply: impl FnOnce(&Pixmap) -> Pixmap) {
        let Some(entry) = self.active_entry() else {
            return;
        };
        let d = &entry.doc;
        let Ok(id) = editable_raster(d, "Preview") else {
            return;
        };
        if !can_cover(d, id) {
            return;
        }
        let Some(l) = d.active() else { return };
        let LayerContent::Raster(r) = &l.content else {
            return;
        };
        let mut raster = r.clone();
        if !filter_raster(
            &mut raster,
            d.bounds(),
            d.selection(),
            l.lock_transparency,
            apply,
        ) {
            return;
        }
        entry.take_changes();
        let Some(l) = entry.doc.find_layer_mut(id) else {
            return;
        };
        let original = std::mem::replace(&mut l.content, LayerContent::Raster(raster));
        entry.display.mark_dirty(None, entry.doc.bounds());
        entry.update_display();
        entry
            .doc
            .find_layer_mut(id)
            .expect("compositing preserves layers")
            .content = original;
    }
    fn clear_preview(&mut self) {
        if let Some(entry) = self.active_entry() {
            entry.display.mark_dirty(None, entry.doc.bounds())
        }
    }

    fn pixels(&mut self, title: &str, apply: impl FnOnce(&Pixmap) -> Pixmap) -> bool {
        let Some(d) = self.active_doc_mut() else {
            return false;
        };
        let id = match editable_raster(d, title) {
            Ok(id) if can_cover(d, id) => id,
            Ok(_) => {
                self.show_message(tr(s::PhotoEditorWindow_BitmapAllocationFailed));
                return false;
            }
            Err(m) => {
                self.show_message(m);
                return false;
            }
        };
        let bounds = d.bounds();
        let sel = d.selection().cloned();
        let Some(layer) = d.find_layer_mut(id) else {
            return false;
        };
        let lock = layer.lock_transparency;
        let LayerContent::Raster(r) = &mut layer.content else {
            return false;
        };
        let mut result = r.clone();
        // The reference drops a filter that changed the image's dimensions without a message (`compute`).
        if !filter_raster(&mut result, bounds, sel.as_ref(), lock, apply) {
            return false;
        }
        *r = result;
        d.invalidate(None);
        d.commit(title);
        true
    }
    fn apply_adjustment(&mut self, a: AdjustmentSettings) {
        // `EditorCommands_ActionApplyAdjustment`: the error when the layer cannot take the pixels.
        if let Some(Err(m)) = self
            .active_doc()
            .map(|d| editable_raster(d, tr(s::EditorCommands_ActionApplyAdjustment)))
        {
            return self.show_message(m);
        }
        self.pixels(a.kind.name(), |p| {
            let mut out = p.clone();
            adjustments::apply(
                &a,
                &mut out,
                RectI::from_xywh(0, 0, p.width() as i32, p.height() as i32),
                None,
            );
            out
        });
    }
    pub fn adjustment_dialog(&mut self, k: K) {
        use std::rc::Rc;
        let mut a = AdjustmentSettings::new(k);
        if k == K::ReplaceColor {
            a.color = self.foreground
        }
        if k == K::GradientMap {
            a.gradient = Some(self.tools_gradient())
        }
        let flat = self
            .active_doc()
            .map(sharex_photo_editor::compositor::flatten)
            .map(Rc::new);
        let histograms: Option<[[i32; 256]; 4]> =
            flat.as_ref().map(|p| adjustments::histogram(p, None));
        let mut f = F::new(k.name(), 430.);
        f.values = adjustment_values(k, &a);
        if k == K::ReplaceColor
            && let Some(source) = &flat
        {
            crate::replace_color::attach(&mut f.values, source.clone(), &a);
        }
        if k == K::MatchColor {
            let names: Vec<String> = std::iter::once(tr(s::PropertiesPanel_None).to_string())
                .chain(self.docs.iter().map(|d| d.doc.display_name()))
                .collect();
            if let Some(r) = f.values.get_mut("ui.source") {
                r.control = Control::Combo {
                    items: names,
                    selected: 0,
                };
            }
            let label = self.active_doc().map_or(String::new(), |d| {
                format!(
                    "{} ({}, RGB/8)",
                    d.display_name(),
                    d.active().map_or("", |l| l.name.as_str())
                )
            });
            f.values.set_text("ui.target", label);
        }
        if let Some(h) = &histograms
            && matches!(k, K::Levels | K::Threshold | K::Curves | K::HdrToning)
        {
            let at = f
                .values
                .rows
                .iter()
                .position(|r| r.id == "ui.channel" || r.id == "ui.curve" || r.id == "ui.method")
                .map_or(0, |i| i + 1);
            f.values.rows.insert(
                at,
                crate::dialog::Row::new(
                    "ui.hist",
                    None,
                    histogram_picture(&h[0], if k == K::Levels { 110 } else { 80 }),
                ),
            );
        }
        let base = a.clone();
        // `StackPanelWith(editor, preview)`: the Preview check under the editor.
        f = f.check("ui.preview", tr(s::EditorCommands_Preview), true);
        let preview: Rc<dyn Fn(&mut PhotoEditor, &mut Values)> = {
            let base = base.clone();
            Rc::new(move |e, v| {
                show_groups(k, v);
                if !v.check("ui.preview") {
                    return e.clear_preview();
                }
                if k == K::Levels
                    && let Some(h) = histograms.as_ref()
                {
                    let channel = v.index("ui.channel").min(3);
                    if let Some(r) = v.get_mut("ui.hist") {
                        r.control = histogram_picture(&h[channel], 110);
                    }
                }
                let mut settings = base.clone();
                read(&mut settings, v);
                if k == K::MatchColor {
                    measure_match(e, v, &mut settings);
                }
                if k == K::ReplaceColor {
                    let result = replace_result(&settings);
                    crate::replace_color::set_result_swatch(v, result);
                }
                if k == K::ColorLookup {
                    match e.ext_ref::<PendingLut>().and_then(|l| l.0.clone()) {
                        Some(lut) => settings.lut = Some(lut),
                        None => return,
                    }
                }
                if k == K::MatchColor && settings.get("hasSource", 0.) <= 0. {
                    return e.clear_preview();
                }
                e.preview_pixels(|p| {
                    let mut out = p.clone();
                    adjustments::apply(
                        &settings,
                        &mut out,
                        RectI::from_xywh(0, 0, p.width() as i32, p.height() as i32),
                        None,
                    );
                    out
                });
            })
        };
        if k == K::ColorLookup {
            *self.ext::<PendingLut>() = PendingLut(None);
        }
        let (for_change, for_button, for_ok) = (preview.clone(), preview, base);
        let flat_for_auto = flat;
        self.show_form(
            f.on_change(move |e, v, id| {
                if k == K::ReplaceColor {
                    crate::replace_color::changed(v, id);
                }
                if id.is_empty() {
                    show_groups(k, v);
                    if k == K::MatchColor || k == K::ReplaceColor {
                        for_change(e, v);
                    }
                    return;
                }
                if id == "ui.source" && k == K::MatchColor {
                    let index = v.index("ui.source");
                    let mut items = vec![tr(s::EditorCommands_Merged).to_string()];
                    if index > 0 {
                        items.extend(match_layers(e, index - 1).into_iter().map(|l| l.1));
                    }
                    v.set_items("ui.layer", items);
                    v.set_index("ui.layer", 0);
                }
                if id == "ui.preset" && k == K::HdrToning {
                    let mut p = AdjustmentSettings::new(K::HdrToning);
                    sharex_photo_editor::imaging::hdr_toning::apply_preset(
                        &mut p,
                        v.index("ui.preset"),
                    );
                    for key in [
                        "radius",
                        "strength",
                        "gamma",
                        "exposure",
                        "detail",
                        "shadow",
                        "highlight",
                        "vibrance",
                        "saturation",
                    ] {
                        v.set_num(key, p.get(key, 0.) as f64);
                    }
                    v.set_check("smoothEdges", p.get("smoothEdges", 0.) > 0.);
                    if let Some(r) = v.get_mut("RGB") {
                        r.control = Control::Curve {
                            points: vec![(0., 0.), (255., 255.)],
                            selected: None,
                        };
                    }
                }
                for_change(e, v);
            })
            .on_button(move |e, v, id| {
                match id {
                    "auto" => {
                        if let Some(p) = &flat_for_auto {
                            for (key, value) in adjustments::auto_levels(p, true, 0.001).values {
                                v.set_num(&key, value as f64);
                            }
                        }
                    }
                    "reset" => {
                        let name = ["RGB", "Red", "Green", "Blue"][v.index("ui.curve").min(3)];
                        if let Some(r) = v.get_mut(name) {
                            r.control = Control::Curve {
                                points: vec![(0., 0.), (255., 255.)],
                                selected: None,
                            };
                        }
                    }
                    "resetcurve" => {
                        if let Some(r) = v.get_mut("RGB") {
                            r.control = Control::Curve {
                                points: vec![(0., 0.), (255., 255.)],
                                selected: None,
                            };
                        }
                    }
                    "load" => {
                        return e.request_files(
                            FileKind::OpenFile,
                            tr(s::ColorLookupEditor_LoadLut),
                            String::new(),
                            vec![(
                                tr(s::ColorLookupEditor_LutFiles).to_string(),
                                vec!["cube".into(), "3dl".into()],
                            )],
                            None,
                            Box::new(move |e, paths| {
                                let Some(path) = paths.first() else { return };
                                match sharex_photo_editor::adjustment::ColorLut::load(path) {
                                    Ok(lut) => {
                                        let name = lut.name.clone();
                                        e.ext::<PendingLut>().0 = Some(lut);
                                        if let Some(crate::dialog::Dialog::Form(form)) =
                                            e.dialogs.last_mut()
                                        {
                                            form.values.set_text("ui.lut", name);
                                            if let Some(f) = form.on_change.clone() {
                                                let mut values = std::mem::take(&mut form.values);
                                                f(e, &mut values, "ui.lut");
                                                if let Some(crate::dialog::Dialog::Form(form)) =
                                                    e.dialogs.last_mut()
                                                {
                                                    form.values = values;
                                                }
                                            }
                                        }
                                    }
                                    Err(m) => {
                                        let text = tr(s::ColorLookupEditor_CouldNotLoad).replacen(
                                            "{0}",
                                            &m.to_string(),
                                            1,
                                        );
                                        e.dialogs.push(crate::dialog::Dialog::Message {
                                            title: tr(s::Adjustments_ColorLookup).to_string(),
                                            text,
                                        });
                                        e.touch()
                                    }
                                }
                            }),
                        );
                    }
                    _ => {}
                }
                for_button(e, v);
            })
            .on_cancel(|e, ()| e.clear_preview())
            .on_ok(move |e, v| {
                e.clear_preview();
                let mut a = for_ok;
                read(&mut a, &v);
                if k == K::MatchColor {
                    measure_match(e, &v, &mut a);
                    if a.get("hasSource", 0.) <= 0. {
                        return e.show_message(tr(s::PropertiesPanel_None));
                    }
                }
                if k == K::ColorLookup {
                    match e.ext_ref::<PendingLut>().and_then(|l| l.0.clone()) {
                        Some(lut) => a.lut = Some(lut),
                        None => return,
                    }
                }
                e.apply_adjustment(a)
            }),
        )
    }
    pub fn has_last_filter(&self) -> bool {
        self.ext_ref::<Last>().is_some_and(|l| l.0.is_some())
    }
    pub fn repeat_last_filter(&mut self) {
        if let Some((f, v)) = self.ext::<Last>().0.clone() {
            self.run_filter(f, Some(v))
        }
    }
    pub fn run_filter(&mut self, f: &'static FilterDefinition, preset: Option<FilterValues>) {
        if preset.is_none() && !f.parameters.is_empty() {
            let mut form = F::new(f.display_name(), 420.);
            for p in f.parameters {
                form = if let Some(opts) = p.options {
                    form.combo(
                        p.key,
                        p.label(),
                        opts.iter().map(|k| tr(*k).into()).collect(),
                        p.default as usize,
                    )
                } else {
                    form.slider(
                        p.key,
                        p.label(),
                        N::decimal(
                            p.minimum as f64,
                            p.maximum as f64,
                            p.default as f64,
                            p.step as f64,
                            "0.00",
                        ),
                    )
                }
            }
            // `AddFull(form, preview)`: the Preview check in the form.
            form = form.check("ui.preview", tr(s::EditorCommands_Preview), true);
            let context = FilterContext {
                foreground: self.foreground,
                background: self.background,
                seed: self.revision as i32,
            };
            return self.show_form(
                form.on_change(move |e, v, key| {
                    if key.is_empty() {
                        return;
                    }
                    if !v.check("ui.preview") {
                        return e.clear_preview();
                    }
                    let values = filter_values(f, v);
                    e.preview_pixels(|p| f.apply(p, &values, &context));
                })
                .on_cancel(|e, ()| e.clear_preview())
                .on_ok(move |e, v| {
                    e.clear_preview();
                    e.run_filter(f, Some(filter_values(f, &v)))
                }),
            );
        }
        let values = preset.unwrap_or_else(|| f.defaults());
        let context = FilterContext {
            foreground: self.foreground,
            background: self.background,
            seed: self.revision as i32,
        };
        if let Some(e) = self
            .active_doc()
            .map(|d| editable_raster(d, tr(s::EditorCommands_ActionRunFilter)))
            .and_then(Result::err)
            && self.active_doc().is_some_and(|d| {
                !matches!(
                    d.active().map(|l| &l.content),
                    Some(LayerContent::SmartObject(_))
                )
            })
        {
            return self.show_message(e);
        }
        if let Some(d) = self.active_doc_mut()
            && let Some(LayerContent::SmartObject(obj)) = d.active_mut().map(|l| &mut l.content)
        {
            obj.filters.push(smart_filters::create_filter(
                f,
                &values,
                &context,
                obj.filters.len(),
            ));
            d.notify_structure_changed();
            d.invalidate(None);
            d.commit(f.display_name())
        } else if !self.pixels(f.display_name(), |p| f.apply(p, &values, &context)) {
            return;
        }
        self.ext::<Last>().0 = Some((f, values))
    }
    pub fn shadows_highlights(&mut self) {
        if let Some(t) = library_effect_named("ShadowsHighlights") {
            self.library(t)
        } else {
            self.show_message(tr(s::EditorCommands_EffectNotAvailable))
        }
    }
    pub fn library(&mut self, t: &'static LibraryType) {
        let Some(def) = t.definition() else { return };
        let mut values = def.defaults();
        let mut f = F::new(def.name, 420.);
        for (i, p) in def.params.iter().enumerate() {
            let (k, l) = (p.key, p.label);
            f = match (p.kind, values.get(i)) {
                (ParamKind::Slider { min, max, tick, .. }, Value::Number(n)) => {
                    f.slider(k, l, N::decimal(min, max, *n, tick.max(0.01), "0.00"))
                }
                (
                    ParamKind::Number {
                        min,
                        max,
                        increment,
                        ..
                    },
                    Value::Number(n),
                ) => f.number(k, l, N::decimal(min, max, *n, increment, "0.00")),
                (_, Value::Bool(b)) => f.check(k, l, *b),
                (ParamKind::Choice { options, .. }, Value::Choice(j)) => {
                    f.combo(k, l, options.iter().map(|s| s.to_string()).collect(), *j)
                }
                (_, Value::Color(c)) => f.color(k, l, Color::rgba(c[0], c[1], c[2], c[3]), l),
                (_, Value::Text(s)) => f.text(k, l, s),
                _ => f,
            }
        }
        let mut apply = move |e: &mut Self, v: Values| {
            for (i, p) in def.params.iter().enumerate() {
                let k = p.key;
                let a = match values.get(i) {
                    Value::Number(_) => Value::Number(v.num(k)),
                    Value::Bool(_) => Value::Bool(v.check(k)),
                    Value::Choice(_) => Value::Choice(v.index(k)),
                    Value::Text(_) => Value::Text(v.text(k)),
                    Value::Color(_) => {
                        let c = v.color(k);
                        Value::Color([c.r, c.g, c.b, c.a])
                    }
                };
                values.set(i, a);
            }
            let recipe = library_effects::create_library(t, def.name, &values, 0)
                .recipe
                .unwrap_or_default();
            e.pixels(def.name, |p| library_effects::apply(&recipe, p));
        };
        if def.params.is_empty() {
            apply(self, f.values)
        } else {
            self.show_form(f.on_ok(apply))
        }
    }
}
