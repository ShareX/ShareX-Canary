//! Native Shell bindings. Keep the canvas mounted across tool events and rebuild controls only on commits.
use crate::{
    PhotoSession,
    commands::{self, Dynamic, MenuNode},
    dialog::{Control, Dialog, FileKind, FileRequest},
    editor::{PhotoEditor, PhotoEditorServices},
    host,
};
use image::RgbaImage;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::{
        ImageSrc, Owner,
        desktop::{MenuItem, popup_menu, window as app_window},
        dynamic,
    },
    file_dialog::FileFilter,
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_icons::photo_editor as icons;
use sharex_l10n::{helpers as hl, photo_editor as s, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, section_heading, setting_slider, setting_switch_row, setting_toggle_row, styled_tooltip};
use sharex_photo_editor::tools::{OptionValue, OverlayItem, ToolId, ToolOption};
use std::cell::RefCell;

#[cfg(test)]
#[path = "replace_window_tests.rs"]
pub mod replace_window_tests;

#[derive(Clone, Copy)]
struct Handle {
    ed: Stored<RefCell<PhotoEditor>>,
    rev: Signal<u64>,
    paint: Signal<u64>,
    t: ShareXTheme,
    close: Stored<Box<dyn Fn()>>,
    /// The window's: a file dialog outlives the button or dialog that asked for it.
    owner: Owner,
}
impl Handle {
    fn edit<R>(self, f: impl FnOnce(&mut PhotoEditor) -> R) -> R {
        self.ed.with(|c| f(&mut c.borrow_mut()))
    }
    fn run(self, f: impl FnOnce(&mut PhotoEditor)) {
        self.event(true, f)
    }
    fn event(self, refresh: bool, f: impl FnOnce(&mut PhotoEditor)) {
        let (req, close, changed, dialog_changed) = self.edit(|e| {
            let dialog_count = e.dialogs.len();
            f(e);
            e.poll_capture();
            let changed = e.update_active();
            let close = std::mem::take(&mut e.close_requested);
            if close {
                e.finish_task();
                e.closing_confirmed = false;
            }
            (e.take_file_request(), close, changed, e.dialogs.len() != dialog_count)
        });
        self.paint.set(self.paint.get_untracked().wrapping_add(1));
        if refresh || dialog_changed || changed && !self.edit(|e| e.tools.pointer_down || e.is_text_editing()) {
            self.rev.set(self.rev.get_untracked().wrapping_add(1))
        }
        if close {
            self.close.with(|cb| cb())
        }
        if let Some(r) = req {
            self.owner.run(|| self.pick(r))
        }
    }
    fn pick(self, r: FileRequest) {
        let filters = r.types.iter().map(|(name, ext)| FileFilter::new(name.clone(), ext.clone()));
        let mut d = file_dialog().title(r.title.clone());
        if let Some(p) = &r.folder {
            d = d.directory(p);
        }
        for f in filters {
            d = d.filter(f);
        }
        if r.kind == FileKind::SaveFile {
            let ans = d.file_name(r.name.clone()).save_file();
            spawn(async move { self.answer(r, ans.await.map(|p| p.into_iter().collect())) });
        } else if r.kind == FileKind::OpenFolder {
            let ans = d.open_folder();
            spawn(async move { self.answer(r, ans.await.map(|p| p.into_iter().collect())) });
        } else if r.kind == FileKind::OpenFiles {
            let ans = d.open_files();
            spawn(async move { self.answer(r, ans.await) });
        } else {
            let ans = d.open_file();
            spawn(async move { self.answer(r, ans.await.map(|p| p.into_iter().collect())) });
        }
    }
    fn answer(self, r: FileRequest, paths: Result<Vec<std::path::PathBuf>, String>) {
        self.run(|e| match paths {
            Ok(p) => e.answer_file_request(r, p),
            Err(msg) => {
                e.answer_file_request(r, vec![]);
                e.show_message(msg)
            }
        })
    }
    fn button(self, label: impl Into<String>, f: impl Fn(&mut PhotoEditor) + 'static) -> impl IntoElement {
        action_button(self.t, label.into(), ActionVariant::Ghost, move || self.run(&f))
    }
    fn secondary_button(self, label: impl Into<String>, f: impl Fn(&mut PhotoEditor) + 'static) -> impl IntoElement {
        action_button(self.t, label.into(), ActionVariant::Secondary, move || self.run(&f))
    }
    fn icon(self, key: &'static str, size: f32) -> impl IntoElement {
        svg(move || themed_icon_source(key, self.t.palette().text)).size(px(size))
    }
    fn label(self, s: impl Into<String>) -> impl IntoElement {
        text(s.into()).text_color(move || self.t.text())
    }
    fn choice(self, label: String, items: Vec<String>, selected: usize, f: impl Fn(&mut PhotoEditor, usize) + 'static) -> impl IntoElement {
        let title = format!("{} {} ▾", label, items.get(selected).map_or("", String::as_str));
        let f = std::rc::Rc::new(f);
        action_button(self.t, title, ActionVariant::Secondary, move || {
            let menu = items
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let f = f.clone();
                    MenuItem::new(name.clone())
                        .checked(selected == i)
                        .on_select(move || self.run(|e| f(e, i)))
                })
                .collect::<Vec<_>>();
            let _ = popup_menu(menu);
        })
    }
    fn menu(self, e: &PhotoEditor, nodes: &[MenuNode], extra: Option<Dynamic>) -> Vec<MenuItem> {
        let mut m = vec![];
        for n in nodes {
            m.push(match n {
                MenuNode::Separator => MenuItem::separator(),
                MenuNode::Command(id) => {
                    let Some(c) = commands::get(id) else { continue };
                    let label = match commands::gesture_of(c, &e.settings.shortcuts) {
                        Some(g) => format!("{}    {g}", c.text),
                        None => c.text.clone(),
                    };
                    let k = id.clone();
                    MenuItem::new(label)
                        .disabled(!e.can_execute(id))
                        .checked(e.is_checked(id).unwrap_or(false))
                        .on_select(move || self.run(|e| e.execute(&k)))
                }
                MenuNode::Submenu { header, children, dynamic } => MenuItem::submenu(header.clone(), self.menu(e, children, *dynamic)),
            })
        }
        match extra {
            Some(Dynamic::RecentFiles) => {
                // The first 15 that exist, then Clear Recent File List; `MenuBuilder_Empty` stands in when none.
                if e.recent.is_empty() {
                    m.push(MenuItem::new(tr(s::MenuBuilder_Empty)).disabled(true))
                }
                for (path, name) in e.recent.iter().take(15) {
                    let p = path.clone();
                    m.push(MenuItem::new(format!("{}   {name}", path.display())).on_select(move || self.run(|e| e.open_file(&p))))
                }
                if !e.recent.is_empty() {
                    m.push(MenuItem::separator());
                    m.push(
                        MenuItem::new(crate::util::access_text(tr(s::EditorCommands_ClearRecentFileList)).0)
                            .on_select(move || self.run(|e| if !e.tools.busy { e.clear_recent_files() })),
                    )
                }
            }
            Some(Dynamic::Documents) => {
                if e.docs.is_empty() {
                    m.push(MenuItem::new(tr(s::MenuBuilder_Empty)).disabled(true))
                }
                for (i, d) in e.docs.iter().enumerate() {
                    m.push(
                        MenuItem::new(crate::documents::tab_text(&d.doc, d.view.zoom))
                            .checked(e.active == Some(i))
                            .on_select(move || self.run(|e| e.activate(i))),
                    )
                }
            }
            Some(Dynamic::EffectsLibrary) => {
                // `LibraryNodes`: the effects by category under Effects Library, each under its `BrowserLabel`.
                let mut groups: Vec<(&'static str, Vec<MenuItem>)> = Vec::new();
                for (ty, def) in crate::adjustments::library_effects() {
                    let item = MenuItem::new(crate::adjustments::browser_label(def))
                        .disabled(e.active.is_none())
                        .on_select(move || self.run(|e| if !e.tools.busy { e.library(ty) }));
                    match groups.last_mut() {
                        Some((category, items)) if *category == def.category.name() => items.push(item),
                        _ => groups.push((def.category.name(), vec![item])),
                    }
                }
                let groups: Vec<MenuItem> = groups.into_iter().map(|(category, items)| MenuItem::submenu(category, items)).collect();
                m.push(MenuItem::submenu(crate::util::access_text(tr(s::EditorCommands_EffectsLibrary)).0, groups))
            }
            None => {}
        }
        m
    }
    fn region(self, f: impl Fn(Self, &mut PhotoEditor) -> nsh_core::element::View + 'static) -> impl IntoElement {
        dynamic(move || {
            self.rev.get();
            self.edit(|e| f(self, e))
        })
    }
}
fn themed_icon_source(key: &str, color: sharex_theme::Rgba8) -> ImageSrc {
    let markup = sharex_icons::svg_source(key, sharex_icons::IconPack::Modern, false)
        .and_then(|source| std::str::from_utf8(source).ok())
        .unwrap_or("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'></svg>");
    // Bind the artwork to the theme explicitly even when a native button sets its own foreground.
    let foreground = format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b);
    ImageSrc::svg_markup(&markup.replace("currentColor", &foreground))
}

fn inspector_slider(
    h: Handle,
    label: &'static str,
    max: f64,
    value: f64,
    suffix: &'static str,
    on_change: impl Fn(f64) + 'static,
) -> View {
    view().flex_col().px_2().child(
        view().flex_row().justify_between()
            .child(h.label(label))
            .child(h.label(format!("{value:.0}{suffix}"))),
    ).child(view().px_2().child(setting_slider(h.t, label, 0., max, 1., move || value, on_change)))
}

fn field(value: String, set: impl Fn(&str) + 'static) -> impl IntoElement {
    let s = signal(value);
    nsh_base::input()
        .value(move || s.get())
        .on_change(move |v: &str| {
            s.set(v.to_owned());
            set(v)
        })
        .h(px(30.))
        .w(px(145.))
}
fn visible(e: &PhotoEditor) -> crate::layout::Visibility {
    crate::layout::visibility(e.screen_mode, e.panels_hidden, &e.settings, e.active.is_some())
}

pub fn photo_editor_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    session: Stored<RefCell<Option<PhotoSession>>>,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    _layers: Signal<Vec<(String, bool)>>,
    on_export: impl Fn(RgbaImage) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    photo_editor_window_with_services(theme, open, session, rendered, PhotoEditorServices::default(), on_export, on_close)
}
pub fn photo_editor_window_with_services(
    t: ShareXTheme,
    open: Signal<bool>,
    session: Stored<RefCell<Option<PhotoSession>>>,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    services: PhotoEditorServices,
    on_export: impl Fn(RgbaImage) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let h = Handle {
        ed: stored(RefCell::new(PhotoEditor::new(services))),
        rev: signal(0),
        paint: signal(0),
        t,
        close: stored(Box::new(on_close) as Box<dyn Fn()>),
        owner: Owner::current(),
    };
    set_interval(std::time::Duration::from_millis(30), move || {
        if open.get_untracked() && h.edit(|e| !e.tools.timers.is_empty() || e.awaiting_capture()) {
            h.event(false, |e| e.tick_timers())
        }
    });
    effect(move || {
        if open.get() {
            let _ = rendered.get();
            if let Some(s) = session.with(|cell| cell.borrow_mut().take()) {
                h.run(|e| e.open_session(s))
            }
        }
    });
    app_window()
        .id("sharex-nsh-photo-editor")
        .kind(WindowKind::Normal)
        .attributes({
            let mut a = WindowAttributes::default();
            a.close_on_press = Some(false);
            a
        })
        .default_size(size(px(1180.), px(760.)))
        .title(move || {
            h.rev.get();
            h.edit(|e| crate::documents::window_title(e.active_doc()))
        })
        .open(move || open.get())
        .on_close_press(move |_| {
            h.run(|e| {
                if !e.dialog_open() {
                    e.request_window_close()
                }
            })
        })
        .content(move || workspace(h, on_export))
}

fn workspace(h: Handle, on_export: impl Fn(RgbaImage) + Copy + 'static) -> View {
    let t = h.t;
    view()
        .flex_col()
        .flex_1()
        .relative()
        .bg(move || t.control_bg())
        .on_file_drop(move |ev: &FileDropEvent| {
            h.run(|e| {
                if e.dialog_open() || e.tools.busy {
                    return;
                }
                for uri in &ev.uris {
                    if let Some(path) = local_drop(uri)
                        && path.is_file()
                    {
                        e.open_file(&path)
                    }
                }
            })
        })
        .on_key_down(move |ev: &KeyEvent| {
            let k = crate::util::key_name(ev);
            let m = ev.modifiers;
            if h.edit(|e| e.dialog_open() || e.is_text_editing()) {
                if k == "escape" {
                    h.run(|e| {
                        if e.dialog_open() {
                            e.dialog_escape()
                        } else {
                            e.finish_text_editing(false)
                        }
                    })
                }
                return;
            }
            h.run(|e| {
                let mods = host::modifiers(m.ctrl, m.shift, m.alt, m.cmd);
                if k == "space" {
                    e.space_held = true;
                    return;
                }
                if e.tool_key_down(host::tool_key(&k), mods) {
                    return;
                }
                if let Some(c) = commands::find(&k, m.ctrl, m.shift, m.alt, m.cmd, &e.settings.shortcuts) {
                    e.execute(&c.id)
                } else if e.active.is_some() {
                    e.tool_shortcut(host::tool_key(&k), mods);
                }
            })
        })
        .on_key_up(move |ev: &KeyEvent| {
            let k = crate::util::key_name(ev);
            let m = ev.modifiers;
            h.event(false, |e| {
                if k == "space" {
                    e.space_held = false
                }
                e.tool_key_up(host::tool_key(&k), host::modifiers(m.ctrl, m.shift, m.alt, m.cmd))
            })
        })
        .child(h.region(move |h, e| {
            let mut row = view().test_id("photo-editor-menu").flex_row();
            if !visible(e).title_bar || inline_dialog_open(e) {
                return row;
            }
            for n in commands::main_menu() {
                if let MenuNode::Submenu { header, children, dynamic } = n {
                    row = row.child(action_button(t, header, ActionVariant::Ghost, move || {
                        let items = h.edit(|e| h.menu(e, &children, dynamic));
                        let _ = popup_menu(items);
                    }));
                }
            }
            if e.active.is_some() {
                row = row
                    .child(h.button(tr(hl::HotkeyType_PixelEditor), PhotoEditor::pixel_mode))
                    .child(h.button(tr(s::EditorCommands_QuickExportAsPng), move |e| {
                        if let Some(img) = e.flattened() {
                            on_export(img)
                        }
                    }))
            }
            row
        }))
        .child(h.region(options))
        .child(h.region(tabs))
        .child(
            view()
                .flex_1()
                .flex_row()
                .min_h(px(0.))
                .child(h.region(toolbar))
                .child(surface(h))
                .child(h.region(dock))
                .child(h.region(dialog)),
        )
        .child(dynamic(move || {
            h.paint.get();
            h.label(h.edit(|e| format!("{}    {}", e.status_line(), e.cursor_info)))
        }))
        .child(h.region(notice_overlay))
}

/// `IconMap.ForTool`.
pub(crate) fn tool_icon(id: ToolId) -> &'static str {
    match id {
        ToolId::Move => icons::MOVE,
        ToolId::Artboard => icons::ARTBOARD,
        ToolId::RectangularMarquee => icons::RECTANGULAR_MARQUEE,
        ToolId::EllipticalMarquee => icons::ELLIPTICAL_MARQUEE,
        ToolId::SingleRowMarquee => icons::SINGLE_ROW_MARQUEE,
        ToolId::SingleColumnMarquee => icons::SINGLE_COLUMN_MARQUEE,
        ToolId::Lasso => icons::LASSO,
        ToolId::PolygonalLasso => icons::POLYGONAL_LASSO,
        ToolId::MagneticLasso => icons::MAGNETIC_LASSO,
        ToolId::ObjectSelection => icons::OBJECT_SELECTION,
        ToolId::QuickSelection => icons::QUICK_SELECTION,
        ToolId::MagicWand => icons::MAGIC_WAND,
        ToolId::SelectionBrush => icons::SELECTION_BRUSH,
        ToolId::Crop => icons::CROP,
        ToolId::PerspectiveCrop => icons::PERSPECTIVE_CROP,
        ToolId::Slice => icons::SLICE,
        ToolId::SliceSelect => icons::SLICE_SELECT,
        ToolId::Frame => icons::FRAME,
        ToolId::Eyedropper => icons::EYEDROPPER,
        ToolId::ColorSampler => icons::COLOR_SAMPLER,
        ToolId::Ruler => icons::RULER,
        ToolId::Note => icons::NOTE,
        ToolId::Count => icons::COUNT,
        ToolId::SpotHealingBrush => icons::SPOT_HEALING_BRUSH,
        ToolId::HealingBrush => icons::HEALING_BRUSH,
        ToolId::Patch => icons::PATCH,
        ToolId::ContentAwareMove => icons::CONTENT_AWARE_MOVE,
        ToolId::RedEye => icons::RED_EYE,
        ToolId::Remove => icons::REMOVE,
        ToolId::Brush => icons::BRUSH,
        ToolId::Pencil => icons::PENCIL,
        ToolId::ColorReplacement => icons::COLOR_REPLACEMENT,
        ToolId::MixerBrush => icons::MIXER_BRUSH,
        ToolId::AdjustmentBrush => icons::ADJUSTMENT_BRUSH,
        ToolId::CloneStamp => icons::CLONE_STAMP,
        ToolId::PatternStamp => icons::PATTERN_STAMP,
        ToolId::HistoryBrush => icons::HISTORY_BRUSH,
        ToolId::ArtHistoryBrush => icons::ART_HISTORY_BRUSH,
        ToolId::Eraser => icons::ERASER,
        ToolId::BackgroundEraser => icons::BACKGROUND_ERASER,
        ToolId::MagicEraser => icons::MAGIC_ERASER,
        ToolId::Gradient => icons::GRADIENT,
        ToolId::PaintBucket => icons::PAINT_BUCKET,
        ToolId::Blur => icons::BLUR,
        ToolId::Sharpen => icons::SHARPEN,
        ToolId::Smudge => icons::SMUDGE,
        ToolId::Dodge => icons::DODGE,
        ToolId::Burn => icons::BURN,
        ToolId::Sponge => icons::SPONGE,
        ToolId::Pen => icons::PEN,
        ToolId::FreeformPen => icons::FREEFORM_PEN,
        ToolId::CurvaturePen => icons::CURVATURE_PEN,
        ToolId::AddAnchorPoint => icons::ADD_ANCHOR_POINT,
        ToolId::DeleteAnchorPoint => icons::DELETE_ANCHOR_POINT,
        ToolId::ConvertPoint => icons::CONVERT_POINT,
        ToolId::HorizontalType => icons::HORIZONTAL_TYPE,
        ToolId::VerticalType => icons::VERTICAL_TYPE,
        ToolId::HorizontalTypeMask => icons::HORIZONTAL_TYPE_MASK,
        ToolId::VerticalTypeMask => icons::VERTICAL_TYPE_MASK,
        ToolId::PathSelection => icons::PATH_SELECTION,
        ToolId::DirectSelection => icons::DIRECT_SELECTION,
        ToolId::Rectangle => icons::RECTANGLE,
        ToolId::Ellipse => icons::ELLIPSE,
        ToolId::Triangle => icons::TRIANGLE,
        ToolId::Polygon => icons::POLYGON,
        ToolId::Line => icons::LINE,
        ToolId::CustomShape => icons::CUSTOM_SHAPE,
        ToolId::Hand => icons::HAND,
        ToolId::RotateView => icons::ROTATE_VIEW,
        ToolId::Zoom => icons::ZOOM,
        ToolId::FreeTransform => icons::FREE_TRANSFORM,
    }
}

/// `SectionOf`: the toolbar's sections by a group's first tool (selection and measuring, retouching and painting,
/// drawing and type, navigation).
pub(crate) fn section_of(first: ToolId) -> u8 {
    use ToolId::*;
    match first {
        SpotHealingBrush | Remove | HealingBrush | Patch | ContentAwareMove | RedEye | Brush | Pencil | ColorReplacement | MixerBrush
        | AdjustmentBrush | CloneStamp | PatternStamp | HistoryBrush | ArtHistoryBrush | Eraser | BackgroundEraser | MagicEraser
        | Gradient | PaintBucket | Blur | Sharpen | Smudge | Dodge | Burn | Sponge => 1,
        Pen | FreeformPen | CurvaturePen | AddAnchorPoint | DeleteAnchorPoint | ConvertPoint | HorizontalType | VerticalType
        | HorizontalTypeMask | VerticalTypeMask | PathSelection | DirectSelection | Rectangle | Ellipse | Triangle | Polygon | Line
        | CustomShape => 2,
        Hand | RotateView | Zoom => 3,
        _ => 0,
    }
}
use nsh_core::element::View;
fn inline_dialog_open(e: &PhotoEditor) -> bool {
    e.dialog_open() && !matches!(e.dialogs.last(), Some(Dialog::Message { .. }))
}

fn tabs(h: Handle, e: &mut PhotoEditor) -> View {
    let mut row = view().flex_row();
    if inline_dialog_open(e) {
        return row;
    }
    if e.docs.is_empty() {
        // The start screen has the quick actions; the tab strip is empty.
        return row;
    }
    if visible(e).tabs {
        for (i, d) in e.docs.iter().enumerate() {
            row = row
                .child(action_button(
                    h.t,
                    crate::documents::tab_text(&d.doc, d.view.zoom),
                    if e.active == Some(i) {
                        ActionVariant::Primary
                    } else {
                        ActionVariant::Ghost
                    },
                    move || h.run(|e| e.activate(i)),
                ))
                .child(h.button("×", move |e| e.request_close(i, Box::new(|_, _| {}))))
        }
    }
    row
}
fn command(h: Handle, e: &PhotoEditor, id: &'static str) -> View {
    let Some(c) = commands::get(id) else { return view() };
    let enabled = e.can_execute(id);
    view()
        .opacity(if enabled { 1. } else { 0.4 })
        .child(h.button(c.text.clone(), move |e| {
            if e.can_execute(id) {
                e.execute(id)
            }
        }))
}
fn toolbar(h: Handle, e: &mut PhotoEditor) -> View {
    if !visible(e).toolbar || e.active.is_none() || inline_dialog_open(e) {
        return view();
    }
    let (groups, active) = e.tool_groups();
    let two = e.settings.toolbar_two_columns;
    let mut col = view().test_id("photo-editor-tools").flex_col().child(
        nsh_base::button()
            .accessibility_label(tr(if two {
                s::ToolbarControl_CollapseTip
            } else {
                s::ToolbarControl_ExpandTip
            }))
            .tooltip(styled_tooltip(h.t, tr(if two {
                s::ToolbarControl_CollapseTip
            } else {
                s::ToolbarControl_ExpandTip
            })))
            .on_press(move || {
                h.run(|e| {
                    if !e.tools.busy {
                        e.execute("window.toolsTwoColumns")
                    }
                })
            })
            .child(h.icon(if two { icons::TOOLBAR_COLLAPSE } else { icons::TOOLBAR_EXPAND }, 12.)),
    );
    let mut section = 0;
    let mut pending = None;
    for g in groups {
        let id = g.current;
        let next = section_of(g.tools.first().map_or(id, |t| t.0));
        if next != section {
            if let Some(left) = pending.take() {
                col = col.child(left)
            }
            col = col.child(view().h(px(6.)));
            section = next
        }
        let mut row = view().flex_row().child(
            nsh_base::button()
                .accessibility_label(g.hint)
                .tooltip(styled_tooltip(h.t, g.hint))
                .on_press(move || h.run(|e| e.select_tool(id)))
                .child(h.icon(tool_icon(id), if active == id { 24. } else { 18. })),
        );
        if g.tools.len() > 1 {
            row = row.child(
                nsh_base::button()
                    .on_press(move || {
                        let _ = popup_menu(
                            g.tools
                                .iter()
                                .map(|&(key, name)| {
                                    MenuItem::new(name)
                                        .checked(key == id)
                                        .on_select(move || h.run(|e| e.select_tool(key)))
                                })
                                .collect::<Vec<_>>(),
                        );
                    })
                    .child(h.label("▾")),
            )
        }
        if two {
            if let Some(left) = pending.take() {
                col = col.child(view().flex_row().child(left).child(row))
            } else {
                pending = Some(row)
            }
        } else {
            col = col.child(row)
        }
    }
    if let Some(left) = pending {
        col = col.child(left)
    }
    let quick_mask = e.active_doc().is_some_and(|d| d.quick_mask);
    let (fg, bg) = (e.foreground, e.background);
    let swatch = |c: sharex_photo_editor::color::Color, tip: sharex_l10n::Key, title: sharex_l10n::Key, background: bool| {
        view().child(
            nsh_base::button()
                .accessibility_label(tr(tip))
                .tooltip(styled_tooltip(h.t, tr(tip)))
                .on_press(move || {
                    h.run(|e| {
                        e.pick_color(c, tr(title), Box::new(move |e, new| if background { e.set_background(new) } else { e.set_foreground(new) }))
                    })
                })
                .child(view().w(px(24.)).h(px(24.)).bg(rgba(u32::from_be_bytes([c.r, c.g, c.b, 255])))),
        )
    };
    let command_button = |tip: sharex_l10n::Key, glyph: &'static str, id: &'static str| {
        nsh_base::button()
            .accessibility_label(tr(tip))
            .tooltip(styled_tooltip(h.t, tr(tip)))
            .on_press(move || {
                h.run(|e| {
                    if e.can_execute(id) {
                        e.execute(id)
                    }
                })
            })
            .child(h.label(glyph))
    };
    view().w(px(if two { 128. } else { 64. })).child(
        scroll().flex_1().child(
            col
                // `SmallButton` Edit Toolbar.
                .child(
                    nsh_base::button()
                        .accessibility_label(tr(s::ToolbarControl_EditToolbarEllipsis))
                        .tooltip(styled_tooltip(h.t, tr(s::ToolbarControl_EditToolbarEllipsis)))
                        .on_press(move || h.run(|e| e.customize_toolbar()))
                        .child(h.icon(icons::EDIT_TOOLBAR, 20.)),
                )
                // `BuildColorWidget`: the foreground over the background, the switch arrow and the default colours.
                .child(
                    view()
                        .flex_row()
                        .child(swatch(fg, s::ToolbarControl_SetForegroundColor, s::ColorPanel_ForegroundColor, false))
                        .child(swatch(bg, s::ToolbarControl_SetBackgroundColor, s::ColorPanel_BackgroundColor, true))
                        .child(command_button(s::ToolbarControl_SwitchColorsTip, "⇄", "color.swap"))
                        .child(command_button(s::ToolbarControl_DefaultColorsTip, "◩", "color.reset")),
                )
                .child(
                    view().opacity(if quick_mask { 1. } else { 0.7 }).child(
                        nsh_base::button()
                            .accessibility_label(tr(s::ToolbarControl_QuickMaskTip))
                            .tooltip(styled_tooltip(h.t, tr(s::ToolbarControl_QuickMaskTip)))
                            .on_press(move || h.run(|e| e.execute("select.quickMask")))
                            .child(h.icon(icons::QUICK_MASK, 20.)),
                    ),
                )
                .child(
                    nsh_base::button()
                        .accessibility_label(tr(s::ToolbarControl_ScreenModeTip))
                        .tooltip(styled_tooltip(h.t, tr(s::ToolbarControl_ScreenModeTip)))
                        .on_press(move || h.run(|e| e.execute("view.screenMode")))
                        .child(h.icon(icons::SCREEN_MODE, 20.)),
                ),
        ),
    )
}
fn options(h: Handle, e: &mut PhotoEditor) -> View {
    let mut row = view().test_id("photo-editor-options").flex_row().items_center().gap_1();
    if e.active.is_none() || inline_dialog_open(e) {
        return row;
    }
    if let Some(ed) = e.text_editing_take() {
        let value = ed.core.live().text.clone();
        e.text_editing_put(ed);
        return row
            .child(field(value, move |s| {
                h.event(false, |e| {
                    if let Some(mut ed) = e.text_editing_take() {
                        e.with_tools(|_, host| ed.core.set_text(host, s));
                        e.text_editing_put(ed)
                    }
                })
            }))
            .child(h.button("✓", |e| e.finish_text_editing(true)))
            .child(h.button("×", |e| e.finish_text_editing(false)));
    }
    if !visible(e).options {
        return row;
    }
    let opts = e.tool_options();
    row = row.child(view().mr_2().child(h.label(opts.name)));
    use OptionValue as V;
    use ToolOption as T;
    for o in opts.options {
        row = match o {
            T::Label { text, .. } => row.child(h.label(text)),
            T::Separator => row.child(h.label(" │ ")),
            T::Number {
                id,
                label,
                min,
                max,
                value,
                format,
                suffix,
                enabled,
                ..
            } => {
                let row = row.child(h.label(label));
                if enabled {
                    row.child(field(crate::util::format_number(value, format), move |s| {
                        if let Ok(n) = s.parse::<f64>()
                            && n.is_finite()
                        {
                            h.event(false, |e| e.set_tool_option(id, V::Number(n.clamp(min, max))))
                        }
                    }))
                    .child(h.label(suffix.unwrap_or_default()))
                } else {
                    row.child(h.label(value.to_string()))
                }
            }
            T::Text { id, label, value, .. } => row
                .child(h.label(label.unwrap_or_default()))
                .child(field(value, move |s| h.event(false, |e| e.set_tool_option(id, V::Text(s.into()))))),
            T::Combo {
                id,
                label,
                items,
                selected,
                ..
            } => row.child(h.choice(label.unwrap_or_default(), items, selected, move |e, i| {
                e.set_tool_option(id, V::Index(i))
            })),
            T::Check { id, text, value, .. } => row.child(setting_toggle_row(
                h.t,
                text,
                move || value,
                move |b| h.run(|e| e.set_tool_option(id, V::Bool(b))),
            )),
            T::Button { id, text, .. } => row.child(h.button(text, move |e| e.set_tool_option(id, V::Click))),
            T::IconButton {
                id,
                icon: key,
                tooltip,
                active,
            } => row.child(
                nsh_base::button()
                    .accessibility_label(tooltip.clone())
                    .tooltip(styled_tooltip(h.t, tooltip))
                    .on_press(move || h.run(|e| e.set_tool_option(id, V::Click)))
                    .child(h.icon(key, if active { 22. } else { 16. })),
            ),
            T::ColorButton {
                id,
                value,
                tooltip,
                allow_none,
                none,
            } => {
                let r = row.child(h.button(if none { "∅".into() } else { value.to_hex(true) }, move |e| {
                    e.pick_color(value, &tooltip, Box::new(move |e, c| e.set_tool_option(id, V::Color(Some(c)))))
                }));
                if allow_none {
                    r.child(layers_panel::icon_text_button(h, s::OptionsBuilder_NoColor, "∅", move |e| e.set_tool_option(id, V::Color(None))))
                } else {
                    r
                }
            }
            T::BrushPicker { id, preset, size } => {
                // The flyout's content: the presets, then Size (1..2500) and Hardness (0..100) number boxes.
                let list = e.brush_presets.clone();
                let sel = list.iter().position(|b| b.name == preset.name).unwrap_or(0);
                let tip = tr(s::OptionsBuilder_BrushPresetPickerTip);
                let hardness = (preset.hardness * 100.0).round() as f64;
                let names: Vec<String> = list.iter().map(|b| b.name.clone()).collect();
                let title = format!("{} {} ▾", preset.name, crate::util::format_number(size as f64, "0"));
                let mut r = row.child(view().child(nsh_base::button().accessibility_label(tip).tooltip(styled_tooltip(h.t, tip)).on_press(move || {
                    let menu = names
                        .iter()
                        .enumerate()
                        .map(|(i, name)| {
                            let preset = list[i].clone();
                            MenuItem::new(name.clone()).checked(sel == i).on_select(move || h.run(|e| e.set_tool_option(id, V::Brush(preset.clone()))))
                        })
                        .collect::<Vec<_>>();
                    let _ = popup_menu(menu);
                }).child(h.label(title))));
                for (label, key, min, max, value) in [
                    (tr(s::PropertiesPanel_SizeColon), "brushsize", 1.0, 2500.0, size as f64),
                    (tr(s::OptionsBuilder_HardnessColon), "brushhardness", 0.0, 100.0, hardness),
                ] {
                    r = r.child(h.label(label)).child(field(crate::util::format_number(value, "0"), move |s| {
                        if let Ok(n) = s.parse::<f64>()
                            && n.is_finite()
                        {
                            h.event(false, |e| e.set_tool_option(key, V::Number(n.clamp(min, max))))
                        }
                    }))
                }
                r
            }
            T::SelectionMode { id, value } => {
                use sharex_photo_editor::imaging::mask_ops::SelectionMode::*;
                let modes = [
                    (Replace, icons::SELECTION_NEW, s::OptionsBuilder_NewSelectionTip),
                    (Add, icons::SELECTION_ADD, s::OptionsBuilder_AddToSelectionTip),
                    (Subtract, icons::SELECTION_SUBTRACT, s::OptionsBuilder_SubtractFromSelectionTip),
                    (Intersect, icons::SELECTION_INTERSECT, s::OptionsBuilder_IntersectWithSelectionTip),
                ];
                for (mode, key, tip) in modes {
                    row = row.child(layers_panel::icon_button(h, tip, key, 16., mode == value, true, move |e| {
                        e.set_tool_option(id, V::Selection(mode))
                    }))
                }
                row
            }
        }
    }
    view().h(px(44.)).child(scroll().horizontal().child(row))
}
fn surface(h: Handle) -> impl IntoElement {
    view()
        .test_id("photo-editor-canvas")
        .flex_1()
        .flex_col()
        .focusable(true)
        .on_context_menu(move |_: &ContextMenuEvent| {
            if let Some(m) = h.edit(|e| {
                if e.dialog_open() || e.tools.pointer_down || e.tools.busy || e.pan_last.is_some() {
                    return None;
                }
                let nodes = crate::canvas_menu::items(e.active_doc()?.has_selection())
                    .iter()
                    .map(|k| k.map_or(MenuNode::Separator, |s| MenuNode::Command(s.into())))
                    .collect::<Vec<_>>();
                Some(h.menu(e, &nodes, None))
            }) {
                let _ = popup_menu(m);
            }
        })
        .on_layout(move |b: &Bounds<Points>| {
            if h.edit(|e| (e.canvas.width, e.canvas.height)) != (b.size.width.0, b.size.height.0) {
                h.event(false, |e| {
                    e.canvas.width = b.size.width.0;
                    e.canvas.height = b.size.height.0
                })
            }
        })
        .on_press_down(move |ev: &PressEvent| {
            let m = ev.modifiers;
            h.event(false, |e| {
                if !e.dialog_open() {
                    e.left_press(
                        ev.position.x.0,
                        ev.position.y.0,
                        host::modifiers(m.ctrl, m.shift, m.alt, m.cmd),
                        ev.clicks as usize,
                    );
                    if matches!(e.dialogs.last(), Some(Dialog::Message { .. })) {
                        // The modal takes the pointer before the canvas can receive its release.
                        e.tool_capture_lost();
                    }
                }
            })
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let m = ev.modifiers;
            h.event(false, |e| {
                if !e.dialog_open() && e.active.is_some() {
                    if ev.pressed_button == Some(MouseButton::Middle) && e.pan_last.is_none() {
                        e.middle_press(ev.position.x.0, ev.position.y.0)
                    }
                    e.pointer_move(
                        ev.position.x.0,
                        ev.position.y.0,
                        ev.pressed_button == Some(MouseButton::Left),
                        ev.pressed_button == Some(MouseButton::Right),
                        ev.pressed_button.is_some(),
                        host::modifiers(m.ctrl, m.shift, m.alt, m.cmd),
                    )
                }
            })
        })
        .on_mouse_up(move |ev: &MouseEvent| {
            let m = ev.modifiers;
            h.run(|e| {
                if !e.dialog_open() {
                    e.pointer_release(ev.position.x.0, ev.position.y.0, host::modifiers(m.ctrl, m.shift, m.alt, m.cmd))
                }
            })
        })
        .on_wheel(move |ev: &WheelEvent| {
            let m = ev.modifiers;
            let delta = match ev.delta {
                WheelDelta::Points(p) => (p.x.0 as f64 / 40., p.y.0 as f64 / 40.),
                WheelDelta::Lines(p) => (p.x as f64, p.y as f64),
            };
            h.run(|e| {
                if !e.dialog_open() {
                    e.wheel(ev.position.x.0, ev.position.y.0, delta, m.ctrl || m.alt, m.shift)
                }
            })
        })
        .child(h.region(|h, e| {
            let mut v = view().flex_col();
            if e.active.is_none() && !e.dialog_open() {
                // The quick actions on the left: New file, Open, then new from the clipboard or a screenshot.
                let action = |id: &'static str, text: &str| {
                    view().opacity(if e.can_execute(id) { 1. } else { 0.4 }).child(h.button(text.to_owned(), move |e| {
                        if e.can_execute(id) {
                            e.execute(id)
                        }
                    }))
                };
                v = v
                    .child(h.label(tr(s::PhotoEditorWindow_PhotoEditor)))
                    .child(action("file.new", &tr(s::StartScreen_NewFile)))
                    .child(action("file.open", &tr(s::EditorCommands_Open)))
                    .child(action("file.newFromClipboard", &tr(s::EditorCommands_NewFromClipboard)));
                if e.services.capture_region.is_some() {
                    v = v.child(action("file.newFromRegion", &tr(s::StartScreen_NewFromScreenshotRegion)))
                }
                if e.services.capture_fullscreen.is_some() {
                    v = v.child(action("file.newFromScreen", &tr(s::EditorCommands_NewFromScreenshotFullScreen)))
                }
                v = v.child(h.label(tr(s::StartScreen_Recent))).child(h.button(
                    tr(if e.settings.recent_tiles {
                        s::StartScreen_ShowAsListTip
                    } else {
                        s::StartScreen_ShowAsTilesTip
                    }),
                    |e| {
                        e.settings.recent_tiles ^= true;
                        e.save_settings()
                    },
                ));
                if e.recent.is_empty() {
                    v = v.child(h.label(tr(s::StartScreen_NoRecentFiles)))
                }
                for (p, n) in &e.recent {
                    let path = p.clone();
                    let mut row = view().flex_row();
                    if e.settings.recent_tiles
                        && crate::start_screen::has_thumbnail(p)
                        && let Ok(img) = image::open(p)
                    {
                        let thumb = img.thumbnail(80, 60).into_rgba8();
                        row = row.child(image(crate::gfx::RenderImage::from_rgba(thumb).src).w(px(80.)).h(px(60.)))
                    }
                    v = v.child(row.child(h.button(format!("{}   {n}", path.display()), move |e| e.open_file(&path))))
                }
                v = v.child(h.button(tr(s::StartScreen_ClearRecentFiles), |e| e.clear_recent_files()))
            }
            v
        }))
        .child(
            canvas(move || {
                h.paint.get();
                h.edit(|e| draw(e, h.t))
            })
            .flex_1(),
        )
}
fn draw(e: &mut PhotoEditor, theme: ShareXTheme) -> Painter {
    let mut p = Painter::new();
    let Some(i) = e.active else { return p };
    let d = &e.docs[i];
    let z = d.view.zoom as f32;
    let (x, y) = d.view.doc_to_screen_point((0., 0.));
    p = p.save().translate(x as f32, y as f32).rotate(d.view.rotation.to_radians() as f32);
    let w = d.doc.width() as f32 * z;
    let ht = d.doc.height() as f32 * z;
    let cell = e.settings.checker_size.max(4) as f32;
    let x0 = (-x as f32).clamp(0., w);
    let y0 = (-y as f32).clamp(0., ht);
    let x1 = (e.canvas.width - x as f32).clamp(0., w);
    let y1 = (e.canvas.height - y as f32).clamp(0., ht);
    p = p.fill_style(rgb(0xffffff)).fill_rect(0., 0., w, ht).fill_style(rgb(0xcccccc));
    for j in (y0 / cell) as i32..(y1 / cell).ceil() as i32 {
        for k in (x0 / cell) as i32..(x1 / cell).ceil() as i32 {
            if (j + k) % 2 == 0 {
                let a = k as f32 * cell;
                let b = j as f32 * cell;
                p = p.fill_rect(a, b, cell.min(w - a), cell.min(ht - b))
            }
        }
    }
    if z >= 8.
        && d.view.rotation == 0.
        && let Some(inv) = d.view.doc_to_screen().invert()
        && let Some(img) = d.display.nearest_image(
            &crate::display::DisplayOptions::of(&d.doc, true),
            |x, y| inv.transform((x, y)),
            (0, 0, e.canvas.width as u32, e.canvas.height as u32),
        )
    {
        p = p.draw_image_src(
            &img.src,
            bounds(point(px(-x as f32), px(-y as f32)), size(px(e.canvas.width), px(e.canvas.height))),
        )
    } else {
        for t in d.display.tiles() {
            let r = t.rect;
            p = p.draw_image_src(
                &t.image.src,
                bounds(
                    point(px(r.left as f32 * z), px(r.top as f32 * z)),
                    size(px(r.width() as f32 * z), px(r.height() as f32 * z)),
                ),
            )
        }
    }
    for (show, step) in [
        (e.settings.show_pixel_grid && z >= 8., z),
        (
            e.settings.show_grid,
            z * e.settings.grid_spacing / e.settings.grid_subdivisions.max(1) as f32,
        ),
    ] {
        if !show || step < 2. {
            continue;
        }
        p = p.stroke_style(rgba(0x77777777)).begin_path();
        for i in (x0 / step).ceil() as i32..=(x1 / step) as i32 {
            let a = i as f32 * step;
            p = p.move_to(a, 0.).line_to(a, ht)
        }
        for i in (y0 / step).ceil() as i32..=(y1 / step) as i32 {
            let a = i as f32 * step;
            p = p.move_to(0., a).line_to(w, a)
        }
        p = p.stroke()
    }
    if e.settings.show_guides {
        p = p.stroke_style(rgb(0x00ffff)).begin_path();
        for g in &d.doc.guides {
            let a = g.position * z;
            p = if g.horizontal {
                p.move_to(0., a).line_to(w, a)
            } else {
                p.move_to(a, 0.).line_to(a, ht)
            }
        }
        p = p.stroke()
    }
    if e.settings.show_selection_edges
        && !d.doc.quick_mask
        && let Some(mask) = d.doc.selection()
    {
        p = p.stroke_style(rgb(0x008aff)).begin_path();
        for (a, b) in sharex_photo_editor::imaging::mask_ops::trace_outline(mask.as_data(), 400_000) {
            p = p.move_to(a.x * z, a.y * z).line_to(b.x * z, b.y * z)
        }
        p = p.stroke()
    }
    p = p.restore().stroke_style(rgb(0x009dff));
    if visible(e).rulers {
        p = p.fill_style(theme.text());
        for t in crate::ruler::ticks(d.view.zoom, x, e.canvas.width as f64) {
            if t.major {
                p = p.fill_text(&crate::ruler::label(t.value), t.position as f32, 14.)
            }
        }
        for t in crate::ruler::ticks(d.view.zoom, y, e.canvas.height as f64) {
            if t.major {
                p = p.fill_text(&crate::ruler::label(t.value), 2., t.position as f32)
            }
        }
    }
    p = p.fill_style(rgb(0xdddddd));
    use OverlayItem::*;
    use sharex_photo_editor::tools::ScreenSegment;
    let items = crate::doc_items::build(
        &d.doc,
        &host::tool_view(&d.view, d.ants_phase),
        &crate::doc_items::ItemOptions {
            show_slices: e.settings.show_slices,
            show_notes: e.settings.show_notes,
            show_count: e.settings.show_count,
            active_tool: e.active_tool(),
            accent: sharex_theme::DEFAULT_ACCENT,
            accent_text: sharex_theme::Rgba8::rgb(0xffffff),
        },
    );
    let overlay = items
        .artboards
        .into_iter()
        .chain(items.slices)
        .chain(items.items)
        .map(|item| match item {
            crate::doc_items::DocItem::Overlay(o) => o,
            crate::doc_items::DocItem::Label { at, text, .. } => OverlayItem::Text {
                at,
                text,
                offset: sharex_photo_editor::tools::view::ScreenPoint { x: 0., y: 0. },
                background: None,
            },
        });
    for o in overlay.chain(e.tool_overlay().0) {
        p = match o {
            Line { from, to, .. } => p
                .begin_path()
                .move_to(from.x as f32, from.y as f32)
                .line_to(to.x as f32, to.y as f32)
                .stroke(),
            Handle { center, size: s, .. } => p.stroke_rect(bounds(
                point(px((center.x - s / 2.) as f32), px((center.y - s / 2.) as f32)),
                size(px(s as f32), px(s as f32)),
            )),
            Circle { center, radius, .. } | Ring { center, radius, .. } => p
                .begin_path()
                .arc(center.x as f32, center.y as f32, radius as f32, 0., std::f32::consts::TAU)
                .stroke(),
            Text { at, text, offset, .. } => p.fill_text(&text, (at.x + offset.x) as f32, (at.y + offset.y) as f32),
            Polyline { points, .. } => {
                p = p.begin_path();
                for (i, a) in points.iter().enumerate() {
                    p = if i == 0 {
                        p.move_to(a.x as f32, a.y as f32)
                    } else {
                        p.line_to(a.x as f32, a.y as f32)
                    }
                }
                p.stroke()
            }
            Area { figures, .. } => {
                for points in figures {
                    p = p.begin_path();
                    for (i, a) in points.iter().enumerate() {
                        p = if i == 0 {
                            p.move_to(a.x as f32, a.y as f32)
                        } else {
                            p.line_to(a.x as f32, a.y as f32)
                        }
                    }
                    p = p.close_path().stroke()
                }
                p
            }
            Path { figures, .. } => {
                for f in figures {
                    p = p.begin_path().move_to(f.start.x as f32, f.start.y as f32);
                    for s in f.segments {
                        p = match s {
                            ScreenSegment::Line(a) => p.line_to(a.x as f32, a.y as f32),
                            ScreenSegment::Quad(a, b) => {
                                p.quadratic_curve_to(point(px(a.x as f32), px(a.y as f32)), point(px(b.x as f32), px(b.y as f32)))
                            }
                            ScreenSegment::Cubic(a, b, c) => p.bezier_curve_to(
                                point(px(a.x as f32), px(a.y as f32)),
                                point(px(b.x as f32), px(b.y as f32)),
                                point(px(c.x as f32), px(c.y as f32)),
                            ),
                        }
                    }
                    if f.closed {
                        p = p.close_path()
                    }
                    p = p.stroke()
                }
                p
            }
        }
    }
    p
}
fn replace_preview(h: Handle, p: crate::replace_color::ReplacePreview) -> View {
    use crate::replace_color::{self as replace, SampleMode};
    let mut tools = view().flex_row().gap_1();
    for (mode, tip, suffix) in [
        (SampleMode::Replace, s::ReplaceColorEditor_EyedropperTip, ""),
        (SampleMode::Add, s::ReplaceColorEditor_AddToSampleTip, "+"),
        (SampleMode::Subtract, s::ReplaceColorEditor_SubtractFromSampleTip, "-"),
    ] {
        tools = tools.child(
            nsh_base::button().accessibility_label(tr(tip)).selected(p.mode == mode)
                .p_1().rounded(px(3.)).bg(move || if p.mode == mode { h.t.accent() } else { h.t.control_bg() })
                .tooltip(styled_tooltip(h.t, tr(tip)))
                .on_press(move || h.run(|e| e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.mode = mode))))
                .child(view().flex_row().child(h.icon(icons::EYEDROPPER, 16.)).child(h.label(suffix))),
        );
    }
    let picture = p.picture();
    let (w, ht) = (picture.width(), picture.height());
    let im = crate::thumbnails::to_image(&picture);
    let mut radios = view().flex_row().gap_4();
    for (show, label) in [(false, s::ReplaceColorEditor_Selection), (true, s::ReplaceColorEditor_Image)] {
        radios = radios.child(nsh_base::button().accessibility_label(tr(label)).selected(p.show_image == show)
            .p_1().rounded(px(3.)).bg(move || if p.show_image == show { h.t.accent() } else { h.t.control_bg() })
            .on_press(move || h.run(|e| e.form_edit(replace::ROW, |v| replace::edit(v, |p| p.show_image = show))))
            .child(h.label(tr(label))));
    }
    view().flex_col().gap_1().items_center().child(tools)
        .child(view().test_id("replace-preview").cursor(nsh_core::Cursor::Crosshair).w(px(w as f32)).h(px(ht as f32)).child(image(im.src).w(px(w as f32)).h(px(ht as f32)))
            .tooltip(styled_tooltip(h.t, tr(s::ReplaceColorEditor_ClickToSample)))
            .on_press(move |ev: &PressEvent| h.run(|e| e.form_edit(replace::ROW, |v| replace::edit(v, |p| {
                p.sample(ev.position.x.0, ev.position.y.0, ev.modifiers.shift, ev.modifiers.alt);
            })))))
        .child(radios)
}

fn notice_overlay(h: Handle, e: &mut PhotoEditor) -> View {
    let Some(Dialog::Message { title, text, .. }) = e.dialogs.last() else {
        return view();
    };
    let card = card(h.t)
        .test_id("photo-editor-notice")
        .flex_col()
        .w_full()
        .max_w(px(400.))
        .rounded(px(8.))
        .bg(move || h.t.bg_popup())
        .child(section_heading(h.t, title.clone()))
        .child(h.label(text.clone()))
        .child(view().flex_row().justify_end().child(action_button(
            h.t,
            tr(s::DialogBuilder_OK),
            ActionVariant::Primary,
            move || h.run(PhotoEditor::message_ok),
        )));
    view().child(
        nsh_base::dialog()
            .role(AccessibilityRole::AlertDialog)
            .label(title.clone())
            .close_on_backdrop_press(false)
            .on_cancel(move || h.run(PhotoEditor::message_ok))
            .child(
                view()
                    .flex_1()
                    .w_full()
                    .bg(Hsla { h: 0., s: 0., l: 0., a: 0.45 })
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(card),
            ),
    )
}

fn dialog(h: Handle, e: &mut PhotoEditor) -> View {
    let Some(d) = e.dialogs.last() else { return view() };
    let mut body = view().flex_col().child(h.label(d.title().to_owned()));
    let mut buttons = view().flex_row();
    let mut width = 390.;
    match d {
        Dialog::Message { .. } => return view(),
        Dialog::Confirm { text, yes, no, cancel, .. } => {
            body = body.child(h.label(text.clone()));
            buttons = buttons
                .child(h.button(yes.as_deref().unwrap_or(tr(s::DialogBuilder_Yes)), |e| e.confirm_answer(Some(true))))
                .child(h.button(no.as_deref().unwrap_or(tr(s::DialogBuilder_No)), |e| e.confirm_answer(Some(false))));
            if *cancel {
                buttons = buttons.child(h.button(tr(s::DialogBuilder_Cancel), |e| e.confirm_answer(None)))
            }
        }
        Dialog::Prompt { label, value, .. } => {
            let input = signal(value.clone());
            body = body
                .child(h.label(label.clone()))
                .child(field(value.clone(), move |s| input.set(s.to_owned())));
            buttons = buttons
                .child(h.button(tr(s::DialogBuilder_OK), move |e| e.prompt_answer(Some(input.get_untracked()))))
                .child(h.button(tr(s::DialogBuilder_Cancel), |e| e.prompt_answer(None)))
        }
        Dialog::Form(f) => {
            width = f.width.max(330.);
            for r in &f.values.rows {
                if !r.visible {
                    continue;
                }
                let id = r.id;
                let label = r.label.clone().unwrap_or_default();
                let mut line = view().flex_row();
                if !r.enabled {
                    body = body.child(view().opacity(0.5).child(h.label(label)));
                    continue;
                }
                line = match r.control.clone() {
                    Control::ReplacePreview(p) => line.child(replace_preview(h, *p)),
                    Control::Check(b) => line.child(setting_switch_row(
                        h.t,
                        label,
                        "",
                        move || b,
                        move |v| h.run(|e| e.form_edit(id, |x| x.set_check(id, v))),
                    )),
                    Control::Number(n) | Control::Slider(n) => {
                        let val = signal(n.value);
                        let mut c = view().flex_col();
                        if matches!(r.control, Control::Slider(_)) {
                            c = c.child(setting_slider(
                                h.t,
                                label,
                                n.min,
                                n.max,
                                n.step,
                                move || val.get(),
                                move |v| {
                                    val.set(v);
                                    h.event(false, |e| e.form_edit(id, |x| x.set_num(id, v)))
                                },
                            ))
                        } else {
                            c = c.child(h.label(label))
                        }
                        line.child(c).child(
                            nsh_base::input()
                                .w(px(78.))
                                .h(px(28.))
                                .value(move || crate::util::format_number(val.get(), n.format))
                                .on_change(move |s: &str| {
                                    if let Ok(v) = s.parse::<f64>()
                                        && v.is_finite()
                                    {
                                        h.event(false, |e| e.form_edit(id, |x| x.set_num(id, v)))
                                    }
                                }),
                        )
                    }
                    Control::Text { value, .. } => line
                        .child(h.label(label))
                        .child(field(value, move |s| h.event(false, |e| e.form_edit(id, |x| x.set_text(id, s))))),
                    Control::List { items, selected, checks: Some(checks) } => {
                        // A choice list whose rows can carry a check box (the layer style's effects).
                        let mut col = view().flex_col();
                        for (i, name) in items.into_iter().enumerate() {
                            let mut row = view().flex_row();
                            if let Some(on) = checks[i] {
                                row = row.child(h.button(if on { "☑" } else { "☐" }, move |e| {
                                    e.form_edit(id, |x| x.set_list_check(id, i, !on))
                                }))
                            }
                            col = col.child(row.child(h.button(
                                format!("{}{name}", if i == selected { "▸ " } else { "" }),
                                move |e| e.form_edit(id, |x| x.set_index(id, i)),
                            )))
                        }
                        line.child(col)
                    }
                    Control::Combo { items, selected } | Control::List { items, selected, .. } => {
                        line.child(h.choice(label, items, selected, move |e, i| e.form_edit(id, |x| x.set_index(id, i))))
                    }
                    Control::Color { value, title } => {
                        let button = h.button(format!("{} {}", label, value.to_hex(true)), move |e| {
                            e.pick_color(value, &title, Box::new(move |e, c| e.form_edit(id, |x| x.set_color(id, c))))
                        });
                        line = match r.tip.clone() {
                            Some(tip) => line.child(view().tooltip(styled_tooltip(h.t, tip)).child(button)),
                            None => line.child(button),
                        };
                        line
                    }
                    Control::Anchor { selected, arrows } => {
                        let mut col = view().flex_col();
                        for y in 0..3 {
                            let mut row = view().flex_row();
                            for x in 0..3 {
                                let i = y * 3 + x;
                                // The anchor shows a dot and its neighbours arrows towards where the canvas grows.
                                let glyph = match (selected == i, arrows[i]) {
                                    (true, _) => "●",
                                    (_, Some(a)) => ["→", "↘", "↓", "↙", "←", "↖", "↑", "↗"][((a.rem_euclid(360.) + 22.5) / 45.) as usize % 8],
                                    _ => " ",
                                };
                                row = row.child(h.button(glyph, move |e| e.form_edit(id, |v| v.set_index(id, i))))
                            }
                            col = col.child(row)
                        }
                        line.child(col)
                    }
                    Control::Note(note) => line.child(h.label(note)),
                    Control::Swatch(c) => {
                        let hex = format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
                        let a11y = if label.is_empty() { hex.clone() } else { format!("{label} {hex}") };
                        let swatch = view()
                            .test_id(id)
                            .label(a11y)
                            .tooltip(styled_tooltip(h.t, hex))
                            .w(px(40.))
                            .h(px(18.))
                            .border_1()
                            .border_color(rgb(0x808080))
                            .bg(rgba(u32::from_be_bytes([c.r, c.g, c.b, c.a])));
                        line.child(h.label(label)).child(swatch)
                    }
                    Control::Gradient(g) => line.child(h.button(label, move |e| {
                        e.edit_gradient(
                            *g.clone(),
                            Box::new(move |e, g| {
                                e.form_edit(id, |v| {
                                    if let Some(r) = v.get_mut(id) {
                                        r.control = Control::Gradient(Box::new(g))
                                    }
                                })
                            }),
                        )
                    })),
                    Control::Picker(p)=>{
let (strip,x,y)=p.current_position();
let mut field=view().flex_row();
for (w,pixels) in [(256,p.field_pixels(strip)),(20,p.strip_pixels(x,y))]{
let src=crate::gfx::RenderImage::from_bgra(image::RgbaImage::from_raw(w,256,pixels).unwrap()).src;
let pick=move|x:f32,y:f32,refresh:bool|h.event(refresh,|e|e.form_edit(id,|v|crate::color_picker::update(v,|p|if w==20{p.pick_strip(y)}else{p.pick_field(x,y)})));
field=field.child(image(src).w(px(w as f32)).h(px(256.)).on_press_down(move|ev:&PressEvent|pick(ev.position.x.0,ev.position.y.0,false))
.on_mouse_move(move|ev:&MouseEvent|if ev.pressed_button==Some(MouseButton::Left){pick(ev.position.x.0,ev.position.y.0,false)})
.on_mouse_up(move|_:&MouseEvent|h.run(|_|{})))
}
let c=p.color();
let initial=p.initial;
let mut col=view().flex_col()
.child(view().w(px(48.)).h(px(24.)).bg(rgba(u32::from_be_bytes([c.r,c.g,c.b,c.a]))))
// The Current swatch: a press restores the colour the dialog opened with.
.child(nsh_base::button().accessibility_label(tr(s::ColorPickerDialog_RestoreCurrentTip))
.tooltip(styled_tooltip(h.t, tr(s::ColorPickerDialog_RestoreCurrentTip)))
.on_press(move||h.run(|e|e.form_edit(id,|v|crate::color_picker::update(v,|p|p.set_color(initial)))))
.child(view().w(px(48.)).h(px(24.)).bg(rgba(u32::from_be_bytes([initial.r,initial.g,initial.b,initial.a])))));
// Not a web colour: the swatch beside the warning uses the nearest one.
let web=crate::color_picker::nearest_web_color(c);
if web!=c{
col=col.child(nsh_base::button().accessibility_label(tr(s::ColorPickerDialog_NotWebColorTip))
.tooltip(styled_tooltip(h.t, tr(s::ColorPickerDialog_NotWebColorTip)))
.on_press(move||h.run(|e|e.form_edit(id,|v|crate::color_picker::update(v,|p|p.set_color(web)))))
.child(view().flex_row().child(h.icon(icons::WEB_COLOR,16.)).child(view().w(px(14.)).h(px(14.)).bg(rgba(u32::from_be_bytes([web.r,web.g,web.b,web.a]))))))
}
line.child(field).child(col)
}
Control::Picture { width, height, rgba } => {
                        if let Some(im) = image::RgbaImage::from_raw(width, height, (*rgba).clone()) {
                            line = line.child(
                                image(crate::gfx::RenderImage::from_rgba(im).src)
                                    .w(px(width as f32))
                                    .h(px(height as f32)),
                            )
                        }
                        line
                    }
                    Control::Buttons(names) => {
                        for name in names {
                            line = line.child(h.button(name, move |e| e.form_button(id)))
                        }
                        line
                    }
                    Control::Curve { points, .. } => line.child(
                        canvas(move || {
                            let mut p = Painter::new().stroke_style(rgb(0x00aaff)).begin_path();
                            for (i, &(x, y)) in points.iter().enumerate() {
                                p = if i == 0 { p.move_to(x, 255. - y) } else { p.line_to(x, 255. - y) }
                            }
                            p.stroke()
                        })
                        .w(px(256.))
                        .h(px(256.))
                        .on_press_down(move |ev: &PressEvent| {
                            h.run(|e| {
                                e.form_edit(id, |v| {
                                    if let Some(r) = v.get_mut(id)
                                        && let Control::Curve { points, .. } = &mut r.control
                                    {
                                        points.push((ev.position.x.0, 255. - ev.position.y.0));
                                        points.sort_by(|a, b| a.0.total_cmp(&b.0))
                                    }
                                })
                            })
                        }),
                    ),
                };
                body = body.child(line)
            }
            for b in &f.extra {
                let id = b.id;
                let variant = if id.starts_with("reset") { ActionVariant::Secondary } else { ActionVariant::Ghost };
                body = body.child(action_button(h.t, b.text.clone(), variant, move || h.run(|e| e.form_button(id))))
            }
            buttons = buttons.child(h.button(f.ok.as_deref().unwrap_or(tr(s::DialogBuilder_OK)), |e| e.form_close(true)));
            if f.cancel.as_deref() != Some("") {
                buttons = buttons.child(h.button(f.cancel.as_deref().unwrap_or(tr(s::DialogBuilder_Cancel)), |e| e.form_close(false)))
            }
        }
    }
    view().flex_col().w(px(width)).child(scroll().flex_1().child(body)).child(buttons)
}
/// `CreatePanelMenu`: move the panel to another group or a new one, collapse or expand the group, close the panel,
/// then close the group.
fn dock_menu(h: Handle, layout: Vec<crate::settings::PanelGroupLayout>, group: usize, id: String) -> Vec<MenuItem> {
    let Some(this) = layout.get(group) else { return Vec::new() };
    let mut menu = Vec::new();
    for (n, other) in layout.iter().enumerate().filter(|(n, _)| *n != group) {
        let titles: Vec<String> = other.panels.iter().filter_map(|p| crate::dock::title(p)).map(|k| tr(k).to_string()).collect();
        let tab = id.clone();
        menu.push(MenuItem::new(tr(s::PanelDock_MoveToGroupWith).replacen("{0}", &titles.join(", "), 1)).on_select(move || {
            h.run(|e| {
                crate::dock::move_to(&mut e.dock.layout, &tab, Some(n));
                e.save_settings()
            })
        }))
    }
    if !menu.is_empty() {
        menu.push(MenuItem::separator())
    }
    let tab = id.clone();
    menu.push(MenuItem::new(tr(s::PanelDock_MoveToNewGroup)).on_select(move || {
        h.run(|e| {
            crate::dock::move_to(&mut e.dock.layout, &tab, None);
            e.save_settings()
        })
    }));
    menu.push(
        MenuItem::new(tr(if this.collapsed { s::PanelDock_ExpandPanelGroup } else { s::PanelDock_CollapsePanelGroup })).on_select(move || {
            h.run(|e| {
                if let Some(g) = e.dock.layout.get_mut(group) {
                    g.collapsed ^= true
                }
                e.save_settings()
            })
        }),
    );
    menu.push(MenuItem::separator());
    let tab = id;
    menu.push(MenuItem::new(tr(s::EditorCommands_Close)).on_select(move || {
        h.run(|e| {
            crate::dock::close(&mut e.dock.layout, &tab);
            e.save_settings()
        })
    }));
    let panels = this.panels.clone();
    menu.push(MenuItem::new(tr(s::PanelDock_CloseTabGroup)).on_select(move || {
        h.run(|e| {
            for p in &panels {
                crate::dock::close(&mut e.dock.layout, p)
            }
            e.save_settings()
        })
    }));
    menu
}
fn dock(h: Handle, e: &mut PhotoEditor) -> View {
    if !visible(e).dock || inline_dialog_open(e) || e.active.is_none() {
        return view();
    }
    let mut col = view().test_id("photo-editor-inspector").flex_col().w(px(crate::settings::dock_width(&e.settings).max(300.)));
    for (i, g) in e.dock.layout.clone().into_iter().enumerate() {
        let mut row = view().flex_row();
        for name in &g.panels {
            let Some(k) = crate::dock::title(name) else { continue };
            let id = name.clone();
            let target = id.clone();
            let layout = e.dock.layout.clone();
            row = row.child(
                view()
                    .on_context_menu(move |_: &ContextMenuEvent| {
                        let _ = popup_menu(dock_menu(h, layout.clone(), i, target.clone()));
                    })
                    .child(action_button(
                        h.t,
                        tr(k),
                        if g.selected.as_ref() == Some(name) {
                            ActionVariant::Primary
                        } else {
                            ActionVariant::Ghost
                        },
                        move || {
                            h.run(|e| {
                                crate::dock::press_tab(&mut e.dock.layout[i], &id, false);
                                e.save_settings()
                            })
                        },
                    )),
            )
        }
        let mut group = view().flex_col().min_h(px(0.)).overflow_hidden().child(
            scroll()
                .horizontal()
                .flex_none()
                .h(px(36.))
                .child(row.child({
                    // The panel menu button (`CreatePanelMenu`) of the selected panel.
                    let target = g.selected.clone().or(g.panels.first().cloned());
                    let layout = e.dock.layout.clone();
                    layers_panel::icon_button(h, s::PanelDock_PanelMenuTip, icons::PANEL_MENU, 12., false, target.is_some(), move |_| {
                        if let Some(id) = &target {
                            let _ = popup_menu(dock_menu(h, layout.clone(), i, id.clone()));
                        }
                    })
                })),
        );
        if !g.collapsed
            && let Some(id) = g.selected.as_ref().or(g.panels.first())
        {
            group = group
                .flex_1()
                .flex_grow(g.height.max(0.2) as f32)
                .child(
                    scroll()
                        .test_id(&format!("photo-editor-inspector-{id}"))
                        .flex_1()
                        .min_h(px(0.))
                        .child(view().pr(px(12.)).child(panel(h, e, id))),
                );
        } else {
            group = group.flex_none();
        }
        col = col.child(group);
    }
    col
}
fn panel(h: Handle, e: &mut PhotoEditor, id: &str) -> View {
    let mut v = view().flex_col();
    let Some(i) = e.active else { return v };
    let entry = &mut e.docs[i];
    let d = &entry.doc;
    match id {
        "layers" | "properties" => return layers_panel::render(h, e, id),
        "history" => return history_panel::render(h, e, id),
        "adjustments" => return color_panels::adjustments(h, e, id),
        "channels" => return channel_path_panels::channels(h, e, i),
        "paths" => return channel_path_panels::paths(h, e, i),
        "navigator" => {
            if let Some(pm) = entry.display.composite() {
                let im = crate::thumbnails::to_image(&crate::side_panels::small_composite(pm, 240., 170.));
                let (w, ht) = (im.width as f32, im.height as f32);
                v = v.child(image(im.src).w(px(w)).h(px(ht)).on_press_down(move |ev: &PressEvent| {
                    h.run(|e| {
                        if let Some(d) = e.active_entry() {
                            d.view.pan = (
                                (0.5 - ev.position.x.0 as f64 / w as f64) * d.view.doc_width * d.view.zoom,
                                (0.5 - ev.position.y.0 as f64 / ht as f64) * d.view.doc_height * d.view.zoom,
                            )
                        }
                    })
                }))
            }
            v = v.child(h.label(format!("{:.1}%", entry.view.zoom * 100.)));
            for k in ["view.zoomIn", "view.zoomOut", "view.fit", "view.100"] {
                v = v.child(command(h, e, k))
            }
        }
        "info" => {
            v = v
                .child(h.label(e.cursor_info.clone()))
                .child(h.label(format!("{} × {}", d.width(), d.height())))
        }
        "color" => return color_panels::render(h, e, id),
        "swatches" => return color_panels::swatches(h, e, id),
        "brushes" => {
            use crate::brushes_panel::*;
            use sharex_photo_editor::resources::BrushTipShape;
            if let Some((vals, square, pressure, flow)) = e.with_active_brush(|_, _, b| {
                (
                    row_values(b),
                    b.tip.shape == BrushTipShape::Square,
                    b.tip.pressure_size,
                    b.tip.pressure_opacity,
                )
            }) {
                for (i, &(_, name, min, max)) in ROWS.iter().enumerate() {
                    v = v.child(setting_slider(
                        h.t,
                        tr(name),
                        min,
                        max,
                        1.,
                        move || vals[i],
                        move |x| h.run(|e| e.edit_active_brush(|b| apply_row(b, i, x))),
                    ))
                }
                for (i, (name, b)) in [
                    (s::BrushesPanel_SquareTip, square),
                    (s::BrushesPanel_PressureSize, pressure),
                    (s::BrushesPanel_PressureFlow, flow),
                ]
                .into_iter()
                .enumerate()
                {
                    v = v.child(setting_switch_row(
                        h.t,
                        tr(name),
                        "",
                        move || b,
                        move |value| {
                            h.run(|e| {
                                e.edit_active_brush(|brush| match i {
                                    0 => brush.tip.shape = if value { BrushTipShape::Square } else { BrushTipShape::Round },
                                    1 => brush.tip.pressure_size = value,
                                    _ => brush.tip.pressure_opacity = value,
                                })
                            })
                        },
                    ))
                }
                v = v.child(h.button(tr(s::BrushesPanel_NewBrushPresetEllipsis), |e| {
                    if let Some(mut tip) = e.with_active_brush(|_, _, b| {
                        let mut tip = b.tip.clone();
                        tip.size = b.size;
                        tip
                    }) {
                        e.prompt(
                            tr(s::EditorCommands_BrushName).into(),
                            tr(s::EditorCommands_NameColon).into(),
                            format!("{} {}", tip.name, tip.size),
                            false,
                            move |e, n| {
                                if let Some(n) = n.filter(|s| !s.trim().is_empty()) {
                                    tip.name = n;
                                    e.brush_presets.push(tip)
                                }
                            },
                        )
                    }
                }))
            } else {
                v = v.child(h.label(tr(s::BrushesPanel_SelectPaintingTool)))
            }
            for b in &e.brush_presets {
                let preset = b.clone();
                let mut row = view().flex_row();
                if let Some(pm) = crate::brush_tip::render(b, 32., 1.) {
                    row = row.child(image(crate::thumbnails::to_image(&pm).src).w(px(32.)).h(px(32.)))
                }
                v = v.child(row.child(h.button(b.name.clone(), move |e| {
                    if e.with_active_brush(|_, _, _| ()).is_none() {
                        e.select_tool(ToolId::Brush)
                    }
                    e.edit_active_brush(|b| {
                        b.tip = preset.clone();
                        b.size = preset.size
                    })
                })))
            }
        }
        _ => {}
    }
    v
}
pub(crate) fn layer_change(e: &mut PhotoEditor, title: &str, f: impl FnOnce(&mut sharex_photo_editor::layer::Layer)) {
    if let Some(d) = e.active_doc_mut()
        && let Some(l) = d.active_mut()
    {
        f(l);
        d.invalidate(None);
        d.commit(title)
    }
}

impl PhotoEditor {
    /// Pixel editing uses the core pencil and nearest-neighbour display at high zoom.
    pub fn open_session(&mut self, session: PhotoSession) {
        self.open_document(session.doc, None);
        if session.pixel_mode {
            self.pixel_mode()
        }
    }
    pub fn pixel_mode(&mut self) {
        if self.active.is_none() {
            return;
        }
        self.select_tool(ToolId::Pencil);
        self.edit_active_brush(|b| {
            b.size = 1.;
            b.flow = 1.;
            b.opacity = 1.;
            b.tip.hardness = 1.
        });
        self.settings.show_pixel_grid = true;
        if let Some(d) = self.active_entry() {
            d.view.rotation = 0.;
            let (w, h) = d.view.viewport;
            d.view.zoom_at(16., (w / 2., h / 2.))
        }
    }
}

#[path = "layers_panel.rs"]
mod layers_panel;
#[path = "channel_path_panels.rs"]
mod channel_path_panels;

#[path = "properties_view.rs"]
mod properties_view;

#[path = "history_panel.rs"]
mod history_panel;

#[path = "color_panels.rs"]
mod color_panels;

/// File drop events contain either a native absolute path or an escaped file URI.
fn local_drop(uri: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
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
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        })
    }
    let path = String::from_utf8(out).ok()?;
    #[cfg(windows)]
    let path = if path.as_bytes().get(2) == Some(&b':') { &path[1..] } else { &path };
    Some(PathBuf::from(path))
}
#[test]
fn drops_decode_local_files_only() {
    assert_eq!(
        local_drop("file:///local/a%20b.png").unwrap(),
        std::path::PathBuf::from("/local/a b.png")
    );
    assert!(local_drop("file://other/share").is_none());
    assert!(local_drop("https://example.com/image").is_none());
    assert!(local_drop("file:///bad%").is_none());
}
