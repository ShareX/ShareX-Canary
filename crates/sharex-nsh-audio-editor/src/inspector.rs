//! The properties at the right: of what is selected, the ringtone, the track and the project.

use nsh_core::element::View;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_audio_editor::edit::{Selection, Target};
use sharex_audio_editor::model::{Clip, Id, PITCHES, RATES, SPEEDS, VOLUMES};
use sharex_audio_editor::time::Time;
use sharex_icons::app as i;
use sharex_l10n::{
    audio_editor as a, image_effects as fx, photo_editor as ph, tools as t, tr, video_editor as v,
};
use sharex_nsh_media_ui::controls::{
    Tool, check_row, choice, label, panel_strip, row, scrolled, section, slide,
};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::colors as c;

use crate::chrome::color_squares;
use crate::editor::{AudioEditor, Handle};
use crate::effects_panel::{add_effect_button, effect_rows, hint, seconds_text};
use crate::heads::{LOUDEST, balance, decibels};
use crate::layout::exact_time;
use crate::ringtone::ringtone_section;

const WIDTH: f32 = 288.0;

pub(crate) fn inspector(h: Handle) -> View {
    let cards = h.region(|h| {
        let (selection, in_range, track) = h.edit(|e| {
            (
                e.selection.clone(),
                e.clip_in_range().map(|c| c.id),
                e.track,
            )
        });
        let mut all = view().flex_col();
        let ranged = matches!(selection, Selection::Range { .. });
        match selection {
            Selection::Range { .. } => {
                // The ringtone comes before the clip, so a found part can be played and saved without scrolling.
                all = all.child(range_card(h)).child(ringtone_section(h));
                if let Some(clip) = in_range {
                    all = all.child(clip_card(h, clip));
                }
            }
            Selection::Clips(clips) if clips.len() == 1 => all = all.child(clip_card(h, clips[0])),
            Selection::Clips(clips) => {
                let title = tr(v::ClipsSelected).replace("{0}", &clips.len().to_string());
                all = all.child(section(
                    h,
                    "audio-clips",
                    title,
                    None,
                    effect_rows(h, Target::Clips(clips)),
                ));
            }
            Selection::None => {}
        }
        if !ranged {
            all = all.child(ringtone_section(h));
        }
        if let Some(track) = track {
            all = all.child(track_card(h, track));
        }
        all.child(project_card(h))
    });
    view()
        .test_id("properties")
        .w(px(WIDTH))
        .flex_shrink_0()
        .h_full()
        .flex_col()
        .bg(c::CHROME.to_hsla())
        .border_l_1()
        .border_color(c::GUTTER.to_hsla())
        .child(panel_strip(tr(ph::EditorCommands_Properties), None))
        .child(scrolled(cards))
}

/// A time that is shown but not set.
fn length_row(h: Handle, length: impl Fn(&mut AudioEditor) -> Time + 'static) -> View {
    let length = h.memo(move |e| exact_time(length(e)));
    row(
        tr(v::Duration),
        label(move || SharedString::from(length.get()), c::TEXT),
    )
}

fn range_card(h: Handle) -> View {
    let length = length_row(h, |e| {
        e.selection
            .range()
            .map_or(Time::ZERO, |(from, to)| to - from)
    });
    section(
        h,
        "audio-range",
        tr(ph::ReplaceColorEditor_Selection),
        None,
        vec![length, hint(tr(a::RangeHint)), add_effect_button(h, None)],
    )
}

/// A slider for something of the clip `id`, which the edit `name` changes.
fn clip_slide(
    h: Handle,
    id: Id,
    name: &'static str,
    (range, step, rest): ((f64, f64), f64, f64),
    label: &'static str,
    value: fn(&mut Clip) -> &mut f64,
    show: fn(f64) -> String,
) -> View {
    slide(label, range, step, rest).build(
        h,
        move |e| e.project().clip(id).map(|c| *value(&mut c.clone())),
        show,
        move |e, to| {
            e.edit_open(&format!("ae-{name}-{}", id.0), |p| {
                if let Some(clip) = p.clip_mut(id) {
                    *value(clip) = to;
                }
            });
        },
    )
}

fn change_clip(e: &mut AudioEditor, id: Id, change: impl FnOnce(&mut Clip)) {
    e.edit(|p| p.clip_mut(id).map(change));
}

fn clip_card(h: Handle, id: Id) -> View {
    let Some((clip, name)) = h.edit(|e| {
        e.project()
            .clip(id)
            .cloned()
            .map(|c| (c.clone(), e.clip_name(&c)))
    }) else {
        return view();
    };
    let muted = clip.muted;
    let (sign, tip) = if muted {
        (i::MUTE, tr(t::VideoPlayer_Unmute))
    } else {
        (i::VOLUME, tr(t::VideoPlayer_Mute))
    };
    let mute = Tool::new(sign, tip).size(22.0, 20.0, 13.0).active(
        h,
        |_| true,
        move |_| muted,
        move |e| change_clip(e, id, |c| c.muted = !muted),
    );
    let mut body = vec![length_row(h, move |e| {
        e.project().clip(id).map_or(Time::ZERO, |c| c.length)
    })];
    if !muted {
        body.push(clip_slide(
            h,
            id,
            "volume",
            (VOLUMES, 0.5, 0.0),
            tr(v::Volume),
            |c| &mut c.volume,
            decibels,
        ));
        let most = clip.length.seconds().clamp(0.05, 10.0);
        let fade = |name: &'static str, label, get: fn(&Clip) -> Time, set: fn(&mut Clip, Time)| {
            slide(label, (0.0, most), 0.05, 0.0).build(
                h,
                move |e| e.project().clip(id).map(|c| get(c).seconds()),
                |s| seconds_text(s, 2),
                move |e, seconds| {
                    e.edit_open(&format!("ae-{name}-{}", id.0), |p| {
                        p.clip_mut(id).map(|c| set(c, Time::from_seconds(seconds)))
                    });
                },
            )
        };
        body.push(fade(
            "fade-in",
            tr(v::FadeIn),
            |c| c.fade_in,
            |c, to| c.fade_in = to.min(c.length - c.fade_out),
        ));
        body.push(fade(
            "fade-out",
            tr(v::FadeOut),
            |c| c.fade_out,
            |c, to| c.fade_out = to.min(c.length - c.fade_in),
        ));
        body.push(
            slide(
                tr(t::MonitorTestWindow_Speed),
                (SPEEDS.0.log2(), SPEEDS.1.log2()),
                0.01,
                0.0,
            )
            .build(
                h,
                move |e| e.project().clip(id).map(|c| c.speed.log2()),
                |place| format!("{:.2}×", settled_speed(place)),
                move |e, place| e.speed_to(id, settled_speed(place)),
            ),
        );
        body.push(clip_slide(
            h,
            id,
            "pitch",
            (PITCHES, 0.5, 0.0),
            tr(a::Pitch),
            |c| &mut c.pitch,
            |pitch| {
                if pitch == 0.0 {
                    "0.0".to_owned()
                } else {
                    format!("{pitch:+.1}")
                }
            },
        ));
        body.push(check_row(
            h,
            tr(a::KeepPitch),
            move |e| e.project().clip(id).is_some_and(|c| !c.tape),
            |_| true,
            move |e| change_clip(e, id, |c| c.tape = !c.tape),
        ));
        body.push(check_row(
            h,
            tr(ph::AdjustmentEditor_Reverse),
            move |e| e.project().clip(id).is_some_and(|c| c.reversed),
            |_| true,
            AudioEditor::reverse,
        ));
        body.extend(effect_rows(h, Target::Clips(vec![id])));
    }
    section(h, "audio-clip", name, Some(mute), body)
}

/// The speed at a place of the slider, which goes by doublings: it catches on tenths.
fn settled_speed(place: f64) -> f64 {
    let speed = place.exp2();
    let tenth = (speed * 10.0).round() / 10.0;
    let speed = if (speed.log2() - tenth.max(0.1).log2()).abs() < 0.012 {
        tenth
    } else {
        (speed * 100.0).round() / 100.0
    };
    speed.clamp(SPEEDS.0, SPEEDS.1)
}

impl AudioEditor {
    /// Plays the clip at `speed`. Every step of a drag starts from the project before it, so what makes room for the clip
    /// goes back too.
    pub fn speed_to(&mut self, clip: Id, speed: f64) {
        let step = format!("ae-speed-{}", clip.0);
        let before = self.history.before_open(&step).clone();
        self.edit_open(&step, |p| {
            *p = (*before).clone();
            p.set_speed(clip, speed);
        });
    }
}

fn track_card(h: Handle, id: Id) -> View {
    let Some((name, color)) = h.edit(|e| {
        e.project()
            .track(id)
            .cloned()
            .map(|t| (e.numbered_name(&t), t.color))
    }) else {
        return view();
    };
    let mix = |name: &'static str,
               label,
               range,
               step,
               value: fn(&mut sharex_audio_editor::model::Track) -> &mut f64,
               show: fn(f64) -> String| {
        slide(label, range, step, 0.0).build(
            h,
            move |e| e.project().track(id).map(|t| *value(&mut t.clone())),
            show,
            move |e, to| {
                e.edit_open(&format!("ae-track-{name}-{}", id.0), |p| {
                    if let Some(track) = p.track_mut(id) {
                        *value(track) = to;
                    }
                });
            },
        )
    };
    let mut body = vec![
        mix(
            "volume",
            tr(v::Volume),
            (VOLUMES.0, LOUDEST),
            0.5,
            |t| &mut t.volume,
            decibels,
        ),
        mix(
            "pan",
            tr(a::Balance),
            (-1.0, 1.0),
            0.05,
            |t| &mut t.pan,
            balance,
        ),
        row(
            tr(fx::ImageEffectProperty_Color),
            color_squares(h, id, color),
        ),
    ];
    body.extend(effect_rows(h, Target::Track(id)));
    section(h, "audio-track", name, None, body)
}

fn project_card(h: Handle) -> View {
    let mut body = vec![
        slide(tr(a::OverallVolume), (VOLUMES.0, LOUDEST), 0.5, 0.0).build(
            h,
            |e| Some(e.project().volume),
            decibels,
            |e, to| {
                e.edit_open("ae-project-volume", |p| p.volume = to);
            },
        ),
    ];
    let rates = RATES
        .iter()
        .map(|r| tr(a::Hertz).replace("{0}", &r.to_string()))
        .collect();
    body.push(row(
        tr(a::SampleRate),
        choice(
            h,
            tr(a::SampleRate),
            rates,
            |e| {
                RATES
                    .iter()
                    .position(|&r| r == e.project().rate)
                    .unwrap_or(0)
            },
            |e, n| {
                e.edit(|p| p.set_rate(RATES[n]));
            },
        ),
    ));
    body.extend(effect_rows(h, Target::Project));
    section(h, "audio-project", tr(v::Project), None, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_catches_on_tenths() {
        assert_eq!(
            [0.0, 1.0, -2.0, 2.0].map(settled_speed),
            [1.0, 2.0, 0.25, 4.0]
        );
        assert_eq!(
            (
                settled_speed(1.205f64.log2()),
                settled_speed(1.25f64.log2())
            ),
            (1.2, 1.25)
        );
    }
}
