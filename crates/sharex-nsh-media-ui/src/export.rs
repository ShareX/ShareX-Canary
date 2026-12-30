//! Saving a file while a dialog over the editor shows how far it is.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use nsh_core::element::View;
use nsh_core::geometry::{px, relative};
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{main as mn, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_media::save::Outcome;
use sharex_media::time::{Time, format_time};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::controls::{label, text_button};
use crate::dialog::{dialog, dialog_buttons, message};
use crate::{Callback, Editor, Handle, thread};

const WIDTH: f32 = 400.0;

enum State {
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

impl Drop for State {
    /// An export stops with its window.
    fn drop(&mut self) {
        if let Self::Running { cancel, .. } = self {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// The export of an editor and its dialog.
#[derive(Default)]
pub struct Export {
    state: Option<State>,
    runs: u64,
    /// Whether the dialog starts with settings, which a cancelled export goes back to.
    has_settings: bool,
}

/// How an export ended.
pub type Exported = Result<Outcome, String>;

impl Export {
    /// An export whose dialog starts with settings.
    pub fn with_settings() -> Self {
        Self {
            has_settings: true,
            ..Self::default()
        }
    }

    /// Whether the dialog is there.
    pub fn is_open(&self) -> bool {
        self.state.is_some()
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, Some(State::Running { .. }))
    }

    pub fn open_settings(&mut self) {
        self.state = Some(State::Settings);
    }

    /// Closes the dialog; a running export has to be cancelled first.
    pub fn close(&mut self) {
        if !self.is_running() {
            self.state = None;
        }
    }

    /// Stops the export and forgets it.
    pub fn let_go(&mut self) {
        self.state = None;
    }

    /// Runs `work` on a thread `name`, which gets the path, whether to stop and where to tell the part that is done. How it
    /// ended goes to `report`, with the number of this run for [`Self::finish`].
    pub fn start(
        &mut self,
        name: &str,
        path: PathBuf,
        work: impl FnOnce(&Path, &AtomicBool, &dyn Fn(f64)) -> anyhow::Result<Outcome> + Send + 'static,
        report: impl FnOnce(u64, Exported) + Send + 'static,
    ) {
        if self.is_running() {
            return;
        }
        let (cancel, progress) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
        );
        self.runs += 1;
        self.state = Some(State::Running {
            path: path.clone(),
            cancel: cancel.clone(),
            progress: progress.clone(),
            since: Instant::now(),
        });
        let run = self.runs;
        thread(name, move || {
            let work = || {
                work(&path, &cancel, &|done| {
                    progress.store(done.to_bits(), Ordering::Relaxed)
                })
            };
            // The dialog must not run on for good when an encoder fails badly.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the export stopped unexpectedly")));
            report(run, result.map_err(|e| format!("{e:#}")));
        });
    }

    /// Takes in how a run ended. Gives the file when it was saved.
    pub fn finish(&mut self, run: u64, result: Exported) -> Option<PathBuf> {
        let Some(State::Running { path, .. }) = self.state.as_ref().filter(|_| run == self.runs)
        else {
            return None;
        };
        let path = path.clone();
        let saved = matches!(result, Ok(Outcome::Saved));
        self.state = match result {
            Ok(Outcome::Saved) => Some(State::Done(path.clone())),
            Ok(Outcome::Cancelled) => self.start_state(),
            Err(e) => {
                log::warn!("the export failed: {e}");
                Some(State::Failed(e))
            }
        };
        saved.then_some(path)
    }

    fn start_state(&self) -> Option<State> {
        self.has_settings.then_some(State::Settings)
    }

    fn cancel(&self) {
        if let Some(State::Running { cancel, .. }) = &self.state {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// How much is done, and the seconds it took.
    fn progress(&self) -> (f64, f64) {
        match &self.state {
            Some(State::Running {
                progress, since, ..
            }) => (
                f64::from_bits(progress.load(Ordering::Relaxed)),
                since.elapsed().as_secs_f64(),
            ),
            _ => (0.0, 0.0),
        }
    }
}

/// What the app does with a file that was saved.
#[derive(Clone, Default)]
pub struct FileActions {
    pub upload_file: Option<Callback<PathBuf>>,
    /// Shows a file in its folder.
    pub show_file: Option<Callback<PathBuf>>,
    /// Opens a file with its app.
    pub open_file: Option<Callback<PathBuf>>,
}

/// An editor that saves with [`Export`].
pub trait Exports: Editor {
    fn export(&mut self) -> &mut Export;
    fn file_actions(&self) -> FileActions;

    /// Closes the dialog, unless an export runs.
    fn close_export(&mut self) {
        self.export().close();
        self.rebuild();
    }
}

/// The time left as it is shown, once there is something to judge it by.
fn time_left(done: f64, taken: f64) -> Option<String> {
    let left = Time::from_seconds(taken / done * (1.0 - done));
    (done > 0.03 && taken > 1.0).then(|| {
        format_time(left)
            .split('.')
            .next()
            .unwrap_or_default()
            .to_owned()
    })
}

/// What the dialog shows, without what only its thread needs.
enum Shown {
    Settings,
    Running,
    Done(PathBuf),
    Failed(String),
}

/// The dialog, when there is one. `settings` is what it starts with.
pub fn export_dialog<E: Exports>(
    h: Handle<E>,
    title: &'static str,
    settings: impl FnOnce() -> View,
) -> View {
    let shown = h.edit(|e| {
        Some(match e.export().state.as_ref()? {
            State::Settings => Shown::Settings,
            State::Running { .. } => Shown::Running,
            State::Done(path) => Shown::Done(path.clone()),
            State::Failed(why) => Shown::Failed(why.clone()),
        })
    });
    let palette = h.t.palette();
    let button = |name, accent, act: fn(&mut E)| text_button(h, name, accent, |_| true, act);
    let body = match shown {
        None => return view(),
        Some(Shown::Settings) => settings(),
        Some(Shown::Running) => {
            // To the tenth of a percent, which is finer than a pixel.
            let done = h.memo(|e| (e.export().progress().0 * 1000.0).round() / 1000.0);
            let left = h.memo(|e| {
                let (done, taken) = e.export().progress();
                time_left(done, taken).unwrap_or_default()
            });
            let state = move || {
                SharedString::from(
                    tr(v::Exporting).replace("{0}", &format!("{:.0}", done.get() * 100.0)),
                )
            };
            view()
                .child(
                    view()
                        .flex_row()
                        .justify_between()
                        .child(label(state, c::TEXT))
                        .child(label(move || SharedString::from(left.get()), c::TEXT_DIM)),
                )
                .child(
                    view()
                        .h(px(6.0))
                        .w_full()
                        .rounded(px(3.0))
                        .overflow_hidden()
                        .bg(Rgba8 { a: 0x30, ..c::TEXT }.to_hsla())
                        .child(
                            view()
                                .h_full()
                                .w(move || relative(done.get() as f32))
                                .bg(move || h.t.accent()),
                        ),
                )
                .child(dialog_buttons(vec![button(
                    tr(ph::DialogBuilder_Cancel),
                    false,
                    |e| e.export().cancel(),
                )]))
        }
        Some(Shown::Done(path)) => {
            let does = h.edit(|e| e.file_actions());
            let act = |name, does: Option<Callback<PathBuf>>, closes: bool| {
                let path = path.clone();
                does.map(|does| {
                    text_button(
                        h,
                        name,
                        false,
                        |_| true,
                        move |e: &mut E| {
                            does(path.clone());
                            if closes {
                                e.close_export();
                            }
                        },
                    )
                })
            };
            let mut buttons: Vec<View> = [
                act(
                    tr(mn::ApplicationSettingsWindow_Upload),
                    does.upload_file,
                    true,
                ),
                act(tr(v::ShowFile), does.show_file, false),
                act(tr(t::AnimatedGifTrimmer_Play), does.open_file, false),
            ]
            .into_iter()
            .flatten()
            .collect();
            buttons.push(button(
                tr(ph::ToolbarCustomizeDialog_Done),
                true,
                E::close_export,
            ));
            view()
                .child(message(
                    i::CIRCLE_CHECK,
                    palette.status_success,
                    tr(v::Exported).replace("{0}", &path.display().to_string()),
                ))
                .child(dialog_buttons(buttons))
        }
        Some(Shown::Failed(why)) => view()
            .child(message(
                i::CIRCLE_X,
                palette.status_error,
                tr(v::ExportFailed).replace("{0}", &why),
            ))
            .child(dialog_buttons(vec![button(
                tr(ph::EditorCommands_Close),
                false,
                |e| {
                    let export = e.export();
                    export.state = export.start_state();
                    e.rebuild();
                },
            )])),
    };
    dialog(h, "export-dialog", title, WIDTH, body, E::close_export)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_waits_for_something_to_judge_by() {
        assert_eq!((time_left(0.0, 5.0), time_left(0.5, 0.5)), (None, None));
        assert!(time_left(0.5, 30.0).is_some_and(|left| left.ends_with("30")));
    }

    #[test]
    fn only_the_last_run_ends_the_export() {
        for (settings, mut export) in [(true, Export::with_settings()), (false, Export::default())]
        {
            let (send, ended) = std::sync::mpsc::channel();
            let report = move |run, result| send.send((run, result)).unwrap();
            export.start(
                "test",
                "a.m4r".into(),
                |_, _, progress| {
                    progress(0.5);
                    Ok(Outcome::Saved)
                },
                report.clone(),
            );
            let (run, result) = ended.recv().unwrap();
            assert_eq!(export.finish(run + 1, Ok(Outcome::Saved)), None);
            assert!(export.is_running());
            assert_eq!(export.finish(run, result), Some("a.m4r".into()));
            export.start(
                "test",
                "a.m4r".into(),
                |_, _, _| Ok(Outcome::Cancelled),
                report,
            );
            let (run, result) = ended.recv().unwrap();
            assert_eq!(
                (export.finish(run, result), export.is_open()),
                (None, settings)
            );
        }
    }
}
