//! The panel on the right: the part to keep, how it sounds and what it is saved as.

use nsh_core::element::View;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{audio_editor as a, main as mn, screen_capture as sc, tools as t, tr, video_editor as v};
use sharex_nsh_media_ui::controls::{check_row, choice, icon, label, row, scrolled, section, slide, text_button};
use sharex_nsh_media_ui::export::quality_name;
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::export::{Quality, SoundFormat};
use sharex_video_editor::model::{Clip, MAX_VOLUME};
use sharex_video_editor::time::{Time, format_time};

use crate::editor::{AudioEditor, Handle, RINGTONE_LENGTH, RINGTONE_LIMIT, seconds};

pub(crate) const WIDTH: f32 = 300.0;
/// A part that is too long is only a warning: it can still be saved.
const WARN: Rgba8 = Rgba8::rgb(0xD9A441);
/// The longest fade, in seconds.
const LONGEST_FADE: f64 = 10.0;

pub(crate) fn panel(h: Handle) -> View {
    if !h.edit(|e| e.has_sound()) {
        return view();
    }
    view()
        .test_id("audio-panel")
        .w(px(WIDTH))
        .ml(px(2.0))
        .h_full()
        .flex_shrink_0()
        .flex_col()
        .bg(c::CHROME.to_hsla())
        .child(scrolled(view().flex_col().child(part(h)).child(sound(h)).child(saved_as(h))))
}

/// A name that is written elsewhere with a colon after it.
fn plain(name: &'static str) -> &'static str {
    name.trim_end_matches([':', '：', ' ', '\u{a0}', '\u{202f}'])
}

fn part(h: Handle) -> View {
    let length = h.memo(|e| format_time(e.length()));
    let can_shorten = h.memo(|e| e.format == SoundFormat::M4r && e.length() > seconds(RINGTONE_LENGTH));
    let shorten = tr(a::ShortenTo).replace("{0}", &RINGTONE_LENGTH.to_string());
    let shorten_row = view().child(nsh_core::element::dynamic(move || {
        if !can_shorten.get() {
            return view();
        }
        view().mt(px(4.0)).child(text_button(h, shorten.clone(), false, |_| true, AudioEditor::shorten))
    }));
    section(h, "part", tr(a::PartToKeep), None, vec![
        row(plain(tr(t::VideoTrimmer_Start)), time_box(h, "start", plain(tr(t::VideoTrimmer_Start)), |e| e.range().0, AudioEditor::set_start)),
        row(plain(tr(t::VideoTrimmer_End)), time_box(h, "end", plain(tr(t::VideoTrimmer_End)), |e| e.range().1, AudioEditor::set_end)),
        row(tr(v::Duration), label(move || SharedString::from(length.get()), c::TEXT)),
        shorten_row,
    ])
}

/// A time that can be typed. What is no time is taken back.
fn time_box(h: Handle, id: &'static str, name: &'static str, get: fn(&mut AudioEditor) -> Time, set: fn(&mut AudioEditor, Time)) -> View {
    let shown = h.memo(move |e| format_time(get(e)));
    // What is being typed, until it is taken.
    let typed = signal(None::<String>);
    let take = move || {
        let Some(text) = typed.get_untracked() else { return };
        typed.set(None);
        if let Some(time) = parse_time(&text) {
            h.run(|e| set(e, time));
        }
    };
    view()
        .w(px(110.0))
        .h(px(24.0))
        .px(px(8.0))
        .justify_center()
        .rounded(px(3.0))
        .border_1()
        .border_color(c::FIELD_BORDER.to_hsla())
        .bg(c::FIELD.to_hsla())
        .child(
            nsh_core::element::input()
                .test_id(id)
                .label(name)
                .select_text_on_focus(true)
                .value(move || typed.get().unwrap_or_else(|| shown.get()))
                .on_change(move |text: &str| {
                    if text != typed.get_untracked().unwrap_or_else(|| shown.get_untracked()) {
                        typed.set(Some(text.to_owned()));
                    }
                })
                .on_submit(move |_: &str| {
                    take();
                    h.root.focus();
                })
                .on_focus(move || h.typing.set(true))
                .on_blur(move || {
                    h.typing.set(false);
                    take();
                })
                .text_size(px(12.0))
                .text_color(c::TEXT.to_hsla()),
        )
}

/// A time as people write it: seconds, or minutes and hours before a colon.
fn parse_time(text: &str) -> Option<Time> {
    let text = text.trim().replace(',', ".");
    let mut total = 0.0;
    for part in text.split(':') {
        let part = part.trim();
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    (total < 1e6).then(|| Time::from_seconds(total))
}

fn sound(h: Handle) -> View {
    let slide = |name, range, step, rest, get: fn(&Clip) -> f64, show: fn(f64) -> String, id: &'static str, set: fn(&mut Clip, f64)| {
        slide(name, range, step, rest).build(h, move |e: &mut AudioEditor| e.clip().map(get), show, move |e, value| e.change_clip(id, |c| set(c, value)))
    };
    let check = |name, on: fn(&Clip) -> bool, toggle: fn(&mut Clip)| {
        check_row(h, name, move |e: &mut AudioEditor| e.clip().is_some_and(on), |_| true, move |e| {
            e.change_clip("check", toggle);
            e.history.close();
        })
    };
    let percent = |v: f64| format!("{:.0}%", v * 100.0);
    let short = |v: f64| tr(v::SecondsShort).replace("{0}", &format!("{v:.1}"));
    let fades = (0.0, LONGEST_FADE);
    section(h, "sound", tr(sc::FFmpegOptionsWindow_Audio), None, vec![
        slide(tr(v::Volume), (0.0, MAX_VOLUME), 0.01, 1.0, |c| c.sound.volume, percent, "volume", |c, v| c.sound.volume = v),
        slide(tr(v::FadeIn), fades, 0.1, 0.0, |c| c.sound.fade_in.seconds(), short, "fade-in", |c, v| c.sound.fade_in = Time::from_seconds(v).min(c.length)),
        slide(tr(v::FadeOut), fades, 0.1, 0.0, |c| c.sound.fade_out.seconds(), short, "fade-out", |c, v| c.sound.fade_out = Time::from_seconds(v).min(c.length)),
        check(tr(v::ReduceNoise), |c| c.sound.denoise, |c| c.sound.denoise = !c.sound.denoise),
        check(tr(v::EvenLoudness), |c| c.sound.level, |c| c.sound.level = !c.sound.level),
    ])
}

pub(crate) fn format_name(format: SoundFormat) -> &'static str {
    tr(match format {
        SoundFormat::M4r => a::Ringtone,
        SoundFormat::M4a => a::AudioFile,
    })
}

fn saved_as(h: Handle) -> View {
    let formats = SoundFormat::ALL.map(|f| format_name(f).to_owned()).to_vec();
    let qualities = Quality::ALL.map(|q| quality_name(q).to_owned()).to_vec();
    let format = choice(h, tr(mn::ApplicationSettingsWindow_Format), formats, |e| SoundFormat::ALL.iter().position(|f| *f == e.format).unwrap_or(0), |e, n| e.format = SoundFormat::ALL[n]);
    let quality = choice(h, tr(t::VideoConverterWindow_Quality), qualities, |e| Quality::ALL.iter().position(|q| *q == e.quality).unwrap_or(0), |e, n| e.quality = Quality::ALL[n]);
    section(h, "saved-as", tr(mn::ApplicationSettingsWindow_Format), None, vec![format, row(tr(t::VideoConverterWindow_Quality), quality), fitness(h)])
}

/// Whether the part is short enough for a ringtone.
fn fitness(h: Handle) -> View {
    let state = h.memo(|e| (e.format == SoundFormat::M4r, e.is_too_long()));
    let palette = h.t.palette();
    view().child(nsh_core::element::dynamic(move || {
        let (ringtone, long) = state.get();
        if !ringtone {
            return view();
        }
        let (sign, color, said) = if long { (i::WARNING, WARN, a::RingtoneTooLong) } else { (i::CIRCLE_CHECK, palette.status_success, a::RingtoneFits) };
        let said = tr(said).replace("{0}", &RINGTONE_LIMIT.to_string());
        view()
            .test_id("fitness")
            .flex_row()
            .gap(px(8.0))
            .mt(px(4.0))
            .child(icon(sign, 16.0, color))
            .child(view().flex_1().min_w(px(0.0)).child(text(said).text_size(px(12.0)).text_color(c::TEXT.to_hsla())))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_as_people_write_them() {
        let read = |text| parse_time(text).map(Time::seconds);
        assert_eq!([read("65.5"), read(" 1:05,5 "), read("01:05.50"), read("1:00:00")], [Some(65.5), Some(65.5), Some(65.5), Some(3600.0)]);
        assert_eq!([read(""), read("1:"), read("abc"), read("-3"), read("1.2.3"), read("inf")], [None; 6]);
        // What is shown can be typed again.
        assert_eq!(read(&format_time(Time::from_seconds(3725.25))), Some(3725.25));
    }

    #[test]
    fn names_lose_their_colon() {
        assert_eq!([plain("Start:"), plain("Début :"), plain("开始："), plain("End")], ["Start", "Début", "开始", "End"]);
    }
}
