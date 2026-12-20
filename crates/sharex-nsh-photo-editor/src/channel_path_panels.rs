//! The Channels and Paths panels as the reference lays them out: rows (colour channels, Quick Mask, alpha channels;
//! the work path, saved paths, the shape layer's path) with the icon buttons under them. Uses `super::*` (window.rs).
use super::*;
use super::layers_panel::icon_button;
use sharex_photo_editor::document::ActivePath;
use sharex_photo_editor::items::ChannelView;

const COLOR_CHANNELS: [(ChannelView, &str, &str); 4] = [
    (ChannelView::Composite, "view.channel.rgb", "Ctrl+2"),
    (ChannelView::Red, "view.channel.red", "Ctrl+3"),
    (ChannelView::Green, "view.channel.green", "Ctrl+4"),
    (ChannelView::Blue, "view.channel.blue", "Ctrl+5"),
];

fn channel_name(view: ChannelView) -> String {
    match view {
        ChannelView::Composite => "RGB".to_string(),
        ChannelView::Red => tr(s::EditorCommands_Red).to_string(),
        ChannelView::Green => tr(s::EditorCommands_Green).to_string(),
        ChannelView::Blue => tr(s::EditorCommands_Blue).to_string(),
    }
}

fn footer(buttons: Vec<View>) -> View {
    buttons.into_iter().fold(view().flex_row(), |row, b| row.child(b))
}

/// `ChannelsPanel`: the colour channels (eye, thumbnail, name, gesture), Quick Mask while it is on, the alpha channels
/// (shown or not, selected), and under them Load as Selection, Save Selection, New and Delete Channel.
pub(super) fn channels(h: Handle, e: &mut PhotoEditor, i: usize) -> View {
    let entry = &e.docs[i];
    let doc = &entry.doc;
    let thumb = entry.display.composite().map(|p| crate::side_panels::small_composite(p, 30., 30.));
    let mut v = view().flex_col();
    for (view_, key, gesture) in COLOR_CHANNELS {
        let shown = doc.channel_view == view_ || doc.channel_view == ChannelView::Composite;
        // In composite view every colour channel is active.
        let selected = doc.active_channel.is_none() && shown;
        let mut row = view().flex_row();
        row = row.child(h.label(if shown { "◉" } else { "○" }));
        if let Some(p) = &thumb {
            let img = crate::thumbnails::to_image(&crate::side_panels::channel_thumbnail(p, view_));
            row = row.child(image(img.src).w(px(30.)).h(px(30.)))
        }
        row = row
            .child(h.label(format!("{}{}", if selected { "▸ " } else { "" }, channel_name(view_))))
            .child(h.label(gesture));
        // `SetChannelView`.
        v = v.child(view().on_press_down(move |_: &PressEvent| h.run(|e| e.execute(key))).child(row))
    }
    if doc.quick_mask {
        v = v.child(h.label(tr(s::ChannelsPanel_QuickMask)))
    }
    for (n, c) in doc.channels.iter().enumerate() {
        let active = doc.active_channel == Some(n);
        let name = format!("{}{}", if active { "▸ " } else { "" }, c.name);
        v = v.child(
            view()
                .flex_row()
                .child(
                    nsh_base::button()
                        .accessibility_label(tr(s::ChannelsPanel_ShowOverlayTip))
                        .tooltip(nsh_base::tooltip().child(h.label(tr(s::ChannelsPanel_ShowOverlayTip))))
                        .on_press(move || {
                            h.run(|e| {
                                if let Some(d) = e.active_doc_mut()
                                    && let Some(ch) = d.channels.get_mut(n)
                                {
                                    ch.visible ^= true;
                                    d.invalidate(None)
                                }
                            })
                        })
                        .child(h.label(if c.visible { "☑" } else { "☐" })),
                )
                .child(view().on_press_down(move |ev: &PressEvent| {
                    h.run(|e| crate::side_panels::press_channel(e, n, ev.clicks >= 2, ev.modifiers.ctrl || ev.modifiers.cmd))
                }).child(h.label(name))),
        )
    }
    let on = |id: &str, e: &PhotoEditor| e.can_execute(id);
    v.child(footer(vec![
        icon_button(h, s::ChannelsPanel_LoadAsSelectionTip, icons::SELECTION, 16., false, on("select.load", e), |e| e.execute("select.load")),
        icon_button(h, s::ChannelsPanel_SaveSelectionTip, icons::MASK, 16., false, on("select.save", e), |e| e.execute("select.save")),
        icon_button(h, s::ChannelsPanel_NewChannelTip, icons::NEW_LAYER, 16., false, true, |e| {
            e.run_panel(|d| Ok(crate::panel_commands::new_channel(d)))
        }),
        icon_button(h, s::ChannelsPanel_DeleteChannelTip, icons::TRASH, 16., false, true, |e| {
            e.run_panel(|d| Ok(crate::panel_commands::delete_channel(d)))
        }),
    ]))
}

/// `PathsPanel`: the work path (italic in the reference), the saved paths, the active shape layer's path, and under
/// them Fill Path, Stroke Path, Load as Selection, Make Work Path, Add Vector Mask, New Path and Delete Path.
pub(super) fn paths(h: Handle, e: &mut PhotoEditor, i: usize) -> View {
    use crate::panel_commands as pc;
    let d = &e.docs[i].doc;
    let mut v = view().flex_col();
    let mark = |selected: bool| if selected { "▸ " } else { "" };
    if d.work_path.is_some() {
        let selected = d.active_path == Some(ActivePath::Work);
        v = v.child(
            view()
                .on_press_down(move |ev: &PressEvent| h.run(|e| press_work_path(e, selected, ev.clicks >= 2)))
                .child(h.label(format!("{}{}", mark(selected), tr(s::PathNames_WorkPath)))),
        )
    }
    for (n, p) in d.paths.iter().enumerate() {
        let selected = d.active_path == Some(ActivePath::Saved(n));
        v = v.child(
            view()
                .on_press_down(move |ev: &PressEvent| {
                    h.run(|e| press_saved_path(e, n, selected, ev.clicks >= 2, ev.modifiers.ctrl || ev.modifiers.cmd))
                })
                .child(h.label(format!("{}{}", mark(selected), p.name))),
        )
    }
    if let Some(shape) = d.active().filter(|l| l.as_shape().is_some()) {
        v = v.child(h.label(tr(s::PathsPanel_ShapePathName).replacen("{0}", &shape.name, 1)))
    }
    v.child(footer(vec![
        icon_button(h, s::PathsPanel_FillPathTip, icons::FILL_PATH, 16., false, true, |e| {
            let c = e.foreground;
            e.run_panel(|d| pc::fill_path(d, c))
        }),
        // `StrokePath` with the Brush tool's tip and settings.
        icon_button(h, s::PathsPanel_StrokePathTip, icons::STROKE_PATH, 16., false, true, |e| {
            let c = e.foreground;
            let b = e.brush_tool_settings();
            e.run_panel(|d| pc::stroke_path(d, &b, c))
        }),
        icon_button(h, s::PathsPanel_LoadAsSelectionTip, icons::SELECTION, 16., false, true, |e| e.run_panel(pc::path_to_selection)),
        icon_button(h, s::PathsPanel_MakeWorkPathTip, icons::PEN, 16., false, true, |e| {
            e.run_panel(|d| Ok(pc::selection_to_path(d)))
        }),
        // The reference's Add Vector Mask button makes a shape layer from the path (`PathToShape`).
        icon_button(h, s::PathsPanel_AddVectorMaskTip, icons::MASK, 16., false, true, |e| {
            let c = e.foreground;
            e.run_panel(|d| Ok(pc::path_to_shape(d, c)))
        }),
        icon_button(h, s::PathsPanel_NewPathTip, icons::NEW_LAYER, 16., false, true, |e| e.run_panel(|d| Ok(pc::new_path(d)))),
        icon_button(h, s::PathsPanel_DeletePathTip, icons::TRASH, 16., false, true, |e| e.run_panel(|d| Ok(pc::delete_path(d)))),
    ]))
}

/// A press on the work path: a double click saves it under a name ("Path {n}" offered), otherwise it becomes the
/// active path, or stops being it.
pub(crate) fn press_work_path(e: &mut PhotoEditor, selected: bool, double: bool) {
    let Some(d) = e.active_doc_mut() else { return };
    if double {
        let offered = tr(s::EditorCommands_PathNumber).replacen("{0}", &(d.paths.len() + 1).to_string(), 1);
        let id = e.active_doc_id();
        e.prompt(tr(s::PathsPanel_SavePath).into(), tr(s::EditorCommands_NameColon).into(), offered, false, move |e, name| {
            if let Some(name) = name.filter(|t| !t.trim().is_empty())
                && let Some(i) = id.and_then(|id| e.doc_index(id))
            {
                crate::panel_commands::save_work_path(&mut e.docs[i].doc, name);
            }
        });
        return;
    }
    d.active_path = if selected { None } else { Some(ActivePath::Work) };
}

/// A press on a saved path: a double click renames it, Ctrl loads it as the selection, otherwise it becomes the
/// active path, or stops being it.
pub(crate) fn press_saved_path(e: &mut PhotoEditor, n: usize, selected: bool, double: bool, load: bool) {
    let Some(d) = e.active_doc_mut() else { return };
    let Some(name) = d.paths.get(n).map(|p| p.name.clone()) else { return };
    if double {
        let id = e.active_doc_id();
        e.prompt(tr(s::PathsPanel_RenamePath).into(), tr(s::EditorCommands_NameColon).into(), name, false, move |e, name| {
            if let Some(name) = name.filter(|t| !t.trim().is_empty())
                && let Some(i) = id.and_then(|id| e.doc_index(id))
                && let Some(p) = e.docs[i].doc.paths.get_mut(n)
            {
                p.name = name;
                e.docs[i].doc.commit(tr(s::PathsPanel_RenamePath));
            }
        });
        return;
    }
    if load {
        d.active_path = Some(ActivePath::Saved(n));
        e.run_panel(crate::panel_commands::path_to_selection);
        return;
    }
    d.active_path = if selected { None } else { Some(ActivePath::Saved(n)) };
}
