//! What is at the left of each track: its name, its switches, its volume and its balance.

use std::time::{Duration, Instant};

use nsh_core::element::View;
use nsh_core::element::desktop::MenuItem;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_audio_editor::model::{Id, Project, Track, VOLUMES};
use sharex_icons::{app as i, audio_editor as ai};
use sharex_l10n::{
    audio_editor as a, history as hi, main as mn, tools as t, tr, video_editor as v,
};
use sharex_nsh_media_ui::controls::{Tool, icon, label, slider, text_button};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::colors as c;

use crate::deck::record_button;
use crate::editor::{AudioEditor, Handle};
use crate::layout::{self, HEAD_WIDTH, RULER_HEIGHT};
use crate::timeline::track_color;

/// The loudest that a track and the project go.
pub(crate) const LOUDEST: f64 = 12.0;
/// From this height on there is room for the balance.
const TALL: f32 = 78.0;

pub(crate) fn decibels(volume: f64) -> String {
    let number = if volume <= VOLUMES.0 {
        "-∞".to_owned()
    } else {
        format!("{:.1}", (volume * 10.0).round() / 10.0 + 0.0)
    };
    tr(a::Decibels).replace("{0}", &number)
}

pub(crate) fn balance(pan: f64) -> String {
    format!("{:.0}%", (pan * 100.0).round() + 0.0)
}

/// What can be done with the track `id`.
pub(crate) fn track_entries(h: Handle, id: Id) -> Vec<MenuItem> {
    let place = h.edit(|e| {
        (
            e.project().tracks.iter().position(|t| t.id == id),
            e.project().tracks.len(),
        )
    });
    let (n, any) = (place.0.unwrap_or(0), place.0.is_some());
    let item = |key, enabled: bool, act: fn(&mut AudioEditor, Id)| {
        MenuItem::new(tr(key))
            .disabled(!enabled)
            .on_select(move || h.run(|e| act(e, id)))
    };
    vec![
        item(hi::HistoryWindow_Rename, any, |e, id| e.rename_track(id)),
        item(a::DuplicateTrack, any, |e, id| {
            e.track = e.edit(|p| p.duplicate_track(id)).or(e.track);
        }),
        item(mn::HotkeySettingsWindow_MoveUp, any && n > 0, |e, id| {
            e.edit(|p| p.move_track(id, -1))
        }),
        item(
            mn::HotkeySettingsWindow_MoveDown,
            any && n + 1 < place.1,
            |e, id| e.edit(|p| p.move_track(id, 1)),
        ),
        MenuItem::separator(),
        item(a::RemoveTrack, any, |e, id| {
            e.edit(|p| p.remove_track(id));
        }),
    ]
}

/// The heads of the tracks, which scroll with them.
pub(crate) fn heads(h: Handle, wheel: fn(Handle, &WheelEvent, f32, bool)) -> View {
    let place = h.memo(|e| {
        e.settle_view();
        (e.timeline.view.scroll_y, e.timeline.height)
    });
    let list = h.region(move |h| {
        let project = h.edit(|e| e.project().clone());
        let mut all = view()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .h(px(0.0))
            .top(move || px(-place.get().0));
        for (n, track) in project.tracks.iter().enumerate() {
            all = all.child(head(h, &project, track, n, move || place.get().1));
        }
        all
    });
    view()
        .w(px(HEAD_WIDTH))
        .flex_shrink_0()
        .flex_col()
        .bg(c::DEEP.to_hsla())
        .border_r_1()
        .border_color(c::GUTTER.to_hsla())
        .child(
            view()
                .h(px(RULER_HEIGHT))
                .flex_shrink_0()
                .flex_row()
                .items_center()
                .justify_end()
                .px(px(4.0))
                .bg(c::CHROME.to_hsla())
                .child(
                    Tool::new(i::PLUS, tr(a::AddTrack))
                        .size(24.0, 22.0, 13.0)
                        .build(h, |_| true, AudioEditor::add_track),
                ),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .on_wheel(move |e: &WheelEvent| wheel(h, e, 0.0, true))
                .child(list),
        )
}

fn head(
    h: Handle,
    project: &Project,
    track: &Track,
    n: usize,
    height: impl Fn() -> f32 + Copy + 'static,
) -> View {
    let id = track.id;
    let heard = project.is_heard(track);
    let current = h.memo(move |e| e.track == Some(id));
    let switch = |key, tip, on: bool, set: fn(&mut Track)| {
        Tool::new(key, tip).size(22.0, 20.0, 13.0).active(
            h,
            |_| true,
            move |_| on,
            move |e| e.change_track(id, set),
        )
    };
    let (mute_icon, mute_tip) = if track.muted {
        (i::MUTE, tr(t::VideoPlayer_Unmute))
    } else {
        (i::VOLUME, tr(t::VideoPlayer_Mute))
    };
    let mut first = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(name(h, track, heard, current));
    if track.effects.iter().any(|e| e.on) {
        first = first.child(icon(i::SLIDERS, 12.0, h.t.palette().accent_icon));
    }
    first = first
        .child(switch(mute_icon, mute_tip, track.muted, |t| {
            t.muted = !t.muted
        }))
        .child(switch(ai::SOLO, tr(a::Solo), track.solo, |t| {
            t.solo = !t.solo
        }));
    let volume = mix_row(
        h,
        id,
        i::VOLUME,
        tr(v::Volume),
        (VOLUMES.0, LOUDEST),
        0.5,
        |t| &mut t.volume,
        decibels,
    );
    let pan = mix_row(
        h,
        id,
        i::MOVE_HORIZONTAL,
        tr(a::Balance),
        (-1.0, 1.0),
        0.05,
        |t| &mut t.pan,
        balance,
    );
    view()
        .test_id(&format!("track-{}", id.0))
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .top(move || px(layout::top(n, height())))
        .h(move || px(height()))
        .overflow_hidden()
        .flex_row()
        .bg(move || {
            if current.get() {
                c::HOVER.to_hsla()
            } else {
                c::CHROME.to_hsla()
            }
        })
        .on_press_down(move || {
            h.run(|e| {
                e.rebuild |= e.track != Some(id);
                e.track = Some(id);
            });
        })
        .on_context_menu(move |_: &ContextMenuEvent| {
            h.run(|e| {
                e.rebuild |= e.track != Some(id);
                e.track = Some(id);
            });
            h.popup(track_entries(h, id));
        })
        .child(
            view()
                .w(px(4.0))
                .h_full()
                .flex_shrink_0()
                .bg(track_color(track.color).to_hsla()),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_col()
                .pt(px(4.0))
                .pl(px(7.0))
                .pr(px(5.0))
                .gap(px(3.0))
                .child(first)
                .child(volume)
                .child(
                    view()
                        .h(move || px(if height() >= TALL { 18.0 } else { 0.0 }))
                        .overflow_hidden()
                        .child(pan),
                ),
        )
}

/// The track's name, or the box to change it in.
fn name(h: Handle, track: &Track, heard: bool, current: Memo<bool>) -> View {
    let (id, start) = (
        track.id,
        h.edit(|e| {
            (
                e.numbered_name(track),
                e.track_name(track),
                e.renaming == Some(track.id),
            )
        }),
    );
    let place = view().flex_1().min_w(px(0.0)).h(px(20.0)).justify_center();
    let twice = double_press();
    if !start.2 {
        return place.child(
            nsh_base::button()
                .accessibility_label(start.0.clone())
                .on_press(move || {
                    let twice = twice();
                    h.run(|e| {
                        e.rebuild |= e.track != Some(id);
                        e.track = Some(id);
                        if twice {
                            e.rename_track(id);
                        }
                    });
                })
                .justify_start()
                .child(
                    label(start.0, c::TEXT)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if !heard {
                                c::TEXT_DISABLED.to_hsla()
                            } else if current.get() {
                                c::WHITE.to_hsla()
                            } else {
                                c::TEXT.to_hsla()
                            }
                        }),
                ),
        );
    }
    let typed = signal(start.1);
    let done = move || h.run(|e| e.finish_rename(Some(typed.get_untracked())));
    place.child(
        nsh_core::element::input()
            .test_id("rename-track")
            .label(tr(hi::HistoryWindow_Rename))
            .value(move || typed.get())
            .on_change(move |v: &str| typed.set(v.to_owned()))
            .auto_focus(true)
            .select_text_on_focus(true)
            .on_key_down(move |e: &KeyEvent| match e.key.as_str() {
                "Enter" => done(),
                "Escape" => h.run(|e| e.finish_rename(None)),
                _ => {}
            })
            .on_focus(move || h.typing.set(true))
            .on_blur(move || {
                h.typing.set(false);
                done();
            })
            .w_full()
            .h(px(20.0))
            .px(px(4.0))
            .bg(c::FIELD.to_hsla())
            .border_1()
            .border_color(move || h.t.accent())
            .text_color(c::WHITE.to_hsla()),
    )
}

/// Says of each press whether it is the second of a double click.
fn double_press() -> impl Fn() -> bool + Copy + 'static {
    let last = signal(None::<Instant>);
    move || {
        let now = Instant::now();
        let twice = last
            .get_untracked()
            .is_some_and(|before| now - before < Duration::from_millis(400));
        last.set((!twice).then_some(now));
        twice
    }
}

/// A slider of the track; a double click on its sign puts it back in the middle.
#[allow(clippy::too_many_arguments)]
fn mix_row(
    h: Handle,
    id: Id,
    sign: &'static str,
    tip: &'static str,
    range: (f64, f64),
    step: f64,
    value: fn(&mut Track) -> &mut f64,
    show: fn(f64) -> String,
) -> View {
    let set = move |e: &mut AudioEditor, to: f64| {
        e.edit_open(&format!("ae-head-{tip}-{}", id.0), |p| {
            if let Some(track) = p.track_mut(id) {
                *value(track) = to;
            }
        });
    };
    let twice = double_press();
    let now = h.memo(move |e| {
        e.project()
            .track(id)
            .map_or(0.0, |t| *value(&mut t.clone()))
    });
    view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(
            nsh_base::button()
                .accessibility_label(format!("{tip}: 0"))
                .on_press(move || {
                    if twice() {
                        h.run(|e| {
                            set(e, 0.0);
                            e.finish_edit();
                        });
                    }
                })
                .child(icon(sign, 12.0, c::TEXT_DIM)),
        )
        .child(view().flex_1().min_w(px(0.0)).child(slider(
            h,
            tip,
            range,
            step,
            move || now.get(),
            set,
            |h| h.run(AudioEditor::finish_edit),
        )))
        .child(view().w(px(50.0)).items_end().child(
            label(move || SharedString::from(show(now.get())), c::TEXT_DIM).text_size(px(11.0)),
        ))
}

/// What to do first, while there is nothing in the project.
pub(crate) fn start(h: Handle) -> View {
    view()
        .test_id("start")
        .size_full()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.0))
        .child(icon(i::AUDIO, 44.0, c::TEXT_DIM))
        .child(
            view().max_w(px(460.0)).child(
                text(tr(a::StartHint))
                    .text_size(px(13.0))
                    .text_center()
                    .text_color(c::TEXT_DIM.to_hsla()),
            ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(text_button(
                    h,
                    tr(a::AddAudio),
                    true,
                    |e| !e.is_importing(),
                    AudioEditor::browse_audio,
                ))
                .child(record_button(h)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_and_balances_read_well() {
        assert_eq!(
            [-60.0, -0.04, 3.0, -12.25].map(decibels),
            ["-∞ dB", "0.0 dB", "3.0 dB", "-12.3 dB"]
        );
        assert_eq!([-1.0, -0.001, 0.25].map(balance), ["-100%", "0%", "25%"]);
    }
}
