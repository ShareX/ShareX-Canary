//! Colour field and strip use the same colour model as the GPUI editor.
use crate::{dialog::{Control,Done,FormDialog as F,NumberSpec as N,Values as FormValues},editor::PhotoEditor};
use sharex_l10n::{photo_editor as s,tr};
use sharex_photo_editor::{color::Color, imaging::color_math as cm};
const FIELD_SIZE:usize=256;
const STRIP_WIDTH:usize=20;
const LAB_AXIS_OFFSET: f32 = 128.0;
const LAB_AXIS_RANGE: f32 = 255.0;
const WEB_STEPS: f32 = 5.0;
/// What runs along the strip (`PickMode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PickMode {
    Hue,
    Saturation,
    Brightness,
    Red,
    Green,
    Blue,
    LabL,
    LabA,
    LabB,
}

/// The picker's colour and how it is being picked (`ColorPickerControl`'s state).
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
    pub mode: PickMode,
    pub web_only: bool,
    /// The colour the dialog opened with, which its Current swatch restores.
    pub initial: Color,
    /// The pointer's place while picking, so rounding and gamut clipping don't make the markers jump.
    picked: Option<(f32, f32, f32)>,
}

/// The values the boxes show (`Refresh`), rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Values {
    pub h: i32,
    pub s: i32,
    pub v: i32,
    pub r: i32,
    pub g: i32,
    pub b: i32,
    pub lab_l: i32,
    pub lab_a: i32,
    pub lab_b: i32,
    pub c: i32,
    pub m: i32,
    pub y: i32,
    pub k: i32,
    pub alpha: i32,
}

fn snap_channel(value: f32) -> f32 {
    (value * WEB_STEPS).round_ties_even() / WEB_STEPS
}

/// `NearestWebColor`.
pub fn nearest_web_color(c: Color) -> Color {
    let snap = |ch: u8| ((ch as f32 / 255.0 * WEB_STEPS).round_ties_even() * 255.0 / WEB_STEPS) as u8;
    Color::rgba(snap(c.r), snap(c.g), snap(c.b), c.a)
}

fn lab_axis(position: f32) -> f32 {
    position * LAB_AXIS_RANGE - LAB_AXIS_OFFSET
}

fn lab_position(value: f32) -> f32 {
    (value + LAB_AXIS_OFFSET) / LAB_AXIS_RANGE
}

/// .NET's `Math.Round` (to even).
fn round_even(x: f64) -> i32 {
    x.round_ties_even() as i32
}

impl Picker {
    pub fn new(initial: Color) -> Picker {
        let mut p = Picker { h: 0.0, s: 0.0, v: 0.0, a: 1.0, mode: PickMode::Hue, web_only: false, initial, picked: None };
        p.set_color(initial);
        p
    }

    /// `Color`.
    pub fn color(&self) -> Color {
        cm::from_hsv(self.h, self.s, self.v, (self.a * 255.0).round_ties_even() as u8)
    }

    /// `SetColor`.
    pub fn set_color(&mut self, color: Color) {
        self.picked = None;
        self.set_rgb(color.r as f32 / 255.0, color.g as f32 / 255.0, color.b as f32 / 255.0);
        self.a = color.a as f32 / 255.0;
        self.snap_to_web();
    }

    /// `SetRgb`: keeps the hue and saturation that black, white and greys can't express.
    fn set_rgb(&mut self, r: f32, g: f32, b: f32) {
        let (h, s, v) = cm::rgb_to_hsv(r, g, b);
        if s > 0.001 {
            self.h = h;
        }
        if v > 0.001 {
            self.s = s;
        }
        self.v = v;
    }

    fn snap_to_web(&mut self) {
        if !self.web_only {
            return;
        }
        let web = nearest_web_color(self.color());
        self.set_rgb(web.r as f32 / 255.0, web.g as f32 / 255.0, web.b as f32 / 255.0);
    }

    /// The Only Web Colors box.
    pub fn set_web_only(&mut self, on: bool) {
        self.web_only = on;
        self.picked = None;
        self.snap_to_web();
    }

    /// A mode's radio button.
    pub fn set_mode(&mut self, mode: PickMode) {
        self.mode = mode;
        self.picked = None;
    }

    /// `ColorAt`: the colour at a strip place and a field place, all 0..1 with y up.
    pub fn color_at(&self, strip: f32, x: f32, y: f32) -> (f32, f32, f32) {
        let (r, g, b) = match self.mode {
            PickMode::Hue => cm::hsv_to_rgb(strip * 360.0, x, y),
            PickMode::Saturation => cm::hsv_to_rgb(x * 360.0, strip, y),
            PickMode::Brightness => cm::hsv_to_rgb(x * 360.0, y, strip),
            PickMode::Red => (strip, y, x),
            PickMode::Green => (y, strip, x),
            PickMode::Blue => (x, y, strip),
            PickMode::LabL => cm::lab_to_rgb(strip * 100.0, lab_axis(x), lab_axis(y)),
            PickMode::LabA => cm::lab_to_rgb(y * 100.0, lab_axis(strip), lab_axis(x)),
            PickMode::LabB => cm::lab_to_rgb(y * 100.0, lab_axis(x), lab_axis(strip)),
        };
        if self.web_only { (snap_channel(r), snap_channel(g), snap_channel(b)) } else { (r, g, b) }
    }

    /// `CurrentPosition`: the inverse of [`Picker::color_at`] for the colour now.
    pub fn current_position(&self) -> (f32, f32, f32) {
        if let Some(p) = self.picked {
            return p;
        }
        let c = self.color();
        let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
        let (l, la, lb) = cm::rgb_to_lab(r, g, b);
        match self.mode {
            PickMode::Hue => (self.h / 360.0, self.s, self.v),
            PickMode::Saturation => (self.s, self.h / 360.0, self.v),
            PickMode::Brightness => (self.v, self.h / 360.0, self.s),
            PickMode::Red => (r, b, g),
            PickMode::Green => (g, b, r),
            PickMode::Blue => (b, r, g),
            PickMode::LabL => (l / 100.0, lab_position(la), lab_position(lb)),
            PickMode::LabA => (lab_position(la), lab_position(lb), l / 100.0),
            PickMode::LabB => (lab_position(lb), lab_position(la), l / 100.0),
        }
    }

    /// `PickField` at a place in the field's pixels.
    pub fn pick_field(&mut self, px: f32, py: f32) {
        let x = (px / (FIELD_SIZE - 1) as f32).clamp(0.0, 1.0);
        let y = (1.0 - py / (FIELD_SIZE - 1) as f32).clamp(0.0, 1.0);
        let strip = self.current_position().0;
        self.apply_picked((strip, x, y));
    }

    /// `PickStrip` at a height in the strip's pixels.
    pub fn pick_strip(&mut self, py: f32) {
        let (_, x, y) = self.current_position();
        self.apply_picked(((1.0 - py / (FIELD_SIZE - 1) as f32).clamp(0.0, 1.0), x, y));
    }

    fn apply_picked(&mut self, position: (f32, f32, f32)) {
        self.picked = Some(position);
        let (strip, x, y) = position;
        if self.web_only || self.mode > PickMode::Brightness {
            let (r, g, b) = self.color_at(strip, x, y);
            self.set_rgb(r, g, b);
        } else {
            // Hue, saturation and brightness are kept as they are, so the hue survives on black and grey.
            (self.h, self.s, self.v) = match self.mode {
                PickMode::Hue => (strip * 360.0, x, y),
                PickMode::Saturation => (x * 360.0, strip, y),
                _ => (x * 360.0, y, strip),
            };
        }
    }

    fn after_box_edit(&mut self) {
        self.picked = None;
        self.snap_to_web();
    }

    /// The H, S or B box.
    pub fn set_hsb(&mut self, h: Option<f32>, s: Option<f32>, v: Option<f32>) {
        if let Some(h) = h {
            self.h = h;
        }
        if let Some(s) = s {
            self.s = s / 100.0;
        }
        if let Some(v) = v {
            self.v = v / 100.0;
        }
        self.after_box_edit();
    }

    /// `FromRgbBoxes`.
    pub fn from_rgb(&mut self, r: f32, g: f32, b: f32) {
        self.set_rgb(r / 255.0, g / 255.0, b / 255.0);
        self.after_box_edit();
    }

    /// `FromLabBoxes`.
    pub fn from_lab(&mut self, l: f32, a: f32, b: f32) {
        let (r, g, bl) = cm::lab_to_rgb(l, a, b);
        self.set_rgb(r, g, bl);
        self.after_box_edit();
    }

    /// `FromCmykBoxes`.
    pub fn from_cmyk(&mut self, c: f32, m: f32, y: f32, k: f32) {
        let keep = 1.0 - k / 100.0;
        self.set_rgb((1.0 - c / 100.0) * keep, (1.0 - m / 100.0) * keep, (1.0 - y / 100.0) * keep);
        self.after_box_edit();
    }

    /// `ApplyHex`: a hex colour, keeping the opacity.
    pub fn apply_hex(&mut self, text: &str) -> bool {
        let Some(parsed) = cm::try_parse_hex(text) else { return false };
        let alpha = self.color().a;
        self.set_color(Color::rgba(parsed.r, parsed.g, parsed.b, alpha));
        true
    }

    /// `Refresh`'s values.
    pub fn values(&self) -> Values {
        let c = self.color();
        let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
        let (l, la, lb) = cm::rgb_to_lab(r, g, b);
        let black = 1.0 - r.max(g.max(b));
        let ink = if black < 1.0 { 1.0 - black } else { 1.0 };
        let on = if black < 1.0 { 1.0 } else { 0.0 };
        Values {
            h: round_even(self.h as f64),
            s: round_even((self.s * 100.0) as f64),
            v: round_even((self.v * 100.0) as f64),
            r: c.r as i32,
            g: c.g as i32,
            b: c.b as i32,
            lab_l: round_even(l as f64),
            lab_a: round_even(la.clamp(-128.0, 127.0) as f64),
            lab_b: round_even(lb.clamp(-128.0, 127.0) as f64),
            c: round_even(((ink - r) / ink * 100.0 * on) as f64),
            m: round_even(((ink - g) / ink * 100.0 * on) as f64),
            y: round_even(((ink - b) / ink * 100.0 * on) as f64),
            k: round_even((black * 100.0) as f64),
            alpha: round_even((self.a * 100.0) as f64),
        }
    }

    /// The hex box's text (`ToHex(c, c.Alpha < 255)`, lower case).
    pub fn hex(&self) -> String {
        let c = self.color();
        cm::to_hex(c, c.a < 255).to_lowercase()
    }

    /// `RenderField`'s pixels (`PackUnpremul` of [`Picker::color_at`]), BGRA rows.
    pub fn field_pixels(&self, strip: f32) -> Vec<u8> {
        let mut out = Vec::with_capacity(FIELD_SIZE * FIELD_SIZE * 4);
        let n = (FIELD_SIZE - 1) as f32;
        for py in 0..FIELD_SIZE {
            for px in 0..FIELD_SIZE {
                let (r, g, b) = self.color_at(strip, px as f32 / n, 1.0 - py as f32 / n);
                push_bgra(&mut out, r, g, b);
            }
        }
        out
    }

    /// `RenderStrip`'s pixels; the hue strip is always the whole spectrum.
    pub fn strip_pixels(&self, x: f32, y: f32) -> Vec<u8> {
        let hue = self.mode == PickMode::Hue;
        let mut out = Vec::with_capacity(STRIP_WIDTH * FIELD_SIZE * 4);
        let n = (FIELD_SIZE - 1) as f32;
        for py in 0..FIELD_SIZE {
            let position = 1.0 - py as f32 / n;
            let (r, g, b) = if hue { self.color_at(position, 1.0, 1.0) } else { self.color_at(position, x, y) };
            for _ in 0..STRIP_WIDTH {
                push_bgra(&mut out, r, g, b);
            }
        }
        out
    }
}

fn push_bgra(out: &mut Vec<u8>, r: f32, g: f32, b: f32) {
    let p = sharex_photo_editor::color::pack_unpremul(r, g, b, 1.0);
    out.extend_from_slice(&[p as u8, (p >> 8) as u8, (p >> 16) as u8, 255]);
}

/// The boxes, in the order of their rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxId {
    H,
    S,
    V,
    R,
    G,
    B,
    L,
    LabA,
    LabB,
    C,
    M,
    Y,
    K,
    Alpha,
}

impl BoxId {
    const ALL: [BoxId; 14] = [BoxId::H, BoxId::S, BoxId::V, BoxId::R, BoxId::G, BoxId::B, BoxId::L, BoxId::LabA, BoxId::LabB, BoxId::C, BoxId::M, BoxId::Y, BoxId::K, BoxId::Alpha];

    fn range(self) -> (i32, i32) {
        match self {
            BoxId::H => (0, 360),
            BoxId::R | BoxId::G | BoxId::B => (0, 255),
            BoxId::LabA | BoxId::LabB => (-128, 127),
            _ => (0, 100),
        }
    }

    fn shown(self, v: &Values) -> i32 {
        match self {
            BoxId::H => v.h,
            BoxId::S => v.s,
            BoxId::V => v.v,
            BoxId::R => v.r,
            BoxId::G => v.g,
            BoxId::B => v.b,
            BoxId::L => v.lab_l,
            BoxId::LabA => v.lab_a,
            BoxId::LabB => v.lab_b,
            BoxId::C => v.c,
            BoxId::M => v.m,
            BoxId::Y => v.y,
            BoxId::K => v.k,
            BoxId::Alpha => v.alpha,
        }
    }
}


const KEYS:[&str;14]=["H","S","V","R","G","B","L","Lab a","Lab b","C","M","Y","K","Alpha"];
const MODES:[PickMode;9]=[PickMode::Hue,PickMode::Saturation,PickMode::Brightness,PickMode::Red,PickMode::Green,PickMode::Blue,PickMode::LabL,PickMode::LabA,PickMode::LabB];
fn picker(v:&FormValues)->&Picker{let Control::Picker(p)=&v.get("picker").unwrap().control else{unreachable!()};p}
pub(crate) fn update(v:&mut FormValues,f:impl FnOnce(&mut Picker)){if let Some(r)=v.get_mut("picker")&&let Control::Picker(p)=&mut r.control{f(p)}}
impl PhotoEditor {
pub fn pick_color(&mut self,c:Color,title:&str,picked:Done<Color>){
let p=Picker::new(c);
let caption=if title.is_empty(){tr(s::ColorPickerDialog_Title).to_string()}else{tr(s::ColorPickerDialog_TitleWith).replace("{0}",title)};
let mut form=F::new(caption,400.).full("picker",Control::Picker(p.clone())).combo("mode","Channel",KEYS[..9].iter().map(|s|s.to_string()).collect(),0).check("web",tr(s::ColorPickerDialog_OnlyWebColors),false).text("hex","#",p.hex());
for b in BoxId::ALL{let id=KEYS[b as usize];let(min,max)=b.range();form=form.number(id,if b==BoxId::Alpha{tr(s::EditorCommands_OpacityColon)}else{id},N::whole(min,max,b.shown(&p.values())))}
self.show_form(form.extra_button("reset",tr(s::ColorPickerDialog_Reset)).extra_button("add",tr(s::ColorPickerDialog_AddToSwatches))
.on_button(move|e,v,id|if id=="add"{e.settings.swatches.push(crate::editor::setting_hex(picker(v).color()));e.save_settings()}else{v.set_check("web",false);v.set_index("mode",0);update(v,|p|*p=Picker::new(c))})
.on_change(|_,v,id|{
let mut p=picker(v).clone();
let n=|key|v.num(key) as f32;
match id{
"mode"=>p.set_mode(MODES[v.index(id)]),"web"=>p.set_web_only(v.check(id)),"hex"=>{p.apply_hex(&v.text(id));},
"H"=>p.set_hsb(Some(n(id)),None,None),"S"=>p.set_hsb(None,Some(n(id)),None),"V"=>p.set_hsb(None,None,Some(n(id))),
"R"|"G"|"B"=>p.from_rgb(n("R"),n("G"),n("B")),
"L"|"Lab a"|"Lab b"=>p.from_lab(n("L"),n("Lab a"),n("Lab b")),
"C"|"M"|"Y"|"K"=>p.from_cmyk(n("C"),n("M"),n("Y"),n("K")),
"Alpha"=>p.a=n(id)/100.,_=>{}
}
let shown=p.values();
for b in BoxId::ALL{let key=KEYS[b as usize];if key!=id{v.set_num(key,b.shown(&shown)as f64)}}
if id!="hex"{v.set_text("hex",p.hex())}update(v,|x|*x=p)
}).on_ok(move|e,v|picked(e,picker(&v).color())))
}
}
