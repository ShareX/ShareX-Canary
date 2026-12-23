//! The export: its settings, then its progress, over the editor.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use nsh_core::element::View;
use nsh_core::geometry::{px, relative};
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{main as mn, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::export::{ExportSettings, Format, Outcome, Quality, export};
use sharex_video_editor::time::{FrameRate, Time, format_time};

use crate::chrome::{dialog, dialog_buttons, message};
use crate::editor::{Ask, Event, VideoEditor, thread};
use crate::inspector::rate_text;
use crate::ui::{Handle, check_row, choice, label, row, text_button};

const WIDTH: f32 = 400.0;

pub(crate) enum ExportDialog {
    Settings,
    Running {
        path: PathBuf,
        cancel: Arc<AtomicBool>,
        /// The part that is done, as the bits of an `f64`.
        progress: Arc<AtomicU64>,
        since: Instant,
    },
    Done(PathBuf),
    Failed(String),
}

impl Drop for ExportDialog {
    /// An export stops with its window.
    fn drop(&mut self) {
        if let Self::Running { cancel, .. } = self {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn format_name(f: Format) -> &'static str {
    match f {
        Format::Mp4 => "MP4 (H.264)",
        Format::Hevc => "MP4 (HEVC)",
        Format::WebM => "WebM (VP9)",
        Format::Gif => "GIF",
    }
}

fn quality_name(q: Quality) -> &'static str {
    tr(match q {
        Quality::Small => v::QualitySmall,
        Quality::Balanced => v::QualityBalanced,
        Quality::High => v::QualityHigh,
    })
}

/// The time left as it is shown, once there is something to judge it by.
fn time_left(done: f64, taken: f64) -> Option<String> {
    let left = Time::from_seconds(taken / done * (1.0 - done));
    (done > 0.03 && taken > 1.0).then(|| format_time(left).split('.').next().unwrap_or_default().to_owned())
}

impl VideoEditor {
    pub(crate) fn open_export(&mut self) {
        if !self.project().is_empty() && self.export.is_none() {
            self.player.pause();
            self.export_settings.keep_below(&self.history.project().canvas);
            self.export = Some(ExportDialog::Settings);
            self.rebuild = true;
        }
    }

    pub(crate) fn is_exporting(&self) -> bool {
        matches!(self.export, Some(ExportDialog::Running { .. }))
    }

    /// Closes the dialog; a running export has to be cancelled first.
    pub(crate) fn close_export(&mut self) {
        if !self.is_exporting() {
            self.export = None;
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
        if self.is_exporting() {
            return;
        }
        let (cancel, progress) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
        self.export_runs += 1;
        self.export = Some(ExportDialog::Running { path: path.clone(), cancel: cancel.clone(), progress: progress.clone(), since: Instant::now() });
        self.rebuild = true;
        let (project, settings, send, run) = (self.project().clone(), self.export_settings.clone(), self.send.clone(), self.export_runs);
        thread("video-editor-export", move || {
            let work = || export(&project, &settings, &path, &cancel, |done| progress.store(done.to_bits(), Ordering::Relaxed));
            // The dialog must not run on for good when an encoder fails badly.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err(anyhow::anyhow!("the export stopped unexpectedly")));
            let _ = send.try_send(Event::Exported { run, result: result.map_err(|e| format!("{e:#}")) });
        });
    }

    pub(crate) fn exported(&mut self, run: u64, result: Result<Outcome, String>) {
        let Some(ExportDialog::Running { path, .. }) = self.export.as_ref().filter(|_| run == self.export_runs) else { return };
        let path = path.clone();
        self.export = Some(match result {
            Ok(Outcome::Saved) => {
                if let Some(done) = self.services.on_exported.clone() {
                    done(path.clone());
                }
                ExportDialog::Done(path)
            }
            Ok(Outcome::Cancelled) => ExportDialog::Settings,
            Err(e) => {
                log::warn!("exporting a video failed: {e}");
                ExportDialog::Failed(e)
            }
        });
        self.rebuild = true;
    }

    fn cancel_export(&mut self) {
        if let Some(ExportDialog::Running { cancel, .. }) = &self.export {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// How much is done, and the seconds it took.
    fn export_progress(&self) -> (f64, f64) {
        match &self.export {
            Some(ExportDialog::Running { progress, since, .. }) => (f64::from_bits(progress.load(Ordering::Relaxed)), since.elapsed().as_secs_f64()),
            _ => (0.0, 0.0),
        }
    }
}

/// What the dialog shows, without what only its thread needs.
enum Shown {
    Settings,
    Running,
    Done(PathBuf),
    Failed(String),
}

/// The dialog, when there is one.
pub(crate) fn export_dialog(h: Handle) -> View {
    let shown = h.edit(|e| {
        Some(match e.export.as_ref()? {
            ExportDialog::Settings => Shown::Settings,
            ExportDialog::Running { .. } => Shown::Running,
            ExportDialog::Done(path) => Shown::Done(path.clone()),
            ExportDialog::Failed(why) => Shown::Failed(why.clone()),
        })
    });
    let palette = h.t.palette();
    let button = |name, accent, act: fn(&mut VideoEditor)| text_button(h, name, accent, |_| true, act);
    let mut body = view();
    match shown {
        None => return view(),
        Some(Shown::Settings) => {
            for row in settings_rows(h) {
                body = body.child(row);
            }
            body = body.child(dialog_buttons(vec![button(tr(ph::DialogBuilder_Cancel), false, VideoEditor::close_export), button(tr(ph::EditorCommands_Export), true, VideoEditor::ask_export)]));
        }
        Some(Shown::Running) => {
            // To the tenth of a percent, which is finer than a pixel.
            let done = h.memo(|e| (e.export_progress().0 * 1000.0).round() / 1000.0);
            let left = h.memo(|e| {
                let (done, taken) = e.export_progress();
                time_left(done, taken).unwrap_or_default()
            });
            let state = move || SharedString::from(tr(v::Exporting).replace("{0}", &format!("{:.0}", done.get() * 100.0)));
            body = body
                .child(view().flex_row().justify_between().child(label(state, c::TEXT)).child(label(move || SharedString::from(left.get()), c::TEXT_DIM)))
                .child(
                    view()
                        .h(px(6.0))
                        .w_full()
                        .rounded(px(3.0))
                        .overflow_hidden()
                        .bg(sharex_theme::Rgba8 { a: 0x30, ..c::TEXT }.to_hsla())
                        .child(view().h_full().w(move || relative(done.get() as f32)).bg(move || h.t.accent())),
                )
                .child(dialog_buttons(vec![button(tr(ph::DialogBuilder_Cancel), false, VideoEditor::cancel_export)]));
        }
        Some(Shown::Done(path)) => {
            let services = h.edit(|e| e.services.clone());
            let act = |name, does: Option<crate::Callback<PathBuf>>, closes: bool| {
                let path = path.clone();
                does.map(|does| {
                    text_button(h, name, false, |_| true, move |e| {
                        does(path.clone());
                        if closes {
                            e.close_export();
                        }
                    })
                })
            };
            let mut buttons: Vec<View> =
                [act(tr(mn::ApplicationSettingsWindow_Upload), services.upload_file, true), act(tr(v::ShowFile), services.show_file, false), act(tr(t::AnimatedGifTrimmer_Play), services.open_file, false)].into_iter().flatten().collect();
            buttons.push(button(tr(ph::ToolbarCustomizeDialog_Done), true, VideoEditor::close_export));
            body = body.child(message(i::CIRCLE_CHECK, palette.status_success, tr(v::Exported).replace("{0}", &path.display().to_string()))).child(dialog_buttons(buttons));
        }
        Some(Shown::Failed(why)) => {
            body = body.child(message(i::CIRCLE_X, palette.status_error, tr(v::ExportFailed).replace("{0}", &why))).child(dialog_buttons(vec![button(tr(ph::EditorCommands_Close), false, |e| {
                e.export = Some(ExportDialog::Settings);
                e.rebuild = true;
            })]));
        }
    }
    dialog(h, "export-dialog", tr(v::ExportVideo), WIDTH, body, VideoEditor::close_export)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_waits_for_something_to_judge_by() {
        assert_eq!((time_left(0.0, 5.0), time_left(0.5, 0.5)), (None, None));
        assert!(time_left(0.5, 30.0).is_some_and(|left| left.ends_with("30")));
    }
}
