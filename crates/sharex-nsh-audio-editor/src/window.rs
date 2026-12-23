//! The window: its layout, its keys and its file dialogs.

use std::path::PathBuf;
use std::rc::Rc;

use nsh_core::element::View;
use nsh_core::element::desktop::current_window;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::{app as i, video_editor as vi};
use sharex_l10n::{audio_editor as a, image_editor as im, photo_editor as ph, tools as t, tr, video_editor as v};
use sharex_nsh_media_ui::controls::{Tool, label, text_button};
use sharex_nsh_media_ui::dialog::{self, FileDialog, Naming, filter};
use sharex_nsh_media_ui::export::export_dialog;
use sharex_nsh_media_ui::timeline::zoom_tools;
use sharex_nsh_media_ui::transport::{play_button, transport};
use sharex_nsh_media_ui::window::{Frame, bind_keys, editor_window, surface, title_bar};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::photo_editor::{colors as c, metrics as m};
use sharex_video_editor::probe;

use crate::AudioEditorServices;
use crate::editor::{Ask, AudioEditor, Handle};
use crate::panel::{format_name, panel};
use crate::wave::CLOSEST;
use crate::wave_view::wave;

const SIZE: (f32, f32) = (1060.0, 520.0);
const LEAST: (f32, f32) = (760.0, 400.0);

/// The files it opens: sounds, and videos for their sound.
pub(crate) fn extensions() -> Vec<&'static str> {
    [&probe::AUDIO_EXTENSIONS[..], &probe::VIDEO_EXTENSIONS].concat()
}

/// Shows the file dialog that the editor asks for, and gives it the answer.
pub(crate) fn pick(h: Handle, ask: Ask) {
    let dialog = match &ask {
        Ask::Sound { folder } => FileDialog::open(tr(a::WindowTitle), filter(tr(a::SoundFiles), &extensions()), folder.clone(), false),
        Ask::Save { folder, name, format, .. } => FileDialog::save(tr(ph::EditorCommands_Save), filter(format_name(*format), &[format.extension()]), folder.clone(), name.clone()),
    };
    dialog.ask(h, |e, chosen| match chosen {
        Ok(paths) => e.answer(ask, paths),
        Err(message) => e.show_error(message),
    });
}

/// The window. `files` gives the file to open, once.
pub fn audio_editor_window(t: ShareXTheme, open: Signal<bool>, files: Signal<Vec<PathBuf>>, services: AudioEditorServices, on_close: impl Fn() + 'static) -> impl IntoElement {
    let h = Handle::new(t, AudioEditor::new(services), Rc::new(on_close));
    let frame = Frame { id: "sharex-nsh-audio-editor", size: SIZE, least: LEAST };
    let title = |e: &mut AudioEditor| if e.has_sound() { format!("{} - {}", e.marked_name(), tr(a::WindowTitle)) } else { tr(a::WindowTitle).to_owned() };
    editor_window(h, frame, open, files, title, workspace)
}

/// Everything in the window.
pub(crate) fn workspace(h: Handle) -> View {
    bind_keys(h, &KEYS);
    // The user may have put a missing file back meanwhile.
    current_window().on_focus_change(move |focused| {
        if focused {
            h.run(AudioEditor::retry_file);
        }
    });
    let has_sound = h.memo(|e| e.has_sound());
    let left = view().flex_1().min_w(px(0.0)).h_full().flex_col().child(h.region(wave)).child(player_bar(h));
    let side = view()
        .h_full()
        .flex_shrink_0()
        .w(move || px(if has_sound.get() { crate::panel::WIDTH + 2.0 } else { 0.0 }))
        .child(h.region(panel));
    let middle = view().flex_1().min_h(px(0.0)).mt(px(2.0)).flex_row().child(left).child(side);
    let editor = view().size_full().flex_col().child(top_bar(h)).child(middle).child(status_bar());
    surface(h, "audio-editor")
        .child(editor)
        .child(h.region(|h| export_dialog(h, tr(a::WindowTitle), view)))
        .child(h.region(question))
}

fn top_bar(h: Handle) -> View {
    let left = view()
        .gap(px(2.0))
        .child(Tool::new(i::FOLDER_OPEN, tr(t::VideoEditor_Open)).build(h, |_| true, AudioEditor::browse))
        .child(Tool::new(i::UNDO, tr(ph::EditorCommands_Undo)).build(h, |e| e.history.can_undo(), AudioEditor::undo))
        .child(Tool::new(i::REDO, tr(ph::EditorCommands_Redo)).build(h, |e| e.history.can_redo(), AudioEditor::redo));
    title_bar(h, left, |e| e.marked_name(), text_button(h, tr(im::AnnotationToolbar_SaveasEllipsis), true, |e| e.has_sound(), AudioEditor::save_as))
}

/// The clock and the buttons under the waveform.
fn player_bar(h: Handle) -> View {
    let any = |e: &mut AudioEditor| e.has_sound();
    let gap = || view().w(px(12.0));
    let mut buttons = vec![
        Tool::new(vi::TRIM_START, tr(v::TrimStart)).build(h, any, AudioEditor::start_here),
        Tool::new(i::ARROW_LEFT_TO_LINE, tr(v::GoToStart)).build(h, any, AudioEditor::go_to_start),
        play_button(h, any),
        Tool::new(i::ARROW_RIGHT_TO_LINE, tr(v::GoToEnd)).build(h, any, AudioEditor::go_to_end),
        Tool::new(vi::TRIM_END, tr(v::TrimEnd)).build(h, any, AudioEditor::end_here),
        gap(),
    ];
    buttons.extend(zoom_tools(h, any, (0.5, CLOSEST), |e| e.wave.view.zoom, AudioEditor::zoom, AudioEditor::fit));
    transport(h, |e| e.duration(), buttons)
}

fn status_bar() -> View {
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .mt(px(m::STATUS_MARGIN_TOP))
        .h(px(m::STATUS_HEIGHT))
        .px(px(12.0))
        .bg(c::CHROME.to_hsla())
        .child(label(tr(a::StatusHint), c::TEXT_DIM).text_size(px(m::SMALL_FONT_SIZE)))
}

/// The question or message there is over the window.
fn question(h: Handle) -> View {
    let naming = Naming { title: tr(a::WindowTitle), message: "audio-editor-message", question: "audio-editor-question", sign: i::AUDIO };
    dialog::question(h, naming, h.edit(|e| e.dialog.clone()), AudioEditor::answer_dialog, |e| e.answer_dialog(None))
}

/// The keys of the window: Ctrl (Command on a Mac), Shift and the key.
pub(crate) const KEYS: [(bool, bool, &str); 22] = [
    (true, false, "z"),
    (true, true, "z"),
    (true, false, "y"),
    (true, false, "o"),
    (true, false, "s"),
    (true, true, "s"),
    (true, false, "="),
    (true, true, "="),
    (true, false, "plus"),
    (true, true, "plus"),
    (true, false, "-"),
    (true, false, "0"),
    (false, false, "space"),
    (false, false, "q"),
    (false, false, "w"),
    (false, false, "left"),
    (false, false, "right"),
    (false, true, "left"),
    (false, true, "right"),
    (false, false, "home"),
    (false, false, "end"),
    (false, false, "escape"),
];
