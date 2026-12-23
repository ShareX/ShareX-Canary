//! The window: its layout, its keys, its file dialogs and what drives it.

use std::path::PathBuf;
use std::rc::Rc;

use nsh_core::element::desktop::current_window;
use nsh_core::element::{View, on_key_with};
use nsh_core::geometry::px;
use nsh_core::keymap::{Keystroke, When};
use nsh_core::prelude::*;
use sharex_l10n::{helpers as hl, tools as t, tr, video_editor as v};
use sharex_nsh_media_ui::dialog::{FileDialog, filter};
use sharex_nsh_media_ui::window::{Frame, bind_keys, editor_window, surface};
use sharex_nsh_ui::ShareXTheme;
use sharex_video_editor::{file, probe};

use crate::VideoEditorServices;
use crate::chrome::{access_keys, gutter, open_menu, question, status_bar, top_bar};
use crate::editor::{Ask, VideoEditor};
use crate::export_dialog::export_dialog;
use crate::inspector::inspector;
use crate::panels::Panel;
use crate::properties::tool_rail;
use crate::shelf::shelf;
use crate::stage_view::{stage, transport};
use crate::timeline_view::timeline;
use crate::ui::Handle;

const SIZE: (f32, f32) = (1440.0, 900.0);
const LEAST: (f32, f32) = (980.0, 620.0);
/// Shows the file dialog that the editor asks for, and gives it the answer.
pub(crate) fn pick(h: Handle, ask: Ask) {
    let project = || filter(tr(v::ProjectFiles), &[file::EXTENSION]);
    let dialog = match &ask {
        Ask::Media { folder } => {
            let all = [&probe::VIDEO_EXTENSIONS[..], &probe::AUDIO_EXTENSIONS, &probe::IMAGE_EXTENSIONS].concat();
            FileDialog::open(tr(v::ImportMedia), filter(tr(v::MediaFiles), &all), folder.clone(), true)
        }
        Ask::Backdrop { folder } => FileDialog::open(tr(v::ChooseImage), filter(tr(hl::ImageHelpers_Image_files), &probe::IMAGE_EXTENSIONS), folder.clone(), false),
        Ask::Project => FileDialog::open(tr(v::OpenProject), project(), None, false),
        Ask::SaveProject { folder, name, .. } => FileDialog::save(tr(sharex_l10n::photo_editor::EditorCommands_Save), project(), folder.clone(), name.clone()),
        Ask::Export { folder, name, extension } => FileDialog::save(tr(v::ExportVideo), filter(tr(t::VideoTrimmer_VideoFiles), &[*extension]), folder.clone(), name.clone()),
    };
    dialog.ask(h, |e, chosen| match chosen {
        Ok(paths) => e.answer(ask, paths),
        Err(message) => e.show_error(message),
    });
}

/// The editor behind signals.
pub(crate) fn handle(t: ShareXTheme, editor: VideoEditor, close: Rc<dyn Fn()>) -> Handle {
    let h = Handle::new(t, editor, close);
    // What the preview needs to know of what is selected and under the pointer.
    effect(move || {
        h.see(|e| {
            let bypass = e.bypassed();
            e.player.set_bypass(bypass);
            let peeked = e.peeked();
            e.player.peek(peeked);
        });
    });
    h
}

/// The window. `files` gives the files to open, each once.
pub fn video_editor_window(t: ShareXTheme, open: Signal<bool>, files: Signal<Vec<PathBuf>>, services: VideoEditorServices, on_close: impl Fn() + 'static) -> impl IntoElement {
    let h = handle(t, VideoEditor::new(services), Rc::new(on_close));
    let frame = Frame { id: "sharex-nsh-video-editor", size: SIZE, least: LEAST };
    editor_window(h, frame, open, files, |e| format!("{} - {}", e.marked_name(), tr(v::WindowTitle)), workspace)
}

/// Everything in the window.
pub(crate) fn workspace(h: Handle) -> View {
    bind_keys(h, &KEYS);
    bind_menus(h);
    // The user may have put a missing file back meanwhile.
    current_window().on_focus_change(move |focused| {
        if focused {
            h.run(VideoEditor::retry_files);
        }
    });
    let room = signal(SIZE);
    let sizes = computed(move || {
        let (width, height) = room.get();
        h.see(|e| e.panels.fitted(width, height))
    });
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
                .child(view().h_full().flex_shrink_0().w(move || px(sizes.get().0)).child(shelf(h)))
                .child(gutter(h, Panel::Shelf, move || sizes.get_untracked().0))
                .child(tool_rail(h))
                .child(view().h_full().flex_1().min_w(px(0.0)).flex_col().child(stage(h)).child(transport(h)))
                .child(gutter(h, Panel::Inspector, move || sizes.get_untracked().1))
                .child(view().h_full().flex_shrink_0().w(move || px(sizes.get().1)).child(inspector(h))),
        )
        .child(gutter(h, Panel::Timeline, move || sizes.get_untracked().2))
        .child(view().w_full().flex_shrink_0().h(move || px(sizes.get().2)).child(timeline(h)))
        .child(status_bar(h));
    surface(h, "video-editor")
        .on_layout(move |at: &Bounds<Points>| room.set((at.size.width.0, at.size.height.0)))
        .child(editor)
        .child(h.region(export_dialog))
        .child(h.region(question))
}

/// The keys that act at the playhead or on the whole project: Ctrl (Command on a Mac), Shift and the key.
pub(crate) const KEYS: [(bool, bool, &str); 33] = [
    (true, false, "z"),
    (true, true, "z"),
    (true, false, "y"),
    (true, false, "n"),
    (true, false, "o"),
    (true, false, "s"),
    (true, true, "s"),
    (true, false, "i"),
    (true, false, "e"),
    (true, false, "d"),
    (true, false, "a"),
    (true, false, "="),
    (true, true, "="),
    (true, false, "plus"),
    (true, true, "plus"),
    (true, false, "-"),
    (true, false, "0"),
    (false, false, "space"),
    (false, false, "s"),
    (false, false, "q"),
    (false, false, "w"),
    (false, false, "n"),
    (false, false, "delete"),
    (false, false, "backspace"),
    (false, true, "delete"),
    (false, true, "backspace"),
    (false, false, "left"),
    (false, false, "right"),
    (false, true, "left"),
    (false, true, "right"),
    (false, false, "home"),
    (false, false, "end"),
    (false, false, "escape"),
];

/// Alt and a letter open a menu.
fn bind_menus(h: Handle) {
    for (menu, letter) in access_keys() {
        let stroke = format!("alt+{letter}");
        if Keystroke::parse_with(&stroke, apple_keys()).is_ok() {
            on_key_with(&stroke, KeyOptions { when: When::NotEditing, ..KeyOptions::default() }, move |_| {
                if !h.edit(|e| e.is_blocked()) {
                    open_menu(h, menu);
                }
            });
        }
    }
}
