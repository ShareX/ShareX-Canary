//! The waveform as it is drawn: the ruler, the sound, the part to keep between its handles, and the playhead.

use nsh_core::element::{View, canvas};
use nsh_core::geometry::{Bounds, Points, px};
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{audio_editor as a, tools as t, tr, video_editor as v};
use sharex_nsh_media_ui::controls::{dragging, icon, place, text_button};
use sharex_nsh_media_ui::timeline::{Levels, RULER, RULER_HEIGHT, notches, playhead, rect, ruler, write};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::edit::Edge;
use sharex_video_editor::model::Clip;
use sharex_video_editor::time::{Time, format_time};

use crate::editor::{AudioEditor, Handle};
use crate::wave::{GRIP, HANDLE, Hold, PAD};

/// Behind the part to keep, and the sound around it.
const PART: Rgba8 = Rgba8::rgb(0x2D2D2D);
const AROUND: Rgba8 = c::TEXT_DISABLED.with_alpha(0x90);

/// The waveform, or how to begin when nothing is open.
pub(crate) fn wave(h: Handle) -> View {
    let (open, broken) = h.edit(|e| (e.has_sound(), e.has_sound() && e.is_broken()));
    let around = view().relative().flex_1().min_h(px(0.0)).bg(c::DEEP.to_hsla());
    if !open {
        return around.child(notice(i::AUDIO, tr(a::Empty)).test_id("audio-empty").child(text_button(h, tr(t::VideoEditor_Open), true, |_| true, AudioEditor::browse)));
    }
    let surface = surface(h);
    if broken { around.child(surface).child(notice(i::WARNING, tr(v::MissingFile)).pointer_events(PointerEvents::None)) } else { around.child(surface) }
}

fn notice(sign: &'static str, message: &'static str) -> View {
    view()
        .absolute()
        .inset(px(0.0))
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(icon(sign, 36.0, c::TEXT_DIM))
        .child(view().max_w(px(420.0)).child(text(message).text_size(px(12.0)).text_center().text_color(c::TEXT_DIM.to_hsla())))
}

fn surface(h: Handle) -> View {
    let over = signal(Hold::Playhead);
    let surface = view()
        .test_id("wave")
        .size_full()
        .overflow_hidden()
        .cursor(move || match over.get() {
            Hold::Playhead => Cursor::Default,
            Hold::Edge(..) => Cursor::EwResize,
            Hold::Part(_) => Cursor::Grab,
        })
        .on_layout(move |b: &Bounds<Points>| {
            let size = (b.size.width.0, b.size.height.0);
            let changed = h.edit(|e| {
                if e.wave.size == size {
                    return false;
                }
                let fitted = e.wave.size.0 > 0.0 && (e.wave.view.zoom - e.furthest()).abs() < 1e-6;
                e.wave.size = size;
                if fitted {
                    e.fit();
                }
                true
            });
            if changed {
                h.run(|_| ());
            }
        })
        .on_mouse_move(move |e: &MouseEvent| {
            let at = place(e.position);
            let (held, new) = h.edit(|e| (e.wave.hold.is_some(), e.hold_at(at)));
            if !held && std::mem::discriminant(&over.get_untracked()) != std::mem::discriminant(&new) {
                over.set(new);
            }
        })
        .on_mouse_leave(move |_: &MouseEvent| over.set(Hold::Playhead))
        .on_wheel(move |e: &WheelEvent| {
            let (x, turned, command) = (e.position.x.0, notches(e), e.modifiers.ctrl || e.modifiers.cmd);
            h.run(|e| e.wheel(x, turned, command));
        })
        .child(
            canvas(move || {
                h.see(|e| {
                    e.settle();
                    draw(e, h.t)
                })
            })
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None),
        );
    dragging(
        surface,
        move |at, _| {
            h.root.focus();
            h.run(|e| e.wave_down(at));
        },
        move |at| h.run(|e| e.wave_drag(at)),
        move || h.run(AudioEditor::wave_up),
    )
}

fn draw(e: &AudioEditor, theme: ShareXTheme) -> Painter {
    let mut p = Painter::new();
    let Some(clip) = e.clip() else { return p };
    let ((width, height), view, wide) = (e.wave.size, e.wave.view, e.wave.width());
    let accent = theme.palette().accent_icon;
    p = p.fill_color(RULER.to_hsla()).fill_rect(0.0, 0.0, width, RULER_HEIGHT).save().translate(PAD, 0.0);
    p = ruler(p, e.project().canvas.rate, &view, wide);
    // From the ruler down, with some room at the bottom.
    let (top, tall) = (RULER_HEIGHT, height - RULER_HEIGHT);
    let (from, to) = (view.x(clip.start), view.x(clip.end()));
    p = p.save().begin_path().rect(rect(0.0, top, wide, tall)).clip();
    p = p.fill_color(PART.to_hsla()).fill_rect(from, top, to - from, tall);
    let inner = (tall - GRIP - 16.0).max(1.0);
    let line = top + GRIP + 8.0 + inner / 2.0;
    if let Some(levels) = &e.levels {
        for (shown, color) in [((0.0, from.min(wide)), AROUND), ((from.max(0.0), to.min(wide)), accent), ((to.max(0.0), wide), AROUND)] {
            if shown.1 <= shown.0 {
                continue;
            }
            let bars = Levels { levels, left: view.x(Time::ZERO), zoom: view.zoom, shown, line, height: inner, above: 0.5 };
            // Cut where the part ends, not where a bar does.
            p = p.save().begin_path().rect(rect(shown.0, top, shown.1 - shown.0, tall)).clip();
            p = bars.paint(p, color, |time| time, |time| gain(clip, time)).restore();
        }
    }
    p = p.restore();
    p = part_frame(p, e, (from, to), (top, tall), accent);
    playhead(p, view.x(e.player.position()), (wide, height), c::WHITE).restore()
}

/// How loud the sound is at a time, as far as it can be shown.
fn gain(clip: &Clip, time: Time) -> f64 {
    let sound = &clip.sound;
    if time < clip.start || time > clip.end() {
        return sound.volume;
    }
    let ramp = |passed: Time, fade: Time| if passed < fade { (passed.seconds() / fade.seconds() * std::f64::consts::FRAC_PI_2).sin() } else { 1.0 };
    sound.volume * ramp(time - clip.start, sound.fade_in) * ramp(clip.end() - time, sound.fade_out)
}

/// The bar over the part, with how long it is, and a handle at each end.
fn part_frame(mut p: Painter, e: &AudioEditor, (from, to): (f32, f32), (top, tall): (f32, f32), accent: Rgba8) -> Painter {
    let wide = e.wave.width();
    let shown = (from.max(0.0), to.min(wide));
    if shown.1 > shown.0 {
        p = p.fill_color(accent.with_alpha(0x38).to_hsla()).fill_rect(shown.0, top, shown.1 - shown.0, GRIP);
        p = p.fill_color(accent.to_hsla()).fill_rect(shown.0, top + tall - 2.0, shown.1 - shown.0, 2.0);
        let length = format_time(e.length());
        if shown.1 - shown.0 > 64.0 {
            p = write(p, &length, (shown.0 + 7.0, top), GRIP, 11.0, 600, c::WHITE);
        }
    }
    for (edge, x) in [(Edge::Start, from), (Edge::End, to)] {
        // Also where the room beside the sound shows it.
        if !(-1.0..=wide + 1.0).contains(&x) {
            continue;
        }
        let left = if edge == Edge::Start { x - HANDLE } else { x };
        p = p.begin_path().round_rect(rect(left, top, HANDLE, tall), px(3.0)).fill_color(accent.to_hsla()).fill();
        let middle = top + tall / 2.0;
        p = p.fill_color(c::GUTTER.with_alpha(0xB0).to_hsla()).fill_rect(left + HANDLE / 2.0 - 2.5, middle - 9.0, 1.5, 18.0).fill_rect(left + HANDLE / 2.0 + 1.0, middle - 9.0, 1.5, 18.0);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_video_editor::model::{Id, Media, MediaKind, Project};

    #[test]
    fn a_fade_shows_only_in_the_part() {
        let s = Time::from_seconds;
        let media = Media { id: Id(0), path: "a.m4a".into(), kind: MediaKind::Audio, width: 0, height: 0, duration: s(60.0), rate: None, has_audio: true, pointer: None };
        let mut p = Project::of_sound(media).unwrap();
        p.set_sound_range(s(10.0), s(20.0));
        let mut clip = p.sound_clip().unwrap().clone();
        (clip.sound.fade_in, clip.sound.fade_out, clip.sound.volume) = (s(2.0), s(4.0), 0.5);
        let at = |time| (gain(&clip, s(time)) * 1000.0).round() / 1000.0;
        assert_eq!([at(5.0), at(10.0), at(11.0), at(14.0), at(18.0), at(20.0), at(25.0)], [0.5, 0.0, 0.354, 0.5, 0.354, 0.0, 0.5]);
    }
}
