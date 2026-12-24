//! The export of a video: its settings and what runs it.

use std::path::{Path, PathBuf};

use nsh_core::element::View;
use nsh_core::prelude::*;
use sharex_l10n::{main as mn, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_nsh_media_ui::dialog::dialog_buttons;
use sharex_nsh_media_ui::export::{Export, Exported, Exports, FileActions, export_dialog as dialog};
use sharex_video_editor::export::{ExportSettings, Format, Quality, export};
use sharex_video_editor::time::FrameRate;

use crate::editor::{Ask, Event, VideoEditor};
use crate::inspector::rate_text;
use crate::ui::{Handle, check_row, choice, row, text_button};

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Mp4 => "MP4 (H.264)",
        Format::Hevc => "MP4 (HEVC)",
        Format::WebM => "WebM (VP9)",
        Format::Gif => "GIF",
    }
}

impl VideoEditor {
    pub(crate) fn open_export(&mut self) {
        if !self.project().is_empty() && !self.export.is_open() {
            self.player.pause();
            self.export_settings.keep_below(&self.history.present().canvas);
            self.export.open_settings();
            self.rebuild = true;
        }
    }

    /// Asks where to save.
    fn ask_export(&mut self) {
        let extension = self.export_settings.format.extension();
        let folder = self.path.as_deref().and_then(Path::parent).map(Path::to_path_buf).or_else(|| self.services.default_folder.clone()).unwrap_or_default();
        self.asks.push_back(Ask::Export { name: self.export_name(&folder, extension), folder, extension });
    }

    /// The project's name, unless that is a file the project reads.
    pub(crate) fn export_name(&self, folder: &Path, extension: &str) -> String {
        let name = format!("{}.{extension}", self.name());
        if self.project().media.iter().any(|m| m.path == folder.join(&name)) { format!("{} (2).{extension}", self.name()) } else { name }
    }

    pub(crate) fn start_export(&mut self, path: PathBuf) {
        self.rebuild = true;
        let (project, settings, send) = (self.project().clone(), self.export_settings.clone(), self.send.clone());
        self.export.start("video-editor-export", path, move |path, cancel, progress| export(&project, &settings, path, cancel, progress), move |run, result| {
            let _ = send.try_send(Event::Exported { run, result });
        });
    }

    pub(crate) fn exported(&mut self, run: u64, result: Exported) {
        if let (Some(path), Some(done)) = (self.export.finish(run, result), self.services.on_exported.clone()) {
            done(path);
        }
        self.rebuild = true;
    }
}

impl Exports for VideoEditor {
    fn export(&mut self) -> &mut Export {
        &mut self.export
    }

    fn file_actions(&self) -> FileActions {
        self.services.file_actions.clone()
    }
}

/// The dialog, when there is one.
pub(crate) fn export_dialog(h: Handle) -> View {
    dialog(h, tr(v::ExportVideo), || {
        let button = |name, accent, act: fn(&mut VideoEditor)| text_button(h, name, accent, |_| true, act);
        settings_rows(h).into_iter().fold(view(), View::child).child(dialog_buttons(vec![button(tr(ph::DialogBuilder_Cancel), false, VideoEditor::close_export), button(tr(ph::EditorCommands_Export), true, VideoEditor::ask_export)]))
    })
}

fn settings_rows(h: Handle) -> Vec<View> {
    let (s, canvas) = h.edit(|e| (e.export_settings.clone(), e.project().canvas.clone()));
    let pick = |name, items: Vec<String>, current: Option<usize>, set: Box<dyn Fn(&mut ExportSettings, usize)>| {
        row(
            name,
            choice(h, name, items, move |_| current.unwrap_or(0), move |e, n| {
                set(&mut e.export_settings, n);
                e.rebuild = true;
            }),
        )
    };
    // The canvas's own height, then the usual ones below it.
    let size = |height| {
        let (w, h) = ExportSettings { height, ..s.clone() }.size(&canvas);
        format!("{w} × {h}")
    };
    let heights: Vec<Option<u32>> = std::iter::once(None).chain([2160, 1440, 1080, 720, 480, 360].into_iter().filter(|&h| h < canvas.height).map(Some)).collect();
    // The canvas's own rate, or the most the format has, then the usual ones below it.
    let most = ExportSettings { rate: None, ..s.clone() }.frame_rate(&canvas);
    let rates: Vec<Option<FrameRate>> = std::iter::once(None).chain([60, 50, 30, 25, 20, 15, 10].into_iter().filter(|&r| f64::from(r) < most.as_f64()).map(|r| FrameRate::new(r, 1))).collect();
    let format = Format::ALL.iter().position(|&f| f == s.format);
    let mut rows = vec![pick(tr(mn::ApplicationSettingsWindow_Format), Format::ALL.iter().map(|&f| format_name(f).to_owned()).collect(), format, Box::new(|s, n| s.format = Format::ALL[n]))];
    let (names, now) = (heights.iter().map(|&h| size(h)).collect(), heights.iter().position(|&h| h == s.height));
    rows.push(pick(tr(t::VideoConverterWindow_Resolution), names, now, Box::new(move |s, n| s.height = heights[n])));
    let (names, now) = (rates.iter().map(|r| rate_text(r.unwrap_or(most))).collect(), rates.iter().position(|&r| r == s.rate));
    rows.push(pick(tr(v::FrameRate), names, now, Box::new(move |s, n| s.rate = rates[n])));
    if s.format != Format::Gif {
        let now = Quality::ALL.iter().position(|&q| q == s.quality);
        rows.push(pick(tr(t::VideoConverterWindow_Quality), Quality::ALL.iter().map(|&q| quality_name(q).to_owned()).collect(), now, Box::new(|s, n| s.quality = Quality::ALL[n])));
    }
    if s.format.has_hardware() {
        rows.push(check_row(h, tr(v::UseGraphicsCard), |e| e.export_settings.hardware, |_| true, |e| e.export_settings.hardware = !e.export_settings.hardware));
    }
    rows
}

fn quality_name(q: Quality) -> &'static str {
    tr(match q {
        Quality::Small => v::QualitySmall,
        Quality::Balanced => v::QualityBalanced,
        Quality::High => v::QualityHigh,
    })
}
