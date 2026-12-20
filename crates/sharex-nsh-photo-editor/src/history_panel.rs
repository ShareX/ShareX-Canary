use super::*;
/// The history brush source column: a press sets the row as the source (`HistoryBrushSourceTip`).
fn source_button(h: Handle, is_source: bool, id: sharex_photo_editor::history::EntryId) -> View {
    view().child(
        nsh_base::button()
            .accessibility_label(tr(s::HistoryPanel_HistoryBrushSourceTip))
            .tooltip(styled_tooltip(h.t, tr(s::HistoryPanel_HistoryBrushSourceTip)))
            .on_press(move || {
                h.run(|e| {
                    if let Some(d) = e.active_doc_mut() {
                        d.history_mut().set_source(Some(id))
                    }
                })
            })
            .child(view().w(px(16.)).h(px(16.)).child(is_source.then(|| h.icon(icons::HISTORY_BRUSH, 16.)))),
    )
}
fn history_entry(h: Handle, title: String, on_press: impl Fn(&mut PhotoEditor) + 'static) -> impl IntoElement {
    nsh_base::button()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .px_1()
        .accessibility_label(title.clone())
        .tooltip(styled_tooltip(h.t, title.clone()))
        .on_press(move || h.run(&on_press))
        .child(text(title).w_full().truncate().text_color(move || h.t.text()))
}

pub(super) fn render(h: Handle, e: &mut PhotoEditor, _id: &str) -> View {
    let mut v = view().flex_col();
    let Some(i) = e.active else { return v };
    let entry = &mut e.docs[i];
    let d = &entry.doc;
    for s in d.history().snapshots() {
        let id = s.id();
        v = v.child(
            view()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap_1()
                .pr_2()
                .child(source_button(h, d.history().source().is_some_and(|x| x.id() == id), id))
                .child(history_entry(h, s.name.clone(), move |e| {
                    if let Some(d) = e.active_doc_mut() {
                        d.restore_snapshot(id)
                    }
                }))
                .child(h.button("×", move |e| {
                    if let Some(d) = e.active_doc_mut() {
                        d.history_mut().delete_snapshot(id)
                    }
                })),
        )
    }
    for (i, s) in d.history().entries().iter().enumerate() {
        let id = s.id();
        v = v.child(
            view()
                .flex_row()
                .items_center()
                .min_w_0()
                .gap_1()
                .pr_2()
                .child(source_button(h, d.history().source().is_some_and(|x| x.id() == id), id))
                .child(h.icon(history_icon(&s.name),16.)).child(history_entry(
                    h,
                    format!("{}{}", if i as i32 == d.history().index() { "▶ " } else { "" }, s.name),
                    move |e| {
                        if let Some(d) = e.active_doc_mut() {
                            d.jump_to(i as i32)
                        }
                    },
                )),
        )
    }


v.child(view().flex_row()
.child(nsh_base::button().accessibility_label(tr(s::HistoryPanel_NewDocumentTip)).tooltip(styled_tooltip(h.t, tr(s::HistoryPanel_NewDocumentTip))).on_press(move||h.run(|e|e.execute("image.duplicate"))).child(h.icon(icons::NEW_DOCUMENT,16.)))
.child(nsh_base::button().accessibility_label(tr(s::HistoryPanel_NewSnapshotTip)).tooltip(styled_tooltip(h.t, tr(s::HistoryPanel_NewSnapshotTip))).on_press(move||h.run(|e|if let Some(d)=e.active_doc_mut(){d.create_snapshot(None);})).child(h.icon(icons::SNAPSHOT,16.)))
.child(nsh_base::button().accessibility_label(tr(s::HistoryPanel_DeleteStatesTip)).tooltip(styled_tooltip(h.t, tr(s::HistoryPanel_DeleteStatesTip))).on_press(move||h.run(|e|if let Some(d)=e.active_doc_mut(){d.history_mut().discard_redo()})).child(h.icon(icons::TRASH,16.))))
}
pub fn history_icon(name: &str) -> &'static str {
    let n = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["open", "new document", "duplicate image"]) {
        icons::NEW_DOCUMENT
    } else if has(&["brush", "pencil", "paint", "stamp", "healing", "smudge", "blur", "dodge", "burn", "sponge"]) {
        icons::BRUSH
    } else if has(&["eras"]) {
        icons::ERASER
    } else if has(&["select", "marquee", "lasso", "wand", "deselect"]) {
        icons::RECTANGULAR_MARQUEE
    } else if has(&["type", "text"]) {
        icons::HORIZONTAL_TYPE
    } else if has(&["move", "nudge", "align"]) {
        icons::MOVE
    } else if has(&["crop", "trim"]) {
        icons::CROP
    } else if has(&["transform", "rotate", "flip", "scale"]) {
        icons::FREE_TRANSFORM
    } else if has(&["gradient"]) {
        icons::GRADIENT
    } else if has(&["fill", "bucket"]) {
        icons::PAINT_BUCKET
    } else if has(&["layer", "merge", "flatten", "group"]) {
        icons::NEW_LAYER
    } else if has(&["shape", "rectangle", "ellipse", "polygon"]) {
        icons::RECTANGLE
    } else if has(&["path", "pen", "anchor"]) {
        icons::PEN
    } else {
        icons::ADJUSTMENT
    }
}