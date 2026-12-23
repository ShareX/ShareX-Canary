//! The properties that belong to one kind of clip each: text, shapes, regions and zooms; and what every picture has: its
//! frame, its colours and its transitions.

use nsh_core::element::View;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::{app as i, image_editor as ie_icons};
use sharex_l10n::{helpers as h10n, history as hi, image_editor as im, image_effects as fx, main as mn, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, dropdown};
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::font_families;
use sharex_video_editor::model::{Align, Clip, Color, Content, Id, Region, RegionKind, Shape, ShapeKind, Side, Text, Transition, TransitionKind, ZOOMS, Zoom};
use sharex_video_editor::pointer::PointerTrack;
use sharex_video_editor::time::Time;

use crate::editor::VideoEditor;
use crate::inspector::{clip_check, clip_slide, clip_tool, color_row, only_if, percent};
use crate::panels::RAIL_WIDTH;
use crate::stage::LEAST_ZOOM;
use crate::ui::{Handle, Tool, check_row, choice, row, section, slide};

pub(crate) fn shape_name(kind: ShapeKind) -> &'static str {
    tr(match kind {
        ShapeKind::Rectangle => im::ToolbarCustomizationItemViewModel_Rectangle,
        ShapeKind::Ellipse => im::ToolbarCustomizationItemViewModel_Ellipse,
        ShapeKind::Arrow => im::ToolbarCustomizationItemViewModel_Arrow,
        ShapeKind::Line => ph::Enum_ShapeKind_Line,
    })
}

pub(crate) fn region_name(kind: RegionKind) -> &'static str {
    tr(match kind {
        RegionKind::Blur => im::ToolbarCustomizationItemViewModel_Blur,
        RegionKind::Pixelate => im::ToolbarCustomizationItemViewModel_Pixelate,
        RegionKind::Spotlight => im::ToolbarCustomizationItemViewModel_Spotlight,
    })
}

fn transition_name(kind: TransitionKind) -> &'static str {
    tr(match kind {
        TransitionKind::Fade => v::TransitionFade,
        TransitionKind::Slide => v::TransitionSlide,
        TransitionKind::Push => v::TransitionPush,
        TransitionKind::Wipe => v::TransitionWipe,
        TransitionKind::Grow => v::TransitionGrow,
    })
}

fn side_name(side: Side) -> &'static str {
    tr(match side {
        Side::Left => ph::Enum_CanvasAnchor_Left,
        Side::Right => ph::Enum_CanvasAnchor_Right,
        Side::Top => ph::Enum_CanvasAnchor_Top,
        Side::Bottom => ph::Enum_CanvasAnchor_Bottom,
    })
}

/// The name and icon of a clip that plays no media.
pub(crate) fn content_label(content: &Content) -> Option<(String, &'static str)> {
    Some(match content {
        Content::Media(_) => return None,
        Content::Text(text) => {
            let line = text.text.split_whitespace().collect::<Vec<_>>().join(" ");
            (if line.is_empty() { tr(im::ToolbarCustomizationItemViewModel_Text).to_owned() } else { line }, ie_icons::TEXT)
        }
        Content::Shape(s) => (
            shape_name(s.kind).to_owned(),
            match s.kind {
                ShapeKind::Rectangle => ie_icons::RECTANGLE,
                ShapeKind::Ellipse => ie_icons::ELLIPSE,
                ShapeKind::Arrow => ie_icons::ARROW,
                ShapeKind::Line => ie_icons::LINE,
            },
        ),
        Content::Region(r) => (region_name(r.kind).to_owned(), region_icon(r.kind)),
        Content::Zoom(_) => (tr(v::Zoom).to_owned(), i::ZOOM_IN),
    })
}

fn region_icon(kind: RegionKind) -> &'static str {
    match kind {
        RegionKind::Blur => ie_icons::BLUR,
        RegionKind::Pixelate => ie_icons::PIXELATE,
        RegionKind::Spotlight => ie_icons::SPOTLIGHT,
    }
}

/// What the rail offers to add, with its name and icon.
pub(crate) fn addable() -> Vec<(Content, &'static str, &'static str)> {
    let text = Text { text: tr(v::TextPlaceholder).to_owned(), ..Default::default() };
    let arrow = Shape { kind: ShapeKind::Arrow, width: 0.35, stroke: 0.012, ..Default::default() };
    let region = |kind| Content::Region(Region { kind, ..Default::default() });
    let spotlight = Region { kind: RegionKind::Spotlight, round: 0.2, feather: 0.1, ..Default::default() };
    vec![
        (Content::Text(text), tr(im::ToolbarCustomizationItemViewModel_Text), ie_icons::TEXT),
        (Content::Zoom(Zoom::default()), tr(v::Zoom), i::ZOOM_IN),
        (Content::Shape(arrow), shape_name(ShapeKind::Arrow), ie_icons::ARROW),
        (Content::Shape(Shape { kind: ShapeKind::Line, width: 0.35, stroke: 0.012, ..Default::default() }), shape_name(ShapeKind::Line), ie_icons::LINE),
        (Content::Shape(Shape::default()), shape_name(ShapeKind::Rectangle), ie_icons::RECTANGLE),
        (Content::Shape(Shape { kind: ShapeKind::Ellipse, ..Default::default() }), shape_name(ShapeKind::Ellipse), ie_icons::ELLIPSE),
        (region(RegionKind::Blur), region_name(RegionKind::Blur), ie_icons::BLUR),
        (region(RegionKind::Pixelate), region_name(RegionKind::Pixelate), ie_icons::PIXELATE),
        (Content::Region(spotlight), region_name(RegionKind::Spotlight), ie_icons::SPOTLIGHT),
    ]
}

/// Parts of the canvas's height as pixels of a 1080 line video, which is what people know.
fn pixels(v: f64) -> String {
    format!("{:.0}", v * 1080.0)
}

/// What a content card reads and changes: nothing when the clip is of another kind by now.
macro_rules! part {
    ($name:ident, $change:ident, $kind:ident, $type:ty) => {
        fn $name(c: &Clip) -> Option<&$type> {
            if let Content::$kind(part) = &c.content { Some(part) } else { None }
        }
        fn $change(c: &mut Clip, change: impl FnOnce(&mut $type)) {
            if let Content::$kind(part) = &mut c.content {
                change(part);
            }
        }
    };
}
part!(text_of, change_text, Text, Text);
part!(shape_of, change_shape, Shape, Shape);
part!(region_of, change_region, Region, Region);
part!(zoom_of, change_zoom, Zoom, Zoom);

fn seconds(v: f64) -> String {
    tr(v::SecondsShort).replace("{0}", &format!("{v:.2}"))
}

/// The box a text clip is written in.
fn writing(h: Handle, id: Id) -> View {
    let written = h.memo(move |e| e.project().clip(id).and_then(text_of).map(|t| t.text.clone()).unwrap_or_default());
    view()
        .h(px(76.0))
        .p(px(4.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(c::FIELD_BORDER.to_hsla())
        .bg(c::FIELD.to_hsla())
        .child(
            nsh_core::element::input()
                .test_id("clip-text")
                .label(tr(im::ToolbarCustomizationItemViewModel_Text))
                .multiline(true)
                .value(move || written.get())
                .on_change(move |text: &str| {
                    if text != written.get_untracked() {
                        h.run(|e| e.change_clip_open(id, "text", |c| change_text(c, |t| t.text = text.to_owned())));
                    }
                })
                .on_focus(move || h.typing.set(true))
                .on_blur(move || {
                    h.typing.set(false);
                    h.commit();
                })
                .flex_1()
                .text_size(px(13.0))
                .text_color(c::TEXT.to_hsla()),
        )
}

pub(crate) fn text_card(h: Handle, id: Id, text: &Text) -> View {
    let fonts = font_families().iter().map(|f| (f.clone(), f.clone())).collect();
    let font = h.memo(move |e| e.project().clip(id).and_then(text_of).map(|t| t.font.clone()).unwrap_or_default());
    let font = dropdown(h.t, tr(fx::ImageEffectProperty_Font), fonts, move || font.get(), move |name| {
        let name = name.to_owned();
        h.run(|e| e.change_clip(id, |c| change_text(c, |t| t.font = name)));
    });
    let align = move |icon, name, on: fn(&Clip) -> bool, set: fn(&mut Clip)| clip_tool(h, id, Tool::new(icon, name), on, set);
    let looks = view()
        .flex_row()
        .justify_between()
        .child(
            view()
                .flex_row()
                .gap(px(2.0))
                .child(clip_tool(h, id, Tool::new(i::BOLD, tr(ph::PropertiesPanel_Bold)), |c| text_of(c).is_some_and(|t| t.bold), |c| change_text(c, |t| t.bold = !t.bold)))
                .child(clip_tool(h, id, Tool::new(i::ITALIC, tr(ph::PropertiesPanel_Italic)), |c| text_of(c).is_some_and(|t| t.italic), |c| change_text(c, |t| t.italic = !t.italic))),
        )
        .child(
            view()
                .flex_row()
                .gap(px(2.0))
                .child(align(i::ALIGN_LEFT, tr(ph::Enum_TextAlignment_Left), |c| text_of(c).is_some_and(|t| t.align == Align::Left), |c| change_text(c, |t| t.align = Align::Left)))
                .child(align(i::ALIGN_CENTER, tr(ph::EditorCommands_Center), |c| text_of(c).is_some_and(|t| t.align == Align::Center), |c| change_text(c, |t| t.align = Align::Center)))
                .child(align(i::ALIGN_RIGHT, tr(ph::Enum_TextAlignment_Right), |c| text_of(c).is_some_and(|t| t.align == Align::Right), |c| change_text(c, |t| t.align = Align::Right))),
        );
    let color = move |name, key: &'static str, get: fn(&Text) -> Option<Color>, set: fn(&mut Text, Color)| {
        color_row(h, name, format!("{key}-{}", id.0), true, move |e| e.project().clip(id).and_then(text_of).and_then(get), move |e, color| e.change_clip_open(id, key, |c| change_text(c, |t| set(t, color))))
    };
    let mut rows = vec![
        writing(h, id),
        view().w_full().child(font),
        looks,
        clip_slide(h, id, slide(tr(t::RemoteStorageBrowser_Size), (0.02, 0.4), 0.0025, 0.08), |c| text_of(c).map_or(0.0, |t| t.size), pixels, |c, v| change_text(c, |t| t.size = v)),
        color(tr(im::MainViewModel_BackgroundModeColor), "text-color", |t| Some(t.color), |t, c| t.color = c),
        clip_slide(h, id, slide(tr(fx::ImageEffect_Outline), (0.0, 0.02), 0.0005, 0.0), |c| text_of(c).map_or(0.0, |t| t.outline), pixels, |c, v| change_text(c, |t| t.outline = v)),
        only_if(h, move |e| e.project().clip(id).and_then(text_of).is_some_and(|t| t.outline > 0.0), move || color(tr(v::OutlineColor), "text-outline", |t| Some(t.outline_color), |t, c| t.outline_color = c)),
        clip_check(h, id, tr(im::AnnotationToolbar_Shadow), |c| text_of(c).is_some_and(|t| t.shadow), |c| change_text(c, |t| t.shadow = !t.shadow)),
        clip_check(h, id, tr(im::EditorView_Background), |c| text_of(c).is_some_and(|t| t.background.is_some()), |c| {
            change_text(c, |t| t.background = if t.background.is_some() { None } else { Some(Color([0, 0, 0, 200])) })
        }),
    ];
    if text.background.is_some() {
        rows.push(color(tr(t::ImageConverterWindow_BackgroundColor), "text-box", |t| t.background, |t, c| t.background = Some(c)));
    }
    section(h, "text", tr(im::ToolbarCustomizationItemViewModel_Text), None, rows)
}

pub(crate) fn shape_card(h: Handle, id: Id, shape: &Shape) -> View {
    let now = ShapeKind::ALL.iter().position(|&k| k == shape.kind).unwrap_or(0);
    let kind = choice(h, tr(hi::HistoryWindows_Type), ShapeKind::ALL.iter().map(|&k| shape_name(k).to_owned()).collect(), move |_| now, move |e, n| {
        e.change_clip(id, |c| change_shape(c, |s| s.kind = ShapeKind::ALL[n]));
    });
    let color = move |name, key: &'static str, get: fn(&Shape) -> Color, set: fn(&mut Shape, Color)| {
        color_row(h, name, format!("{key}-{}", id.0), true, move |e| e.project().clip(id).and_then(shape_of).map(get), move |e, color| e.change_clip_open(id, key, |c| change_shape(c, |s| set(s, color))))
    };
    let mut rows = vec![
        row(tr(hi::HistoryWindows_Type), kind),
        clip_slide(h, id, slide(tr(im::AnnotationToolbar_Thickness), (0.0, 0.05), 0.0005, 0.009), |c| shape_of(c).map_or(0.0, |s| s.stroke), pixels, |c, v| change_shape(c, |s| s.stroke = v)),
        color(tr(im::MainViewModel_BackgroundModeColor), "stroke", |s| s.stroke_color, |s, c| s.stroke_color = c),
    ];
    if !shape.kind.is_line() {
        rows.push(color(tr(v::Fill), "fill", |s| s.fill, |s, c| s.fill = c));
    }
    if shape.kind == ShapeKind::Rectangle {
        rows.push(clip_slide(h, id, slide(tr(fx::ImageEffectProperty_CornerRadius), (0.0, 0.2), 0.0025, 0.0), |c| shape_of(c).map_or(0.0, |s| s.radius), pixels, |c, v| change_shape(c, |s| s.radius = v)));
    }
    rows.push(clip_check(h, id, tr(im::AnnotationToolbar_Shadow), |c| shape_of(c).is_some_and(|s| s.shadow), |c| change_shape(c, |s| s.shadow = !s.shadow)));
    section(h, "shape", shape_name(shape.kind), None, rows)
}

pub(crate) fn region_card(h: Handle, id: Id, region: &Region) -> View {
    let now = RegionKind::ALL.iter().position(|&k| k == region.kind).unwrap_or(0);
    let kind = choice(h, tr(hi::HistoryWindows_Type), RegionKind::ALL.iter().map(|&k| region_name(k).to_owned()).collect(), move |_| now, move |e, n| {
        e.change_clip(id, |c| change_region(c, |r| r.kind = RegionKind::ALL[n]));
    });
    section(h, "region", region_name(region.kind), None, vec![
        row(tr(hi::HistoryWindows_Type), kind),
        clip_slide(h, id, slide(tr(fx::ImageEffectProperty_Strength), (0.0, 1.0), 0.01, 0.5), |c| region_of(c).map_or(0.0, |r| r.strength), percent, |c, v| change_region(c, |r| r.strength = v)),
        clip_slide(h, id, slide(tr(v::Softness), (0.0, 1.0), 0.01, 0.05), |c| region_of(c).map_or(0.0, |r| r.feather), percent, |c, v| change_region(c, |r| r.feather = v)),
        clip_slide(h, id, slide(tr(v::Roundness), (0.0, 1.0), 0.01, 0.1), |c| region_of(c).map_or(0.0, |r| r.round), percent, |c, v| change_region(c, |r| r.round = v)),
    ])
}

pub(crate) fn zoom_card(h: Handle, id: Id, pointer: bool) -> View {
    let mut rows = vec![
        view().pb(px(4.0)).child(text(tr(v::ZoomHint)).text_size(px(12.0)).text_color(c::TEXT_DIM.to_hsla())),
        clip_slide(h, id, slide(tr(t::ImageWatermarkWindow_Scale), (LEAST_ZOOM, ZOOMS.1), 0.05, 1.8), |c| zoom_of(c).map_or(1.0, |z| z.amount), |v| format!("{v:.2}×"), |c, v| change_zoom(c, |z| z.amount = v)),
        clip_slide(h, id, slide(tr(v::EaseLength), (0.0, 3.0), 0.05, 0.7), |c| zoom_of(c).map_or(0.0, |z| z.ease.seconds()), seconds, |c, v| change_zoom(c, |z| z.ease = Time::from_seconds(v))),
    ];
    if pointer {
        rows.push(clip_check(h, id, tr(v::FollowCursor), |c| zoom_of(c).is_some_and(|z| z.follow), |c| change_zoom(c, |z| z.follow = !z.follow)));
    }
    section(h, "zoom", tr(v::Zoom), None, rows)
}

/// What is made of the mouse pointer of a recording.
pub(crate) fn pointer_card(h: Handle, id: Id, clip: &Clip, track: &PointerTrack) -> View {
    let (look, clicked) = (clip.pointer, !track.clicks.is_empty());
    let amount = Zoom::default().amount;
    let zooms = Tool::new(i::ZOOM_IN, tr(v::ZoomAtClicks)).size(24.0, 22.0, 14.0).build(h, move |e| !e.project().click_zooms(amount).is_empty(), move |e| {
        e.edit(|p| p.add_click_zooms(amount));
    });
    let click = |name, get: fn(&Clip) -> bool, toggle: fn(&mut Clip)| check_row(h, name, move |e| e.project().clip(id).is_some_and(get), move |_| clicked, move |e| e.change_clip(id, toggle));
    let mut rows = vec![click(tr(v::HighlightClicks), |c| c.pointer.clicks, |c| c.pointer.clicks = !c.pointer.clicks)];
    if look.clicks {
        rows.push(color_row(
            h,
            tr(im::MainViewModel_BackgroundModeColor),
            format!("click-{}", id.0),
            true,
            move |e| e.project().clip(id).map(|c| c.pointer.click_color),
            move |e, color| e.change_clip_open(id, "click", |c| c.pointer.click_color = color),
        ));
    }
    rows.push(click(tr(v::PlayClickSound), |c| c.pointer.click_sound, |c| c.pointer.click_sound = !c.pointer.click_sound));
    if look.click_sound {
        rows.push(clip_slide(h, id, slide(tr(v::Volume), (0.0, 1.0), 0.01, 0.5), |c| c.pointer.click_volume, percent, |c, v| c.pointer.click_volume = v));
    }
    // A recording that shows the pointer would have two.
    if !track.drawn {
        rows.push(clip_check(h, id, tr(mn::MainMenuBuilder_ShowCursor), |c| c.pointer.show, |c| c.pointer.show = !c.pointer.show));
        if look.show {
            rows.push(clip_slide(h, id, slide(tr(t::RemoteStorageBrowser_Size), (0.02, 0.15), 0.0025, 0.045), |c| c.pointer.size, pixels, |c, v| c.pointer.size = v));
            rows.push(clip_slide(h, id, slide(tr(fx::ImageEffect_Smooth), (0.0, 1.0), 0.01, 0.4), |c| c.pointer.smooth, percent, |c, v| c.pointer.smooth = v));
        }
    }
    section(h, "cursor", tr(mn::DisplayDiagnosticsWindow_MouseCursor), Some(zooms), rows)
}

/// The frame of a picture and its colours.
pub(crate) fn look_cards(h: Handle, id: Id) -> [View; 2] {
    let border = move || {
        color_row(
            h,
            tr(im::MainViewModel_BackgroundModeColor),
            format!("border-{}", id.0),
            true,
            move |e| e.project().clip(id).map(|c| c.look.border_color),
            move |e, color| e.change_clip_open(id, "border", |c| c.look.border_color = color),
        )
    };
    let frame = section(h, "frame", tr(v::Frame), None, vec![
        clip_slide(h, id, slide(tr(fx::ImageEffectProperty_CornerRadius), (0.0, 0.3), 0.0025, 0.0), |c| c.look.radius, pixels, |c, v| c.look.radius = v),
        clip_slide(h, id, slide(tr(im::AnnotationToolbar_Shadow), (0.0, 1.0), 0.01, 0.0), |c| c.look.shadow, percent, |c, v| c.look.shadow = v),
        clip_slide(h, id, slide(tr(fx::ImageEffect_DrawBorder), (0.0, 0.05), 0.0005, 0.0), |c| c.look.border, pixels, |c, v| c.look.border = v),
        only_if(h, move |e| e.project().clip(id).is_some_and(|c| c.look.border > 0.0), border),
    ]);
    let level = |name, get: fn(&Clip) -> f64, set: fn(&mut Clip, f64)| clip_slide(h, id, slide(name, (-1.0, 1.0), 0.01, 0.0), get, |v| format!("{:+.0}", v * 100.0), set);
    let reset = Tool::new(i::RESET, tr(ph::ColorPickerDialog_Reset)).size(24.0, 22.0, 14.0).build(
        h,
        move |e| e.project().clip(id).is_some_and(|c| c.color != Default::default()),
        move |e| e.change_clip(id, |c| c.color = Default::default()),
    );
    let colors = section(h, "colors", tr(v::Colors), Some(reset), vec![
        level(tr(im::EffectBrowserPanel_Effect_exposure), |c| c.color.exposure, |c, v| c.color.exposure = v),
        level(tr(im::EffectBrowserPanel_Effect_contrast), |c| c.color.contrast, |c, v| c.color.contrast = v),
        level(tr(im::EffectBrowserPanel_Effect_saturation), |c| c.color.saturation, |c, v| c.color.saturation = v),
        level(tr(v::Temperature), |c| c.color.temperature, |c, v| c.color.temperature = v),
        clip_slide(h, id, slide(tr(im::EffectBrowserPanel_Effect_vignette), (0.0, 1.0), 0.01, 0.0), |c| c.color.vignette, percent, |c, v| c.color.vignette = v),
    ]);
    [frame, colors]
}

/// How a clip comes and goes. `follows` says that another clip comes right after it, whose own entry leads over.
pub(crate) fn transition_card(h: Handle, id: Id, clip: &Clip, follows: bool) -> View {
    fn slot(c: &mut Clip, entry: bool) -> &mut Option<Transition> {
        if entry { &mut c.entry } else { &mut c.exit }
    }
    let mut rows = Vec::new();
    for entry in [true, false] {
        if !entry && follows {
            break;
        }
        let now = if entry { clip.entry } else { clip.exit };
        let name = tr(if entry { v::TransitionIn } else { v::TransitionOut });
        let kinds = std::iter::once(tr(h10n::HotkeyType_None)).chain(TransitionKind::ALL.iter().map(|&k| transition_name(k))).map(str::to_owned).collect();
        let selected = now.map_or(0, |t| TransitionKind::ALL.iter().position(|&k| k == t.kind).unwrap_or(0) + 1);
        rows.push(row(
            name,
            choice(h, name, kinds, move |_| selected, move |e, n| {
                e.change_clip(id, |c| {
                    let slot = slot(c, entry);
                    *slot = n.checked_sub(1).map(|n| Transition { kind: TransitionKind::ALL[n], ..slot.unwrap_or_default() });
                });
            }),
        ));
        let Some(now) = now else { continue };
        if matches!(now.kind, TransitionKind::Slide | TransitionKind::Push | TransitionKind::Wipe) {
            let side = Side::ALL.iter().position(|&s| s == now.from).unwrap_or(0);
            rows.push(row(
                tr(v::TransitionFrom),
                choice(h, tr(v::TransitionFrom), Side::ALL.iter().map(|&s| side_name(s).to_owned()).collect(), move |_| side, move |e, n| {
                    e.change_clip(id, |c| {
                        if let Some(t) = slot(c, entry) {
                            t.from = Side::ALL[n];
                        }
                    });
                }),
            ));
        }
        rows.push(clip_slide(
            h,
            id,
            slide(tr(v::Duration), (0.1, 3.0), 0.05, 0.5),
            if entry { |c| c.entry.map_or(0.5, |t| t.length.seconds()) } else { |c| c.exit.map_or(0.5, |t| t.length.seconds()) },
            seconds,
            move |c, v| {
                if let Some(t) = slot(c, entry) {
                    t.length = Time::from_seconds(v);
                }
            },
        ));
    }
    section(h, "transition", tr(v::Transition), None, rows)
}

/// The rail of tools beside the stage: each adds something of the editor's own at the playhead.
pub(crate) fn tool_rail(h: Handle) -> View {
    let mut rail = view().test_id("tool-rail").flex_shrink_0().w(px(RAIL_WIDTH)).h_full().mr(px(2.0)).py(px(5.0)).items_center().gap(px(2.0)).bg(c::CHROME.to_hsla());
    for (n, (content, name, icon)) in addable().into_iter().enumerate() {
        // The lines between what is written, drawn and done to the picture.
        if n == 2 || n == 6 {
            rail = rail.child(view().w(px(24.0)).h(px(1.0)).my(px(4.0)).bg(c::DIVIDER.to_hsla()));
        }
        rail = rail.child(Tool::new(icon, name).size(34.0, 30.0, 18.0).build(h, |_| true, move |e| e.add_at_playhead(&content)));
    }
    rail
}

impl VideoEditor {
    fn add_at_playhead(&mut self, content: &Content) {
        // At the start again when the playhead is at the end, where nothing would show.
        let (now, end) = (self.player.position(), self.project().duration());
        let time = if now >= end { Time::ZERO } else { now };
        let id = self.edit(|p| p.add_content(content.clone(), time));
        self.select(vec![id]);
        self.player.pause();
        // Where it has come in, to see what was added.
        let shown = self.project().clip(id).map_or(time, |c| c.start + c.entry.map_or(Time::ZERO, |t| t.length));
        self.seek(shown);
    }
}
