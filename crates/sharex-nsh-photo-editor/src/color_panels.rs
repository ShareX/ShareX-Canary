use super::*;
use sharex_photo_editor::color::Color;
use sharex_photo_editor::imaging::color_math::{from_hsv, rgb_to_hsv};

/// `DEFAULT_SWATCHES` of the reference, which fills an empty list.
const DEFAULT_SWATCHES: [&str; 45] = [
    "#000000", "#404040", "#808080", "#C0C0C0", "#FFFFFF", "#FF0000", "#FF8000", "#FFFF00", "#80FF00", "#00FF00", "#00FF80", "#00FFFF", "#0080FF",
    "#0000FF", "#8000FF", "#FF00FF", "#FF0080", "#800000", "#804000", "#808000", "#408000", "#008000", "#008040", "#008080", "#004080", "#000080",
    "#400080", "#800080", "#800040", "#F4CCCC", "#FCE5CD", "#FFF2CC", "#D9EAD3", "#D0E0E3", "#CFE2F3", "#D9D2E9", "#EAD1DC", "#E06666", "#F6B26B",
    "#FFD966", "#93C47D", "#76A5AF", "#6FA8DC", "#8E7CC3", "#C27BA0",
];

fn opaque(c: Color) -> u32 {
    u32::from_be_bytes([c.r, c.g, c.b, 255])
}

/// Sets the colour the Color panel edits (`SetPanelColor`), keeping its alpha.
fn set_panel_color(e: &mut PhotoEditor, c: Color) {
    if e.color_panel.0 {
        e.set_background(Color { a: e.background.a, ..c })
    } else {
        e.set_foreground(Color { a: e.foreground.a, ..c })
    }
}

/// `ColorPanel`: the foreground and background swatches (a press picks the one the panel edits, a double click opens
/// the Color Picker on it), then hue, saturation, brightness and R, G, B of the edited colour.
pub(super) fn render(h: Handle, e: &mut PhotoEditor, _id: &str) -> View {
    let (edit_bg, kept_hue) = e.color_panel;
    let color = if edit_bg { e.background } else { e.foreground };
    let (hue, sat, val) = rgb_to_hsv(color.r as f32 / 255., color.g as f32 / 255., color.b as f32 / 255.);
    // The hue is kept where the colour is grey or black.
    let hue = if sat > 0.001 && val > 0.001 { hue } else { kept_hue };
    e.color_panel.1 = hue;
    let mut v = view().flex_col();
    let mut swatches = view().flex_row();
    for (background, c, tip, title) in [
        (false, e.foreground, s::ColorPanel_ForegroundTip, s::ColorPanel_ForegroundColor),
        (true, e.background, s::ColorPanel_BackgroundTip, s::ColorPanel_BackgroundColor),
    ] {
        let active = background == edit_bg;
        swatches = swatches.child(
            view()
                .opacity(if active { 1. } else { 0.7 })
                .on_press_down(move |ev: &PressEvent| {
                    h.run(|e| {
                        if ev.clicks >= 2 {
                            e.pick_color(
                                c,
                                tr(title),
                                Box::new(move |e, new| if background { e.set_background(new) } else { e.set_foreground(new) }),
                            )
                        } else {
                            e.color_panel.0 = background
                        }
                    })
                })
                .child(
                    nsh_base::button()
                        .accessibility_label(tr(tip))
                        .tooltip(styled_tooltip(h.t, tr(tip)))
                        .child(view().w(px(26.)).h(px(26.)).bg(rgba(opaque(c))).child(h.label(if active { "▸" } else { "" }))),
                ),
        )
    }
    v = v.child(swatches);
    let rgb = [color.r as f64, color.g as f64, color.b as f64];
    let hsv = [hue as f64, sat as f64 * 100., val as f64 * 100.];
    let hsv_channels = [
        (s::AdjustmentEditor_HueColon, 359., "°"),
        (s::AdjustmentEditor_SaturationColon, 100., "%"),
        (s::AdjustmentEditor_BrightnessColon, 100., "%"),
    ];
    for (i, (name, max, suffix)) in hsv_channels.into_iter().enumerate() {
        v = v.child(inspector_slider(
            h,
            tr(name).trim_end_matches(':'),
            max,
            hsv[i],
            suffix,
            move |x| {
                h.run(|e| {
                    let mut p = hsv;
                    p[i] = x;
                    e.color_panel.1 = p[0] as f32;
                    set_panel_color(e, from_hsv(p[0] as f32, p[1] as f32 / 100., p[2] as f32 / 100., 255))
                })
            },
        ))
    }
    for (i, name) in [s::EditorCommands_Red, s::EditorCommands_Green, s::EditorCommands_Blue].into_iter().enumerate() {
        v = v.child(inspector_slider(
            h,
            tr(name),
            255.,
            rgb[i],
            "",
            move |x| {
                h.run(|e| {
                    let mut p = rgb;
                    p[i] = x;
                    set_panel_color(e, Color { r: p[0] as u8, g: p[1] as u8, b: p[2] as u8, a: 255 })
                })
            },
        ))
    }
    v.child(h.label(color.to_hex(false)))
}

/// `SwatchesPanel`: the swatches (the defaults when the list is empty), a click picking the foreground, Alt or Ctrl the
/// background, a right click removing it; New Swatch adds the foreground.
pub(super) fn swatches(h: Handle, e: &mut PhotoEditor, _id: &str) -> View {
    if e.settings.swatches.is_empty() {
        e.settings.swatches.extend(DEFAULT_SWATCHES.iter().map(|s| s.to_string()));
    }
    let mut wrap = view().flex_row().flex_wrap();
    for hex in e.settings.swatches.clone() {
        let Some(c) = Color::parse_hex(&hex) else { continue };
        let tip = tr(s::SwatchesPanel_SwatchTip).replacen("{0}", &c.to_hex(false), 1);
        let remove = hex.clone();
        wrap = wrap.child(
            view()
                .on_press_down(move |ev: &PressEvent| {
                    h.run(|e| {
                        if ev.modifiers.alt || ev.modifiers.ctrl || ev.modifiers.cmd {
                            e.set_background(c)
                        } else {
                            e.set_foreground(c)
                        }
                    })
                })
                .on_context_menu(move |_: &ContextMenuEvent| {
                    let hex = remove.clone();
                    h.run(|e| e.settings.swatches.retain(|x| *x != hex))
                })
                .child(
                    nsh_base::button()
                        .accessibility_label(tip.clone())
                        .tooltip(styled_tooltip(h.t, tip))
                        .child(view().w(px(18.)).h(px(18.)).m(px(1.)).bg(rgba(u32::from_be_bytes([c.r, c.g, c.b, c.a])))),
                ),
        )
    }
    view().flex_col().child(wrap).child(layers_panel::icon_button(h, s::SwatchesPanel_NewSwatchTip, icons::PLUS, 16., false, true, |e| {
        e.settings.swatches.push(crate::editor::setting_hex(e.foreground))
    }))
}

/// `AdjustmentsPanel`: a button per adjustment, grouped as in the New Adjustment Layer menu, each adding that layer.
pub(super) fn adjustments(h: Handle, _e: &mut PhotoEditor, _id: &str) -> View {
    let mut v = view().flex_col().child(h.label(tr(s::AdjustmentsPanel_AddAdjustment)));
    for group in commands::ADJUSTMENT_LAYER_GROUPS {
        let mut row = view().flex_row().flex_wrap();
        for k in *group {
            let key = format!("layer.adjust.{}", commands::kind_id(*k));
            let tip = tr(s::AdjustmentsPanel_CreateAdjustmentLayerTip).replacen("{0}", &tr(k.name_key()), 1);
            row = row.child(view().child(nsh_base::button().accessibility_label(tip.clone()).tooltip(styled_tooltip(h.t, tip)).on_press(move || h.run(|e| e.execute(&key))).child(h.label(tr(k.name_key())))))
        }
        v = v.child(row)
    }
    v
}
