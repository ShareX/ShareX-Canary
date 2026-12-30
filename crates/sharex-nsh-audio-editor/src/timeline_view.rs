//! The tracks as they are drawn: the ruler, the clips with their waveforms, the range, the playhead and the overview.

use nsh_core::element::{ImageSrc, View, canvas, measure_text};
use nsh_core::geometry::{Bounds, Points, px};
use nsh_core::prelude::*;
use sharex_audio_editor::edit::{Edge, Selection};
use sharex_audio_editor::engine;
use sharex_audio_editor::library::Sound;
use sharex_audio_editor::model::{Clip, Project, Track};
use sharex_audio_editor::time::{Time, format_time};
use sharex_audio_editor::waveform::{self, Colors};
use sharex_l10n::{tr, video_editor as v};
use sharex_nsh_media_ui::controls::{dragging, place};
use sharex_nsh_media_ui::timeline::{RULER, font, notches, playhead, rect, write};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::chrome::timeline_menu;
use crate::editor::{AudioEditor, Handle};
use crate::heads::{heads, start};
use crate::layout::{
    self, HANDLE_TOP, HEAD_WIDTH, Hit, NAME_HEIGHT, OVERVIEW_HEIGHT, Part, RULER_HEIGHT,
};
use crate::timeline::{Drag, RED, Wave, mix, track_color, wave_color};

/// A track under its clips.
const LANE: Rgba8 = Rgba8::rgb(0x2D2D2D);
const MARKER: Rgba8 = Rgba8::rgb(0xE2C044);

/// The tracks with their heads, the ruler and the overview.
pub(crate) fn timeline(h: Handle) -> View {
    let empty = h.memo(|e| e.project().tracks.is_empty() && e.recording.is_none());
    let begin = h.region(move |h| {
        if empty.get() {
            view()
                .absolute()
                .inset(px(0.0))
                .bg(c::DEEP.to_hsla())
                .child(start(h))
        } else {
            view()
        }
    });
    view()
        .test_id("timeline")
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex_col()
        .bg(c::DEEP.to_hsla())
        .child(
            view()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .child(heads(h, wheel))
                .child(tracks(h)),
        )
        .child(overview(h))
        .child(begin)
}

/// The wheel over the tracks or their heads.
fn wheel(h: Handle, e: &WheelEvent, x: f32, heads: bool) {
    let m = e.modifiers;
    let turned = notches(e);
    h.run(|e| e.timeline_wheel(x, heads, turned, m.ctrl || m.cmd, m.shift, m.alt));
}

/// The ruler and the tracks.
fn tracks(h: Handle) -> View {
    // From the corner of the tracks: the ruler is above it.
    let on_tracks = |(x, y): (f32, f32)| (x, y - RULER_HEIGHT);
    let cursor = signal(Cursor::Default);
    let surface = view()
        .test_id("tracks")
        .flex_1()
        .min_w(px(0.0))
        .overflow_hidden()
        .cursor(move || cursor.get())
        .on_layout(move |b: &Bounds<Points>| {
            let size = (b.size.width.0, (b.size.height.0 - RULER_HEIGHT).max(0.0));
            if h.edit(|e| std::mem::replace(&mut e.timeline.size, size)) != size {
                h.run(|_| ());
            }
        })
        .on_mouse_move(move |e: &MouseEvent| {
            let at = on_tracks(place(e.position));
            let page = place(e.page_position);
            if h.edit(|e| {
                e.timeline.origin = (page.0 - at.0, page.1 - at.1);
                e.timeline_hover(Some(at))
            }) {
                h.run(|_| ());
            }
            cursor.set(h.edit(|e| e.cursor()));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            if h.edit(|e| e.timeline_hover(None)) {
                h.run(|_| ());
            }
        })
        .on_wheel(move |e: &WheelEvent| wheel(h, e, e.position.x.0, false))
        .on_context_menu(move |e: &ContextMenuEvent| timeline_menu(h, on_tracks(place(e.position))))
        .child(
            canvas(move || {
                let scale = nsh_core::element::pixel_ratio();
                h.see(|e| {
                    e.settle_view();
                    e.timeline.scale = scale;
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
            h.run(|e| {
                e.timeline_down(
                    on_tracks(at),
                    modifiers.ctrl || modifiers.cmd,
                    modifiers.shift,
                )
            });
        },
        move |at| {
            h.run(|e| e.timeline_move(on_tracks(at)));
            cursor.set(h.edit(|e| e.cursor()));
        },
        move || h.run(AudioEditor::timeline_up),
    )
}

fn draw(e: &AudioEditor, theme: ShareXTheme) -> Painter {
    let (width, height) = e.timeline.size;
    let project = e.project();
    let (view, tall) = (e.timeline.view, e.timeline.height);
    let row = |index: usize| RULER_HEIGHT + layout::top(index, tall) - view.scroll_y;
    let recording = e.recording.is_some();
    let mut p = draw_ruler(Painter::new(), e, theme, width);
    p = p
        .save()
        .begin_path()
        .rect(rect(0.0, RULER_HEIGHT, width, height))
        .clip();
    let mut drawn = Vec::new();
    for (index, track) in project.tracks.iter().enumerate() {
        let top = row(index);
        if top + tall < RULER_HEIGHT || top > RULER_HEIGHT + height {
            continue;
        }
        let lane = if e.track == Some(track.id) {
            c::RULER_CORNER.with_alpha(0xFF)
        } else {
            LANE
        };
        p = p
            .fill_color(lane.to_hsla())
            .fill_rect(0.0, top, width, tall);
        for clip in &track.clips {
            let (from, to) = (view.x(clip.start), view.x(clip.end()));
            if to >= 0.0 && from <= width {
                p = draw_clip(
                    p,
                    e,
                    theme,
                    (track, clip),
                    (from, (to - from - 1.0).max(2.0), top),
                    width,
                );
                drawn.push(clip.id);
            }
        }
    }
    if let Some((clip, project, sound)) = e.recorded_so_far() {
        let top = row(e.project().tracks.len());
        let (from, to) = (view.x(clip.start), view.x(clip.end()));
        let (left, wide) = (from, (to - from).max(2.0));
        p = p
            .fill_color(mix(c::DEEP, RED, 0.25).to_hsla())
            .fill_rect(left, top, wide, tall);
        p = p
            .fill_color(RED.to_hsla())
            .fill_rect(left, top, wide, NAME_HEIGHT);
        p = write(
            p,
            &format_time(clip.length),
            (left.max(0.0) + 8.0, top),
            NAME_HEIGHT,
            11.0,
            600,
            c::WHITE,
        );
        p = draw_wave(
            p,
            e,
            &project,
            &clip,
            3,
            &sound,
            (left, wide, top + NAME_HEIGHT, tall - NAME_HEIGHT),
            width,
        );
        drawn.push(clip.id);
    }
    if let Selection::Range { from, to, tracks } = &e.selection {
        let (x, wide) = (view.x(*from), (view.x(*to) - view.x(*from)).max(1.0));
        for (index, _) in project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| tracks.contains(&t.id))
        {
            p = p.fill_color(c::WHITE.with_alpha(0x2C).to_hsla()).fill_rect(
                x,
                row(index),
                wide,
                tall,
            );
            p = p
                .fill_color(c::WHITE.with_alpha(0xC0).to_hsla())
                .fill_rect(x, row(index), 1.0, tall)
                .fill_rect(x + wide - 1.0, row(index), 1.0, tall);
        }
    }
    p = p.restore();
    // The waveforms that are not seen any more.
    e.timeline
        .waves
        .borrow_mut()
        .retain(|id, _| drawn.contains(id));
    for marker in &project.markers {
        p = p.fill_color(MARKER.with_alpha(0x90).to_hsla()).fill_rect(
            view.x(marker.time) - 0.5,
            RULER_HEIGHT,
            1.0,
            height,
        );
    }
    if let Some(time) = e.timeline.caught {
        p = p
            .fill_color(theme.palette().status_success.to_hsla())
            .fill_rect(view.x(time) - 0.5, 0.0, 1.0, RULER_HEIGHT + height);
    }
    let (now, color) = if recording {
        (e.recording_end(), RED)
    } else {
        (e.player.position(), theme.palette().accent_icon)
    };
    playhead(p, view.x(now), (width, RULER_HEIGHT + height), color)
}

fn draw_ruler(mut p: Painter, e: &AudioEditor, theme: ShareXTheme, width: f32) -> Painter {
    let view = e.timeline.view;
    p = p
        .fill_color(RULER.to_hsla())
        .fill_rect(0.0, 0.0, width, RULER_HEIGHT);
    if let Some((from, to)) = e.selection.range() {
        let color = if e.player.is_looping() {
            theme.palette().accent_icon.with_alpha(0x60)
        } else {
            c::WHITE.with_alpha(0x1C)
        };
        p = p.fill_color(color.to_hsla()).fill_rect(
            view.x(from),
            0.0,
            view.x(to) - view.x(from),
            RULER_HEIGHT,
        );
    }
    let (step, parts) = layout::ruler_step(view.zoom);
    let first = view.time(0.0).max(Time::ZERO).0.div_euclid(step.0);
    let last = view.time(width).0.div_euclid(step.0);
    for n in first..=last {
        let time = Time(n * step.0);
        for part in 0..parts {
            let x = view.x(time + Time(step.0 * part / parts));
            let (height, color) = if part == 0 {
                (9.0, c::TEXT_DISABLED)
            } else {
                (4.0, c::FIELD_BORDER)
            };
            p = p
                .fill_color(color.to_hsla())
                .fill_rect(x, RULER_HEIGHT - height, 1.0, height);
        }
        p = write(
            p,
            &layout::ruler_label(time, step),
            (view.x(time) + 4.0, 2.0),
            14.0,
            10.0,
            400,
            c::TEXT_DIM,
        );
    }
    for marker in &e.project().markers {
        let x = view.x(marker.time);
        p = p
            .begin_path()
            .move_to(x - 5.0, RULER_HEIGHT - 13.0)
            .line_to(x + 5.0, RULER_HEIGHT - 13.0)
            .line_to(x + 5.0, RULER_HEIGHT - 6.0)
            .line_to(x, RULER_HEIGHT)
            .line_to(x - 5.0, RULER_HEIGHT - 6.0)
            .close_path()
            .fill_color(MARKER.to_hsla())
            .fill();
    }
    p
}

/// A clip at `left` with `wide` on the lane at `top`.
fn draw_clip(
    mut p: Painter,
    e: &AudioEditor,
    theme: ShareXTheme,
    (track, clip): (&Track, &Clip),
    (left, wide, top): (f32, f32, f32),
    width: f32,
) -> Painter {
    let project = e.project();
    let tall = e.timeline.height;
    let bar = track_color(track.color);
    let radius = px(4.0f32.min(wide / 2.0));
    let whole = rect(left, top, wide, tall);
    // What lies outside the window costs nothing.
    let shown = (left.max(0.0), (left + wide).min(width));
    p = p
        .begin_path()
        .round_rect(whole, radius)
        .fill_color(mix(c::DEEP, bar, 0.30).to_hsla())
        .fill();
    p = p
        .save()
        .begin_path()
        .rect(rect(shown.0, top, (shown.1 - shown.0).max(0.0), tall))
        .clip();
    // Round at the top only: the rest of the bar goes under the body.
    p = p
        .save()
        .begin_path()
        .rect(rect(
            shown.0,
            top,
            (shown.1 - shown.0).max(0.0),
            NAME_HEIGHT,
        ))
        .clip();
    p = p
        .begin_path()
        .round_rect(rect(left, top, wide, NAME_HEIGHT + 6.0), radius)
        .fill_color(bar.to_hsla())
        .fill()
        .restore();
    let (inner, body) = (top + NAME_HEIGHT, tall - NAME_HEIGHT);
    let sound = project
        .source(clip.source)
        .map(|s| e.library.get(s, project.rate));
    let missing = sound.as_ref().is_none_or(|s| s.error().is_some());
    if let Some(sound) = sound.filter(|_| !missing) {
        p = draw_wave(
            p,
            e,
            project,
            clip,
            track.color,
            &sound,
            (left, wide, inner, body),
            width,
        );
    }
    p = draw_fades(p, clip, e.timeline.view.zoom, (left, wide, inner, body));
    let has_effect = clip.effects.iter().any(|e| e.on) && wide > 60.0;
    if wide > 28.0 {
        let speed = if clip.speed == 1.0 {
            String::new()
        } else {
            format!("{:.2}×  ", clip.speed)
        };
        let (name, color) = if missing {
            (tr(v::MissingFile).to_owned(), theme.palette().status_error)
        } else {
            (e.clip_name(clip), Rgba8::argb(0xF0FFFFFF))
        };
        // The name stays in sight while its clip runs out on the left.
        let line = fitted(
            &format!("{speed}{name}"),
            wide - 16.0 - if has_effect { 18.0 } else { 0.0 } - (left.min(0.0)).abs(),
        );
        p = write(
            p,
            &line,
            (left.max(0.0) + 8.0, top),
            NAME_HEIGHT,
            11.0,
            400,
            color,
        );
    }
    if has_effect {
        // Three little sliders.
        let x = shown.1 - 18.0;
        for (n, knob) in [6.0, 2.0, 5.0].into_iter().enumerate() {
            let x = x + n as f32 * 4.0;
            p = p
                .fill_color(c::WHITE.with_alpha(0xB0).to_hsla())
                .fill_rect(x, top + 4.0, 1.0, 10.0)
                .fill_rect(x - 1.0, top + 4.0 + knob, 3.0, 2.0);
        }
    }
    p = p.restore();
    if !project.is_heard(track) || clip.muted {
        p = p
            .begin_path()
            .round_rect(whole, radius)
            .fill_color(c::DEEP.with_alpha(0xA0).to_hsla())
            .fill();
    }
    let selected = matches!(&e.selection, Selection::Clips(all) if all.contains(&clip.id));
    if selected {
        let frame = rect(left + 0.75, top + 0.75, (wide - 1.5).max(0.5), tall - 1.5);
        p = p
            .begin_path()
            .round_rect(frame, radius)
            .stroke_color(theme.palette().accent_icon.to_hsla())
            .line_width(px(1.5))
            .stroke();
    }
    let hovered = matches!(e.timeline.hover, Some(Hit::Clip { clip: over, .. }) if over == clip.id);
    if wide > 40.0 {
        for (edge, x) in layout::fade_handles(clip, &e.timeline.view) {
            let held = matches!(e.timeline.drag, Some(Drag::Fade { clip: held, edge: of }) if held == clip.id && of == edge);
            if selected || hovered || held {
                let dot = rect(x - 4.5, inner + HANDLE_TOP - 4.5, 9.0, 9.0);
                p = p
                    .begin_path()
                    .round_rect(dot, px(4.5))
                    .fill_color(c::WHITE.to_hsla())
                    .fill()
                    .stroke_color(bar.to_hsla())
                    .line_width(px(1.5))
                    .stroke();
            }
        }
    }
    p
}

/// As much of `line` as fits into `width`.
fn fitted(line: &str, width: f32) -> String {
    let wide = |line: &str| measure_text(&font(11.0, 400), line).0;
    if wide(line) <= width {
        return line.to_owned();
    }
    let ends: Vec<usize> = line.char_indices().map(|(n, _)| n).collect();
    let most = ends.partition_point(|&end| wide(&format!("{}…", &line[..end])) <= width);
    if most == 0 {
        String::new()
    } else {
        format!("{}…", &line[..ends[most - 1]])
    }
}

/// How the clip comes and goes: a line of how loud it is, and shade over it.
fn draw_fades(
    mut p: Painter,
    clip: &Clip,
    zoom: f64,
    (left, wide, top, tall): (f32, f32, f32, f32),
) -> Painter {
    for (edge, length) in [(Edge::Start, clip.fade_in), (Edge::End, clip.fade_out)] {
        let across = (length.seconds() * zoom) as f32;
        if across < 2.0 {
            continue;
        }
        let points: Vec<(f32, f32)> = (0..=24)
            .map(|n| {
                let along = across * n as f32 / 24.0;
                let x = if edge == Edge::Start {
                    left + along
                } else {
                    left + wide - along
                };
                (x, top + tall * (1.0 - engine::fade(n * 100, 2400)))
            })
            .collect();
        let corner = if edge == Edge::Start {
            left
        } else {
            left + wide
        };
        p = p.begin_path().move_to(corner, top);
        for &(x, y) in &points {
            p = p.line_to(x, y);
        }
        p = p
            .close_path()
            .fill_color(c::DEEP.with_alpha(0x80).to_hsla())
            .fill()
            .begin_path()
            .move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            p = p.line_to(x, y);
        }
        p = p
            .stroke_color(c::WHITE.with_alpha(0xB0).to_hsla())
            .line_width(px(1.5))
            .stroke();
    }
    p
}

/// The part of a clip's waveform that is seen, drawn again only when something about it changed.
#[allow(clippy::too_many_arguments)]
fn draw_wave(
    p: Painter,
    e: &AudioEditor,
    project: &Project,
    clip: &Clip,
    color: u8,
    sound: &Sound,
    (left, wide, top, tall): (f32, f32, f32, f32),
    room: f32,
) -> Painter {
    let (from, to) = (left.max(0.0), (left + wide).min(room));
    let scale = f64::from(e.timeline.scale);
    let pixels = |v: f32| (f64::from(v.max(0.0)) * scale).round() as usize;
    let (width, height) = (pixels(to - from), pixels(tall));
    if width == 0 || height < 8 {
        return p;
    }
    let zoom = e.timeline.view.zoom;
    // Counted from the clip's start, so moving it needs no other picture.
    let still = Clip {
        start: Time::ZERO,
        ..clip.clone()
    };
    let view = waveform::View {
        from: Time::from_seconds(f64::from(from - left) / zoom),
        zoom: zoom * scale,
        width,
        height,
    };
    let frames = sound.frames();
    let mut waves = e.timeline.waves.borrow_mut();
    if !waves.get(&clip.id).is_some_and(|w| {
        w.clip == still && w.view == view && w.color == color && w.frames == frames
    }) {
        let of = |c: Rgba8, alpha| [c.r, c.g, c.b, alpha];
        let wave = wave_color(color);
        let picture = waveform::draw(
            project,
            &still,
            sound,
            view,
            Colors {
                peak: of(wave, 0x98),
                body: of(wave, 0xFF),
                over: of(RED, 0xFF),
            },
        );
        waves.insert(
            clip.id,
            Wave {
                clip: still,
                view,
                color,
                frames,
                image: ImageSrc::rgba(width as u32, height as u32, picture),
            },
        );
    }
    match waves.get(&clip.id) {
        Some(wave) => p.draw_image_src(&wave.image, rect(from, top, to - from, tall)),
        None => p,
    }
}

/// The whole project in one line, with the part that the tracks show.
fn overview(h: Handle) -> View {
    let surface = view().test_id("overview").flex_1().min_w(px(0.0)).child(
        canvas(move || {
            h.see(|e| {
                e.settle_view();
                draw_overview(e, h.t)
            })
        })
        .absolute()
        .inset(px(0.0))
        .pointer_events(PointerEvents::None),
    );
    let surface = dragging(
        surface,
        move |at, _| h.run(|e| e.overview_down(at.0)),
        move |at| h.run(|e| e.timeline_move((at.0, 0.0))),
        move || h.run(AudioEditor::timeline_up),
    );
    view()
        .flex_row()
        .flex_shrink_0()
        .h(px(OVERVIEW_HEIGHT))
        .pl(px(HEAD_WIDTH))
        .bg(RULER.to_hsla())
        .border_t_1()
        .border_color(c::GUTTER.to_hsla())
        .child(surface)
}

fn draw_overview(e: &AudioEditor, theme: ShareXTheme) -> Painter {
    let (project, width, height) = (e.project(), e.timeline.size.0, OVERVIEW_HEIGHT - 1.0);
    let seconds = e.overview_seconds();
    let x = |time: Time| (time.seconds() / seconds * f64::from(width)) as f32;
    let line = (height - 6.0) / project.tracks.len().max(1) as f32;
    let mut p = Painter::new();
    for (n, track) in project.tracks.iter().enumerate() {
        for clip in &track.clips {
            let (from, to) = (x(clip.start), x(clip.end()));
            p = p.fill_color(track_color(track.color).to_hsla()).fill_rect(
                from,
                3.0 + n as f32 * line,
                (to - from - 0.5).max(1.0),
                (line - 1.0).max(1.0),
            );
        }
    }
    let palette = theme.palette();
    p = p.fill_color(palette.accent_icon.to_hsla()).fill_rect(
        x(e.player.position()) - 0.5,
        0.0,
        1.0,
        height,
    );
    let (left, wide) = e.overview_window();
    let frame = rect(left + 0.5, 1.5, wide.max(10.0) - 1.0, height - 3.0);
    p.begin_path()
        .round_rect(frame, px(3.0))
        .fill_color(palette.text.with_alpha(0x18).to_hsla())
        .fill()
        .stroke_color(palette.text.with_alpha(0x70).to_hsla())
        .line_width(px(1.0))
        .stroke()
}

impl AudioEditor {
    /// The pointer over the tracks, for what it is over or drags.
    pub(crate) fn cursor(&self) -> Cursor {
        match (&self.timeline.drag, self.timeline.hover) {
            (Some(Drag::Edge { .. } | Drag::Fade { .. }), _) => Cursor::EwResize,
            (Some(Drag::Clips { .. }), _) => Cursor::Grabbing,
            (Some(Drag::Range { .. }), _) => Cursor::Text,
            (Some(_), _) => Cursor::Default,
            (None, Some(Hit::Clip { part, .. })) => match part {
                Part::Name => Cursor::Grab,
                Part::Body => Cursor::Text,
                Part::Edge(_) | Part::Fade(_) => Cursor::EwResize,
            },
            (None, Some(Hit::Track(_))) => Cursor::Text,
            (None, _) => Cursor::Default,
        }
    }
}
