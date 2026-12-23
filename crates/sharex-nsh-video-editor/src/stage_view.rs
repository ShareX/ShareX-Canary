//! The stage as it is drawn, and the transport under it.

use nsh_core::element::{View, pixel_ratio};
use nsh_core::geometry::{Bounds, Points, bounds, point, px, size};
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{tools as t, tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::time::format_time;

use crate::editor::VideoEditor;
use crate::panels::TRANSPORT_HEIGHT;
use crate::stage::{HANDLE, Handles, Outline, outline};
use crate::ui::{Handle, Tool, dragging, icon, label, slider, text_button};

const SHADE: Rgba8 = Rgba8 { r: 0, g: 0, b: 0, a: 0x80 };

/// Where a picture of `canvas` pixels is in a room, on whole pixels of the screen, and how many of those it has.
fn fitted(room: (f64, f64), canvas: (u32, u32), scale: f64) -> (Bounds<Points>, (u32, u32)) {
    let canvas = (f64::from(canvas.0.max(1)), f64::from(canvas.1.max(1)));
    let fit = (room.0 / canvas.0).min(room.1 / canvas.1).max(0.0);
    let device = |v: f64| (v * fit * scale + 0.01).floor().max(2.0);
    let (w, h) = (device(canvas.0), device(canvas.1));
    let origin = |room: f64, size: f64| px((((room - size / scale) / 2.0 * scale).round() / scale) as f32);
    let at = point(origin(room.0, w), origin(room.1, h));
    (bounds(at, size(px((w / scale) as f32), px((h / scale) as f32))), (w as u32, h as u32))
}

pub(crate) fn stage(h: Handle) -> View {
    let room = signal((0.0f64, 0.0f64));
    let area = h.memo(move |e| {
        let canvas = &e.project().canvas;
        fitted(room.get(), (canvas.width, canvas.height), f64::from(pixel_ratio()).max(0.5))
    });
    effect(move || {
        let (at, pixels) = area.get();
        h.edit(|e| {
            e.stage.area = (f64::from(at.size.width.0), f64::from(at.size.height.0));
            if room.get_untracked().0 > 0.0 {
                e.player.set_size(pixels);
            }
        });
    });
    // What the player shows follows the selection and the pointer.
    effect(move || {
        h.see(|e| {
            let (bypass, peeked) = (e.bypassed(), e.peeked());
            e.player.set_bypass(bypass);
            e.player.peek(peeked);
        });
    });
    let picture = move || {
        let (at, _) = area.get();
        view()
            .absolute()
            .left(at.origin.x)
            .top(at.origin.y)
            .w(at.size.width)
            .h(at.size.height)
    };
    let state = h.memo(|e| (e.project().is_empty(), e.player.error()));
    view()
        .test_id("stage")
        .flex_1()
        .min_h(px(0.0))
        .bg(c::DEEP.to_hsla())
        .child(
            view()
                .absolute()
                .inset(px(12.0))
                .on_layout(move |b: &Bounds<Points>| room.set((f64::from(b.size.width.0), f64::from(b.size.height.0))))
                .child(dynamic(move || {
                    let (empty, failed) = state.get();
                    if empty || failed.is_some() {
                        return notice(h, failed);
                    }
                    view().absolute().inset(px(0.0)).child(dynamic(move || surface(h, picture())))
                })),
        )
}

/// The picture with its handles, which can be dragged.
fn surface(h: Handle, over: View) -> View {
    let at = |p: (f32, f32)| (f64::from(p.0), f64::from(p.1));
    let pointer = signal(None::<(f64, f64)>);
    let cursor = h.memo(move |e| pointer.get().map_or(Cursor::Default, |at| cursor(e, at)));
    let over = over
        .test_id("stage-picture")
        .cursor(move || cursor.get())
        .on_mouse_move(move |e: &MouseEvent| pointer.set(Some((f64::from(e.position.x.0), f64::from(e.position.y.0)))))
        .on_mouse_leave(move |_: &MouseEvent| pointer.set(None))
        .child(
            canvas(move || h.see(|e| draw(e, h.t)))
                .absolute()
                .inset(px(0.0))
                .pointer_events(PointerEvents::None),
        );
    dragging(
        over,
        move |p, _| {
            h.root.focus();
            h.run(|e| e.stage_down(at(p), e.stage.area));
        },
        move |p| h.run(|e| e.stage_drag(at(p), e.stage.area)),
        move || h.run(VideoEditor::stage_up),
    )
}

/// What the pointer turns into over a handle.
fn cursor(e: &VideoEditor, at: (f64, f64)) -> Cursor {
    let near = |p: (f64, f64)| (p.0 - at.0).hypot(p.1 - at.1) <= f64::from(HANDLE) * 2.0;
    let Some(o) = e.staged(e.stage.area).filter(|_| !e.player.is_playing()).map(|s| outline(&s, e.stage.area)) else { return Cursor::Default };
    if o.turn.is_some_and(near) || o.ends.is_some_and(|ends| ends.into_iter().any(near)) {
        return Cursor::Pointer;
    }
    match o.corners.into_iter().find(|&corner| near(corner)).filter(|_| o.ends.is_none()) {
        Some(p) if (p.0 - o.middle.0) * (p.1 - o.middle.1) >= 0.0 => Cursor::NwseResize,
        Some(_) => Cursor::NeswResize,
        None => Cursor::Default,
    }
}

fn draw(e: &mut VideoEditor, theme: ShareXTheme) -> Painter {
    let (w, h) = (e.stage.area.0 as f32, e.stage.area.1 as f32);
    let whole = bounds(point(px(0.0), px(0.0)), size(px(w), px(h)));
    let mut p = Painter::new().fill_color(Rgba8::rgb(0).to_hsla()).fill_rect(0.0, 0.0, w, h);
    if let Some((picture, _)) = &e.picture {
        p = p.draw_image_src(picture, whole);
    }
    p = p.fill_color(theme.accent());
    if let Some(x) = e.stage.guides.0 {
        p = p.fill_rect((x as f32 * w).round(), 0.0, 1.0, h);
    }
    if let Some(y) = e.stage.guides.1 {
        p = p.fill_rect(0.0, (y as f32 * h).round(), w, 1.0);
    }
    let Some(staged) = e.staged(e.stage.area).filter(|_| !e.player.is_playing()) else { return p };
    let o = outline(&staged, e.stage.area);
    p = p.save().begin_path().rect(whole).clip();
    if staged.handles == Handles::Frame {
        p = around(p, &o, (w, h));
    }
    let xy = |q: (f64, f64)| (q.0 as f32, q.1 as f32);
    let path = |mut p: Painter| {
        p = p.begin_path();
        if let Some([a, b]) = o.ends.map(|ends| ends.map(xy)) {
            return p.move_to(a.0, a.1).line_to(b.0, b.1);
        }
        for (n, (x, y)) in o.corners.map(xy).into_iter().enumerate() {
            p = if n == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
        }
        p = p.close_path();
        if let Some(turn) = o.turn {
            let (top, turn) = (xy(((o.corners[0].0 + o.corners[1].0) / 2.0, (o.corners[0].1 + o.corners[1].1) / 2.0)), xy(turn));
            p = p.move_to(top.0, top.1).line_to(turn.0, turn.1);
        }
        p
    };
    p = path(p.stroke_color(SHADE.to_hsla()).line_width(px(3.0))).stroke();
    p = path(p.stroke_color(theme.accent()).line_width(px(1.5))).stroke();
    let handle = |p: Painter, at: (f64, f64), round: f32| {
        let (x, y) = xy(at);
        // Kept on the stage, where it can be reached.
        let keep = |v: f32, most: f32| v.clamp(HANDLE, (most - HANDLE).max(HANDLE)) - HANDLE;
        let place = bounds(point(px(keep(x, w)), px(keep(y, h))), size(px(HANDLE * 2.0), px(HANDLE * 2.0)));
        p.begin_path().round_rect(place, px(round)).fill_color(c::WHITE.to_hsla()).fill().stroke_color(theme.accent()).line_width(px(1.5)).stroke()
    };
    match o.ends {
        Some(ends) => p = ends.into_iter().fold(p, |p, at| handle(p, at, HANDLE)),
        None => p = o.corners.into_iter().fold(p, |p, at| handle(p, at, 2.0)),
    }
    if let Some(turn) = o.turn {
        p = handle(p, turn, HANDLE);
    }
    p.restore()
}

/// Darkens what the frame of a zoom leaves out.
fn around(p: Painter, o: &Outline, (w, h): (f32, f32)) -> Painter {
    let (left, top) = (o.corners[0].0 as f32, o.corners[0].1 as f32);
    let (right, bottom) = (o.corners[2].0 as f32, o.corners[2].1 as f32);
    p.fill_color(SHADE.to_hsla())
        .fill_rect(0.0, 0.0, w, top.max(0.0))
        .fill_rect(0.0, bottom, w, (h - bottom).max(0.0))
        .fill_rect(0.0, top, left.max(0.0), bottom - top)
        .fill_rect(right, top, (w - right).max(0.0), bottom - top)
}

/// In place of the picture: how to begin, or why it can't be shown.
fn notice(h: Handle, failed: Option<String>) -> View {
    let empty = failed.is_none();
    let message = failed.map_or_else(|| tr(v::StageEmpty).to_owned(), |error| tr(v::PreviewFailed).replace("{0}", &error));
    let all = view()
        .absolute()
        .inset(px(0.0))
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(icon(if empty { i::CLAPPERBOARD } else { i::WARNING }, 36.0, c::TEXT_DIM))
        .child(view().max_w(px(420.0)).child(text(message).text_size(px(12.0)).text_center().text_color(c::TEXT_DIM.to_hsla())));
    if empty { all.child(text_button(h, tr(v::ImportMedia), true, |_| true, VideoEditor::browse_media)) } else { all }
}

/// The clock and the buttons under the stage.
pub(crate) fn transport(h: Handle) -> View {
    let any = |e: &mut VideoEditor| !e.project().is_empty();
    let clock = h.memo(|e| format_time(e.player.position()));
    let length = h.memo(|e| format_time(e.project().duration()));
    let playing = h.memo(|e| e.player.is_playing());
    let muted = h.memo(|e| e.volume() <= 0.0);
    let clock = view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .pl(px(12.0))
        .child(text(move || SharedString::from(clock.get())).text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(c::WHITE.to_hsla()))
        .child(label("/", c::TEXT_DIM))
        .child(label(move || SharedString::from(length.get()), c::TEXT_DIM));
    let buttons = view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(Tool::new(i::ARROW_LEFT_TO_LINE, tr(v::GoToStart)).build(h, any, |e| e.seek(sharex_video_editor::time::Time(0))))
        .child(Tool::new(i::STEP_BACK, tr(t::AnimatedGifTrimmer_PreviousFrame)).build(h, any, |e| e.step(-1)))
        .child(dynamic(move || {
            let (key, tip) = if playing.get() { (i::PAUSE, tr(t::AnimatedGifTrimmer_Pause)) } else { (i::PLAY, tr(t::AnimatedGifTrimmer_Play)) };
            Tool::new(key, tip).size(36.0, 28.0, 20.0).build(h, any, VideoEditor::toggle_play)
        }))
        .child(Tool::new(i::STEP_FORWARD, tr(t::AnimatedGifTrimmer_NextFrame)).build(h, any, |e| e.step(1)))
        .child(Tool::new(i::ARROW_RIGHT_TO_LINE, tr(v::GoToEnd)).build(h, any, |e| e.seek(e.project().duration())));
    let volume = h.memo(|e| e.volume());
    let sound = view()
        .flex_1()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .pr(px(12.0))
        .child(dynamic(move || {
            let (key, tip) = if muted.get() { (i::MUTE, tr(t::VideoPlayer_Unmute)) } else { (i::VOLUME, tr(t::VideoPlayer_Mute)) };
            Tool::new(key, tip).build(h, |_| true, VideoEditor::toggle_mute)
        }))
        .child(view().w(px(84.0)).child(slider(h, tr(v::PreviewVolume), (0.0, 1.0), 0.01, move || f64::from(volume.get()), |e, v| e.set_volume(v as f32, false), |_| ())));
    view().flex_row().flex_shrink_0().items_center().h(px(TRANSPORT_HEIGHT)).bg(c::CHROME.to_hsla()).child(clock).child(buttons).child(sound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_is_on_whole_pixels_of_the_screen() {
        let (at, pixels) = fitted((1000.0, 500.0), (1920, 1080), 1.5);
        assert_eq!(pixels, (1333, 750));
        assert!((at.size.height.0 - 500.0).abs() < 0.01 && at.origin.y.0 == 0.0);
        assert!((at.origin.x.0 * 1.5).fract().abs() < 0.01);
        // A tall canvas has bars at its sides.
        let (at, _) = fitted((1000.0, 500.0), (1080, 1920), 1.0);
        assert!(at.origin.x.0 > 300.0);
    }
}
