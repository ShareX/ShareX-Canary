//! What is around the panels: the menus, the status bar, the gutters and the dialogs.

use nsh_core::element::View;
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{helpers as hl, image_editor as im, photo_editor as ph, tr, video_editor as v};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::{colors as c, metrics as m};
use sharex_video_editor::edit::Edge;
use sharex_video_editor::model::TrackKind;
use sharex_video_editor::time::{Time, format_time};

use crate::editor::{After, Dialog, VideoEditor};
use crate::inspector::rate_text;
use crate::panels::{GUTTER, Panel};
use crate::ui::{Handle, STRIP, Tool, heading, icon, label, place, text_button};

/// A menu item with its keys, as the keymap writes them.
pub(crate) fn entry(name: &str, keys: &str, enabled: bool) -> MenuItem {
    let item = MenuItem::new(name).disabled(!enabled);
    if keys.is_empty() { item } else { item.shortcut(keys) }
}

fn menu_names() -> [&'static str; 4] {
    [tr(ph::EditorCommands_MenuFile), tr(ph::EditorCommands_MenuEdit), tr(v::MenuClip), tr(ph::EditorCommands_MenuView)]
}

/// A menu's name without the mark of its access key.
fn plain(name: &str) -> String {
    name.replacen('_', "", 1)
}

/// The letter after the mark.
fn access_key(name: &str) -> Option<String> {
    let at = name.find('_')?;
    name[at + 1..].chars().next().map(|c| c.to_lowercase().collect())
}

/// Each menu that Alt and a letter open.
pub(crate) fn access_keys() -> Vec<(usize, String)> {
    menu_names().iter().enumerate().filter_map(|(n, name)| Some((n, access_key(name)?))).collect()
}

pub(crate) fn open_menu(h: Handle, menu: usize) {
    h.edit(VideoEditor::end_hover);
    let _ = popup_menu(menu_items(h, menu));
}

fn menu_items(h: Handle, menu: usize) -> Vec<MenuItem> {
    let item = |name, keys, enabled, act: fn(&mut VideoEditor)| entry(tr(name), keys, enabled).on_select(move || h.run(act));
    let line = MenuItem::separator;
    let (selected, any, undo, redo, splits, trims, detaches, snaps) = h.edit(|e| {
        let selected = e.selection.iter().any(|&id| e.project().is_editable(id));
        (selected, !e.project().is_empty(), e.history.can_undo(), e.history.can_redo(), e.can_split(), e.can_trim(), e.can_detach(), e.timeline.snapping)
    });
    match menu {
        0 => vec![
            item(v::NewProject, "mod+n", true, VideoEditor::new_project),
            item(v::OpenProject, "mod+o", true, VideoEditor::browse_project),
            line(),
            item(ph::EditorCommands_Save, "mod+s", true, |e| e.save(false, After::Nothing)),
            item(im::AnnotationToolbar_SaveasEllipsis, "mod+shift+s", true, |e| e.save(true, After::Nothing)),
            line(),
            item(v::ImportMedia, "mod+i", true, VideoEditor::browse_media),
            item(v::ExportVideo, "mod+e", any, VideoEditor::open_export),
            line(),
            item(ph::EditorCommands_Close, "", true, VideoEditor::close),
        ],
        1 => vec![
            item(ph::EditorCommands_Undo, "mod+z", undo, VideoEditor::undo),
            item(ph::EditorCommands_Redo, "mod+y", redo, VideoEditor::redo),
            line(),
            item(im::EditorView_Duplicate, "mod+d", selected, VideoEditor::duplicate),
            item(ph::EditorCommands_Delete, "delete", selected, |e| e.delete(false)),
            item(v::DeleteAndCloseGap, "shift+delete", selected, |e| e.delete(true)),
            line(),
            item(v::SelectAllClips, "mod+a", any, VideoEditor::select_all),
        ],
        2 => vec![
            item(v::Split, "s", splits, VideoEditor::split),
            item(v::TrimStart, "q", trims, |e| e.trim_to_playhead(Edge::Start)),
            item(v::TrimEnd, "w", trims, |e| e.trim_to_playhead(Edge::End)),
            line(),
            item(v::DetachSound, "", detaches, VideoEditor::detach_sound),
            line(),
            item(v::AddVisualTrack, "", true, |e| {
                e.edit(|p| p.add_track(TrackKind::Visual));
            }),
            item(v::AddSoundTrack, "", true, |e| {
                e.edit(|p| p.add_track(TrackKind::Sound));
            }),
        ],
        _ => vec![
            item(ph::EditorCommands_ZoomIn, "mod+=", any, |e| e.zoom_timeline(1.25)),
            item(ph::EditorCommands_ZoomOut, "mod+-", any, |e| e.zoom_timeline(0.8)),
            item(im::ZoomPickerDropdown_ZoomtoFit, "mod+0", any, VideoEditor::fit_timeline),
            line(),
            item(ph::EditorCommands_Snap, "n", true, VideoEditor::toggle_snapping).checked(snaps),
        ],
    }
}

/// The menus on the left, the project's name in the middle and the export on the right.
pub(crate) fn top_bar(h: Handle) -> View {
    let mut menus = view().flex_1().flex_row().items_center().pl(px(4.0));
    for (n, name) in menu_names().into_iter().enumerate() {
        menus = menus.child(
            nsh_base::button()
                .accessibility_label(plain(name))
                .on_press(move || open_menu(h, n))
                .h(px(m::MENU_HEADER_HEIGHT))
                .px(px(m::MENU_HEADER_PADDING_X))
                .justify_center()
                .rounded(px(m::MENU_HEADER_RADIUS))
                .hover(|s| s.bg(c::HOVER.to_hsla()))
                .child(label(plain(name), c::TEXT)),
        );
    }
    let name = h.memo(|e| e.marked_name());
    let export = text_button(h, tr(ph::EditorCommands_Export), true, |e| !e.project().is_empty(), VideoEditor::open_export);
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(m::TITLE_BAR_HEIGHT))
        .bg(c::CHROME.to_hsla())
        .child(menus)
        .child(view().flex_shrink(1.0).min_w(px(0.0)).px(px(12.0)).child(label(move || SharedString::from(name.get()), c::TEXT_DIM)))
        .child(view().flex_1().flex_row().justify_end().pr(px(8.0)).child(export))
}

/// The picture's size and rate, the project's length, and what the mouse and the keys do.
pub(crate) fn status_bar(h: Handle) -> View {
    let small = |t: Text| t.text_size(px(m::SMALL_FONT_SIZE));
    let canvas = h.memo(|e| {
        let canvas = &e.project().canvas;
        (canvas.width, canvas.height, rate_text(canvas.rate))
    });
    let length = h.memo(|e| format_time(e.project().duration().max(Time::ZERO)));
    let size = move || canvas.with(|c| SharedString::from(format!("{} × {}", c.0, c.1)));
    let rate = move || canvas.with(|c| SharedString::from(format!("{}: {}", tr(v::FrameRate), c.2)));
    let length = move || SharedString::from(format!("{}: {}", tr(v::Duration), length.get()));
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .mt(px(m::STATUS_MARGIN_TOP))
        .h(px(m::STATUS_HEIGHT))
        .px(px(8.0))
        .gap(px(20.0))
        .bg(c::CHROME.to_hsla())
        .child(small(label(size, c::TEXT)))
        .child(small(label(rate, c::TEXT_DIM)))
        .child(small(label(length, c::TEXT_DIM)))
        .child(view().flex_1().min_w(px(0.0)).child(small(label(tr(v::StatusHint), c::TEXT_DIM))))
}

/// The space beside a panel: a drag sizes the panel. `size` is how big the panel is drawn.
pub(crate) fn gutter(h: Handle, panel: Panel, size: impl Fn() -> f32 + 'static) -> View {
    let across = panel == Panel::Timeline;
    let along = move |at: (f32, f32)| if across { at.1 } else { at.0 };
    let held = h.memo(move |e| e.panels.dragged() == Some(panel));
    let base = view()
        .test_id(match panel {
            Panel::Shelf => "gutter-shelf",
            Panel::Inspector => "gutter-inspector",
            Panel::Timeline => "gutter-timeline",
        })
        .flex_shrink_0()
        .bg(move || if held.get() { c::PRESSED.to_hsla() } else { c::GUTTER.to_hsla() })
        .hover(|s| s.bg(c::PRESSED.to_hsla()));
    let base = if across { base.h(px(GUTTER)).w_full().cursor(Cursor::RowResize) } else { base.w(px(GUTTER)).h_full().cursor(Cursor::ColResize) };
    base.claim_touches(TouchClaim::on_start().ask(|request: &ClaimRequest| request.claim()))
        .keep_touches(true)
        // The gutter moves with the drag, so only the place in the window says how far it went.
        .on_responder_grant(move |e: &ResponderEvent| {
            let at = along(place(e.page));
            h.run(|e| e.panels.press(panel, at, size()));
        })
        .on_responder_move(move |e: &ResponderEvent| {
            let at = along(place(e.page));
            h.run(|e| e.panels.drag(at));
        })
        .on_responder_release(move |_: &ResponderEvent| h.run(|e| e.panels.release()))
        .on_responder_terminate(move |_: &ResponderEvent| h.run(|e| e.panels.release()))
}

/// A dialog over the editor, which it covers. `close` is what its close button does.
pub(crate) fn dialog(h: Handle, id: &'static str, title: &'static str, width: f32, body: View, close: fn(&mut VideoEditor)) -> View {
    let head = view()
        .flex_row()
        .items_center()
        .h(px(32.0))
        .pl(px(14.0))
        .pr(px(4.0))
        .bg(STRIP.to_hsla())
        .child(view().flex_1().child(heading(title, c::HEADER_TEXT)))
        .child(Tool::new(i::CLOSE, tr(ph::EditorCommands_Close)).size(26.0, 24.0, 12.0).build(h, |_| true, close));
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
    view().absolute().inset_0().items_center().justify_center().bg(sharex_theme::Rgba8 { r: 0, g: 0, b: 0, a: 0x80 }.to_hsla()).on_press_down(|_: &PressEvent| {}).child(frame)
}

/// Buttons at the end of a dialog.
pub(crate) fn dialog_buttons(buttons: Vec<View>) -> View {
    let mut all = view().flex_row().justify_end().items_center().gap(px(8.0)).pt(px(6.0));
    for button in buttons {
        all = all.child(button);
    }
    all
}

/// A sign and what it is about.
pub(crate) fn message(sign: &'static str, color: sharex_theme::Rgba8, text: String) -> View {
    view().flex_row().items_center().gap(px(10.0)).child(icon(sign, 22.0, color)).child(view().flex_1().min_w(px(0.0)).child(nsh_core::prelude::text(text).text_size(px(12.0)).text_color(c::TEXT.to_hsla())))
}

/// The question or message there is over the window.
pub(crate) fn question(h: Handle) -> View {
    let palette = h.t.palette();
    let button = |name, accent, answer: Option<bool>| text_button(h, name, accent, |_| true, move |e| e.answer_dialog(answer));
    match h.edit(|e| e.dialog.clone()) {
        None => view(),
        Some(Dialog::Error(text)) => {
            let body = view().child(message(i::CIRCLE_X, palette.status_error, text)).child(dialog_buttons(vec![button(tr(hl::MyMessageBox_MyMessageBox_OK), true, None)]));
            dialog(h, "video-editor-message", tr(v::WindowTitle), 440.0, body, |e| e.answer_dialog(None))
        }
        Some(Dialog::SaveChanges { question, .. }) => {
            let body = view().child(message(i::FILE_VIDEO, c::TEXT, question)).child(dialog_buttons(vec![
                button(tr(ph::DialogBuilder_Cancel), false, None),
                button(tr(hl::MyMessageBox_MyMessageBox_No), false, Some(false)),
                button(tr(hl::MyMessageBox_MyMessageBox_Yes), true, Some(true)),
            ]));
            dialog(h, "video-editor-question", tr(v::WindowTitle), 440.0, body, |e| e.answer_dialog(None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_has_an_access_key_of_its_own() {
        let mut keys: Vec<_> = menu_names().iter().map(|name| access_key(name).expect("an access key")).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), menu_names().len());
        assert_eq!((plain("_File"), access_key("Fil_ter")), ("File".to_owned(), Some("t".to_owned())));
    }
}
