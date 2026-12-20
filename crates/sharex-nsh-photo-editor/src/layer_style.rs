use crate::{
    dialog::{FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
};
use sharex_l10n::{Key, photo_editor as s, tr};
use sharex_photo_editor::{PhotoDocument as D, blend, kinds::FillKind, layer::LayerId};
impl PhotoEditor {
    pub fn rename_layer(&mut self, id: Option<LayerId>, title: Key) {
        let Some(d) = self.active_doc() else { return };
        let Some(id) = id.or(d.active_layer) else { return };
        let Some(l) = d.find_layer(id) else { return };
        self.prompt(
            tr(title).into(),
            tr(s::EditorCommands_NameColon).into(),
            l.name.clone(),
            false,
            move |e, text| {
                if let Some(name) = text.filter(|n| !n.trim().is_empty())
                    && let Some(d) = e.active_doc_mut()
                    && let Some(l) = d.find_layer_mut(id)
                {
                    l.name = name;
                    d.notify_structure_changed();
                    d.commit(tr(title))
                }
            },
        )
    }
    pub fn edit_tool_gradient(&mut self) {
        self.edit_gradient(self.tools_gradient(), Box::new(|e, g| e.set_tools_gradient(g)))
    }
    pub fn new_fill_layer(&mut self, kind: FillKind) {
        match kind {
            FillKind::SolidColor => self.pick_color(
                self.foreground,
                tr(s::EditorCommands_SolidColor),
                Box::new(|e, c| e.add_fill_layer(D::solid_fill(c))),
            ),
            FillKind::Gradient => self.edit_gradient(
                self.tools_gradient(),
                Box::new(|e, g| e.add_fill_layer(D::gradient_fill(g))),
            ),
            FillKind::Pattern => {
                // No dialog: the current pattern, else the first one.
                let pattern = self.tools.pattern.clone().or_else(|| self.tools.patterns.first().cloned());
                if let Some(p) = pattern {
                    self.add_fill_layer(D::pattern_fill(p));
                }
            }
        }
    }
    fn add_fill_layer(&mut self, fill: sharex_photo_editor::kinds::FillContent) {
        self.run_panel(|d| Ok(d.new_fill_layer(fill)));
        crate::dock::show(&mut self.dock.layout, "properties");
    }
    pub fn layer_style(&mut self) {
        let Some(l) = self.active_doc().and_then(|d| d.active()) else {
            return;
        };
        if l.is_background {
            return self.show_message(tr(s::EditorCommands_BackgroundCannotHaveStyles));
        }
        let original = (l.style.clone(), l.opacity, l.fill_opacity, l.blend_mode);
        let layer_id = l.id();
        let a = l.style.clone().unwrap_or_default();
        let modes = blend::layer_modes();
        let positions = sharex_photo_editor::shape::StrokePosition::ALL;
        let position_name = |p: sharex_photo_editor::shape::StrokePosition| {
            tr(match p {
                sharex_photo_editor::shape::StrokePosition::Outside => s::Enum_StrokePosition_Outside,
                sharex_photo_editor::shape::StrokePosition::Inside => s::Enum_StrokePosition_Inside,
                sharex_photo_editor::shape::StrokePosition::Center => s::Enum_StrokePosition_Center,
            })
            .to_string()
        };
        let pct = |v: f32| N::decimal(0., 100., v as f64 * 100., 1., "0");
        let amount = |min: f64, max: f64, v: f32| N::decimal(min, max, (v as f64).clamp(min, max), 1., "0");
        // The sections as the GPUI dialog lists them: Blending Options, then each effect with its check box.
        let sections = [
            s::LayerStyleDialog_BlendingOptions,
            s::EditorCommands_Stroke,
            s::LayerStyleDialog_InnerShadow,
            s::LayerStyleDialog_ColorOverlay,
            s::LayerStyleDialog_OuterGlow,
            s::LayerStyleDialog_DropShadow,
        ];
        let checks = vec![None, Some(a.stroke), Some(a.inner_shadow), Some(a.color_overlay), Some(a.outer_glow), Some(a.drop_shadow)];
        let color_title = tr(s::EditorCommands_ColorColon);
        let f = F::new(tr(s::EditorCommands_LayerStyle), 560.)
            .list("section", sections.iter().map(|k| tr(*k).to_string()).collect(), 0, Some(checks))
            // Blending Options.
            .combo(
                "mode",
                tr(s::LayerStyleDialog_BlendModeColon),
                modes.iter().map(|m| m.name().into()).collect(),
                modes.iter().position(|m| *m == l.blend_mode).unwrap_or(0),
            )
            .slider("opacity", tr(s::EditorCommands_OpacityColon), N::whole(0, 100, (l.opacity * 100.) as i32))
            .slider("fill", tr(s::LayerStyleDialog_FillOpacityColon), N::whole(0, 100, (l.fill_opacity * 100.) as i32))
            // Stroke.
            .slider("stroke_size", tr(s::PropertiesPanel_SizeColon), amount(1., 250., a.stroke_size))
            .combo(
                "alignment",
                tr(s::LayerStyleDialog_PositionColon),
                positions.iter().map(|p| position_name(*p)).collect(),
                positions.iter().position(|p| *p == a.stroke_position).unwrap_or_default(),
            )
            .slider("stroke_opacity", tr(s::EditorCommands_OpacityColon), pct(a.stroke_opacity))
            .color("stroke_color", color_title, a.stroke_color, tr(s::EditorCommands_StrokeColor))
            // Inner Shadow.
            .color("inner_shadow_color", color_title, a.inner_shadow_color, tr(s::LayerStyleDialog_InnerShadowColor))
            .slider("inner_shadow_opacity", tr(s::EditorCommands_OpacityColon), pct(a.inner_shadow_opacity))
            .slider("inner_shadow_distance", tr(s::LayerStyleDialog_DistanceColon), amount(0., 300., a.inner_shadow_distance))
            .slider("inner_shadow_size", tr(s::PropertiesPanel_SizeColon), amount(0., 250., a.inner_shadow_size))
            // Color Overlay.
            .color("overlay_color", color_title, a.overlay_color, tr(s::LayerStyleDialog_OverlayColor))
            .slider("overlay_opacity", tr(s::EditorCommands_OpacityColon), pct(a.overlay_opacity))
            // Outer Glow.
            .color("glow_color", color_title, a.glow_color, tr(s::LayerStyleDialog_GlowColor))
            .slider("glow_opacity", tr(s::EditorCommands_OpacityColon), pct(a.glow_opacity))
            .slider("glow_size", tr(s::PropertiesPanel_SizeColon), amount(0., 250., a.glow_size))
            // Drop Shadow.
            .color("shadow_color", color_title, a.shadow_color, tr(s::LayerStyleDialog_ShadowColor))
            .slider("shadow_opacity", tr(s::EditorCommands_OpacityColon), pct(a.shadow_opacity))
            .slider("shadow_angle", tr(s::LayerStyleDialog_AngleColon), amount(-180., 180., a.shadow_angle))
            .slider("shadow_distance", tr(s::LayerStyleDialog_DistanceColon), amount(0., 300., a.shadow_distance))
            .slider("shadow_size", tr(s::PropertiesPanel_SizeColon), amount(0., 250., a.shadow_size));
        // The rows of each section; only the selected section's show.
        const ROWS: [&[&str]; 6] = [
            &["mode", "opacity", "fill"],
            &["stroke_size", "alignment", "stroke_opacity", "stroke_color"],
            &["inner_shadow_color", "inner_shadow_opacity", "inner_shadow_distance", "inner_shadow_size"],
            &["overlay_color", "overlay_opacity"],
            &["glow_color", "glow_opacity", "glow_size"],
            &["shadow_color", "shadow_opacity", "shadow_angle", "shadow_distance", "shadow_size"],
        ];
        // Applies the dialog's values to the layer (the dialog edits the layer live, as the reference's does).
        fn apply(e: &mut PhotoEditor, v: &crate::dialog::Values, base: &sharex_photo_editor::LayerStyle, layer_id: LayerId, modes: &[blend::LayerBlendMode], positions: &[sharex_photo_editor::shape::StrokePosition]) {
            if let Some(d) = e.active_doc_mut()
                && let Some(l) = d.find_layer_mut(layer_id)
            {
                let mut a = base.clone();
                a.stroke = v.list_check("section", 1);
                a.inner_shadow = v.list_check("section", 2);
                a.color_overlay = v.list_check("section", 3);
                a.outer_glow = v.list_check("section", 4);
                a.drop_shadow = v.list_check("section", 5);
                a.stroke_size = v.num("stroke_size") as f32;
                a.stroke_position = positions[v.index("alignment").min(positions.len() - 1)];
                a.stroke_opacity = v.num("stroke_opacity") as f32 / 100.;
                a.stroke_color = v.color("stroke_color");
                a.inner_shadow_color = v.color("inner_shadow_color");
                a.inner_shadow_opacity = v.num("inner_shadow_opacity") as f32 / 100.;
                a.inner_shadow_distance = v.num("inner_shadow_distance") as f32;
                a.inner_shadow_size = v.num("inner_shadow_size") as f32;
                a.overlay_color = v.color("overlay_color");
                a.overlay_opacity = v.num("overlay_opacity") as f32 / 100.;
                a.glow_color = v.color("glow_color");
                a.glow_opacity = v.num("glow_opacity") as f32 / 100.;
                a.glow_size = v.num("glow_size") as f32;
                a.shadow_color = v.color("shadow_color");
                a.shadow_opacity = v.num("shadow_opacity") as f32 / 100.;
                a.shadow_angle = v.num("shadow_angle") as f32;
                a.shadow_distance = v.num("shadow_distance") as f32;
                a.shadow_size = v.num("shadow_size") as f32;
                l.style = Some(a);
                l.opacity = v.num("opacity") as f32 / 100.;
                l.fill_opacity = v.num("fill") as f32 / 100.;
                l.blend_mode = modes[v.index("mode").min(modes.len() - 1)];
                d.invalidate(None);
            }
        }
        let (base_live, base_ok) = (a.clone(), a.clone());
        let (modes_live, modes_ok) = (modes.clone(), modes.clone());
        self.show_form(
            f.on_change(move |e, v, _| {
                let shown = v.index("section");
                for (i, rows) in ROWS.iter().enumerate() {
                    for id in *rows {
                        v.set_visible(id, i == shown)
                    }
                }
                apply(e, v, &base_live, layer_id, &modes_live, &positions)
            })
            .on_cancel(move |e, ()| {
                if let Some(d) = e.active_doc_mut()
                    && let Some(l) = d.find_layer_mut(layer_id)
                {
                    (l.style, l.opacity, l.fill_opacity, l.blend_mode) = original;
                    d.invalidate(None);
                }
            })
            .on_ok(move |e, v| {
                apply(e, &v, &base_ok, layer_id, &modes_ok, &positions);
                if let Some(d) = e.active_doc_mut()
                    && let Some(l) = d.find_layer_mut(layer_id)
                {
                    // A style with nothing on is dropped.
                    l.style = l.style.take().filter(|s| s.has_any());
                    d.invalidate(None);
                    d.commit(tr(s::EditorCommands_LayerStyle))
                }
            }),
        );
        self.form_edit("section", |_| {});
    }
}
