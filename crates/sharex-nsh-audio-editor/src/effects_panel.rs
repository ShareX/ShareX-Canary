//! The effects of what is selected: their list in the properties, the settings of the one that is open, the menu that adds
//! one, and the equalizer's curve.

use nsh_core::element::desktop::MenuItem;
use nsh_core::element::{View, canvas};
use nsh_core::geometry::{Bounds, Points, px};
use nsh_core::prelude::*;
use sharex_audio_editor::edit::{Selection, Target};
use sharex_audio_editor::effects::{
    BANDS, Effect, Kind, NoiseSample, Param, PresetName, Unit, response,
};
use sharex_audio_editor::model::{Clip, Id};
use sharex_icons::{app as i, audio_editor as ai};
use sharex_l10n::{
    Key, audio_editor as a, image_effects as fx, main as mn, photo_editor as ph,
    screen_capture as sc, tr, video_editor as v,
};
use sharex_nsh_media_ui::controls::{Tool, choice, dragging, icon, label, row, slide, text_button};
use sharex_nsh_media_ui::timeline::font;
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::photo_editor::colors as c;

use crate::editor::{AudioEditor, Handle};

const CURVE_HEIGHT: f32 = 118.0;
/// The most that the curve shows, in decibels.
const CURVE_MOST: f64 = 14.0;
/// Under the curve, for the bands' names.
const CURVE_NAMES: f32 = 14.0;

/// A number of seconds as text.
pub(crate) fn seconds_text(seconds: f64, digits: usize) -> String {
    tr(v::SecondsShort).replace("{0}", &format!("{:.digits$}", seconds + 0.0))
}

pub(crate) fn kind_name(kind: Kind) -> &'static str {
    tr(match kind {
        Kind::Equalizer => a::Effect_Equalizer,
        Kind::Filter => a::Effect_Filter,
        Kind::Compressor => a::Effect_Compressor,
        Kind::Normalize => a::Effect_Normalize,
        Kind::Loudness => a::Effect_Loudness,
        Kind::Limiter => a::Effect_Limiter,
        Kind::NoiseReduction => v::ReduceNoise,
        Kind::NoiseGate => a::Effect_NoiseGate,
        Kind::HumRemoval => a::Effect_HumRemoval,
        Kind::Reverb => a::Effect_Reverb,
        Kind::Echo => a::Effect_Echo,
        Kind::Chorus => a::Effect_Chorus,
        Kind::Distortion => a::Effect_Distortion,
        Kind::StereoWidth => a::Effect_StereoWidth,
        Kind::VocalRemover => a::Effect_VocalRemover,
    })
}

fn param_name(key: &str) -> &'static str {
    let key: Key = match key {
        "amount" => ph::Filters_ParamAmount,
        "threshold" => ph::Filters_ParamThreshold,
        "size" => ph::Filters_ParamSize,
        "width" => fx::ImageEffectProperty_Width,
        "attack" => a::Param_attack,
        "ceiling" => a::Param_ceiling,
        "decay" => a::Param_decay,
        "delay" => a::Param_delay,
        "depth" => a::Param_depth,
        "drive" => a::Param_drive,
        "feedback" => a::Param_feedback,
        "frequency" => a::Param_frequency,
        "gain" => a::Param_gain,
        "harmonics" => a::Param_harmonics,
        "high_cut" => a::Param_high_cut,
        "low_cut" => a::Param_low_cut,
        "mix" => a::Param_mix,
        "rate" => a::Param_rate,
        "ratio" => a::Param_ratio,
        "reduction" => a::Param_reduction,
        "release" => a::Param_release,
        "sensitivity" => a::Param_sensitivity,
        "target" => a::Param_target,
        // The equalizer's bands are frequencies.
        _ => a::Param_frequency,
    };
    tr(key)
}

fn preset_name(name: PresetName) -> String {
    let hertz = |n: &str| tr(a::Hertz).replace("{0}", n);
    tr(match name {
        PresetName::Mains50 => return hertz("50"),
        PresetName::Mains60 => return hertz("60"),
        PresetName::Flat => a::Preset_Flat,
        PresetName::BassBoost => a::Preset_BassBoost,
        PresetName::TrebleBoost => a::Preset_TrebleBoost,
        PresetName::Voice => a::Preset_Voice,
        PresetName::Warm => a::Preset_Warm,
        PresetName::Telephone => a::Preset_Telephone,
        PresetName::Light => a::Preset_Light,
        PresetName::Medium => a::Preset_Medium,
        PresetName::Strong => a::Preset_Strong,
        PresetName::Podcast => a::Preset_Podcast,
        PresetName::Streaming => a::Preset_Streaming,
        PresetName::Broadcast => a::Preset_Broadcast,
        PresetName::SmallRoom => a::Preset_SmallRoom,
        PresetName::LargeRoom => a::Preset_LargeRoom,
        PresetName::Hall => a::Preset_Hall,
        PresetName::Cathedral => a::Preset_Cathedral,
        PresetName::Short => a::Preset_Short,
        PresetName::Long => a::Preset_Long,
    })
    .to_owned()
}

/// A setting as text.
fn value_text(param: &Param, value: f64) -> String {
    let whole = |v: f64| format!("{:.0}", v.round() + 0.0);
    let fill = |key: Key, number: String| tr(key).replace("{0}", &number);
    match param.unit {
        Unit::Decibels => fill(
            a::Decibels,
            format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0),
        ),
        Unit::Loudness => fill(a::LoudnessUnits, whole(value)),
        Unit::Percent => format!("{}%", whole(value)),
        Unit::Hertz => fill(
            a::Hertz,
            if param.max <= 10.0 {
                format!("{value:.1}")
            } else {
                whole(value)
            },
        ),
        Unit::Milliseconds => fill(
            a::Milliseconds,
            if value < 10.0 {
                format!("{value:.1}")
            } else {
                whole(value)
            },
        ),
        Unit::Seconds => seconds_text(value, 1),
        Unit::Ratio => format!("{value:.1}:1"),
        Unit::Count => whole(value),
    }
}

/// How finely a setting's slider goes.
fn step(param: &Param) -> f64 {
    if param.is_by_doublings() {
        return 0.02;
    }
    match param.unit {
        Unit::Decibels => 0.5,
        Unit::Ratio | Unit::Seconds => 0.1,
        Unit::Hertz if param.max <= 10.0 => 0.1,
        _ => 1.0,
    }
}

impl AudioEditor {
    /// What a new effect goes on: what is selected, or the track that is worked on.
    fn effect_target(&self) -> Option<Target> {
        match &self.selection {
            Selection::Clips(clips) => Some(Target::Clips(clips.clone())),
            _ => self.track.map(Target::Track),
        }
    }

    /// Adds an effect to `target`, or to what is selected. A range is cut out as clips of its own for that.
    pub fn add_effect(&mut self, kind: Kind, target: Option<Target>) {
        let made = if target.is_none() && self.selection.range().is_some() {
            // Silence has nothing to go through it.
            if self.clip_in_range().is_none() {
                return;
            }
            let range = self.selection.clone();
            let (clips, id) = self.edit(|p| {
                let clips = p.take_clips(&range);
                let id = p.add_effect(&Target::Clips(clips.clone()), kind);
                (clips, id)
            });
            self.select(if clips.is_empty() {
                Selection::None
            } else {
                Selection::Clips(clips)
            });
            id
        } else {
            let Some(target) = target.or_else(|| self.effect_target()) else {
                return;
            };
            self.edit(|p| p.add_effect(&target, kind))
        };
        self.open_effect = Some(made);
    }

    /// Turns the selected part or clips around.
    pub fn reverse(&mut self) {
        let selection = self.selection.clone();
        let clips = self.edit(|p| {
            let clips = p.take_clips(&selection);
            clips.iter().for_each(|&c| {
                p.clip_mut(c)
                    .into_iter()
                    .for_each(|c| c.reversed = !c.reversed)
            });
            clips
        });
        self.select(if clips.is_empty() {
            Selection::None
        } else {
            Selection::Clips(clips)
        });
    }

    /// The first clip that the selected part of the time is in.
    pub fn clip_in_range(&self) -> Option<&Clip> {
        let Selection::Range { from, to, tracks } = &self.selection else {
            return None;
        };
        self.project()
            .tracks
            .iter()
            .filter(|t| tracks.contains(&t.id))
            .flat_map(|t| &t.clips)
            .find(|c| c.start < *to && c.end() > *from)
    }

    /// The selected part of the time as a part of the file that is played there.
    pub fn selected_noise(&self) -> Option<NoiseSample> {
        let ((from, to), clip) = (self.selection.range()?, self.clip_in_range()?);
        let (x, y) = (
            clip.source_time(from.max(clip.start)),
            clip.source_time(to.min(clip.end())),
        );
        (x != y).then(|| NoiseSample {
            source: clip.source,
            from: x.min(y),
            to: x.max(y),
        })
    }
}

/// The menu of every effect, for `target` or for what is selected.
pub(crate) fn effect_entries(h: Handle, target: Option<Target>) -> Vec<MenuItem> {
    Kind::ALL
        .into_iter()
        .map(|kind| {
            let target = target.clone();
            MenuItem::new(kind_name(kind))
                .on_select(move || h.run(|e| e.add_effect(kind, target.clone())))
        })
        .collect()
}

pub(crate) fn add_effect_button(h: Handle, target: Option<Target>) -> View {
    let mut row = view().flex_row();
    row = row.child(
        nsh_base::button()
            .accessibility_label(tr(a::AddEffect))
            .on_press(move || h.popup(effect_entries(h, target.clone())))
            .h(px(26.0))
            .px(px(8.0))
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .rounded(px(4.0))
            .bg(c::FIELD.to_hsla())
            .border_1()
            .border_color(c::FIELD_BORDER.to_hsla())
            .hover(|s| s.bg(c::HOVER.to_hsla()))
            .child(icon(i::PLUS, 12.0, c::TEXT))
            .child(label(tr(a::AddEffect), c::TEXT)),
    );
    row
}

/// The effects of `target`, and the settings of the open one.
pub(crate) fn effect_rows(h: Handle, target: Target) -> Vec<View> {
    let (effects, open) = h.edit(|e| {
        (
            e.project().effects(&target).cloned().unwrap_or_default(),
            e.open_effect,
        )
    });
    let last = effects.len().saturating_sub(1);
    let mut all = Vec::new();
    for (n, effect) in effects.iter().enumerate() {
        let shown = open == Some(effect.id);
        all.push(effect_head(h, &target, effect, shown, (n > 0, n < last)));
        if shown {
            all.push(settings(h, &target, effect));
        }
    }
    all.push(add_effect_button(h, Some(target)));
    all
}

fn effect_head(
    h: Handle,
    target: &Target,
    effect: &Effect,
    shown: bool,
    (up, down): (bool, bool),
) -> View {
    let (id, on, name) = (effect.id, effect.on, kind_name(effect.kind));
    let (switched, removed, menu) = (target.clone(), target.clone(), target.clone());
    let open = nsh_base::button()
        .accessibility_label(name)
        .on_press(move || {
            h.run(|e| {
                e.open_effect = if shown { None } else { Some(id) };
                e.rebuild = true;
            });
        })
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex_row()
        .items_center()
        .justify_start()
        .gap(px(5.0))
        .child(icon(
            if shown {
                i::CHEVRON_DOWN
            } else {
                i::CHEVRON_RIGHT
            },
            12.0,
            c::TEXT_DIM,
        ))
        .child(label(name, if on { c::TEXT } else { c::TEXT_DISABLED }));
    let remove =
        move |e: &mut AudioEditor, target: &Target| e.edit(|p| p.remove_effect(target, id));
    view()
        .test_id(&format!("effect-{}", id.0))
        .h(px(26.0))
        .flex_row()
        .items_center()
        .pl(px(4.0))
        .rounded(px(4.0))
        .bg(c::FIELD.to_hsla())
        .on_context_menu(move |_: &ContextMenuEvent| {
            let item = |key, enabled: bool, by: isize| {
                let target = menu.clone();
                MenuItem::new(tr(key))
                    .disabled(!enabled)
                    .on_select(move || h.run(|e| e.edit(|p| p.move_effect(&target, id, by))))
            };
            let target = menu.clone();
            h.popup(vec![
                item(mn::HotkeySettingsWindow_MoveUp, up, -1),
                item(mn::HotkeySettingsWindow_MoveDown, down, 1),
                MenuItem::separator(),
                MenuItem::new(tr(mn::AccessibleName_Remove))
                    .on_select(move || h.run(|e| remove(e, &target))),
            ]);
        })
        .child(open)
        .child(
            Tool::new(ai::POWER, tr(if on { a::TurnOff } else { a::TurnOn }))
                .size(22.0, 22.0, 13.0)
                .active(
                    h,
                    |_| true,
                    move |_| on,
                    move |e| e.edit(|p| p.change_effect(&switched, id, |e| e.on = !on)),
                ),
        )
        .child(
            Tool::new(i::CLOSE, tr(mn::AccessibleName_Remove))
                .size(22.0, 22.0, 12.0)
                .build(h, |_| true, move |e| remove(e, &removed)),
        )
}

/// The effect as it is now.
fn effect_now<'a>(e: &'a AudioEditor, target: &Target, id: Id) -> Option<&'a Effect> {
    e.project().effects(target)?.iter().find(|e| e.id == id)
}

fn settings(h: Handle, target: &Target, effect: &Effect) -> View {
    let (id, kind) = (effect.id, effect.kind);
    let mut all = view().flex_col().gap(px(6.0)).pl(px(6.0)).pb(px(4.0));
    let presets = kind.presets();
    if !presets.is_empty() {
        let mut names: Vec<String> = presets.iter().map(|p| preset_name(p.0)).collect();
        if effect.preset().is_none() {
            names.push(tr(mn::AfterUploadWindow_GroupCustom).to_owned());
        }
        let name = tr(sc::FFmpegOptionsWindow_Preset);
        let (shown, set) = (target.clone(), target.clone());
        all = all.child(row(
            name,
            choice(
                h,
                name,
                names,
                move |e| {
                    effect_now(e, &shown, id)
                        .and_then(Effect::preset)
                        .unwrap_or(presets.len())
                },
                move |e, n| {
                    if let Some(preset) = presets.get(n) {
                        e.edit(|p| p.change_effect(&set, id, |e| e.values = preset.1.to_vec()));
                    }
                },
            ),
        ));
    }
    if kind == Kind::Equalizer {
        all = all.child(curve(h, target.clone(), id));
    } else {
        for (n, param) in kind.params().iter().enumerate() {
            let (shown, set) = (target.clone(), target.clone());
            let doubles = param.is_by_doublings();
            let to = move |value: f64| if doubles { value.log2() } else { value };
            let from = move |place: f64| {
                (if doubles { place.exp2() } else { place }).clamp(param.min, param.max)
            };
            all = all.child(
                slide(
                    param_name(param.key),
                    (to(param.min), to(param.max)),
                    step(param),
                    to(param.usual),
                )
                .build(
                    h,
                    move |e| {
                        effect_now(e, &shown, id)
                            .and_then(|e| e.values.get(n))
                            .map(|&value| to(value))
                    },
                    move |place| value_text(param, from(place)),
                    move |e, place| {
                        e.edit_open(&format!("effect-{}-{n}", id.0), |p| {
                            p.change_effect(&set, id, |e| e.values[n] = from(place))
                        })
                    },
                ),
            );
        }
    }
    if kind == Kind::NoiseReduction {
        for part in noise(h, target, effect) {
            all = all.child(part);
        }
    }
    if effect.on && kind.asks().is_some() {
        let busy = h.memo(|e| e.player.measures().is_busy());
        all = all.child(h.region(move |_| {
            if busy.get() {
                hint(tr(a::Analyzing))
            } else {
                view()
            }
        }));
    }
    all
}

pub(crate) fn hint(line: &'static str) -> View {
    view().child(
        text(line)
            .text_size(px(11.0))
            .text_color(c::TEXT_DIM.to_hsla()),
    )
}

/// Where the noise is learned from.
fn noise(h: Handle, target: &Target, effect: &Effect) -> Vec<View> {
    let (id, target) = (effect.id, target.clone());
    if effect.noise.is_some() {
        let reset = text_button(
            h,
            tr(ph::ColorPickerDialog_Reset),
            false,
            |_| true,
            move |e| e.edit(|p| p.change_effect(&target, id, |e| e.noise = None)),
        );
        return vec![hint(tr(a::NoiseLearned)), view().flex_row().child(reset)];
    }
    let learn = text_button(
        h,
        tr(a::LearnNoise),
        false,
        |e| e.selected_noise().is_some(),
        move |e| {
            if let Some(noise) = e.selected_noise() {
                e.edit(|p| p.change_effect(&target, id, |e| e.noise = Some(noise)));
            }
        },
    );
    vec![hint(tr(a::NoiseHint)), view().flex_row().child(learn)]
}

/// How long after a press another one makes it a double click.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(400);

/// The equalizer: a handle for each band on the curve they make together. A double click puts one back.
fn curve(h: Handle, target: Target, id: Id) -> View {
    let width = signal(250.0f32);
    let height = CURVE_HEIGHT - CURVE_NAMES;
    let held = signal(None::<usize>);
    let shown = target.clone();
    let set = move |band: usize, db: f64| {
        h.run(|e| {
            e.edit_open(&format!("effect-{}-{band}", id.0), |p| {
                p.change_effect(&target, id, |e| e.values[band] = db)
            });
        });
    };
    let put = set.clone();
    let surface = view()
        .test_id("equalizer")
        .label(tr(a::Effect_Equalizer))
        .w_full()
        .h(px(CURVE_HEIGHT))
        .rounded(px(4.0))
        .overflow_hidden()
        .bg(c::DEEP.to_hsla())
        .cursor(Cursor::NsResize)
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0.max(1.0)))
        .child(
            canvas(move || {
                let width = width.get();
                h.see(|e| {
                    let rate = e.project().rate;
                    draw_curve(
                        effect_now(e, &shown, id)
                            .map(|e| e.values.clone())
                            .unwrap_or_default(),
                        rate,
                        (width, height),
                        h.t,
                    )
                })
            })
            .absolute()
            .inset(px(0.0))
            .pointer_events(PointerEvents::None),
        );
    dragging(
        surface,
        move |at, _| {
            let band = nearest_band(at.0, width.get_untracked());
            // The panel is made anew after each change, so the editor remembers the press before.
            let twice = h.edit(|e| {
                let before = e.band_press.replace((std::time::Instant::now(), id, band));
                before.is_some_and(|(when, effect, last)| {
                    (effect, last) == (id, band) && when.elapsed() < DOUBLE_CLICK
                })
            });
            held.set(if twice { None } else { Some(band) });
            set(band, if twice { 0.0 } else { curve_db(at.1, height) });
        },
        move |at| {
            if let Some(band) = held.get_untracked() {
                put(band, curve_db(at.1, height));
            }
        },
        move || {
            held.set(None);
            h.run(AudioEditor::finish_edit);
        },
    )
}

fn draw_curve(
    gains: Vec<f64>,
    rate: u32,
    (width, height): (f32, f32),
    theme: ShareXTheme,
) -> Painter {
    let mut p = Painter::new();
    if gains.len() != BANDS.len() {
        return p;
    }
    for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
        let color = c::TEXT.with_alpha(if db == 0.0 { 0x40 } else { 0x18 });
        p = p
            .fill_color(color.to_hsla())
            .fill_rect(0.0, curve_y(db, height), width, 1.0);
    }
    let accent = theme.palette().accent_icon;
    let points: Vec<(f32, f32)> = (0..=100)
        .map(|n| {
            let x = width * n as f32 / 100.0;
            (
                x,
                curve_y(response(&gains, curve_hertz(x, width), rate), height),
            )
        })
        .collect();
    let middle = curve_y(0.0, height);
    p = p.begin_path().move_to(0.0, middle);
    for &(x, y) in &points {
        p = p.line_to(x, y);
    }
    p = p
        .line_to(width, middle)
        .close_path()
        .fill_color(accent.with_alpha(0x30).to_hsla())
        .fill();
    p = p.begin_path().move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        p = p.line_to(x, y);
    }
    p = p
        .stroke_color(accent.to_hsla())
        .line_width(px(1.8))
        .stroke();
    for (band, (&gain, &hertz)) in gains.iter().zip(&BANDS).enumerate() {
        let (x, y) = (band_x(band, width), curve_y(gain, height));
        let dot = sharex_nsh_media_ui::timeline::rect(x - 4.5, y - 4.5, 9.0, 9.0);
        p = p
            .begin_path()
            .round_rect(dot, px(4.5))
            .fill_color(c::WHITE.to_hsla())
            .fill()
            .stroke_color(accent.to_hsla())
            .line_width(px(1.5))
            .stroke();
        let name = if hertz >= 1000.0 {
            format!("{:.0}k", hertz / 1000.0)
        } else {
            format!("{hertz:.0}")
        };
        let wide = nsh_core::element::measure_text(&font(9.0, 400), &name).0;
        p = sharex_nsh_media_ui::timeline::write(
            p,
            &name,
            (x - wide / 2.0, height),
            CURVE_NAMES,
            9.0,
            400,
            c::TEXT_DIM,
        );
    }
    p
}

fn curve_y(db: f64, height: f32) -> f32 {
    (0.5 - db.clamp(-CURVE_MOST, CURVE_MOST) / CURVE_MOST / 2.0) as f32 * height
}

/// The gain at a height, in halves of a decibel.
fn curve_db(y: f32, height: f32) -> f64 {
    let db = (0.5 - f64::from(y / height)) * 2.0 * CURVE_MOST;
    ((db * 2.0).round() / 2.0).clamp(-12.0, 12.0) + 0.0
}

fn band_x(band: usize, width: f32) -> f32 {
    (band as f32 + 0.5) / BANDS.len() as f32 * width
}

fn nearest_band(x: f32, width: f32) -> usize {
    ((x / width * BANDS.len() as f32) as usize).min(BANDS.len() - 1)
}

/// The frequency at `x`: the bands are as far from each other as they sound.
fn curve_hertz(x: f32, width: f32) -> f64 {
    BANDS[0] * f64::from(x / width * BANDS.len() as f32 - 0.5).exp2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_a_name() {
        for kind in Kind::ALL {
            assert!(!kind_name(kind).is_empty());
            for param in kind.params().iter().filter(|_| kind != Kind::Equalizer) {
                assert!(
                    param.key == "frequency" || param_name(param.key) != tr(a::Param_frequency),
                    "{}",
                    param.key
                );
                assert!(!value_text(param, param.usual).contains('{'));
            }
            assert!(kind.presets().iter().all(|p| !preset_name(p.0).is_empty()));
        }
    }

    #[test]
    fn values_read_well() {
        let text = |kind: Kind, n: usize, value: f64| value_text(&kind.params()[n], value);
        assert_eq!(text(Kind::Compressor, 0, -20.0), "-20.0 dB");
        assert_eq!(text(Kind::Compressor, 1, 3.0), "3.0:1");
        assert_eq!(text(Kind::Compressor, 2, 1.25), "1.2 ms");
        assert_eq!(text(Kind::Filter, 0, 80.4), "80 Hz");
        assert_eq!(text(Kind::Chorus, 0, 0.8), "0.8 Hz");
        assert_eq!(text(Kind::Loudness, 0, -16.0), "-16 LUFS");
        assert_eq!(text(Kind::Reverb, 1, 1.8), "1.8s");
    }

    #[test]
    fn a_handle_is_where_its_gain_is() {
        for db in [-12.0, -3.5, 0.0, 12.0] {
            assert_eq!(curve_db(curve_y(db, 104.0), 104.0), db);
        }
        for (n, hz) in BANDS.iter().enumerate() {
            assert_eq!(nearest_band(band_x(n, 250.0), 250.0), n);
            assert!((curve_hertz(band_x(n, 250.0), 250.0) / hz - 1.0).abs() < 0.05);
        }
        assert_eq!(
            (nearest_band(-5.0, 250.0), nearest_band(900.0, 250.0)),
            (0, 9)
        );
    }
}
