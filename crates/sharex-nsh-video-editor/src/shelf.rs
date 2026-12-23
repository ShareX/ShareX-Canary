//! The shelf: the project's media, to be put on the timeline.

use std::path::Path;

use nsh_core::element::{View, dynamic};
use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{main as main, tr, video_editor as v};
use sharex_nsh_ui::{Rgba8Ext, styled_tooltip};
use sharex_theme::photo_editor::colors as c;
use sharex_video_editor::model::{Id, MediaKind};
use sharex_video_editor::time::format_time;

use crate::editor::{VideoEditor, place_media};
use crate::ui::{Handle, STRIP, Tool, icon, label, panel_strip, scrolled};

/// A file of the shelf that is dragged to the timeline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DraggedMedia(pub Id);

impl VideoEditor {
    /// Puts media after what is on the timeline. The first gives the project its canvas.
    pub(crate) fn place_media(&mut self, media: Id) {
        let placed = self.edit(|p| {
            if let Some(m) = p.media_item(media).cloned() {
                p.adopt_canvas(&m);
            }
            place_media(p, media, None)
        });
        self.select(placed.into_iter().collect());
    }
}

pub(crate) fn shelf(h: Handle) -> View {
    let import = Tool::new(i::PLUS, tr(v::ImportMedia)).size(26.0, 22.0, 14.0).build(h, |e| !e.is_importing(), VideoEditor::browse_media);
    let import = view().pr(px(4.0)).child(import);
    let nothing = h.memo(|e| e.project().media.is_empty());
    view().test_id("shelf").size_full().bg(c::CHROME.to_hsla()).child(panel_strip(tr(v::Media), Some(import))).child(dynamic(move || {
        if nothing.get() {
            return empty(h);
        }
        scrolled(h.region(|h| {
            let media = h.edit(|e| e.project().media.iter().map(|m| m.id).collect::<Vec<_>>());
            media.into_iter().fold(view().flex_col().w_full(), |rows, id| rows.child(item(h, id)))
        }))
    }))
}

fn empty(h: Handle) -> View {
    view().flex_1().child(
        nsh_base::button()
            .accessibility_label(tr(v::ShelfEmpty))
            .on_press(move || h.run(VideoEditor::browse_media))
            .flex_1()
            .m(px(8.0))
            .p(px(12.0))
            .gap(px(8.0))
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .border_1()
            .border_dashed()
            .border_color(c::BUTTON_BORDER.to_hsla())
            .hover(|s| s.bg(c::HOVER.to_hsla()))
            .child(icon(i::IMAGE_ADD, 24.0, c::TEXT_DIM))
            .child(text(tr(v::ShelfEmpty)).text_size(px(12.0)).text_center().text_color(c::TEXT_DIM.to_hsla())),
    )
}

pub(crate) fn kind_icon(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Video => i::FILM,
        MediaKind::Audio => i::AUDIO,
        MediaKind::Image => i::IMAGE,
    }
}

fn item(h: Handle, id: Id) -> View {
    let Some((name, path, kind, details)) = h.edit(|e| {
        let m = e.project().media_item(id)?;
        let details = if m.kind == MediaKind::Image { format!("{} × {}", m.width, m.height) } else { format_time(m.duration) };
        Some((m.name(), m.path.clone(), m.kind, details))
    }) else {
        return view();
    };
    let of = path.clone();
    let broken = h.memo(move |e| e.is_broken(&of));
    let shown = path.display().to_string();
    let tip = move || SharedString::from(if broken.get() { format!("{shown}\n{}", tr(v::MissingFile)) } else { shown.clone() });
    let pictured = path.clone();
    let has_picture = h.memo(move |e| e.first_picture(&pictured).is_some());
    let from = path.clone();
    let thumbnail = view().w(px(60.0)).h(px(34.0)).flex_shrink_0().items_center().justify_center().overflow_hidden().rounded(px(2.0)).bg(c::DEEP.to_hsla()).child(dynamic(move || {
        if broken.get() {
            return view().child(svg(crate::ui::themed_icon_source(i::WARNING, c::TEXT)).size(px(18.0)));
        }
        match has_picture.get().then(|| h.edit(|e| e.first_picture(&from))).flatten() {
            Some(picture) => view().size_full().child(image(picture).size_full().object_fit(ResizeMode::Cover)),
            None => view().child(icon(kind_icon(kind), 18.0, c::TEXT_DIM)),
        }
    }));
    let dragged = name.clone();
    let row = view()
        .test_id(&format!("media-{}", id.0))
        .label(name.clone())
        .group()
        .flex_row()
        .items_center()
        .h(px(44.0))
        .px(px(8.0))
        .gap(px(8.0))
        .border_b_1()
        .border_color(STRIP.to_hsla())
        .hover(|s| s.bg(c::HOVER.to_hsla()))
        .tooltip(styled_tooltip(h.t, tip))
        .drag_value(DragValue::new(DraggedMedia(id)))
        .drag_preview(view().px(px(8.0)).py(px(4.0)).rounded(px(3.0)).bg(c::MENU.to_hsla()).child(label(dragged, c::TEXT)))
        .on_press(move |e: &PressEvent| {
            if e.clicks == 2 {
                h.run(|e| e.place_media(id));
            }
        })
        .on_context_menu(move |_: &ContextMenuEvent| menu(h, id, &path))
        .child(thumbnail)
        .child(view().flex_1().min_w(px(0.0)).child(label(name, c::TEXT)).child(label(details, c::TEXT_DIM).text_size(px(11.0))));
    // There for the pointer over the row, and for the keyboard.
    let add = Tool::new(i::PLUS, tr(v::AddToTimeline)).size(22.0, 22.0, 14.0).build(h, |_| true, move |e| e.place_media(id));
    row.child(add.opacity(0.0).group_hover(|s| s.opacity(1.0)).focus_within(|s| s.opacity(1.0)))
}

fn menu(h: Handle, id: Id, path: &Path) {
    let mut items = vec![MenuItem::new(tr(v::AddToTimeline)).on_select(move || h.run(|e| e.place_media(id)))];
    if let Some(show) = h.edit(|e| e.services.show_file.clone()) {
        let path = path.to_path_buf();
        items.push(MenuItem::new(tr(v::ShowFile)).on_select(move || show(path.clone())));
    }
    items.push(MenuItem::separator());
    items.push(MenuItem::new(tr(main::AccessibleName_Remove)).on_select(move || h.run(|e| e.edit(|p| p.remove_media(id)))));
    let _ = popup_menu(items);
}
