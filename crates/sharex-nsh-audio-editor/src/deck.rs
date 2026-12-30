//! What plays and records: the clock, the buttons, the meter and the volume.

use std::time::{Duration, Instant};

use nsh_core::element::desktop::MenuItem;
use nsh_core::element::{View, canvas};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_audio_editor::recorder;
use sharex_audio_editor::time::Time;
use sharex_icons::{app as i, audio_editor as ai};
use sharex_l10n::{
    audio_editor as a, helpers as hl, main as mn, tools as t, tr, video_editor as v,
};
use sharex_nsh_media_ui::Editor;
use sharex_nsh_media_ui::controls::{Tool, icon, label, slider};
use sharex_nsh_media_ui::timeline::rect;
use sharex_nsh_media_ui::transport::play_button;
use sharex_nsh_ui::{Rgba8Ext, styled_tooltip};
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::editor::{AudioEditor, Handle};
use crate::layout::exact_time;
use crate::timeline::RED;

/// The quietest the meter shows, in decibels.
/// How high the row of the transport is.
pub(crate) const DECK_HEIGHT: f32 = 60.0;
const FLOOR: f32 = -54.0;
/// Decibels a second that the meter falls by.
const FALL: f32 = 30.0;
/// How long the loudest moment stays marked.
const HOLD: Duration = Duration::from_millis(1200);

/// How loud it is, as the meter shows it: up at once, and slowly down.
pub struct Meter {
    /// In decibels, by channel.
    shown: [f32; 2],
    held: [f32; 2],
    held_at: [Instant; 2],
    /// Something was too loud since the last look.
    over: bool,
    at: Instant,
}

impl Default for Meter {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            shown: [FLOOR; 2],
            held: [FLOOR; 2],
            held_at: [now; 2],
            over: false,
            at: now,
        }
    }
}

impl Meter {
    fn update(&mut self, levels: [f32; 2], now: Instant) {
        let fallen = now.saturating_duration_since(self.at).as_secs_f32() * FALL;
        self.at = now;
        for side in 0..2 {
            let level = if levels[side] > 0.0 {
                (20.0 * levels[side].log10()).max(FLOOR)
            } else {
                FLOOR
            };
            self.shown[side] = level.max(self.shown[side] - fallen).max(FLOOR);
            if level >= self.held[side] || now.saturating_duration_since(self.held_at[side]) > HOLD
            {
                (self.held[side], self.held_at[side]) = (self.shown[side], now);
            }
            // Exactly as loud as a file goes is not too loud.
            self.over |= levels[side] > 1.0;
        }
    }

    /// Whether it still goes down.
    pub fn is_falling(&self) -> bool {
        self.shown.iter().chain(&self.held).any(|&l| l > FLOOR)
    }
}

/// How far along the meter `level` decibels are.
fn along(level: f32) -> f32 {
    ((level - FLOOR) / -FLOOR).clamp(0.0, 1.0)
}

impl AudioEditor {
    pub fn update_meter(&mut self) {
        let levels = self
            .recording_level()
            .or_else(|| self.player.levels().map(|l| l.all));
        self.meter
            .update(levels.unwrap_or_default(), Instant::now());
    }
}

const METER: (f32, f32) = (170.0, 17.0);
const GREEN: Rgba8 = Rgba8::rgb(0x4CB782);
const YELLOW: Rgba8 = Rgba8::rgb(0xE2C044);
/// Where the meter turns yellow and red, in decibels.
const ZONES: [(f32, f32, Rgba8); 3] = [
    (FLOOR, -12.0, GREEN),
    (-12.0, -3.0, YELLOW),
    (-3.0, 0.0, RED),
];

fn can_play(e: &mut AudioEditor) -> bool {
    !e.project().is_empty() && e.recording.is_none()
}

/// The bar under the tracks.
pub(crate) fn deck(h: Handle) -> View {
    let side = || view().flex_1().min_w(px(0.0)).flex_row().items_center();
    let middle = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            Tool::new(i::ARROW_LEFT_TO_LINE, tr(v::GoToStart))
                .size(32.0, 30.0, 18.0)
                .build(h, can_play, |e| e.seek(Time::ZERO)),
        )
        .child(play_button(h, can_play))
        .child(
            Tool::new(i::ARROW_RIGHT_TO_LINE, tr(v::GoToEnd))
                .size(32.0, 30.0, 18.0)
                .build(h, can_play, |e| {
                    let end = e.project().duration();
                    e.seek(end);
                }),
        )
        .child(
            Tool::new(ai::LOOP, tr(a::Loop))
                .size(32.0, 30.0, 18.0)
                .active(
                    h,
                    |_| true,
                    |e| e.player.is_looping(),
                    AudioEditor::toggle_loop,
                ),
        )
        .child(record_button(h))
        .child(
            Tool::new(i::CHEVRON_DOWN, tr(a::WhatToRecord))
                .size(20.0, 30.0, 13.0)
                .build(h, |e| e.recording.is_none(), |e| e.record_menu = true),
        );
    view()
        .test_id("deck")
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(DECK_HEIGHT))
        .px(px(14.0))
        .bg(c::CHROME.to_hsla())
        .border_t_1()
        .border_color(c::GUTTER.to_hsla())
        .child(side().child(clock(h)))
        .child(middle)
        .child(
            side()
                .justify_end()
                .gap(px(8.0))
                .child(meter(h))
                .child(lamp(h))
                .child(volume(h)),
        )
}

/// Where the playhead is, and under it the range or how long the project is.
fn clock(h: Handle) -> View {
    let recording = h.memo(|e| e.recording.is_some());
    let now = h.memo(|e| {
        exact_time(if e.recording.is_some() {
            e.recording_end()
        } else {
            e.player.position()
        })
    });
    let under = h.memo(|e| match e.selection.range() {
        Some((from, to)) => format!(
            "{} – {}  ({})",
            exact_time(from),
            exact_time(to),
            exact_time(to - from)
        ),
        None => format!("/ {}", exact_time(e.shown_duration())),
    });
    view()
        .test_id("clock")
        .flex_col()
        .child(
            label(move || SharedString::from(now.get()), c::WHITE)
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || {
                    if recording.get() {
                        RED.to_hsla()
                    } else {
                        c::WHITE.to_hsla()
                    }
                }),
        )
        .child(label(move || SharedString::from(under.get()), c::TEXT_DIM).text_size(px(11.0)))
}

/// Starts and stops recording; without anything chosen to record it asks what.
pub(crate) fn record_button(h: Handle) -> View {
    let on = h.memo(|e| e.recording.is_some());
    let name = move || {
        if on.get() {
            tr(a::StopRecording)
        } else {
            tr(mn::ScreenRecorderBar_Record)
        }
    };
    view().child(
        nsh_base::button()
            .accessibility_label(move || SharedString::from(name()))
            .tooltip(styled_tooltip(h.t, tr(mn::ScreenRecorderBar_Record)))
            .on_press(move || {
                h.run(|e| {
                    if e.recording.is_none()
                        && !e.record_sources.microphone
                        && !e.record_sources.system_audio
                    {
                        e.record_menu = true;
                    } else {
                        e.toggle_recording();
                    }
                });
            })
            .size(px(34.0))
            .rounded(px(17.0))
            .items_center()
            .justify_center()
            .bg(move || RED.with_alpha(if on.get() { 0xFF } else { 0x30 }).to_hsla())
            .child(h.region(move |_| {
                view().child(if on.get() {
                    icon(i::STOP, 15.0, c::WHITE)
                } else {
                    icon(ai::RECORD, 17.0, RED)
                })
            })),
    )
}

/// The menu that chooses what is recorded.
pub(crate) fn record_menu(h: Handle) {
    let (sources, play_along) = h.edit(|e| (e.record_sources.clone(), e.play_along));
    let item = |name: &str, on: bool, act: fn(&mut AudioEditor)| {
        MenuItem::new(name)
            .checked(on)
            .on_select(move || h.run(act))
    };
    let mut all = vec![item(
        tr(mn::ScreenRecorderBar_Microphone),
        sources.microphone,
        |e| e.record_sources.microphone ^= true,
    )];
    if recorder::can_record_system_audio() {
        all.push(item(
            tr(mn::ScreenRecorderBar_SystemAudio),
            sources.system_audio,
            |e| e.record_sources.system_audio ^= true,
        ));
    }
    all.push(
        item(tr(a::PlayWhileRecording), play_along, |e| {
            e.play_along ^= true
        })
        .disabled(sources.system_audio),
    );
    // Which microphone, when there is a choice.
    let microphones = sharex_record::list_microphones()
        .inspect_err(|e| log::warn!("the microphones can't be listed: {e:#}"))
        .unwrap_or_default();
    if microphones.len() > 1 {
        all.push(MenuItem::separator());
        all.push(item(
            tr(hl::PNGBitDepth_Default),
            sources.microphone_id.is_none(),
            |e| e.record_sources.microphone_id = None,
        ));
        for microphone in microphones {
            let (on, id) = (
                sources.microphone_id.as_ref() == Some(&microphone.id),
                microphone.id,
            );
            all.push(
                MenuItem::new(microphone.name)
                    .checked(on)
                    .on_select(move || {
                        h.run(|e| {
                            e.record_sources.microphone_id = Some(id.clone());
                            e.record_sources.microphone = true;
                        });
                    }),
            );
        }
    }
    h.popup(all);
}

/// How loud it is on the left and the right.
fn meter(h: Handle) -> View {
    view()
        .test_id("meter")
        .label(tr(a::Level))
        .flex_shrink_0()
        .w(px(METER.0))
        .h(px(METER.1))
        .child(
            canvas(move || {
                h.see(|e| {
                    let (width, height) = METER;
                    let bar = (height - 3.0) / 2.0;
                    let mut p = Painter::new();
                    for side in 0..2 {
                        let y = side as f32 * (bar + 3.0);
                        let lit = along(e.meter.shown[side]) * width;
                        for (from, to, color) in ZONES {
                            let (from, to) = (along(from) * width, along(to) * width);
                            p = p.fill_color(color.with_alpha(0x28).to_hsla()).fill_rect(
                                from,
                                y,
                                to - from,
                                bar,
                            );
                            if lit > from {
                                p = p.fill_color(color.to_hsla()).fill_rect(
                                    from,
                                    y,
                                    lit.min(to) - from,
                                    bar,
                                );
                            }
                        }
                        if e.meter.held[side] > FLOOR {
                            let at = rect(
                                (along(e.meter.held[side]) * width - 2.0).max(0.0),
                                y,
                                2.0,
                                bar,
                            );
                            p = p.fill_color(c::WHITE.to_hsla()).fill_rect(
                                at.origin.x.0,
                                y,
                                2.0,
                                bar,
                            );
                        }
                    }
                    p
                })
            })
            .size_full()
            .pointer_events(PointerEvents::None),
        )
}

/// Lights up once something was too loud, until it is pressed.
fn lamp(h: Handle) -> View {
    let over = h.memo(|e| e.meter.over);
    view().child(
        nsh_base::button()
            .accessibility_label(tr(a::TooLoud))
            .tooltip(styled_tooltip(h.t, tr(a::TooLoud)))
            .on_press(move || h.run(|e| e.meter.over = false))
            .w(px(8.0))
            .h(px(METER.1))
            .rounded(px(2.0))
            .bg(move || {
                RED.with_alpha(if over.get() { 0xFF } else { 0x28 })
                    .to_hsla()
            }),
    )
}

fn volume(h: Handle) -> View {
    let value = h.memo(|e| f64::from(e.volume()));
    let quiet = h.memo(|e| e.volume() <= 0.0);
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(h.region(move |h| {
            let (key, tip) = if quiet.get() {
                (i::MUTE, tr(t::VideoPlayer_Unmute))
            } else {
                (i::VOLUME, tr(t::VideoPlayer_Mute))
            };
            Tool::new(key, tip).build(h, |_| true, |e| e.toggle_mute())
        }))
        .child(view().w(px(84.0)).child(slider(
            h,
            tr(v::PreviewVolume),
            (0.0, 1.0),
            0.01,
            move || value.get(),
            |e, value| e.set_volume(value as f32, false),
            |_| (),
        )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_rises_at_once_and_falls_slowly() {
        let mut m = Meter::default();
        let start = m.at;
        let after = |s: f32| start + Duration::from_secs_f32(s);
        m.update([1.0, 0.1], after(0.1));
        assert!((m.shown[0] - 0.0).abs() < 1e-4 && (m.shown[1] + 20.0).abs() < 1e-3 && !m.over);
        m.update([0.0, 0.0], after(0.6));
        assert!((m.shown[0] + 15.0).abs() < 0.1, "{:?}", m.shown);
        assert_eq!(m.held[0], 0.0, "the loudest moment stays marked");
        m.update([1.01, 0.0], after(0.7));
        assert!(m.over && m.is_falling());
        m.update([0.0, 0.0], after(5.0));
        m.update([0.0, 0.0], after(9.0));
        assert!(!m.is_falling() && m.over);
        assert_eq!((along(FLOOR), along(0.0), along(6.0)), (0.0, 1.0, 1.0));
    }
}
