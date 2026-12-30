//! The dialog that saves the project as a sound file.

use std::path::PathBuf;

use nsh_core::element::View;
use nsh_core::prelude::*;
use sharex_audio_editor::export::{Depth, ExportSettings, Format, Quality, export};
use sharex_audio_editor::time::Time;
use sharex_icons::app as i;
use sharex_l10n::{
    audio_editor as a, main as mn, photo_editor as ph, tools as t, tr, video_editor as v,
};
use sharex_nsh_media_ui::controls::{check_row, choice, row, text_button};
use sharex_nsh_media_ui::dialog::{dialog_buttons, message};
use sharex_nsh_media_ui::export::{self, Exported};

use crate::editor::{Ask, AudioEditor, Event, Handle};
use crate::ringtone::WARNING;

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Mp3 => "MP3",
        Format::M4a => "M4A (AAC)",
        Format::Wav => "WAV",
        Format::Flac => "FLAC",
        Format::Ogg => "OGG (Vorbis)",
        Format::Opus => "Opus",
        Format::M4r => tr(a::Ringtone),
    }
}

fn depth_name(d: Depth) -> String {
    match d {
        Depth::Bits16 => tr(a::Bits).replace("{0}", "16"),
        Depth::Bits24 => tr(a::Bits).replace("{0}", "24"),
        Depth::Float => tr(a::BitsFloat).replace("{0}", "32"),
    }
}

/// A quality with what it comes to in this format.
fn quality_name(q: Quality, settings: &ExportSettings) -> String {
    let name = tr(match q {
        Quality::Small => v::QualitySmall,
        Quality::Balanced => v::QualityBalanced,
        Quality::High => v::QualityHigh,
    });
    let rate = ExportSettings {
        quality: q,
        ..settings.clone()
    }
    .bit_rate()
        / 1000;
    format!(
        "{name} ({})",
        tr(a::KilobitsPerSecond).replace("{0}", &rate.to_string())
    )
}

impl AudioEditor {
    pub fn open_export(&mut self) {
        if !self.project().is_empty() && !self.export.is_open() && self.recording.is_none() {
            self.player.pause();
            // What it finds would change the part that is exported.
            self.cancel_ringtone();
            self.export.open_settings();
            self.rebuild = true;
        }
    }

    pub fn close_export(&mut self) {
        self.export.close();
        self.rebuild = true;
    }

    /// Asks where to save.
    pub fn ask_export(&mut self) {
        let extension = self.export_settings.format.extension();
        let folder = self.folder();
        // Not the name of a file the project reads.
        let taken = |name: &str| {
            self.project()
                .sources
                .iter()
                .any(|s| s.path == folder.join(name))
        };
        let mut name = format!("{}.{extension}", self.name());
        let mut number = 2;
        while taken(&name) {
            name = format!("{} ({number}).{extension}", self.name());
            number += 1;
        }
        self.asks.push_back(Ask::Export {
            folder,
            name,
            extension,
        });
    }

    pub fn start_export(&mut self, path: PathBuf) {
        let settings = ExportSettings {
            range: self.selection.range().filter(|_| self.export_selection),
            ..self.export_settings.clone()
        };
        let (project, library, measures, send) = (
            self.project().clone(),
            self.library.clone(),
            self.player.measures().clone(),
            self.send.clone(),
        );
        self.export.start(
            "audio-editor-export",
            path,
            move |path, cancel, progress| {
                export(
                    &project, &library, &measures, &settings, path, cancel, progress,
                )
            },
            move |run, result| {
                let _ = send.try_send(Event::Exported { run, result });
            },
        );
        self.rebuild = true;
    }

    pub fn exported(&mut self, run: u64, result: Exported) {
        if let Some(path) = self.export.finish(run, result)
            && let Some(done) = &self.services.on_exported
        {
            done(path);
        }
        self.rebuild = true;
    }

    /// How long the file will be.
    fn exported_length(&self) -> Time {
        self.selection
            .range()
            .filter(|_| self.export_selection)
            .map_or_else(|| self.project().duration(), |(from, to)| to - from)
    }
}

/// A choice between values, with what it is at the left.
fn choose<T: Copy + PartialEq + 'static>(
    h: Handle,
    name: &'static str,
    all: Vec<(T, String)>,
    now: impl Fn(&mut AudioEditor) -> T + 'static,
    set: fn(&mut ExportSettings, T),
) -> View {
    let (values, names): (Vec<T>, Vec<String>) = all.into_iter().unzip();
    let kept = values.clone();
    row(
        name,
        choice(
            h,
            name,
            names,
            move |e| {
                let now = now(e);
                kept.iter().position(|v| *v == now).unwrap_or(0)
            },
            move |e, n| {
                set(&mut e.export_settings, values[n]);
                // The other rows depend on it.
                e.rebuild = true;
            },
        ),
    )
}

fn settings(h: Handle) -> View {
    let (s, project, has_range, length, limit) = h.edit(|e| {
        (
            e.export_settings.clone(),
            e.project().clone(),
            e.selection.range().is_some(),
            e.exported_length(),
            e.ringtone.limit,
        )
    });
    let mut all = view()
        .flex_col()
        .gap(nsh_core::geometry::px(8.0))
        .child(choose(
            h,
            tr(mn::ApplicationSettingsWindow_Format),
            Format::ALL
                .iter()
                .map(|&f| (f, format_name(f).to_owned()))
                .collect(),
            |e| e.export_settings.format,
            |s, format| {
                s.format = format;
                s.rate = None;
            },
        ));
    let depths = s.format.depths();
    if !depths.is_empty() {
        all = all.child(choose(
            h,
            tr(a::BitDepth),
            depths.iter().map(|&d| (d, depth_name(d))).collect(),
            |e| e.export_settings.sample_depth(),
            |s, depth| s.depth = depth,
        ));
    } else {
        all = all.child(choose(
            h,
            tr(t::VideoConverterWindow_Quality),
            Quality::ALL
                .iter()
                .map(|&q| (q, quality_name(q, &s)))
                .collect(),
            |e| e.export_settings.quality,
            |s, quality| s.quality = quality,
        ));
    }
    let hertz = |rate: u32| tr(a::Hertz).replace("{0}", &rate.to_string());
    all = all
        .child(choose(
            h,
            tr(a::SampleRate),
            s.format.rates().iter().map(|&r| (r, hertz(r))).collect(),
            move |e| e.export_settings.sample_rate(&project),
            |s, rate| s.rate = Some(rate),
        ))
        .child(check_row(
            h,
            tr(a::Mono),
            |e| e.export_settings.mono,
            |_| true,
            |e| {
                e.export_settings.mono ^= true;
                e.rebuild = true;
            },
        ));
    if has_range {
        all = all.child(check_row(
            h,
            tr(a::OnlySelection),
            |e| e.export_selection,
            |_| true,
            |e| {
                e.export_selection ^= true;
                e.rebuild = true;
            },
        ));
    }
    if s.format == Format::M4r && length > Time::from_seconds(f64::from(limit)) {
        all = all.child(message(
            i::WARNING,
            WARNING,
            tr(a::RingtoneTooLong).replace("{0}", &limit.to_string()),
        ));
    }
    all.child(dialog_buttons(vec![
        text_button(
            h,
            tr(ph::DialogBuilder_Cancel),
            false,
            |_| true,
            |e| e.close_export(),
        ),
        text_button(
            h,
            tr(ph::EditorCommands_Export),
            true,
            |_| true,
            AudioEditor::ask_export,
        ),
    ]))
}

pub(crate) fn export_dialog(h: Handle) -> View {
    export::export_dialog(h, tr(a::ExportAudio), || settings(h))
}
