//! The properties: of the selected clip, or of the project's picture when nothing is selected.

use std::path::PathBuf;
use std::rc::Rc;

use nsh_core::element::{View, dynamic};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::{app as i, image_effect as fx_icons};
use sharex_l10n::{image_editor as im, image_effects as fx, photo_editor as ph, screen_capture as sc, tools as t, tr, video_editor as v};
use sharex_nsh_ui::Rgba8Ext;
use sharex_nsh_ui::color_picker_panel_with_screen;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::model::{Backdrop, Canvas, Clip, Color, Content, Id, Insets, MAX_VOLUME, MediaKind, TrackKind};
use sharex_video_editor::time::{FrameRate, Time, format_time};

use crate::editor::{Ask, VideoEditor};
use crate::stage::{FARTHEST, SCALES};
use crate::ui::{Handle, Slide, Tool, check_row, choice, label, panel_strip, row, section, slide, text_button};

/// The usual shapes of a video, by its shorter side of 1080 pixels.
const SIZES: [(u32, u32, &str); 6] = [(1920, 1080, "16:9"), (1080, 1920, "9:16"), (1080, 1080, "1:1"), (1080, 1350, "4:5"), (1440, 1080, "4:3"), (2520, 1080, "21:9")];
const RATES: [(i32, i32, &str); 7] = [(24, 1, "24"), (25, 1, "25"), (30000, 1001, "29.97"), (30, 1, "30"), (50, 1, "50"), (60000, 1001, "59.94"), (60, 1, "60")];
/// Colours to pick at once.
const PRESETS: [Rgba8; 9] = [
    Rgba8::rgb(0xFFFFFF),
    Rgba8::rgb(0x000000),
    Rgba8::rgb(0xEF4444),
    Rgba8::rgb(0xF59E0B),
    Rgba8::rgb(0xFACC15),
    Rgba8::rgb(0x22C55E),
    Rgba8::rgb(0x06B6D4),
    Rgba8::rgb(0x2563EB),
    Rgba8::rgb(0x9333EA),
];

pub(crate) fn percent(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

pub(crate) fn rate_text(rate: FrameRate) -> String {
    let v = rate.as_f64();
    if (v - v.round()).abs() < 0.001 { format!("{v:.0}") } else { format!("{v:.2}") }
}

fn to_rgba8(c: Color) -> Rgba8 {
    let [r, g, b, a] = c.0;
    Rgba8 { r, g, b, a }
}

/// Whole tenths near them, and whole hundredths otherwise.
fn neat_speed(speed: f64) -> f64 {
    let tenths = (speed * 10.0).round();
    if (speed * 10.0 - tenths).abs() < 0.15 { tenths / 10.0 } else { (speed * 100.0).round() / 100.0 }
}

impl VideoEditor {
    /// Sets a clip's speed while its slider is moved. Each move starts over from the clip before it, whose length would
    /// otherwise be rounded to frames again and again.
    pub(crate) fn speed_to(&mut self, clip: Id, speed: f64) {
        let step = format!("speed-{}", clip.0);
        let before = self.history.before_open(&step).clone();
        self.edit_open(&step, |p| {
            *p = (*before).clone();
            p.set_speed(clip, speed);
        });
    }

    /// Changes a clip as one step to undo.
    pub(crate) fn change_clip(&mut self, clip: Id, change: impl FnOnce(&mut Clip)) {
        self.edit(|p| {
            if p.is_editable(clip)
                && let Some(c) = p.clip_mut(clip)
            {
                change(c);
            }
        });
    }

    /// Changes a clip as part of the step `name` that goes on.
    pub(crate) fn change_clip_open(&mut self, clip: Id, name: &str, change: impl FnOnce(&mut Clip)) {
        self.edit_open(&format!("{name}-{}", clip.0), |p| {
            if p.is_editable(clip)
                && let Some(c) = p.clip_mut(clip)
            {
                change(c);
            }
        });
    }

    fn browse_backdrop(&mut self) {
        self.asks.push_back(Ask::Backdrop { folder: self.import_folder() });
    }

    pub(crate) fn backdrop_image(&mut self, path: PathBuf) {
        self.edit(|p| p.canvas.backdrop = Backdrop::Image { path });
    }
}

/// A slider that changes something of a clip.
pub(crate) fn clip_slide(h: Handle, id: Id, slide: Slide, get: fn(&Clip) -> f64, show: impl Fn(f64) -> String + 'static, set: impl Fn(&mut Clip, f64) + 'static) -> View {
    let name = slide.label;
    slide.build(h, move |e| e.project().clip(id).map(get), show, move |e, value| e.change_clip_open(id, name, |c| set(c, value)))
}

/// A check box that turns something of a clip on and off.
pub(crate) fn clip_check(h: Handle, id: Id, name: &'static str, get: fn(&Clip) -> bool, toggle: impl Fn(&mut Clip) + Copy + 'static) -> View {
    check_row(h, name, move |e| e.project().clip(id).is_some_and(get), |_| true, move |e| e.change_clip(id, toggle))
}

/// What is only there while `shown`, which a slider next to it may change.
pub(crate) fn only_if(h: Handle, shown: impl Fn(&mut VideoEditor) -> bool + 'static, build: impl Fn() -> View + 'static) -> View {
    let shown = h.memo(shown);
    view().child(dynamic(move || if shown.get() { build() } else { view() }))
}

/// A row with a colour, that opens a picker under it.
pub(crate) fn color_row(h: Handle, name: &'static str, key: String, alpha: bool, get: impl Fn(&mut VideoEditor) -> Option<Color> + 'static, set: impl Fn(&mut VideoEditor, Color) + 'static) -> View {
    let color = h.memo(move |e| to_rgba8(get(e).unwrap_or(Color::BLACK)));
    let set = stored(Rc::new(set));
    let mine = key.clone();
    let open = h.memo(move |e| e.picking.as_ref() == Some(&mine));
    let button = nsh_base::button()
        .test_id(&format!("color-{key}"))
        .accessibility_label(name)
        .on_press(move || {
            h.run(|e| {
                e.picking = if e.picking.as_ref() == Some(&key) { None } else { Some(key.clone()) };
                e.history.close();
            })
        })
        .w(px(46.0))
        .h(px(22.0))
        .p(px(3.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(move || if open.get() { h.t.accent_border() } else { c::FIELD_BORDER.to_hsla() })
        .bg(c::FIELD.to_hsla())
        .child(view().flex_1().rounded(px(1.0)).bg(move || color.get().to_hsla()));
    let pick = move |picked: Rgba8| {
        let before = color.get_untracked();
        // The picker knows no transparency: that is the slider's.
        let a = if alpha { before.a } else { 255 };
        if (picked.r, picked.g, picked.b, a) != (before.r, before.g, before.b, before.a) {
            let set = set.with(|set| set.clone());
            h.run(|e| set(e, Color([picked.r, picked.g, picked.b, a])));
        }
    };
    let panel = move || {
        if !open.get() {
            return view();
        }
        let shown = move || {
            let now = color.get();
            Rgba8 { a: 0xFF, ..now }
        };
        let mut panel = view().items_center().pb(px(4.0)).gap(px(4.0)).child(color_picker_panel_with_screen(h.t, shown, &PRESETS, pick, None::<fn()>));
        if alpha {
            let opacity = slide(tr(im::AnnotationToolbar_Opacity), (0.0, 1.0), 0.01, 1.0);
            panel = panel.child(view().w_full().child(opacity.build(
                h,
                move |_| Some(f64::from(color.get().a) / 255.0),
                percent,
                move |e, value| {
                    let now = color.get_untracked();
                    set.with(|set| set.clone())(e, Color([now.r, now.g, now.b, (value * 255.0).round() as u8]));
                },
            )));
        }
        panel
    };
    view().child(row(name, button)).child(dynamic(panel))
}

/// The panel at the right of the window.
pub(crate) fn inspector(h: Handle) -> View {
    view().test_id("inspector").size_full().bg(c::CHROME.to_hsla()).child(panel_strip(tr(ph::EditorCommands_Properties), None)).child(h.region(|h| {
        let (selection, only) = h.edit(|e| (e.selection.len(), e.only_selected().filter(|&id| e.project().clip(id).is_some())));
        let cards = match (only, selection) {
            (Some(id), _) => clip_cards(h, id),
            (None, 0) => vec![canvas_card(h)],
            (None, count) => vec![view().p(px(10.0)).child(label(tr(v::ClipsSelected).replace("{0}", &count.to_string()), c::TEXT_DIM))],
        };
        let mut all = view().flex_col().w_full();
        for card in cards {
            all = all.child(card);
        }
        view().flex_1().min_h(px(0.0)).child(scroll().flex_1().child(all))
    }))
}

fn clip_cards(h: Handle, id: Id) -> Vec<View> {
    use crate::properties as cards;
    let Some((project, name)) = h.edit(|e| Some((e.project().clone(), e.clip_name(e.project().clip(id)?)))) else { return Vec::new() };
    let (Some(clip), Some((track, index))) = (project.clip(id).cloned(), project.find(id)) else { return Vec::new() };
    let media = project.media_of(&clip).cloned();
    // The name of a clip is the user's own, so its header is no button with a fixed name.
    let title = view().h(px(28.0)).px(px(10.0)).justify_center().child(crate::ui::heading(name, c::HEADER_TEXT));
    let mut about = view().flex_col().border_b_1().border_color(c::GUTTER.to_hsla()).pb(px(8.0)).child(title);
    if project.tracks[track].locked {
        return vec![about.child(view().px(px(10.0)).child(text(tr(v::TrackIsLocked)).text_size(px(12.0)).text_color(c::TEXT_DIM.to_hsla())))];
    }
    let length = h.memo(move |e| e.project().clip(id).map(|c| format_time(c.length)).unwrap_or_default());
    let mut rows = view().px(px(10.0)).gap(px(4.0)).child(row(tr(v::Duration), label(move || SharedString::from(length.get()), c::TEXT)));
    if media.as_ref().is_some_and(|m| m.kind != MediaKind::Image) {
        // The slider goes by doublings, so slower has as much room as faster.
        rows = rows.child(slide(tr(t::MonitorTestWindow_Speed), (-2.0, 3.0), 0.05, 0.0).build(
            h,
            move |e| Some(e.project().clip(id)?.source()?.speed.log2()),
            |value| format!("{:.2}×", value.exp2()),
            move |e, value| e.speed_to(id, neat_speed(value.exp2())),
        ));
    }
    about = about.child(rows);
    let mut all = vec![about];
    let on_picture = project.tracks[track].kind == TrackKind::Visual;
    if on_picture && let Some(pointer) = media.as_ref().and_then(|m| m.pointer.as_ref()) {
        all.push(cards::pointer_card(h, id, &clip, pointer));
    }
    match &clip.content {
        Content::Media(_) => {}
        Content::Text(text) => all.push(cards::text_card(h, id, text)),
        Content::Shape(shape) => all.push(cards::shape_card(h, id, shape)),
        Content::Region(region) => all.push(cards::region_card(h, id, region)),
        Content::Zoom(_) => {
            all.push(cards::zoom_card(h, id, project.media.iter().any(|m| m.pointer.is_some())));
            return all;
        }
    }
    if on_picture {
        all.push(placement_card(h, id, media.is_some()));
        all.push(cards::transition_card(h, id, &clip, project.tracks[track].after(index).is_some()));
        if media.is_some() {
            all.extend(cards::look_cards(h, id));
            all.push(crop_card(h, id));
        }
    }
    if media.is_some_and(|m| m.has_audio) {
        all.push(sound_card(h, id, &clip));
    }
    all
}

/// A button that changes something of a clip, in the header of a group.
pub(crate) fn clip_tool(h: Handle, id: Id, tool: Tool, on: fn(&Clip) -> bool, change: fn(&mut Clip)) -> View {
    tool.size(24.0, 22.0, 14.0).active(h, |_| true, move |e| e.project().clip(id).is_some_and(on), move |e| e.change_clip(id, change))
}

fn placement_card(h: Handle, id: Id, has_media: bool) -> View {
    let mut tools = view().flex_row().gap(px(4.0));
    if has_media {
        tools = tools
            .child(clip_tool(h, id, Tool::new(fx_icons::FLIP_HORIZONTAL, tr(ph::EditorCommands_FlipHorizontal)), |c| c.placement.flip_x, |c| c.placement.flip_x = !c.placement.flip_x))
            .child(clip_tool(h, id, Tool::new(fx_icons::FLIP_VERTICAL, tr(ph::EditorCommands_FlipVertical)), |c| c.placement.flip_y, |c| c.placement.flip_y = !c.placement.flip_y));
    }
    tools = tools.child(Tool::new(i::RESET, tr(ph::ColorPickerDialog_Reset)).size(24.0, 22.0, 14.0).build(
        h,
        move |e| e.project().clip(id).is_some_and(|c| c.placement != Default::default()),
        move |e| e.change_clip(id, |c| c.placement = Default::default()),
    ));
    section(h, "placement", tr(v::Placement), Some(tools), vec![
        clip_slide(h, id, slide(tr(t::ImageWatermarkWindow_Scale), SCALES, 0.01, 1.0), |c| c.placement.scale, percent, |c, v| c.placement.scale = v),
        clip_slide(h, id, slide("X", (-FARTHEST, FARTHEST), 0.005, 0.0), |c| c.placement.x, percent, |c, v| c.placement.x = v),
        clip_slide(h, id, slide("Y", (-FARTHEST, FARTHEST), 0.005, 0.0), |c| c.placement.y, percent, |c, v| c.placement.y = v),
        clip_slide(h, id, slide(tr(t::ImageWatermarkWindow_Rotation), (-180.0, 180.0), 1.0, 0.0), |c| c.placement.rotation, |v| format!("{v:.0}°"), |c, v| c.placement.rotation = v),
        clip_slide(h, id, slide(tr(im::AnnotationToolbar_Opacity), (0.0, 1.0), 0.01, 1.0), |c| c.placement.opacity, percent, |c, v| c.placement.opacity = v),
    ])
}

fn crop_card(h: Handle, id: Id) -> View {
    // Something of the picture always stays between two sides.
    let side = |name, get: fn(&Clip) -> f64, side: fn(&mut Insets) -> (&mut f64, f64)| {
        clip_slide(h, id, slide(name, (0.0, 0.9), 0.005, 0.0), get, percent, move |c, v| {
            let (value, other) = side(&mut c.placement.crop);
            *value = v.min(0.98 - other);
            c.placement.crop = c.placement.crop.valid();
        })
    };
    section(h, "crop", tr(ph::EditorCommands_Crop), None, vec![
        side(tr(ph::Enum_CanvasAnchor_Left), |c| c.placement.crop.left, |c| (&mut c.left, c.right)),
        side(tr(ph::Enum_CanvasAnchor_Top), |c| c.placement.crop.top, |c| (&mut c.top, c.bottom)),
        side(tr(ph::Enum_CanvasAnchor_Right), |c| c.placement.crop.right, |c| (&mut c.right, c.left)),
        side(tr(ph::Enum_CanvasAnchor_Bottom), |c| c.placement.crop.bottom, |c| (&mut c.bottom, c.top)),
    ])
}

fn sound_card(h: Handle, id: Id, clip: &Clip) -> View {
    let muted = clip.sound.muted;
    let (key, tip) = if muted { (i::MUTE, tr(t::VideoPlayer_Unmute)) } else { (i::VOLUME, tr(t::VideoPlayer_Mute)) };
    let mute = clip_tool(h, id, Tool::new(key, tip), |c| c.sound.muted, |c| c.sound.muted = !c.sound.muted);
    let longest = clip.length.seconds().min(10.0);
    let seconds = |v: f64| tr(v::SecondsShort).replace("{0}", &format!("{v:.1}"));
    let rows = if muted {
        Vec::new()
    } else {
        vec![
            clip_slide(h, id, slide(tr(v::Volume), (0.0, MAX_VOLUME), 0.01, 1.0), |c| c.sound.volume, percent, |c, v| c.sound.volume = v),
            clip_slide(h, id, slide(tr(v::FadeIn), (0.0, longest), 0.1, 0.0), |c| c.sound.fade_in.seconds(), seconds, |c, v| c.sound.fade_in = Time::from_seconds(v).min(c.length)),
            clip_slide(h, id, slide(tr(v::FadeOut), (0.0, longest), 0.1, 0.0), |c| c.sound.fade_out.seconds(), seconds, |c, v| c.sound.fade_out = Time::from_seconds(v).min(c.length)),
            clip_check(h, id, tr(v::ReduceNoise), |c| c.sound.denoise, |c| c.sound.denoise = !c.sound.denoise),
            clip_check(h, id, tr(v::EvenLoudness), |c| c.sound.level, |c| c.sound.level = !c.sound.level),
        ]
    };
    section(h, "sound", tr(sc::FFmpegOptionsWindow_Audio), Some(mute), rows)
}

/// The sizes to choose from: the project's own first when it is another, then the usual ones, then the media's.
fn canvas_sizes(e: &VideoEditor) -> Vec<(u32, u32, String)> {
    let canvas = &e.project().canvas;
    let mut sizes: Vec<_> = SIZES.iter().map(|&(w, h, shape)| (w, h, format!("{w} × {h} ({shape})"))).collect();
    for m in e.project().media.iter().filter(|m| m.is_visual()) {
        let (w, h) = Canvas::fit_size(m.width, m.height);
        if !sizes.iter().any(|s| (s.0, s.1) == (w, h)) && sizes.len() < 14 {
            sizes.push((w, h, format!("{w} × {h}")));
        }
    }
    if !sizes.iter().any(|s| (s.0, s.1) == (canvas.width, canvas.height)) {
        sizes.insert(0, (canvas.width, canvas.height, format!("{} × {}", canvas.width, canvas.height)));
    }
    sizes
}

fn canvas_card(h: Handle) -> View {
    let (canvas, sizes) = h.edit(|e| (e.project().canvas.clone(), canvas_sizes(e)));
    let mut rates: Vec<(FrameRate, String)> = RATES.iter().filter_map(|&(n, d, name)| FrameRate::new(n, d).map(|r| (r, name.to_owned()))).collect();
    if !rates.iter().any(|r| r.0 == canvas.rate) {
        rates.insert(0, (canvas.rate, rate_text(canvas.rate)));
    }
    let size = sizes.iter().position(|s| (s.0, s.1) == (canvas.width, canvas.height)).unwrap_or(0);
    let rate = rates.iter().position(|r| r.0 == canvas.rate).unwrap_or(0);
    let mut rows = vec![
        row(
            tr(im::ToolbarCustomizationItemViewModel_CanvasSize),
            choice(h, tr(im::ToolbarCustomizationItemViewModel_CanvasSize), sizes.iter().map(|s| s.2.clone()).collect(), move |_| size, move |e, n| {
                let (w, h) = (sizes[n].0, sizes[n].1);
                e.edit(|p| (p.canvas.width, p.canvas.height) = (w, h));
            }),
        ),
        row(
            tr(v::FrameRate),
            choice(h, tr(v::FrameRate), rates.iter().map(|r| r.1.clone()).collect(), move |_| rate, move |e, n| {
                let rate = rates[n].0;
                e.edit(|p| p.canvas.rate = rate);
            }),
        ),
    ];
    rows.extend(backdrop_rows(h, &canvas.backdrop));
    section(h, "project", tr(v::Project), None, rows)
}

/// What lies behind every clip.
fn backdrop_rows(h: Handle, backdrop: &Backdrop) -> Vec<View> {
    let kinds = [im::MainViewModel_BackgroundModeColor, im::MainViewModel_BackgroundModeGradient, im::MainViewModel_BackgroundModeImage, v::BackdropBlur];
    let now = match backdrop {
        Backdrop::Color(_) => 0,
        Backdrop::Gradient { .. } => 1,
        Backdrop::Image { .. } => 2,
        Backdrop::Blur { .. } => 3,
    };
    let name = tr(im::EditorView_Background);
    let kind = choice(h, name, kinds.iter().map(|&k| tr(k).to_owned()).collect(), move |_| now, move |e, n| {
        let made = match n {
            _ if n == now => return,
            0 => Backdrop::Color(Color::BLACK),
            1 => Backdrop::Gradient { from: Color([37, 99, 235, 255]), to: Color([147, 51, 234, 255]), angle: 45.0 },
            2 => return e.browse_backdrop(),
            _ => Backdrop::Blur { strength: 0.6 },
        };
        e.edit(|p| p.canvas.backdrop = made);
    });
    let mut rows = vec![row(name, kind)];
    fn gradient(e: &mut VideoEditor, change: impl FnOnce(&mut Color, &mut Color, &mut f64)) {
        e.edit_open("backdrop", |p| {
            if let Backdrop::Gradient { from, to, angle } = &mut p.canvas.backdrop {
                change(from, to, angle);
            }
        });
    }
    let end = |last: bool| {
        color_row(
            h,
            if last { "→" } else { tr(v::Colors) },
            format!("gradient-{last}"),
            false,
            move |e| if let Backdrop::Gradient { from, to, .. } = e.project().canvas.backdrop { Some(if last { to } else { from }) } else { None },
            move |e, color| gradient(e, |from, to, _| if last { *to = color } else { *from = color }),
        )
    };
    match backdrop {
        Backdrop::Color(_) => rows.push(color_row(
            h,
            tr(im::MainViewModel_BackgroundModeColor),
            "backdrop".to_owned(),
            false,
            |e| if let Backdrop::Color(color) = e.project().canvas.backdrop { Some(color) } else { None },
            |e, color| e.edit_open("backdrop", |p| p.canvas.backdrop = Backdrop::Color(color)),
        )),
        Backdrop::Gradient { .. } => {
            rows.extend([end(false), end(true)]);
            rows.push(slide(tr(fx::ImageEffectProperty_Angle), (0.0, 360.0), 5.0, 45.0).build(
                h,
                |e| if let Backdrop::Gradient { angle, .. } = e.project().canvas.backdrop { Some(angle) } else { None },
                |v| format!("{v:.0}°"),
                |e, value| gradient(e, |_, _, angle| *angle = value),
            ));
        }
        Backdrop::Image { path } => {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            rows.push(row(name, text_button(h, tr(v::ChooseImage), false, |_| true, VideoEditor::browse_backdrop)));
        }
        Backdrop::Blur { .. } => rows.push(slide(tr(fx::ImageEffectProperty_Strength), (0.05, 1.0), 0.01, 0.6).build(
            h,
            |e| if let Backdrop::Blur { strength } = e.project().canvas.backdrop { Some(strength) } else { None },
            percent,
            |e, value| e.edit_open("backdrop", |p| p.canvas.backdrop = Backdrop::Blur { strength: value }),
        )),
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_catch_on_tenths() {
        assert_eq!([neat_speed(1.012), neat_speed(1.49), neat_speed(1.25)], [1.0, 1.5, 1.25]);
    }
}
