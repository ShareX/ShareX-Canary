//! Dialogs over an editor, and the file dialogs of the desktop.

use std::path::PathBuf;

use nsh_core::element::View;
use nsh_core::file_dialog::{FileDialog as NshFileDialog, FileFilter};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{helpers as hl, photo_editor as ph, tr};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::controls::{STRIP, Tool, heading, icon, text_button};
use crate::{Editor, Handle};

/// A question or message over the window. `Then` is what to do once the changes are saved or given up.
#[derive(Clone)]
pub enum Dialog<Then> {
    Error(String),
    SaveChanges { question: String, then: Then },
}

/// A dialog over the editor, which it covers. `close` is what its close button does.
pub fn dialog<E: Editor>(
    h: Handle<E>,
    id: &'static str,
    title: &'static str,
    width: f32,
    body: View,
    close: fn(&mut E),
) -> View {
    let head = view()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(14.0))
        .pr(px(4.0))
        .bg(STRIP.to_hsla())
        .child(view().flex_1().child(heading(title, c::HEADER_TEXT)))
        .child(
            Tool::new(i::CLOSE, tr(ph::EditorCommands_Close))
                .size(26.0, 24.0, 12.0)
                .build(h, |_| true, close),
        );
    let frame = view()
        .test_id(id)
        .role(AccessibilityRole::Dialog)
        .label(title)
        .w(px(width))
        .overflow_hidden()
        .rounded(px(5.0))
        .border_1()
        .border_color(c::DIVIDER.to_hsla())
        .bg(c::CHROME.to_hsla())
        .child(head)
        .child(body.p(px(14.0)).gap(px(8.0)));
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .bg(Rgba8 {
            r: 0,
            g: 0,
            b: 0,
            a: 0x80,
        }
        .to_hsla())
        .on_press_down(|_: &PressEvent| {})
        .child(frame)
}

/// Buttons at the end of a dialog.
pub fn dialog_buttons(buttons: Vec<View>) -> View {
    let mut all = view()
        .flex_row()
        .justify_end()
        .items_center()
        .gap(px(8.0))
        .pt(px(6.0));
    for button in buttons {
        all = all.child(button);
    }
    all
}

/// A sign and what it is about.
pub fn message(sign: &'static str, color: Rgba8, text: String) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(icon(sign, 22.0, color))
        .child(
            view().flex_1().min_w(px(0.0)).child(
                nsh_core::prelude::text(text)
                    .text_size(px(12.0))
                    .text_color(c::TEXT.to_hsla()),
            ),
        )
}

/// The names a window's questions and messages have for the tests, and what stands before a question.
pub struct Naming {
    pub title: &'static str,
    pub message: &'static str,
    pub question: &'static str,
    pub sign: &'static str,
}

/// The question or message there is over the window. `answer` takes `None` for Cancel.
pub fn question<E: Editor, Then>(
    h: Handle<E>,
    naming: Naming,
    shown: Option<Dialog<Then>>,
    answer: fn(&mut E, Option<bool>),
    cancel: fn(&mut E),
) -> View {
    const WIDTH: f32 = 440.0;
    let button = |name, accent, given: Option<bool>| {
        text_button(h, name, accent, |_| true, move |e| answer(e, given))
    };
    match shown {
        None => view(),
        Some(Dialog::Error(text)) => {
            let body = view()
                .child(message(i::CIRCLE_X, h.t.palette().status_error, text))
                .child(dialog_buttons(vec![button(
                    tr(hl::MyMessageBox_MyMessageBox_OK),
                    true,
                    None,
                )]));
            dialog(h, naming.message, naming.title, WIDTH, body, cancel)
        }
        Some(Dialog::SaveChanges { question, .. }) => {
            let body = view()
                .child(message(naming.sign, c::TEXT, question))
                .child(dialog_buttons(vec![
                    button(tr(ph::DialogBuilder_Cancel), false, None),
                    button(tr(hl::MyMessageBox_MyMessageBox_No), false, Some(false)),
                    button(tr(hl::MyMessageBox_MyMessageBox_Yes), true, Some(true)),
                ]));
            dialog(h, naming.question, naming.title, WIDTH, body, cancel)
        }
    }
}

/// A file dialog of the desktop.
pub enum FileDialog {
    Open { dialog: NshFileDialog, many: bool },
    Save(NshFileDialog),
}

/// The files of `name` by their extensions.
pub fn filter(name: &str, extensions: &[&str]) -> FileFilter {
    FileFilter::new(
        name,
        extensions.iter().map(|&s| s.to_owned()).collect::<Vec<_>>(),
    )
}

impl FileDialog {
    /// Asks for a file, or for some when `many`.
    pub fn open(title: &str, files: FileFilter, folder: Option<PathBuf>, many: bool) -> Self {
        let mut dialog = NshFileDialog::new().title(title).filter(files);
        if let Some(dir) = folder {
            dialog = dialog.directory(dir);
        }
        Self::Open { dialog, many }
    }

    /// Asks where to save.
    pub fn save(title: &str, files: FileFilter, folder: PathBuf, name: String) -> Self {
        let dialog = NshFileDialog::new()
            .title(title)
            .file_name(name)
            .filter(files);
        Self::Save(if folder.as_os_str().is_empty() {
            dialog
        } else {
            dialog.directory(folder)
        })
    }

    /// Shows it and gives the editor what the user chose, or why there was no dialog.
    pub fn ask<E: Editor>(
        self,
        h: Handle<E>,
        answer: impl FnOnce(&mut E, Result<Vec<PathBuf>, String>) + 'static,
    ) {
        let closes = h.edit(|e| e.closes());
        let ask_user = async move {
            let chosen = match self {
                Self::Open { dialog, many: true } => dialog.open_files().await,
                Self::Open {
                    dialog,
                    many: false,
                } => dialog.open_file().await.map(|p| p.into_iter().collect()),
                Self::Save(dialog) => dialog
                    .save_file()
                    .await
                    .map(|path| path.into_iter().collect()),
            };
            h.run(|e| {
                // Unless the window was closed meanwhile.
                if e.closes() == closes {
                    answer(e, chosen);
                }
            });
        };
        h.for_window(|| spawn(ask_user));
    }
}
