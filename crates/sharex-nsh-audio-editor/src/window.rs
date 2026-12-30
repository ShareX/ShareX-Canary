//! The window: its layout, its keys, its file dialogs and what drives it.

use std::path::PathBuf;
use std::rc::Rc;

use nsh_core::element::desktop::current_window;
use nsh_core::element::{View, on_key_with};
use nsh_core::geometry::px;
use nsh_core::keymap::{Keystroke, When};
use nsh_core::prelude::*;
use sharex_audio_editor::file;
use sharex_audio_editor::files::{AUDIO_EXTENSIONS, VIDEO_EXTENSIONS};
use sharex_audio_editor::player::Player;
use sharex_l10n::{audio_editor as a, photo_editor as ph, tr, video_editor as v};
use sharex_nsh_media_ui::dialog::{FileDialog, filter};
use sharex_nsh_media_ui::window::{Frame, bind_keys, editor_window, surface};
use sharex_nsh_ui::ShareXTheme;

use crate::AudioEditorServices;
use crate::chrome::{access_keys, action_bar, open_menu, question, status_bar, top_bar};
use crate::deck::{deck, record_menu};
use crate::editor::{Ask, AudioEditor, Handle};
use crate::export_dialog::export_dialog;
use crate::inspector::inspector;
use crate::timeline_view::timeline;

const SIZE: (f32, f32) = (1360.0, 820.0);
const LEAST: (f32, f32) = (980.0, 560.0);

/// What sound is read from: sound files and videos.
pub(crate) fn extensions() -> Vec<&'static str> {
    AUDIO_EXTENSIONS
        .iter()
        .chain(&VIDEO_EXTENSIONS)
        .copied()
        .filter(|&e| e != "gif")
        .collect()
}

/// Shows the file dialog that the editor asks for, and gives it the answer.
pub(crate) fn pick(h: Handle, ask: Ask) {
    let project = || filter(tr(a::AudioProjects), &[file::EXTENSION]);
    let dialog = match &ask {
        Ask::Audio { folder } => FileDialog::open(
            tr(a::AddAudio),
            filter(tr(a::AudioFiles), &extensions()),
            folder.clone(),
            true,
        ),
        Ask::Project => FileDialog::open(tr(v::OpenProject), project(), None, false),
        Ask::SaveProject { folder, name, .. } => FileDialog::save(
            tr(ph::EditorCommands_Save),
            project(),
            folder.clone(),
            name.clone(),
        ),
        Ask::Export {
            folder,
            name,
            extension,
        } => FileDialog::save(
            tr(a::ExportAudio),
            filter(tr(a::AudioFiles), &[*extension]),
            folder.clone(),
            name.clone(),
        ),
    };
    dialog.ask(h, |e, chosen| match chosen {
        Ok(paths) => e.answer(ask, paths),
        Err(message) => e.show_error(message),
    });
}

/// The window. `files` gives the files to open, each once.
pub fn audio_editor_window(
    t: ShareXTheme,
    open: Signal<bool>,
    files: Signal<Vec<PathBuf>>,
    services: AudioEditorServices,
    on_close: impl Fn() + 'static,
) -> impl IntoElement {
    let h = Handle::new(
        t,
        AudioEditor::new(services, Player::new),
        Rc::new(on_close),
    );
    let frame = Frame {
        id: "sharex-nsh-audio-editor",
        size: SIZE,
        least: LEAST,
    };
    editor_window(
        h,
        frame,
        open,
        files,
        |e| format!("{} - {}", e.marked_name(), tr(a::WindowTitle)),
        workspace,
    )
}

/// Everything in the window.
pub(crate) fn workspace(h: Handle) -> View {
    bind_keys(h, &KEYS);
    bind_menus(h);
    // The user may have put a missing file back meanwhile.
    current_window().on_focus_change(move |focused| {
        if focused {
            h.run(AudioEditor::retry_files);
        }
    });
    // A command that needs the menu of what to record asks for it.
    let asked = h.memo(|e| e.record_menu);
    effect(move || {
        if asked.get() {
            h.edit(|e| e.record_menu = false);
            record_menu(h);
        }
    });
    let width = signal(SIZE.0);
    let editor = view()
        .size_full()
        .flex_col()
        .child(top_bar(h))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .mt(px(2.0))
                .flex_row()
                .child(timeline(h))
                .child(inspector(h)),
        )
        .child(action_bar(h, width))
        .child(deck(h))
        .child(status_bar(h));
    surface(h, "audio-editor")
        .on_layout(move |at: &Bounds<Points>| width.set(at.size.width.0))
        .child(editor)
        .child(h.region(export_dialog))
        .child(h.region(question))
}

/// The keys of the editor: Ctrl (Command on a Mac), Shift and the key.
pub(crate) const KEYS: [(bool, bool, &str); 43] = [
    (true, false, "z"),
    (true, true, "z"),
    (true, false, "y"),
    (true, false, "n"),
    (true, false, "o"),
    (true, false, "s"),
    (true, true, "s"),
    (true, false, "i"),
    (true, false, "e"),
    (true, false, "x"),
    (true, false, "c"),
    (true, false, "v"),
    (true, false, "d"),
    (true, false, "a"),
    (true, false, "l"),
    (true, false, "t"),
    (true, false, "j"),
    (true, false, "="),
    (true, true, "="),
    (true, false, "plus"),
    (true, true, "plus"),
    (true, false, "-"),
    (true, false, "0"),
    (false, false, "z"),
    (false, false, "s"),
    (false, false, "q"),
    (false, false, "w"),
    (false, false, "m"),
    (false, false, "n"),
    (false, false, "l"),
    (false, false, "r"),
    (false, false, "delete"),
    (false, false, "backspace"),
    (false, true, "delete"),
    (false, true, "backspace"),
    (false, false, "space"),
    (false, false, "home"),
    (false, false, "end"),
    (false, false, "left"),
    (false, false, "right"),
    (false, true, "left"),
    (false, true, "right"),
    (false, false, "escape"),
];

/// Alt and a letter open a menu, and Alt with up and down makes the tracks taller and shorter.
fn bind_menus(h: Handle) {
    let options = || KeyOptions {
        when: When::NotEditing,
        ..KeyOptions::default()
    };
    for (menu, letter) in access_keys() {
        let stroke = format!("alt+{letter}");
        if Keystroke::parse_with(&stroke, apple_keys()).is_ok() {
            on_key_with(&stroke, options(), move |_| {
                if !h.edit(|e| e.is_blocked()) {
                    open_menu(h, menu);
                }
            });
        }
    }
    for (stroke, factor) in [("alt+up", 1.25), ("alt+down", 0.8)] {
        on_key_with(stroke, options(), move |_| {
            if !h.edit(|e| e.is_blocked()) {
                h.run(|e| e.scale_tracks(factor));
            }
        });
    }
}
