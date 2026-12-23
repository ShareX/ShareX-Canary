//! The timeline as it is drawn: the bar over it, the heads of the tracks, the tracks with the ruler, and the overview.

use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::element::{View, canvas, measure_text};
use nsh_core::geometry::{Bounds, Points, bounds, point, px, size};
use nsh_core::prelude::*;
use sharex_icons::{app as i, video_editor as vi};
use sharex_l10n::{helpers as hl, image_editor as im, main as mn, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::edit::Edge;
use sharex_video_editor::model::{Clip, Id, MediaKind, Project, Track, TrackKind};
use sharex_video_editor::previews::LEVELS;
use sharex_video_editor::time::{FrameRate, TICKS, Time, format_time};

use crate::editor::{Strip, VideoEditor};
use crate::layout::{self, HEADER_WIDTH, OVERVIEW_HEIGHT, RULER_HEIGHT};
use crate::shelf::DraggedMedia;
use crate::timeline::{ClipKind, SCROLL_BAR, clip_kind};
use crate::ui::{Handle, Tool, dragging, icon, label, place, slider};

/// The bar over the tracks with what to do with the clips.
const BAR_HEIGHT: f32 = 32.0;
/// A track under its clips, and the ruler.
const LANE: Rgba8 = Rgba8::rgb(0x2D2D2D);
const RULER: Rgba8 = Rgba8::rgb(0x2C2C2C);
/// The bar at the top of a clip with its name.
const NAME_HEIGHT: f32 = 17.0;
/// Over what a drag cuts off a clip, and the label with how long that is.
const CUT: Rgba8 = Rgba8::argb(0xD0481C20);
const CUT_LABEL: Rgba8 = Rgba8::rgb(0xD92D2D);
const CUT_LABEL_HEIGHT: f32 = 17.0;
/// How dark what is hidden, muted or locked is.
const DIM: Rgba8 = c::DEEP.with_alpha(0x90);

fn clip_color(kind: ClipKind) -> Rgba8 {
    match kind {
        ClipKind::Media(MediaKind::Video) => Rgba8::rgb(0x2C5876),
        ClipKind::Media(MediaKind::Image) => Rgba8::rgb(0x57477F),
        ClipKind::Media(MediaKind::Audio) => Rgba8::rgb(0x2A6650),
        ClipKind::Drawn => Rgba8::rgb(0x7B5C28),
        ClipKind::Effect => Rgba8::rgb(0x7D3E57),
    }
}

fn cut_label(length: Time) -> String {
    let seconds = length.seconds();
    if seconds >= 60.0 {
        return format_time(length);
    }
    let number = if seconds < 1.0 { format!("{seconds:.2}") } else { format!("{seconds:.1}") };
    tr(v::SecondsShort).replace("{0}", &number)
}

/// The left end and width of what stays of a clip and of what is cut off it.
fn split_place((left, width): (f32, f32), edge: Edge, cut: f32) -> ((f32, f32), (f32, f32)) {
    let cut = cut.min(width - 2.0).max(0.0);
    let rest = width - cut;
    match edge {
        Edge::Start => ((left + cut, rest), (left, cut)),
        Edge::End => ((left, rest), (left + rest, cut)),
    }
}

/// `frames` past the second, when the ruler is that fine.
fn ruler_label(time: Time, frames: Option<i64>) -> String {
    let clock = format_time(time);
    let clock = clock.split('.').next().unwrap_or_default();
    frames.map_or_else(|| clock.to_owned(), |n| format!("{clock}:{n:02}"))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
    bounds(point(px(x), px(y)), size(px(w), px(h)))
}

fn font(size: f32, weight: u32) -> String {
    format!("{weight} {size}px sans-serif")
}

/// A line of text in the middle of `height`.
fn write(p: Painter, line: &str, (x, y): (f32, f32), height: f32, size: f32, weight: u32, color: Rgba8) -> Painter {
    p.font(&font(size, weight)).text_baseline(CanvasTextBaseline::Middle).fill_color(color.to_hsla()).fill_text(line, x, y + height / 2.0)
}

/// The timeline with everything around it.
pub(crate) fn timeline(h: Handle) -> View {
    view()
        .test_id("timeline")
        .size_full()
        .bg(c::DEEP.to_hsla())
        .child(bar(h))
        .child(view().flex_row().flex_1().min_h(px(0.0)).child(heads(h)).child(tracks(h)))
        .child(overview(h))
}

fn separator() -> View {
    view().w(px(1.0)).h(px(16.0)).mx(px(4.0)).bg(c::DIVIDER.to_hsla())
}

fn bar(h: Handle) -> View {
    let group = || view().flex_row().items_center().gap(px(2.0));
    let selected = |e: &mut VideoEditor| !e.selection.is_empty();
    let any = |e: &mut VideoEditor| !e.project().is_empty();
    let trims = |e: &mut VideoEditor| e.can_trim();
    let zoom = h.memo(|e| e.timeline.view.zoom.log2());
    let left = group()
        .child(Tool::new(i::UNDO, tr(ph::EditorCommands_Undo)).build(h, |e| e.history.can_undo(), VideoEditor::undo))
        .child(Tool::new(i::REDO, tr(ph::EditorCommands_Redo)).build(h, |e| e.history.can_redo(), VideoEditor::redo))
        .child(separator())
        .child(Tool::new(i::SCISSORS, tr(v::Split)).build(h, |e| e.can_split(), VideoEditor::split))
        .child(Tool::new(vi::TRIM_START, tr(v::TrimStart)).build(h, trims, |e| e.trim_to_playhead(Edge::Start)))
        .child(Tool::new(vi::TRIM_END, tr(v::TrimEnd)).build(h, trims, |e| e.trim_to_playhead(Edge::End)))
        .child(separator())
        .child(Tool::new(i::DUPLICATE, tr(im::EditorView_Duplicate)).build(h, selected, VideoEditor::duplicate))
        .child(Tool::new(i::AUDIO, tr(v::DetachSound)).build(h, |e| e.can_detach(), VideoEditor::detach_sound))
        .child(Tool::new(i::TRASH, tr(ph::EditorCommands_Delete)).build(h, selected, |e| e.delete(false)))
        .child(Tool::new(vi::CLOSE_GAP, tr(v::DeleteAndCloseGap)).build(h, selected, |e| e.delete(true)))
        .child(separator())
        .child(Tool::new(vi::ADD_VISUAL_TRACK, tr(v::AddVisualTrack)).build(h, |_| true, |e| {
            e.edit(|p| p.add_track(TrackKind::Visual));
        }))
        .child(Tool::new(vi::ADD_SOUND_TRACK, tr(v::AddSoundTrack)).build(h, |_| true, |e| {
            e.edit(|p| p.add_track(TrackKind::Sound));
        }));
    let right = group()
        .child(Tool::new(vi::MAGNET, tr(ph::EditorCommands_Snap)).active(h, |_| true, |e| e.timeline.snapping, VideoEditor::toggle_snapping))
        .child(separator())
        .child(Tool::new(i::MOVE_HORIZONTAL, tr(im::ZoomPickerDropdown_ZoomtoFit)).build(h, any, VideoEditor::fit_timeline))
        .child(Tool::new(i::MINUS, tr(ph::EditorCommands_ZoomOut)).size(28.0, 24.0, 13.0).build(h, any, |e| e.zoom_timeline(0.8)))
        // By doublings, as the eye takes it.
        .child(view().w(px(110.0)).child(slider(
            h,
            tr(v::Zoom),
            (layout::ZOOMS.0.log2(), layout::ZOOMS.1.log2()),
            0.05,
            move || zoom.get(),
            |e, value| {
                let factor = value.exp2() / e.timeline.view.zoom;
                e.zoom_timeline(factor);
            },
            |_| (),
        )))
        .child(Tool::new(i::PLUS, tr(ph::EditorCommands_ZoomIn)).size(28.0, 24.0, 13.0).build(h, any, |e| e.zoom_timeline(1.25)));
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .h(px(BAR_HEIGHT))
        .px(px(6.0))
        .bg(c::CHROME.to_hsla())
        .border_b_1()
        .border_color(c::GUTTER.to_hsla())
        .child(left)
        .child(right)
}

/// The names and switches of the tracks, which scroll with them.
fn heads(h: Handle) -> View {
    let scroll = h.memo(|e| {
        e.settle_timeline();
        e.timeline.view.scroll_y
    });
    let list = h.region(move |h| {
        let (project, rows) = h.edit(|e| (e.project().clone(), layout::rows(e.project())));
        let main = project.tracks.iter().rposition(|t| t.kind == TrackKind::Visual).unwrap_or(0);
        let mut all = view().absolute().left(px(0.0)).right(px(0.0)).h(px(0.0)).top(move || px(-scroll.get()));
        for (n, (track, row)) in project.tracks.iter().zip(rows).enumerate() {
            // Pictures count from the main track up, sound from the first down.
            let number = if track.kind == TrackKind::Visual { main - n + 1 } else { n - project.tracks.iter().position(|t| t.kind == TrackKind::Sound).unwrap_or(n) + 1 };
            all = all.child(head(h, track, number, n == main && track.kind == TrackKind::Visual, row));
        }
        all
    });
    view()
        .w(px(HEADER_WIDTH))
        .flex_shrink_0()
        .bg(c::DEEP.to_hsla())
        .child(view().h(px(RULER_HEIGHT)).flex_shrink_0().bg(c::CHROME.to_hsla()))
        .child(view().flex_1().overflow_hidden().on_wheel(move |e: &WheelEvent| wheel(h, e, 0.0, true)).child(list))
}

fn head(h: Handle, track: &Track, number: usize, main: bool, (top, height): (f32, f32)) -> View {
    let (id, visual, packed, locked) = (track.id, track.kind == TrackKind::Visual, track.packed, track.locked);
    let button = |key, tip, on: bool, set: fn(&mut Track)| Tool::new(key, tip).size(22.0, 22.0, 13.0).active(h, |_| true, move |_| on, move |e| e.change_track(id, set));
    let name = format!("{number}");
    let mut all = view()
        .test_id(&format!("track-{}", id.0))
        .absolute()
        .left(px(0.0))
        .right(px(1.0))
        .top(px(top))
        .h(px(height))
        .flex_row()
        .items_center()
        .pl(px(8.0))
        .pr(px(4.0))
        .bg(c::CHROME.to_hsla())
        .on_context_menu(move |_: &ContextMenuEvent| {
            let _ = popup_menu(vec![
                MenuItem::new(tr(v::KeepClipsTogether)).checked(packed).disabled(locked).on_select(move || h.run(|e| e.edit(|p| p.set_packed(id, !packed)))),
                MenuItem::new(tr(mn::AccessibleName_Remove)).disabled(main || locked).on_select(move || {
                    h.run(|e| {
                        e.edit(|p| p.remove_track(id));
                    })
                }),
            ]);
        })
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(icon(if visual { i::FILM } else { i::AUDIO }, 13.0, if main { c::WHITE } else { c::TEXT_DIM }))
                .child(if main { crate::ui::heading(name, c::WHITE) } else { label(name, c::TEXT_DIM) }),
        );
    if visual {
        let (key, tip) = if track.hidden { (vi::EYE_OFF, tr(ph::EditorCommands_Show)) } else { (i::EYE, tr(hl::ImagePreviewVisibility_Hide)) };
        all = all.child(button(key, tip, track.hidden, |t| t.hidden = !t.hidden));
    }
    let (key, tip) = if track.muted { (i::MUTE, tr(t::VideoPlayer_Unmute)) } else { (i::VOLUME, tr(t::VideoPlayer_Mute)) };
    all = all.child(button(key, tip, track.muted, |t| t.muted = !t.muted));
    let (key, tip) = if locked { (i::LOCK, tr(v::UnlockTrack)) } else { (vi::LOCK_OPEN, tr(v::LockTrack)) };
    all.child(button(key, tip, locked, |t| t.locked = !t.locked))
}

/// The wheel in notches, up and left positive.
fn wheel(h: Handle, e: &WheelEvent, x: f32, heads: bool) {
    let notches = match e.delta {
        WheelDelta::Points(p) => (f64::from(-p.x.0) / 40.0, f64::from(-p.y.0) / 40.0),
        WheelDelta::Lines(p) => (f64::from(-p.x) / 3.0, f64::from(-p.y) / 3.0),
    };
    let (command, shift) = (e.modifiers.ctrl || e.modifiers.cmd, e.modifiers.shift);
    h.run(|e| e.timeline_wheel(x, heads, notches, command, shift));
}

/// The ruler and the tracks.
fn tracks(h: Handle) -> View {
    // From the corner of the tracks: the ruler is above it.
    let on_tracks = |(x, y): (f32, f32)| (x, y - RULER_HEIGHT);
    let edge = signal(false);
    let surface = view()
        .test_id("tracks")
        .flex_1()
        .min_w(px(0.0))
        .overflow_hidden()
        .cursor(move || if edge.get() { Cursor::EwResize } else { Cursor::Default })
        .on_layout(move |b: &Bounds<Points>| {
            let size = (b.size.width.0, (b.size.height.0 - RULER_HEIGHT).max(0.0));
            if h.edit(|e| std::mem::replace(&mut e.timeline.size, size)) != size {
                h.run(|_| ());
            }
        })
        .on_mouse_move(move |e: &MouseEvent| {
            let at = on_tracks(place(e.position));
            if !h.edit(|e| e.is_dragging_timeline()) {
                edge.set(h.edit(|e| e.is_on_edge(at)));
                h.run(|e| e.timeline_hover(at));
            }
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            edge.set(false);
            h.run(VideoEditor::pointer_left_timeline);
        })
        .on_wheel(move |e: &WheelEvent| wheel(h, e, e.position.x.0, false))
        .on_context_menu(move |e: &ContextMenuEvent| {
            let at = on_tracks(place(e.position));
            let mut on_clip = false;
            h.run(|e| on_clip = e.select_for_menu(at));
            if on_clip {
                clip_menu(h);
            }
        })
        .can_drop(|value: &DragValue| value.downcast_ref::<DraggedMedia>().is_some())
        .on_drop(move |e: &DragEvent| {
            if let Some(&DraggedMedia(media)) = e.value.downcast_ref::<DraggedMedia>() {
                let at = on_tracks(place(e.position));
                h.run(|e| e.drop_media(media, at));
            }
        })
        .child(
            canvas(move || {
                h.see(|e| {
                    e.settle_timeline();
                    draw(e, h.t)
                })
            })
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None),
        );
    dragging(
        surface,
        move |at, modifiers| {
            h.root.focus();
            h.run(|e| e.timeline_down(on_tracks(at), modifiers.ctrl || modifiers.cmd || modifiers.shift));
        },
        move |at| h.run(|e| e.timeline_drag(on_tracks(at))),
        move || h.run(VideoEditor::timeline_up),
    )
}

/// What to do with the clip under the pointer, at the playhead.
pub(crate) fn clip_menu(h: Handle) {
    let (trims, editable, detaches) = h.edit(|e| (e.can_trim(), !e.selection.is_empty(), e.can_detach()));
    let entry = |name: &str, keys: &str, enabled: bool, act: fn(&mut VideoEditor)| crate::chrome::entry(name, keys, enabled).on_select(move || h.run(act));
    let _ = popup_menu(vec![
        entry(tr(v::Split), "s", trims, VideoEditor::split),
        entry(tr(v::TrimStart), "q", trims, |e| e.trim_to_playhead(Edge::Start)),
        entry(tr(v::TrimEnd), "w", trims, |e| e.trim_to_playhead(Edge::End)),
        entry(tr(im::EditorView_Duplicate), "mod+d", editable, VideoEditor::duplicate),
        entry(tr(v::DetachSound), "", detaches, VideoEditor::detach_sound),
        MenuItem::separator(),
        entry(tr(ph::EditorCommands_Delete), "delete", editable, |e| e.delete(false)),
        entry(tr(v::DeleteAndCloseGap), "shift+delete", editable, |e| e.delete(true)),
    ]);
}

fn draw(e: &VideoEditor, theme: ShareXTheme) -> Painter {
    let (width, height) = e.timeline.size;
    let project = e.project();
    let view = e.timeline.view;
    let accent = theme.palette().accent_icon;
    let mut p = ruler(Painter::new(), project.canvas.rate, &view, width);
    p = p.save().begin_path().rect(rect(0.0, RULER_HEIGHT, width, height)).clip();
    let mut cut = None;
    for (track, (top, tall)) in project.tracks.iter().zip(layout::rows(project)) {
        let top = RULER_HEIGHT + top - view.scroll_y;
        if top + tall < RULER_HEIGHT || top > RULER_HEIGHT + height {
            continue;
        }
        p = p.fill_color(LANE.to_hsla()).fill_rect(0.0, top, width, tall);
        for clip in &track.clips {
            let (from, to) = (view.x(clip.start), view.x(clip.end()));
            // A hairline between two clips that touch.
            let place = (from, (to - from - 1.0).max(2.0));
            // What a drag cuts off stays in sight until it ends.
            let (kept, gone) = match e.cut_of(clip.id) {
                Some((edge, length)) => {
                    let (kept, gone) = split_place(place, edge, (length.seconds() * view.zoom) as f32);
                    cut = Some((gone, (top, tall), length));
                    (kept, Some(gone))
                }
                None => (place, None),
            };
            if place.0 < width && place.0 + place.1 > 0.0 {
                p = ClipPainter { e, track, clip, top, tall, place, kept, gone, width, theme }.paint(p);
            }
        }
    }
    if let Some((gone, row, length)) = cut {
        p = cut_pill(p, gone, row, (width, height), &cut_label(length));
    }
    p = p.restore();
    p = lines(p, e, theme, accent);
    if let Some((top, tall)) = e.scroll_bar() {
        p = p
            .begin_path()
            .round_rect(rect(width - SCROLL_BAR + 2.0, RULER_HEIGHT + top + 2.0, SCROLL_BAR - 4.0, (tall - 4.0).max(4.0)), px(3.0))
            .fill_color(theme.palette().text.with_alpha(0x50).to_hsla())
            .fill();
    }
    p
}

fn ruler(mut p: Painter, rate: FrameRate, view: &layout::View, width: f32) -> Painter {
    p = p.fill_color(RULER.to_hsla()).fill_rect(0.0, 0.0, width, RULER_HEIGHT);
    let (step, parts) = layout::ruler_step(view.zoom, rate.frame());
    for n in view.time(0.0).0.div_euclid(step.0)..=view.time(width).0.div_euclid(step.0) {
        let time = Time(n * step.0);
        for part in 0..parts {
            let x = view.x(Time(time.0 + step.0 * part / parts)).round();
            let (tall, color) = if part == 0 { (9.0, c::TEXT_DISABLED) } else { (4.0, c::FIELD_BORDER) };
            p = p.fill_color(color.to_hsla()).fill_rect(x, RULER_HEIGHT - tall, 1.0, tall);
        }
        let second = Time(time.0.div_euclid(TICKS) * TICKS);
        let frames = (step.0 < TICKS).then(|| rate.frame_at(time) - rate.frame_at(second));
        p = write(p, &ruler_label(time, frames), (view.x(time) + 4.0, 2.0), 14.0, 10.0, 400, c::TEXT_DIM);
    }
    p
}

/// What was caught on, the pointer and the playhead, over the ruler and the tracks.
fn lines(mut p: Painter, e: &VideoEditor, theme: ShareXTheme, accent: Rgba8) -> Painter {
    let ((width, height), view) = (e.timeline.size, e.timeline.view);
    let caught = e.timeline.caught.map(|time| (time, theme.palette().status_success, 1.0));
    let hover = e.hover_time().map(|time| (time, accent.with_alpha(0x90), 1.0));
    let playhead = (e.player.position(), accent, 1.5);
    for (time, color, wide) in caught.into_iter().chain(hover).chain([playhead]) {
        let x = view.x(time);
        if (-1.0..=width).contains(&x) {
            p = p.fill_color(color.to_hsla()).fill_rect(x - wide / 2.0, 0.0, wide, RULER_HEIGHT + height);
        }
    }
    let x = view.x(playhead.0);
    if !(-6.0..=width + 6.0).contains(&x) {
        return p;
    }
    let top = RULER_HEIGHT - 15.0;
    p.begin_path().move_to(x - 5.5, top).line_to(x + 5.5, top).line_to(x + 5.5, top + 8.0).line_to(x, top + 14.0).line_to(x - 5.5, top + 8.0).close_path().fill_color(accent.to_hsla()).fill()
}

/// How long the part is that a drag cuts off, over the part.
fn cut_pill(p: Painter, (left, wide): (f32, f32), (top, tall): (f32, f32), (width, height): (f32, f32), line: &str) -> Painter {
    let pill = measure_text(&font(11.0, 600), line).0 + 12.0;
    let middle = (left.max(0.0) + (left + wide).min(width)) / 2.0;
    let x = (middle - pill / 2.0).min(width - pill - 2.0).max(2.0);
    let y = (top + (tall - CUT_LABEL_HEIGHT) / 2.0).min(RULER_HEIGHT + height - CUT_LABEL_HEIGHT - 2.0).max(RULER_HEIGHT + 2.0);
    let p = p.begin_path().round_rect(rect(x, y, pill, CUT_LABEL_HEIGHT), px(5.0)).fill_color(CUT_LABEL.to_hsla()).fill();
    write(p, line, (x + 6.0, y), CUT_LABEL_HEIGHT, 11.0, 600, c::WHITE)
}

/// A clip on its track. While a drag cuts some of it off, that is `gone` and the rest `kept`, which is all of it otherwise.
struct ClipPainter<'a> {
    e: &'a VideoEditor,
    track: &'a Track,
    clip: &'a Clip,
    top: f32,
    tall: f32,
    place: (f32, f32),
    kept: (f32, f32),
    gone: Option<(f32, f32)>,
    /// The width of the tracks.
    width: f32,
    theme: ShareXTheme,
}

impl ClipPainter<'_> {
    fn paint(self, mut p: Painter) -> Painter {
        let Self { e, track, clip, top, tall, place, kept, gone, width, theme } = self;
        let palette = theme.palette();
        let visual = track.kind == TrackKind::Visual;
        let radius = px(3.0f32.min(place.1 / 2.0));
        let whole = rect(place.0, top, place.1, tall);
        p = p.begin_path().round_rect(whole, radius).fill_color(clip_color(clip_kind(e.project(), track, clip)).to_hsla()).fill();
        // What lies outside the window costs nothing.
        let shown = (place.0.max(0.0), (place.0 + place.1).min(width));
        p = p.save().begin_path().rect(rect(shown.0, top, (shown.1 - shown.0).max(0.0), tall)).clip();
        let (inner, inner_tall) = (top + NAME_HEIGHT, tall - NAME_HEIGHT - 2.0);
        if let Some(media) = e.project().media_of(clip) {
            if let Some(strip) = e.strips.get(&media.path).filter(|_| visual) {
                p = self.pictures(p, strip, (inner, inner_tall), shown);
            }
            if let Some(levels) = e.levels.get(&media.path).filter(|_| media.has_audio && !clip.sound.muted) {
                // Over the pictures only the lower part.
                let height = if visual { inner_tall * 0.45 } else { inner_tall };
                let color = palette.text.with_alpha(if visual { 0xB0 } else { 0xD0 });
                p = self.levels(p, levels, (inner + inner_tall, height), shown, color);
            }
        }
        // How a clip comes and goes: a wedge as long as it takes.
        for (length, coming) in [(clip.entry.map(|t| t.length), true), (clip.exit.map(|t| t.length), false)] {
            let Some(length) = length else { continue };
            let wedge = (length.min(clip.length).seconds() * e.timeline.view.zoom) as f32;
            let (edge, inner) = if coming { (place.0, place.0 + wedge) } else { (place.0 + place.1, place.0 + place.1 - wedge) };
            p = p.begin_path().move_to(edge, top).line_to(inner, top).line_to(edge, top + tall).close_path().fill_color(DIM.to_hsla()).fill();
        }
        if let Some(gone) = gone {
            p = p.fill_color(CUT.to_hsla()).fill_rect(gone.0, top, gone.1, tall);
        }
        if kept.1 > 26.0 {
            let speed = clip.source().map(|s| s.speed).filter(|s| *s != 1.0).map(|s| format!("{s}×  ")).unwrap_or_default();
            // The name stays in sight while its clip runs out on the left.
            p = write(p, &format!("{speed}{}", e.clip_name(clip)), (kept.0.max(0.0) + 7.0, top), NAME_HEIGHT, 11.0, 400, Rgba8::argb(0xE8FFFFFF));
        }
        p = p.restore();
        if track.hidden || track.locked || (!visual && (track.muted || clip.sound.muted)) {
            p = p.begin_path().round_rect(whole, radius).fill_color(DIM.to_hsla()).fill();
        }
        if e.selection.contains(&clip.id) {
            let accent = palette.accent_icon.to_hsla();
            let frame = rect(kept.0 + 0.75, top + 0.75, (kept.1 - 1.5).max(0.5), tall - 1.5);
            p = p.begin_path().round_rect(frame, radius).stroke_color(accent).line_width(px(1.5)).stroke();
            // Grips where the clip can be trimmed.
            if !track.locked && kept.1 > 24.0 {
                for x in [kept.0 + 3.5, kept.0 + kept.1 - 5.5] {
                    p = p.begin_path().round_rect(rect(x, top + tall / 2.0 - 8.0, 2.0, 16.0), px(1.0)).fill_color(accent).fill();
                }
            }
        }
        p
    }

    /// The clip's pictures side by side, each the one of the time under its middle.
    fn pictures(&self, mut p: Painter, strip: &Strip, (top, tall): (f32, f32), shown: (f32, f32)) -> Painter {
        let Some((_, aspect)) = strip.at(Time::ZERO) else { return p };
        let (left, clip) = (self.place.0, self.clip);
        let width = (tall * aspect).max(8.0);
        let first = ((shown.0 - left) / width).floor().max(0.0) as i64;
        let last = ((shown.1 - left) / width).ceil() as i64;
        for n in first..last {
            let time = clip.start + Time::from_seconds(f64::from((n as f32 + 0.5) * width) / self.e.timeline.view.zoom);
            if let Some((picture, _)) = strip.at(clip.source_time(time.min(clip.end()))) {
                p = p.draw_image_src(picture, rect(left + n as f32 * width, top, width, tall));
            }
        }
        p
    }

    /// The clip's sound as bars, 2 pixels wide.
    fn levels(&self, mut p: Painter, levels: &[u8], (bottom, height): (f32, f32), shown: (f32, f32), color: Rgba8) -> Painter {
        const BAR: f32 = 2.0;
        let (left, clip, zoom) = (self.place.0, self.clip, self.e.timeline.view.zoom);
        let first = ((shown.0 - left) / BAR).floor().max(0.0) as i64;
        let last = ((shown.1 - left).max(0.0) / BAR).ceil() as i64;
        let level_at = |bar: i64| {
            let time = clip.start + Time::from_seconds(bar as f64 * f64::from(BAR) / zoom);
            (clip.source_time(time).seconds() * LEVELS as f64).max(0.0) as usize
        };
        p = p.begin_path();
        for bar in first..last {
            let from = level_at(bar);
            let to = level_at(bar + 1).max(from + 1).min(levels.len());
            let Some(peak) = levels.get(from..to).and_then(|l| l.iter().max()) else { continue };
            // Loudness as it is heard: quiet sound still shows.
            let tall = ((f32::from(*peak) / 255.0).powf(0.6) * clip.sound.volume.min(1.5) as f32 * height).clamp(1.0, height.max(1.0));
            p = p.rect(rect(left + bar as f32 * BAR, bottom - tall, BAR - 0.5, tall));
        }
        p.fill_color(color.to_hsla()).fill()
    }
}

/// The whole project in one line, with the part the timeline shows.
fn overview(h: Handle) -> View {
    let surface = view().test_id("overview").flex_1().min_w(px(0.0)).child(
        canvas(move || {
            h.see(|e| {
                e.settle_timeline();
                draw_overview(e, h.t)
            })
        })
        .absolute()
        .inset(px(0.0))
        .pointer_events(PointerEvents::None),
    );
    let surface = dragging(surface, move |at, _| h.run(|e| e.overview_down(at.0)), move |at| h.run(|e| e.overview_drag(at.0)), move || h.run(VideoEditor::timeline_up));
    view()
        .flex_row()
        .flex_shrink_0()
        .h(px(OVERVIEW_HEIGHT))
        .pl(px(HEADER_WIDTH))
        .bg(RULER.to_hsla())
        .border_t_1()
        .border_color(c::GUTTER.to_hsla())
        .child(surface)
}

fn draw_overview(e: &VideoEditor, theme: ShareXTheme) -> Painter {
    let (project, width, height) = (e.project(), e.timeline.size.0, OVERVIEW_HEIGHT - 1.0);
    let seconds = overview_seconds(project);
    let x = |time: Time| (time.seconds() / seconds * f64::from(width)) as f32;
    let line = (height - 6.0) / project.tracks.len().max(1) as f32;
    let mut p = Painter::new();
    for (n, track) in project.tracks.iter().enumerate() {
        for clip in &track.clips {
            let (from, to) = (x(clip.start), x(clip.end()));
            p = p.fill_color(clip_color(clip_kind(project, track, clip)).to_hsla()).fill_rect(from, 3.0 + n as f32 * line, (to - from - 0.5).max(1.0), (line - 1.0).max(1.0));
        }
    }
    let palette = theme.palette();
    p = p.fill_color(palette.accent_icon.to_hsla()).fill_rect(x(e.player.position()) - 0.5, 0.0, 1.0, height);
    let (left, wide) = e.overview_window();
    let frame = rect(left + 0.5, 1.5, wide.max(10.0) - 1.0, height - 3.0);
    p.begin_path().round_rect(frame, px(3.0)).fill_color(palette.text.with_alpha(0x18).to_hsla()).fill().stroke_color(palette.text.with_alpha(0x70).to_hsla()).line_width(px(1.0)).stroke()
}

/// How much time the overview shows: a little more than there is.
pub(crate) fn overview_seconds(project: &Project) -> f64 {
    (project.duration().seconds() * 1.05).max(1.0)
}

impl VideoEditor {
    /// What a clip is called: its text or shape, or its file.
    pub(crate) fn clip_name(&self, clip: &Clip) -> String {
        crate::properties::content_label(&clip.content)
            .map(|(name, _)| name)
            .or_else(|| self.project().media_of(clip).map(|m| m.name()))
            .unwrap_or_else(|| tr(mn::DestinationRoutesWindow_KindFile).to_owned())
    }

    pub(crate) fn only_selected(&self) -> Option<Id> {
        if let [id] = self.selection[..] { Some(id) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_says_how_long_it_is() {
        let label = |seconds| cut_label(Time::from_seconds(seconds));
        assert_eq!([label(1.0 / 30.0), label(0.5), label(1.6), label(59.0), label(65.2)], ["0.03s", "0.50s", "1.6s", "59.0s", "01:05.20"]);
    }

    #[test]
    fn a_cut_splits_the_place_of_its_clip() {
        assert_eq!(split_place((100.0, 200.0), Edge::Start, 50.0), ((150.0, 150.0), (100.0, 50.0)));
        assert_eq!(split_place((100.0, 200.0), Edge::End, 50.0), ((100.0, 150.0), (250.0, 50.0)));
        // Something of the clip always stays.
        assert_eq!(split_place((100.0, 200.0), Edge::Start, 200.0), ((298.0, 2.0), (100.0, 198.0)));
    }

    #[test]
    fn the_ruler_counts_frames_when_it_is_fine() {
        assert_eq!(ruler_label(Time::from_seconds(65.0), None), "01:05");
        assert_eq!(ruler_label(Time::from_seconds(1.5), Some(15)), "00:01:15");
    }
}
