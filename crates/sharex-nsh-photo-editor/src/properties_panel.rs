//! Layer-specific fields share the command dialog's apply/cancel boundary.
use crate::{
    dialog::{FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
    window::layer_change,
};
use sharex_photo_editor::{
    color::Color,
    layer::LayerContent as L,
    shape::StrokePosition,
    text::{TextAlignment, TextAntiAlias},
};
impl PhotoEditor {
    pub fn edit_properties(&mut self) {
        let Some(l) = self.active_doc().and_then(|d| d.active()) else {
            return;
        };
        let id = l.id();
        let f = F::new("Properties", 380.);
        let form = match &l.content {
            L::Text(t) => f
                .text("text", "Text", &t.text)
                .text("font", "Family", &t.font_family)
                .number("size", "Size", N::decimal(1., 4096., t.font_size as f64, 1., "0.##"))
                .color("color", "Color", t.color, "Text color")
                .combo(
                    "align",
                    "Alignment",
                    TextAlignment::ALL.map(|a| a.id().to_string()).to_vec(),
                    TextAlignment::ALL.iter().position(|a| *a == t.alignment).unwrap_or_default(),
                )
                .combo(
                    "aa",
                    "Anti-alias",
                    TextAntiAlias::ALL.map(|a| a.id().to_string()).to_vec(),
                    TextAntiAlias::ALL.iter().position(|a| *a == t.anti_alias).unwrap_or_default(),
                )
                .number("tracking", "Tracking", N::decimal(-1000., 10000., t.tracking as f64, 1., "0.##"))
                .number("leading", "Leading", N::decimal(0., 20., t.leading as f64, 0.1, "0.##"))
                .check("bold", "Bold", t.bold)
                .check("italic", "Italic", t.italic)
                .check("fb", "Faux Bold", t.faux_bold)
                .check("fi", "Faux Italic", t.faux_italic)
                .check("under", "Underline", t.underline)
                .check("strike", "Strikethrough", t.strikethrough)
                .check("caps", "All Caps", t.all_caps)
                .check("vertical", "Vertical", t.vertical),
            L::Shape(s) => f
                .check("fill", "Fill", s.fill_color.is_some())
                .color("fc", "Fill color", s.fill_color.unwrap_or(self.foreground), "Fill")
                .check("stroke", "Stroke", s.stroke_color.is_some())
                .color("sc", "Stroke color", s.stroke_color.unwrap_or(Color::BLACK), "Stroke")
                .number("width", "Stroke width", N::decimal(0., 1000., s.stroke_width as f64, 1., "0.##"))
                .combo(
                    "pos",
                    "Alignment",
                    StrokePosition::ALL.map(|a| a.id().to_string()).to_vec(),
                    StrokePosition::ALL
                        .iter()
                        .position(|a| *a == s.stroke_alignment)
                        .unwrap_or_default(),
                )
                .check("dash", "Dashed", s.dashed),
            L::Frame(s) => f
                .check("ellipse", "Ellipse", s.ellipse)
                .color("sc", "Stroke color", s.stroke_color, "Stroke")
                .number("width", "Stroke width", N::decimal(0., 1000., s.stroke_width as f64, 1., "0.##")),
            _ => return,
        };
        self.show_form(form.on_ok(move |e, v| {
            if e.active_doc().and_then(|d| d.active()).map(|l| l.id()) != Some(id) {
                return;
            }
            layer_change(e, "Properties", |l| match &mut l.content {
                L::Text(t) => {
                    t.text = v.text("text");
                    t.font_family = v.text("font");
                    t.font_size = v.num("size") as f32;
                    t.color = v.color("color");
                    t.alignment = TextAlignment::ALL[v.index("align")];
                    t.anti_alias = TextAntiAlias::ALL[v.index("aa")];
                    t.tracking = v.num("tracking") as f32;
                    t.leading = v.num("leading") as f32;
                    t.bold = v.check("bold");
                    t.italic = v.check("italic");
                    t.faux_bold = v.check("fb");
                    t.faux_italic = v.check("fi");
                    t.underline = v.check("under");
                    t.strikethrough = v.check("strike");
                    t.all_caps = v.check("caps");
                    t.vertical = v.check("vertical")
                }
                L::Shape(s) => {
                    s.fill_color = v.check("fill").then(|| v.color("fc"));
                    s.stroke_color = v.check("stroke").then(|| v.color("sc"));
                    s.stroke_width = v.num("width") as f32;
                    s.stroke_alignment = StrokePosition::ALL[v.index("pos")];
                    s.dashed = v.check("dash")
                }
                L::Frame(s) => {
                    s.ellipse = v.check("ellipse");
                    s.stroke_width = v.num("width") as f32;
                    s.stroke_color = v.color("sc")
                }
                _ => {}
            })
        }))
    }
}
