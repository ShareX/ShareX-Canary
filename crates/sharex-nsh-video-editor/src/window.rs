//! The window: its layout, its keys, its file dialogs and what drives it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use nsh_core::desktop::{WindowAttributes, WindowKind};
use nsh_core::element::desktop::{current_window, window as app_window};
use nsh_core::element::{Owner, View, on_key_with};
use nsh_core::keymap::{Keystroke, OverFocused, When};
use nsh_core::file_dialog::{FileFilter, OpenDialog, SaveDialog};
use nsh_core::geometry::{px, size};
use nsh_core::prelude::*;
use sharex_l10n::{helpers as hl, tools as t, tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::photo_editor::colors as c;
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
/// How often the picture and the playhead move while something runs.
const TICK: Duration = Duration::from_millis(16);

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Shows the file dialog that the editor asks for, and gives it the answer.
pub(crate) fn pick(h: Handle, ask: Ask) {
    let many = matches!(ask, Ask::Media { .. });
    let open = |title: &str, filter: FileFilter, folder: Option<PathBuf>| {
        let dialog = OpenDialog::files().title(title).multiple(many).filter(filter);
        folder.into_iter().fold(dialog, OpenDialog::directory)
    };
    let save = |title: &str, filter: FileFilter, folder: PathBuf, name: String| {
        let dialog = SaveDialog::new().title(title).file_name(name).filter(filter);
        if folder.as_os_str().is_empty() { dialog } else { dialog.directory(folder) }
    };
    let project = || FileFilter::new(tr(v::ProjectFiles), strings(&[file::EXTENSION]));
    let dialog = match &ask {
        Ask::Media { folder } => {
            let all = [&probe::VIDEO_EXTENSIONS[..], &probe::AUDIO_EXTENSIONS, &probe::IMAGE_EXTENSIONS].concat();
            Ok(open(tr(v::ImportMedia), FileFilter::new(tr(v::MediaFiles), strings(&all)), folder.clone()))
        }
        Ask::Backdrop { folder } => Ok(open(tr(v::ChooseImage), FileFilter::new(tr(hl::ImageHelpers_Image_files), strings(&probe::IMAGE_EXTENSIONS)), folder.clone())),
        Ask::Project => Ok(open(tr(v::OpenProject), project(), None)),
        Ask::SaveProject { folder, name, .. } => Err(save(tr(sharex_l10n::photo_editor::EditorCommands_Save), project(), folder.clone(), name.clone())),
        Ask::Export { folder, name, extension } => Err(save(tr(v::ExportVideo), FileFilter::new(tr(t::VideoTrimmer_VideoFiles), strings(&[*extension])), folder.clone(), name.clone())),
    };
    let closes = h.edit(|e| e.closes);
    let ask_user = async move {
        let answer = match dialog {
            Ok(dialog) => pick_paths(dialog).await.map(Option::unwrap_or_default),
            Err(dialog) => pick_save_path(dialog).await.map(|path| path.into_iter().collect()),
        };
        h.run(|e| match answer {
            // The window was closed meanwhile.
            _ if e.closes != closes => {}
            Ok(paths) => e.answer(ask, paths),
            Err(message) => e.show_error(message),
        });
    };
    h.for_window(|| spawn(ask_user));
}

/// The editor behind signals, and what drives it as long as the window is there.
pub(crate) fn handle(t: ShareXTheme, editor: VideoEditor, close: Rc<dyn Fn()>) -> Handle {
    let events = editor.events.clone();
    let h = Handle { ed: stored(RefCell::new(editor)), rev: signal(0), paint: signal(0), t, close: stored(close), typing: signal(false), root: element_ref(), owner: stored(Owner::current()) };
    spawn(async move {
        while let Ok(event) = events.recv().await {
            h.run(|e| e.take(event));
        }
    });
    let played = stored(Cell::new(false));
    set_interval(TICK, move || {
        let runs = h.edit(|e| e.player.is_playing() || e.is_exporting());
        // Once more after it stopped, to show where.
        if runs || played.with(|p| p.get()) {
            h.run(|e| {
                if runs {
                    e.poll();
                }
            });
        }
        played.with(|p| p.set(runs));
    });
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

/// The window. `opens` gives the files to open, each once.
pub fn video_editor_window(t: ShareXTheme, open: Signal<bool>, files: Signal<Vec<PathBuf>>, services: VideoEditorServices, on_close: impl Fn() + 'static) -> impl IntoElement {
    let h = handle(t, VideoEditor::new(services), Rc::new(on_close));
    effect(move || {
        if open.get() && !files.with(Vec::is_empty) {
            let given = files.get_untracked();
            files.set(Vec::new());
            untracked(|| h.run(|e| e.open_files(given)));
        }
    });
    let name = h.memo(|e| e.marked_name());
    app_window()
        .id("sharex-nsh-video-editor")
        .kind(WindowKind::Normal)
        .attributes({
            let mut a = WindowAttributes::default();
            a.close_on_press = Some(false);
            a.min_size = Some(Some(size(px(LEAST.0), px(LEAST.1))));
            a
        })
        .default_size(size(px(SIZE.0), px(SIZE.1)))
        .title(move || format!("{} - {}", name.get(), tr(v::WindowTitle)))
        .open(move || open.get())
        .on_close_press(move |_| h.run(VideoEditor::close))
        .content(move || workspace(h))
}

/// Everything in the window.
pub(crate) fn workspace(h: Handle) -> View {
    bind_keys(h);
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
    let covered = h.memo(|e| e.is_blocked());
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
    view()
        .test_id("video-editor")
        .element_ref(&h.root)
        .focusable(true)
        .relative()
        .flex_1()
        .flex_col()
        .bg(c::GUTTER.to_hsla())
        .on_layout(move |at: &Bounds<Points>| room.set((at.size.width.0, at.size.height.0)))
        .on_file_drop(move |e: &FileDropEvent| {
            let files: Vec<PathBuf> = e.uris.iter().filter_map(|uri| local_drop(uri)).filter(|path| path.is_file()).collect();
            if !files.is_empty() && !covered.get_untracked() {
                h.run(|e| e.open_files(files));
            }
        })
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

pub(crate) fn stroke(command: bool, shift: bool, key: &str) -> String {
    format!("{}{}{key}", if command { "mod+" } else { "" }, if shift { "shift+" } else { "" })
}

/// Listens to the keys of the window, wherever its keyboard focus is. A text box keeps the keys it uses itself.
fn bind_keys(h: Handle) {
    for (command, shift, key) in KEYS {
        let stroke = stroke(command, shift, key);
        let options = KeyOptions {
            repeat: matches!(key, "z" | "y" | "=" | "plus" | "-" | "left" | "right"),
            // After a click on a button, Space still plays.
            over_focused: OverFocused::Pointer,
            when: if key == "escape" { When::Always } else { When::Auto },
            ..KeyOptions::default()
        };
        on_key_with(&stroke, options, move |_| {
            if h.typing.get_untracked() && key == "escape" {
                h.root.focus();
            } else {
                h.run(|e| {
                    e.shortcut(key, command, shift);
                });
            }
        });
    }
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

/// A file drop gives a native absolute path or an escaped file URI.
fn local_drop(uri: &str) -> Option<PathBuf> {
    let Some(path) = uri.strip_prefix("file://") else {
        let path = PathBuf::from(uri);
        return path.is_absolute().then_some(path);
    };
    if !path.starts_with('/') || path.starts_with("//") {
        return None;
    }
    let mut bytes = path.bytes();
    let mut out = Vec::new();
    while let Some(b) = bytes.next() {
        out.push(if b == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            b
        });
    }
    let path = String::from_utf8(out).ok()?;
    #[cfg(windows)]
    let path = if path.as_bytes().get(2) == Some(&b':') { &path[1..] } else { &path };
    Some(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_are_local_files_only() {
        assert_eq!(local_drop("file:///local/a%20b.mp4"), Some(PathBuf::from("/local/a b.mp4")));
        assert_eq!((local_drop("file://other/share"), local_drop("https://example.com/video"), local_drop("file:///bad%")), (None, None, None));
    }
}
