use sharex_l10n::{tr,photo_editor as s};
use sharex_photo_editor::{color::Color,resources::GradientDefinition};
use crate::dialog::Control;
pub(crate) fn finished_name(gradient: &GradientDefinition, typed: &str, foreground: Color, background: Color) -> String {
    let custom = tr(s::GradientEditorDialog_Custom).to_string();
    let name = if typed.trim().is_empty() { custom.clone() } else { typed.to_string() };
    let named = GradientDefinition { name: name.clone(), ..gradient.clone() };
    if named.is_dynamic() {
        let expected = named.resolve_colors(foreground, background).stops;
        if named.stops != expected && !expected.is_empty() {
            return custom;
        }
    }
    name
}

use crate::{
    dialog::{Done, FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
};
use sharex_photo_editor::resources::{GradientDefinition as G, GradientStop, GradientType as T};
use std::{cell::RefCell, rc::Rc};
impl PhotoEditor {
    pub fn edit_gradient(&mut self, g: G, done: Done<G>) {
        let presets = G::presets(self.foreground, self.background);
        let mut g = g.resolve_colors(self.foreground, self.background);
        if g.stops.len() < 2 {
            g = G::two_color(self.foreground, self.background, "Custom")
        }
        let mut names = vec!["Custom".into()];
        names.extend(presets.iter().map(|p| p.display_name().to_string()));
        let f = F::new(tr(s::GradientEditorDialog_Title), 420.)
.text("name",tr(s::EditorCommands_NameColon),g.name.clone())
.full("preview",Control::Picture{width:320,height:24,rgba:Rc::new(vec![])})
            .combo("preset", tr(s::GradientEditorDialog_Presets), names, 0)
            .combo(
                "type",
                "Type",
                T::ALL.map(|t| t.id().into()).to_vec(),
                T::ALL.iter().position(|x| *x == g.gradient_type).unwrap_or(0),
            )
            .number("angle", "Angle", N::whole(-360, 360, g.angle as i32))
            .check("reverse", "Reverse", g.reverse)
            .check("dither", "Dither", g.dither)
            .combo("stop", "Stop", (1..=g.stops.len()).map(|n| n.to_string()).collect(), 0)
            .color("color", tr(s::GradientEditorDialog_StopColor),g.stops[0].color,tr(s::GradientEditorDialog_StopColor))
            .slider("pos", tr(s::GradientEditorDialog_Location), N::whole(0, 100, (g.stops[0].position * 100.) as i32))
            .extra_button("add",tr(s::GradientEditorDialog_AddStop))
            .extra_button("remove",tr(s::EditorCommands_Delete));
        let state = Rc::new(RefCell::new(g));
        let button = state.clone();
        let change = state.clone();
        self.show_form(
            f.on_button(move |_, v, key| {
                let mut g = button.borrow_mut();
                let i = v.index("stop");
                if key == "add" {
                    g.stops.push(GradientStop::new(0.5, v.color("color")))
                } else if g.stops.len() > 2 {
                    g.stops.remove(i);
                }
                v.set_items("stop", (1..=g.stops.len()).map(|n| n.to_string()).collect());
                v.set_index("stop", g.stops.len() - 1)
            })
            .on_change(move |_, v, key| {
                let mut g = change.borrow_mut();
                if key == "preset" && v.index(key) > 0 {
                    *g = presets[v.index(key) - 1].clone();
                    v.set_items("stop", (1..=g.stops.len()).map(|n| n.to_string()).collect());
                    v.set_text("name",g.name.clone());
v.set_index("type",T::ALL.iter().position(|t|*t==g.gradient_type).unwrap_or_default());
v.set_num("angle",g.angle as f64);v.set_check("reverse",g.reverse);v.set_check("dither",g.dither);
v.set_index("stop", 0)
                }
                let stop = &mut g.stops[v.index("stop")];
                if key == "pos" || key == "color" {
                    stop.position = v.num("pos") as f32 / 100.;
                    stop.color = v.color("color")
                } else {
                    v.set_num("pos", stop.position as f64 * 100.);
                    v.set_color("color", stop.color)
                }
g.reverse=v.check("reverse");
let line:Vec<u8>=(0..320).flat_map(|x|{let c=g.sample(x as f32/319.);[c.r,c.g,c.b,c.a]}).collect();
if let Some(row)=v.get_mut("preview"){row.control=Control::Picture{width:320,height:24,rgba:Rc::new(line.repeat(24))}}
            })
            .on_ok(move |e, v| {
                let mut g = state.borrow().clone();
                g.name = finished_name(&g,&v.text("name"),e.foreground,e.background);
                g.gradient_type = T::ALL[v.index("type")];
                g.angle = v.num("angle") as f32;
                g.reverse = v.check("reverse");
                g.dither = v.check("dither");
                g.stops.sort_by(|a, b| a.position.total_cmp(&b.position));
                done(e, g)
            }),
        )
    }
}
