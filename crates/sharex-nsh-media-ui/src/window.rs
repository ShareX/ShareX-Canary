//! The window around an editor: what it is made as, the bar at its top, its keys and the files dropped on it.

use std::path::PathBuf;

use nsh_core::desktop::{WindowAttributes, WindowKind};
use nsh_core::element::desktop::{MenuItem, window as app_window};
use nsh_core::element::{View, on_key_with};
use nsh_core::geometry::{px, size};
use nsh_core::keymap::{OverFocused, When};
use nsh_core::prelude::*;
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::{colors as c, metrics as m};

use crate::controls::label;
use crate::{Editor, Handle};

/// What an editor's window is.
pub struct Frame {
    pub id: &'static str,
    pub size: (f32, f32),
    pub least: (f32, f32),
}

/// The window. `files` gives the files to open, each once. `name` goes before its title.
pub fn editor_window<E: Editor>(
    h: Handle<E>,
    frame: Frame,
    open: Signal<bool>,
    files: Signal<Vec<PathBuf>>,
    title: impl Fn(&mut E) -> String + 'static,
    content: fn(Handle<E>) -> View,
) -> impl IntoElement {
    effect(move || {
        if open.get() && !files.with(Vec::is_empty) {
            let given = files.get_untracked();
            files.set(Vec::new());
            untracked(|| h.run(|e| e.open_files(given)));
        }
    });
    let title = h.memo(title);
    app_window()
        .id(frame.id)
        .kind(WindowKind::Normal)
        .attributes({
            let mut a = WindowAttributes::default();
            a.close_on_press = Some(false);
            a.min_size = Some(Some(size(px(frame.least.0), px(frame.least.1))));
            a
        })
        .default_size(size(px(frame.size.0), px(frame.size.1)))
        .title(move || title.get())
        .open(move || open.get())
        .on_close_press(move |_| h.run(E::close))
        .content(move || content(h))
}

/// All of the window's content: it hears the keys and takes dropped files.
pub fn surface<E: Editor>(h: Handle<E>, id: &'static str) -> View {
    let covered = h.memo(|e| e.is_blocked());
    view()
        .test_id(id)
        .element_ref(&h.root)
        .focusable(true)
        .relative()
        .flex_1()
        .flex_col()
        .bg(c::GUTTER.to_hsla())
        .on_file_drop(move |e: &FileDropEvent| {
            let files: Vec<PathBuf> = e
                .uris
                .iter()
                .filter_map(|uri| local_drop(uri))
                .filter(|path| path.is_file())
                .collect();
            if !files.is_empty() && !covered.get_untracked() {
                let at = e.page_position.map(crate::controls::place);
                h.run(|e| e.drop_files(files, at));
            }
        })
}

/// The bar at the top: `left`, the name in the middle and `right` at the end.
pub fn title_bar<E: Editor>(
    h: Handle<E>,
    left: View,
    name: impl Fn(&mut E) -> String + 'static,
    right: View,
) -> View {
    let name = h.memo(name);
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(m::TITLE_BAR_HEIGHT))
        .bg(c::CHROME.to_hsla())
        .child(left.flex_1().flex_row().items_center().pl(px(4.0)))
        .child(
            view()
                .flex_shrink(1.0)
                .min_w(px(0.0))
                .px(px(12.0))
                .child(label(move || SharedString::from(name.get()), c::TEXT_DIM)),
        )
        .child(
            view()
                .flex_1()
                .flex_row()
                .justify_end()
                .pr(px(8.0))
                .child(right),
        )
}

/// A menu item with its keys, as the keymap writes them.
pub fn entry(name: &str, keys: &str, enabled: bool) -> MenuItem {
    let item = MenuItem::new(name).disabled(!enabled);
    if keys.is_empty() {
        item
    } else {
        item.shortcut(keys)
    }
}

/// A key as the keymap writes it: Ctrl (Command on a Mac), Shift and the key.
pub fn stroke(command: bool, shift: bool, key: &str) -> String {
    format!(
        "{}{}{key}",
        if command { "mod+" } else { "" },
        if shift { "shift+" } else { "" }
    )
}

/// Listens to `keys` in the window, wherever its keyboard focus is. A text box keeps the keys it uses itself.
pub fn bind_keys<E: Editor>(h: Handle<E>, keys: &[(bool, bool, &'static str)]) {
    for &(command, shift, key) in keys {
        let options = KeyOptions {
            repeat: matches!(key, "z" | "y" | "=" | "plus" | "-" | "left" | "right"),
            // After a click on a button, Space still plays.
            over_focused: OverFocused::Pointer,
            when: if key == "escape" {
                When::Always
            } else {
                When::Auto
            },
            ..KeyOptions::default()
        };
        on_key_with(&stroke(command, shift, key), options, move |_| {
            if h.typing.get_untracked() && key == "escape" {
                h.root.focus();
            } else {
                h.run(|e| {
                    e.shortcut(key, command, shift);
                });
            }
        });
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
    let path = if path.as_bytes().get(2) == Some(&b':') {
        &path[1..]
    } else {
        &path
    };
    Some(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_are_local_files_only() {
        assert_eq!(
            local_drop("file:///local/a%20b.mp4"),
            Some(PathBuf::from("/local/a b.mp4"))
        );
        assert_eq!(
            (
                local_drop("file://other/share"),
                local_drop("https://example.com/video"),
                local_drop("file:///bad%")
            ),
            (None, None, None)
        );
    }
}
