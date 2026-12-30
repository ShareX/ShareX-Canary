//! Annotation toolbar (`AnnotationToolbar.axaml`): the customizable main tool row,
//! contextual tool options row (shared with Region Capture), and bottom action bar.

use crate::cursors;
use crate::effects_panel;
use crate::pickers::{
    cursor_type_picker_panel, font_family_picker_panel, font_size_picker_panel,
    shadow_options_panel,
};
use crate::toolbar_items::{ItemKind, ToolbarLayout};
use crate::tools::{self, ToolbarItem};
use nsh_base::button;
use nsh_core::element::{
    ImageSrc,
    desktop::{MenuItem, popup_menu},
    dynamic, image as nsh_image, svg,
};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_annotate::{
    ArrowStyle, BorderStyle, Changes, Editor, EditorTool, Kind, Rgba8, StepType, TextAlignment,
    ToolOptionVisibility,
};
use sharex_icons::{app as ia, image_editor as ie};
use sharex_imaging::effects::EffectDefinition;
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    Rgba8Ext, ShareXTheme, choice_chip, color_picker_panel_with_screen, icon, setting_slider,
    shortcut_text,
};
use std::cell::RefCell;

pub const ZOOM_LEVELS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];

/// A popup opened from an editor toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popup {
    FileMenu,
    BorderColor,
    FillColor,
    TextColor,
    Width,
    BorderStyle,
    CornerRadius,
    ArrowStyle,
    StepType,
    FontSize,
    StepStart,
    FontFamily,
    TextAlignment,
    CursorType,
    Shadow,
    Zoom,
    FavoriteEffects,
}

/// Compact vs normal toolbar metrics (Region Capture passes `compact: true` and scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolbarMetrics {
    pub compact: bool,
    pub scale: f32,
}

impl Default for ToolbarMetrics {
    fn default() -> Self {
        Self {
            compact: false,
            scale: 1.0,
        }
    }
}

impl ToolbarMetrics {
    pub fn s(self, v: f32) -> f32 {
        v * self.scale
    }

    pub fn button(self) -> f32 {
        self.s(if self.compact { 28.0 } else { 40.0 })
    }

    pub fn icon(self) -> f32 {
        self.s(if self.compact { 16.0 } else { 20.0 })
    }

    pub fn gap(self) -> f32 {
        self.s(if self.compact { 2.0 } else { 4.0 })
    }
}

/// Effective tool whose options show (`Select` edits the selected annotation's tool options).
pub fn effective_tool(editor: &Editor) -> EditorTool {
    if editor.tool == EditorTool::Select {
        if let Some(a) = editor.selected() {
            return a.tool;
        }
    }
    editor.tool
}

fn effect_strength(a: &sharex_annotate::Annotation) -> Option<f32> {
    match a.kind {
        Kind::Blur { amount, .. } | Kind::Pixelate { amount, .. } => Some(amount),
        Kind::Magnify { zoom, .. } => Some(zoom),
        Kind::Spotlight { darken_opacity, .. } => {
            Some((darken_opacity as f32 / 255.0 * 100.0).round())
        }
        _ => None,
    }
}

fn border_style_of(a: &sharex_annotate::Annotation) -> Option<BorderStyle> {
    match a.kind {
        Kind::Rectangle { border_style, .. }
        | Kind::Ellipse { border_style }
        | Kind::Line { border_style, .. }
        | Kind::Freehand { border_style, .. }
        | Kind::Magnify { border_style, .. } => Some(border_style),
        _ => None,
    }
}

fn svg_hex(c: Rgba8) -> String {
    if c.a == 0xFF {
        format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.r, c.g, c.b, c.a)
    }
}

fn arrow_svg(style: ArrowStyle, color: Rgba8) -> String {
    let (filled, open) = sharex_render::shapes::arrow_preview_paths(
        style,
        sharex_annotate::Point::new(2.0, 7.0),
        sharex_annotate::Point::new(34.0, 7.0),
        1.75,
    );
    let c = svg_hex(color);
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 36 14' width='36' height='14'><g stroke='{c}' stroke-width='1.75' stroke-linecap='round' stroke-linejoin='round'><path d='{open}' fill='none'/><path d='{filled}' fill='{c}'/></g></svg>"
    )
}

fn dash_svg(style: BorderStyle, color: Rgba8) -> String {
    let dash: Vec<String> = style
        .dash_pattern()
        .iter()
        .map(|d| format!("{}", d * 1.75))
        .collect();
    let dash_attr = if dash.is_empty() {
        String::new()
    } else {
        format!(" stroke-dasharray='{}'", dash.join(" "))
    };
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 36 14' width='36' height='14'><path d='M 2,7 L 34,7' stroke='{}' stroke-width='1.75' stroke-linecap='butt'{dash_attr}/></svg>",
        svg_hex(color)
    )
}

fn corner_svg(radius: i32, color: Rgba8) -> String {
    let sz = 20.0;
    let r = (radius as f32).clamp(0.0, sz);
    let d = if r <= 0.01 {
        format!("M 0,{sz} L 0,0 L {sz},0")
    } else {
        format!("M 0,{sz} L 0,{r} A {r},{r} 0 0 1 {r},0 L {sz},0")
    };
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='-2 -2 24 24' width='24' height='24'><path d='{d}' fill='none' stroke='{}' stroke-width='2.5' stroke-linejoin='round'/></svg>",
        svg_hex(color)
    )
}

fn border_style_name(style: BorderStyle) -> &'static str {
    tr(match style {
        BorderStyle::Solid => s::BorderStyleDisplayConverter_Solid,
        BorderStyle::Dash => s::BorderStyleDisplayConverter_Dash,
        BorderStyle::Dot => s::BorderStyleDisplayConverter_Dot,
        BorderStyle::DashDot => s::BorderStyleDisplayConverter_DashDot,
        BorderStyle::DashDotDot => s::BorderStyleDisplayConverter_DashDotDot,
    })
}

fn arrow_style_name(style: ArrowStyle) -> &'static str {
    tr(match style {
        ArrowStyle::Classic => s::ArrowStyleDisplayNameConverter_Classic,
        ArrowStyle::Modern => s::ArrowStyleDisplayNameConverter_Modern,
        ArrowStyle::Double => s::ArrowStyleDisplayNameConverter_Double,
        ArrowStyle::Basic => s::ArrowStyleDisplayNameConverter_Basic,
        ArrowStyle::Line => s::ArrowStyleDisplayNameConverter_Line,
    })
}

fn alignment_name(align: TextAlignment) -> &'static str {
    tr(match align {
        TextAlignment::Left => s::TextHorizontalAlignmentHelper_Left,
        TextAlignment::Center => s::TextHorizontalAlignmentHelper_Center,
        TextAlignment::Right => s::TextHorizontalAlignmentHelper_Right,
    })
}

fn alignment_icon(align: TextAlignment) -> &'static str {
    match align {
        TextAlignment::Left => ia::ALIGN_LEFT,
        TextAlignment::Center => ia::ALIGN_CENTER,
        TextAlignment::Right => ia::ALIGN_RIGHT,
    }
}

fn toolbar_icon_btn(
    t: ShareXTheme,
    m: ToolbarMetrics,
    icon_key: &'static str,
    tip: String,
    active: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let tip_s = tip.clone();
    button()
        .on_press(on_press)
        .accessibility_label(tip)
        .selected(active)
        .size(px(m.button()))
        .rounded(px(4.0))
        .items_center()
        .justify_center()
        .bg(move || {
            if active() {
                t.accent()
            } else {
                Hsla::transparent_black()
            }
        })
        .tooltip(sharex_nsh_ui::styled_tooltip_bottom(t, tip_s))
        .child(
            view()
                .text_color(move || if active() { t.accent_fg() } else { t.text() })
                .child(icon(icon_key, m.icon())),
        )
}

/// Eight-dot drag grip (`top-toolbar-drag-handle`, `MoveToolbar`) placed before the File menu
/// on the top annotation toolbar: dragging moves the toolbar, double-clicking resets it.
pub fn top_toolbar_drag_handle(
    t: ShareXTheme,
    on_press_down: impl Fn(&PressEvent) + 'static,
) -> AnyElement {
    let tip = tr(s::EditorBuiltInToolbars_MoveToolbar);
    let dots_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 6 14\" width=\"6\" height=\"14\"><path fill=\"currentColor\" d=\"M0,0h2v2h-2z M4,0h2v2h-2z M0,4h2v2h-2z M4,4h2v2h-2z M0,8h2v2h-2z M4,8h2v2h-2z M0,12h2v2h-2z M4,12h2v2h-2z\"/></svg>";
    view()
        .test_id("top-toolbar-drag-handle")
        .tooltip(sharex_nsh_ui::styled_tooltip_bottom(t, tip))
        .w(px(14.0))
        .h(px(32.0))
        .items_center()
        .justify_center()
        .text_color(move || t.text_secondary())
        .on_press_down(on_press_down)
        .child(svg(dots_svg).w(px(6.0)).h(px(14.0)))
        .into_element()
}

/// Top annotation toolbar (`MainToolbarBorder`), supporting customized layout items,
/// spacers, separators, File menu, Favorite Image Effects right-click menu, and Customize button.
#[allow(clippy::too_many_arguments)]
pub fn main_toolbar<S: 'static>(
    t: ShareXTheme,
    m: ToolbarMetrics,
    layout: Signal<ToolbarLayout>,
    layout_ver: Signal<u64>,
    popup: Signal<Option<Popup>>,
    show_file_menu: bool,
    show_customize: bool,
    session_read: impl Fn() -> Option<(EditorTool, bool, bool, bool)> + Copy + 'static,
    favorites_read: impl Fn() -> Vec<String> + Copy + 'static,
    host_active: impl Fn(&'static str) -> bool + Copy + 'static,
    file_menu_items: impl Fn() -> Vec<MenuItem> + Copy + 'static,
    on_item: impl Fn(ItemKind) + Copy + 'static,
    on_customize: impl Fn() + Copy + 'static,
    on_fav_effect: impl Fn(&'static EffectDefinition) + Copy + 'static,
    on_reset_offset: impl Fn() + Copy + 'static,
    _phantom: std::marker::PhantomData<S>,
) -> impl IntoElement {
    main_toolbar_with_leading::<S>(
        t,
        m,
        None,
        layout,
        layout_ver,
        popup,
        show_file_menu,
        show_customize,
        session_read,
        favorites_read,
        host_active,
        file_menu_items,
        on_item,
        on_customize,
        on_fav_effect,
        on_reset_offset,
        _phantom,
    )
}

/// Top annotation toolbar with an optional leading element (e.g. the `MoveToolbar` drag grip).
#[allow(clippy::too_many_arguments)]
pub fn main_toolbar_with_leading<S: 'static>(
    t: ShareXTheme,
    m: ToolbarMetrics,
    leading: Option<AnyElement>,
    layout: Signal<ToolbarLayout>,
    layout_ver: Signal<u64>,
    popup: Signal<Option<Popup>>,
    show_file_menu: bool,
    show_customize: bool,
    session_read: impl Fn() -> Option<(EditorTool, bool, bool, bool)> + Copy + 'static,
    favorites_read: impl Fn() -> Vec<String> + Copy + 'static,
    host_active: impl Fn(&'static str) -> bool + Copy + 'static,
    file_menu_items: impl Fn() -> Vec<MenuItem> + Copy + 'static,
    on_item: impl Fn(ItemKind) + Copy + 'static,
    on_customize: impl Fn() + Copy + 'static,
    on_fav_effect: impl Fn(&'static EffectDefinition) + Copy + 'static,
    on_reset_offset: impl Fn() + Copy + 'static,
    _phantom: std::marker::PhantomData<S>,
) -> impl IntoElement {
    let headless = crate::is_headless();

    let mut bar = view()
        .bg(move || t.bg_toolbar())
        .border_1()
        .border_color(move || t.border())
        .rounded(px(4.0))
        .p_1()
        .flex_row()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap(px(m.gap()))
        .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| {
            if !headless {
                let _ = popup_menu(vec![
                    MenuItem::new(tr(s::ToolbarCustomizationDialogView_Resettoolbartodefault))
                        .on_select(on_reset_offset),
                ]);
            }
        });
    if let Some(lead) = leading {
        bar = bar.child(lead);
    }
    bar.child(dynamic(move || {
        let _ = layout_ver.get();
        let cur_layout = layout.get_untracked();
        let mut out: Vec<AnyElement> = Vec::new();
        let mut first = true;

        for item in &cur_layout.items {
            if !item.visible {
                continue;
            }
            if !show_file_menu && item.kind == ItemKind::Builtin(ToolbarItem::File) {
                continue;
            }
            if !first && item.begin_group {
                let half = (item.spacer_width as f32 / 2.0).max(0.0);
                let mut sep = view().flex_row().items_center().px(px(2.0 + half));
                if item.show_spacer_line {
                    sep = sep.child(
                        view()
                            .w(px(1.0))
                            .h(px(m.icon() + 4.0))
                            .bg(move || t.border()),
                    );
                } else if half == 0.0 {
                    sep = sep.w(px(6.0));
                }
                out.push(sep.into_element());
            }
            first = false;

            let kind = item.kind;
            let tip = item.tooltip();
            let icon_key = item.icon;

            let active_fn = move || {
                let Some((tool, canvas_active, bg_active, eff_active)) = session_read() else {
                    return false;
                };
                match kind {
                    ItemKind::Builtin(ToolbarItem::File) => popup.get() == Some(Popup::FileMenu),
                    ItemKind::Builtin(ToolbarItem::CanvasSize) => canvas_active,
                    ItemKind::Builtin(ToolbarItem::Background) => bg_active,
                    ItemKind::Builtin(ToolbarItem::ImageEffects) => eff_active,
                    ItemKind::Builtin(ToolbarItem::Tool(et)) => tool == et,
                    ItemKind::Host(id) => host_active(id),
                }
            };

            if kind == ItemKind::Builtin(ToolbarItem::File) {
                let btn = toolbar_icon_btn(t, m, icon_key, tip, active_fn, move || {
                    let items = file_menu_items();
                    if headless {
                        let next = if popup.get_untracked() == Some(Popup::FileMenu) {
                            None
                        } else {
                            Some(Popup::FileMenu)
                        };
                        popup.set(next);
                    } else if !items.is_empty() {
                        popup.set(None);
                        let _ = popup_menu(items);
                    }
                });
                out.push(btn.into_element());
            } else if kind == ItemKind::Builtin(ToolbarItem::ImageEffects) {
                let btn = toolbar_icon_btn(t, m, icon_key, tip, active_fn, move || {
                    popup.set(None);
                    on_item(kind);
                });
                out.push(
                    view()
                        .on_context_menu(move |_: &nsh_core::element::ContextMenuEvent| {
                            let favs = favorites_read();
                            let items =
                                effects_panel::favorite_effects_menu_items(&favs, on_fav_effect);
                            if !items.is_empty() && !headless {
                                let _ = popup_menu(items);
                            } else if !items.is_empty() {
                                popup.set(Some(Popup::FavoriteEffects));
                            }
                        })
                        .child(btn)
                        .into_element(),
                );
            } else {
                out.push(
                    toolbar_icon_btn(t, m, icon_key, tip, active_fn, move || {
                        popup.set(None);
                        on_item(kind);
                    })
                    .into_element(),
                );
            }
        }

        if show_customize {
            out.push(
                view()
                    .w(px(1.0))
                    .h(px(m.icon() + 4.0))
                    .mx_1()
                    .bg(move || t.border())
                    .into_element(),
            );
            out.push(
                toolbar_icon_btn(
                    t,
                    m,
                    ia::SLIDERS,
                    tr(s::ToolbarCustomizationDialogView_CustomizeToolbar).to_owned(),
                    || false,
                    move || {
                        popup.set(None);
                        on_customize();
                    },
                )
                .into_element(),
            );
        }

        out
    }))
}

const STRENGTH_GROUP: u64 = u64::MAX - 1;
const SPOTLIGHT_BLUR_GROUP: u64 = u64::MAX - 2;
const SHADOW_GROUP: u64 = u64::MAX - 3;

const PRESET_COLORS: &[Rgba8] = &[
    Rgba8::rgb(0xF23C3C),
    Rgba8::rgb(0x09AAFF),
    Rgba8::rgb(0x16C60C),
    Rgba8::rgb(0xFFF100),
    Rgba8::rgb(0xFF8C00),
    Rgba8::rgb(0x9333EA),
    Rgba8::WHITE,
    Rgba8::BLACK,
    Rgba8::TRANSPARENT,
];

/// Contextual tool options bar (`ToolOptionsBorder`), driven by `ToolOptionVisibility`.
#[allow(clippy::too_many_arguments)]
pub fn options_toolbar<H>(
    t: ShareXTheme,
    m: ToolbarMetrics,
    editor_cell: Stored<RefCell<Option<H>>>,
    editor_ver: Signal<u64>,
    popup: Signal<Option<Popup>>,
    read_editor: fn(&H) -> &Editor,
    mut_editor: fn(&mut H) -> &mut Editor,
    on_changes: impl Fn(Changes) + Copy + 'static,
) -> impl IntoElement
where
    H: 'static,
{
    let apply_edit = move |f: Box<dyn FnOnce(&mut Editor) -> Changes>| {
        let ch = editor_cell.with(|c| {
            let mut b = c.borrow_mut();
            let Some(h) = b.as_mut() else {
                return Changes::NONE;
            };
            f(mut_editor(h))
        });
        on_changes(ch);
    };

    let get_tool_vis = move || -> Option<(EditorTool, ToolOptionVisibility)> {
        let _ = editor_ver.get();
        editor_cell.with(|c| {
            let b = c.borrow();
            let h = b.as_ref()?;
            let e = read_editor(h);
            let tool = effective_tool(e);
            let vis = ToolOptionVisibility::for_tool(tool);
            vis.any().then_some((tool, vis))
        })
    };

    when(
        move || get_tool_vis().is_some(),
        move || {
            let mut row = view().flex_row().items_center().gap(px(m.gap()));

            let read_snapshot = move || {
                let _ = editor_ver.get();
                editor_cell.with(|c| {
                    let b = c.borrow();
                    let h = b.as_ref()?;
                    let e = read_editor(h);
                    let tool = effective_tool(e);
                    let vis = ToolOptionVisibility::for_tool(tool);
                    let selected = e
                        .selected()
                        .filter(|a| e.tool == EditorTool::Select || a.tool == e.tool);
                    let o = &e.options;
                    Some((
                        tool,
                        vis,
                        o.clone(),
                        e.step_start_number,
                        selected.map(|a| a.stroke_color),
                        selected.map(|a| a.fill_color),
                        selected.map(|a| a.stroke_width as i32),
                        selected.and_then(border_style_of),
                        selected.and_then(|a| match a.kind {
                            Kind::Rectangle { corner_radius, .. }
                            | Kind::SpeechBalloon { corner_radius, .. } => {
                                Some(corner_radius as i32)
                            }
                            _ => None,
                        }),
                        selected.and_then(|a| match a.kind {
                            Kind::Arrow { style, .. } => Some(style),
                            _ => None,
                        }),
                        selected.and_then(|a| match a.kind {
                            Kind::Spotlight { blur, .. } => Some(blur),
                            _ => None,
                        }),
                        selected.and_then(effect_strength),
                        selected.and_then(|a| match a.kind {
                            Kind::Arrow {
                                rounded_corners, ..
                            } => Some(rounded_corners),
                            _ => None,
                        }),
                        selected.and_then(|a| match a.kind {
                            Kind::Step { tail_enabled, .. }
                            | Kind::SpeechBalloon { tail_enabled, .. } => Some(tail_enabled),
                            _ => None,
                        }),
                        selected.map(|a| a.shadow.is_some()),
                    ))
                })
            };

            row = row.child(dynamic(move || {
                let Some((
                    tool,
                    vis,
                    o,
                    step_start,
                    sel_stroke,
                    sel_fill,
                    sel_width,
                    sel_bstyle,
                    sel_radius,
                    sel_arrow,
                    sel_blur,
                    sel_strength,
                    sel_arrow_round,
                    sel_tail,
                    sel_shadow,
                )) = read_snapshot()
                else {
                    return Vec::new();
                };

                let mut items: Vec<AnyElement> = Vec::new();
                let item_def = tools::item_for_tool(tool);

                // Tool option indicator
                items.push(
                    view()
                        .size(px(m.button()))
                        .items_center()
                        .justify_center()
                        .tooltip(sharex_nsh_ui::styled_tooltip_bottom(t, tr(item_def.name)))
                        .text_color(move || t.accent())
                        .child(icon(item_def.icon, m.icon()))
                        .into_element(),
                );

                // Effect strength
                if vis.strength
                    && let Some((val, max)) = o.strength_for(tool)
                {
                    let cur = sel_strength.unwrap_or(val);
                    items.push(
                        view()
                            .w(px(160.0))
                            .child(setting_slider(
                                t,
                                tr(s::AnnotationToolbar_Effectstrength),
                                1.0,
                                max as f64,
                                1.0,
                                move || cur as f64,
                                move |v| {
                                    let vf = v as f32;
                                    apply_edit(Box::new(move |e| {
                                        let t0 = effective_tool(e);
                                        e.options.set_strength_for(t0, vf);
                                        let c = e.modify_selected_coalesced(STRENGTH_GROUP, |a| {
                                            match &mut a.kind {
                                                Kind::Blur { amount, .. }
                                                | Kind::Pixelate { amount, .. } => *amount = vf,
                                                Kind::Magnify { zoom, .. } => *zoom = vf,
                                                Kind::Spotlight { darken_opacity, .. } => {
                                                    *darken_opacity = (vf / 100.0 * 255.0)
                                                        .clamp(0.0, 255.0)
                                                        as u8;
                                                }
                                                _ => {}
                                            }
                                        });
                                        c | Changes::SELECTION
                                    }));
                                },
                            ))
                            .into_element(),
                    );
                }

                // Color dropdown helper
                let make_color_btn =
                    |which: Popup, cur_color: Rgba8, tip: sharex_l10n::Key, is_text: bool| {
                        let screen_pick = crate::screen_pick::pick_screen(move |c| {
                            apply_edit(Box::new(move |e| apply_color_to_editor(e, which, c)))
                        });
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next = if popup.get_untracked() == Some(which) {
                                            None
                                        } else {
                                            Some(which)
                                        };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || {
                                        if popup.get() == Some(which) {
                                            t.control_bg_hover()
                                        } else {
                                            t.control_bg()
                                        }
                                    })
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(t, tr(tip)))
                                    .child(
                                        view()
                                            .size(px(18.0))
                                            .rounded(px(3.0))
                                            .bg(cur_color.to_hsla())
                                            .border_1()
                                            .border_color(move || t.border()),
                                    )
                                    .child(when(
                                        move || is_text,
                                        move || {
                                            text("A")
                                                .text_size(px(11.0))
                                                .text_color(move || t.text_secondary())
                                        },
                                    ))
                                    .child(
                                        view()
                                            .text_color(move || t.text_secondary())
                                            .child(icon(ia::CHEVRON_DOWN, 12.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(which),
                                move || {
                                    color_picker_panel_with_screen(
                                        t,
                                        move || cur_color,
                                        PRESET_COLORS,
                                        move |c| {
                                            apply_edit(Box::new(move |e| {
                                                apply_color_to_editor(e, which, c)
                                            }));
                                        },
                                        screen_pick,
                                    )
                                },
                            ))
                            .into_element()
                    };

                if vis.border_color {
                    let c = sel_stroke.unwrap_or_else(|| o.border_color_for(tool));
                    items.push(make_color_btn(
                        Popup::BorderColor,
                        c,
                        s::AnnotationToolbar_Bordercolor,
                        false,
                    ));
                }
                if vis.fill_color {
                    let c = sel_fill.unwrap_or_else(|| o.fill_color_for(tool));
                    items.push(make_color_btn(
                        Popup::FillColor,
                        c,
                        s::AnnotationToolbar_Fillcolor,
                        false,
                    ));
                }
                if vis.text_color {
                    let c = o.text_color_for(tool);
                    items.push(make_color_btn(
                        Popup::TextColor,
                        c,
                        s::AnnotationToolbar_Textcolor,
                        true,
                    ));
                }

                // Thickness dropdown
                if vis.thickness {
                    let w_val = sel_width.unwrap_or_else(|| o.thickness_for(tool));
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next = if popup.get_untracked() == Some(Popup::Width) {
                                            None
                                        } else {
                                            Some(Popup::Width)
                                        };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Thickness),
                                    ))
                                    .child(
                                        text(format!("{w_val} px"))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(
                                        view()
                                            .text_color(move || t.text_secondary())
                                            .child(icon(ia::CHEVRON_DOWN, 12.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::Width),
                                move || {
                                    let mut grid =
                                        view().flex_row().flex_wrap().w(px(160.0)).gap_1();
                                    for w in [2, 4, 6, 8, 10, 12, 14, 16, 18, 20] {
                                        grid = grid.child(
                                            button()
                                                .on_press(move || {
                                                    apply_edit(Box::new(move |e| {
                                                        let t0 = effective_tool(e);
                                                        e.options.set_thickness_for(t0, w);
                                                        let ch = e.modify_selected(|a| {
                                                            a.stroke_width = w as f32
                                                        });
                                                        ch | Changes::SELECTION
                                                    }));
                                                    popup.set(None);
                                                })
                                                .size(px(28.0))
                                                .rounded(px(4.0))
                                                .items_center()
                                                .justify_center()
                                                .bg(move || {
                                                    if w == w_val {
                                                        t.accent()
                                                    } else {
                                                        t.control_bg()
                                                    }
                                                })
                                                .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                                    t,
                                                    format!("{w} px"),
                                                ))
                                                .child(
                                                    view()
                                                        .size(px(w.clamp(2, 20) as f32))
                                                        .rounded_full()
                                                        .bg(move || {
                                                            if w == w_val {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        }),
                                                ),
                                        );
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(grid)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Border style
                if vis.border_style {
                    let cur_bs = sel_bstyle.unwrap_or_else(|| o.border_style_for(tool));
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::BorderStyle) {
                                                None
                                            } else {
                                                Some(Popup::BorderStyle)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Borderstyle),
                                    ))
                                    .child(
                                        text(border_style_name(cur_bs))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(
                                        svg(ImageSrc::svg_markup(&dash_svg(
                                            cur_bs,
                                            Rgba8::rgb(0xA0A0A0),
                                        )))
                                        .w(px(36.0))
                                        .h(px(14.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::BorderStyle),
                                move || {
                                    let mut bs_list = view().gap_1();
                                    for bs in BorderStyle::ALL {
                                        bs_list = bs_list.child(
                                            button()
                                                .on_press(move || {
                                                    apply_edit(Box::new(move |e| {
                                                        let t0 = effective_tool(e);
                                                        e.options.set_border_style_for(t0, bs);
                                                        let ch =
                                                            e.modify_selected(|a| {
                                                                match &mut a.kind {
                                                                    Kind::Rectangle {
                                                                        border_style,
                                                                        ..
                                                                    }
                                                                    | Kind::Ellipse {
                                                                        border_style,
                                                                    }
                                                                    | Kind::Line {
                                                                        border_style,
                                                                        ..
                                                                    }
                                                                    | Kind::Freehand {
                                                                        border_style,
                                                                        ..
                                                                    }
                                                                    | Kind::Magnify {
                                                                        border_style,
                                                                        ..
                                                                    } => *border_style = bs,
                                                                    _ => {}
                                                                }
                                                            });
                                                        ch | Changes::SELECTION
                                                    }));
                                                    popup.set(None);
                                                })
                                                .px_2()
                                                .h(px(28.0))
                                                .rounded(px(4.0))
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap_3()
                                                .bg(move || {
                                                    if bs == cur_bs {
                                                        t.accent()
                                                    } else {
                                                        Hsla::transparent_black()
                                                    }
                                                })
                                                .child(
                                                    text(border_style_name(bs))
                                                        .text_size(px(12.0))
                                                        .text_color(move || {
                                                            if bs == cur_bs {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    svg(ImageSrc::svg_markup(&dash_svg(
                                                        bs,
                                                        Rgba8::WHITE,
                                                    )))
                                                    .w(px(36.0))
                                                    .h(px(14.0)),
                                                ),
                                        );
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(bs_list)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Corner radius
                if vis.corner_radius {
                    let cur_rad = sel_radius.unwrap_or(o.corner_radius);
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::CornerRadius) {
                                                None
                                            } else {
                                                Some(Popup::CornerRadius)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Cornerradius),
                                    ))
                                    .child(
                                        svg(ImageSrc::svg_markup(&corner_svg(
                                            cur_rad,
                                            Rgba8::rgb(0xA0A0A0),
                                        )))
                                        .size(px(20.0)),
                                    )
                                    .child(
                                        text(format!("{cur_rad} px"))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::CornerRadius),
                                move || {
                                    let mut grid =
                                        view().flex_row().flex_wrap().w(px(180.0)).gap_1();
                                    for r in [0, 2, 4, 6, 8, 10, 15, 20, 25, 30] {
                                        grid = grid.child(
                                            button()
                                                .on_press(move || {
                                                    apply_edit(Box::new(move |e| {
                                                        e.options.corner_radius = r;
                                                        let ch = e.modify_selected(|a| {
                                                            if let Kind::Rectangle {
                                                                corner_radius,
                                                                ..
                                                            }
                                                            | Kind::SpeechBalloon {
                                                                corner_radius,
                                                                ..
                                                            } = &mut a.kind
                                                            {
                                                                *corner_radius = r as f32;
                                                            }
                                                        });
                                                        ch | Changes::SELECTION
                                                    }));
                                                    popup.set(None);
                                                })
                                                .size(px(32.0))
                                                .rounded(px(4.0))
                                                .items_center()
                                                .justify_center()
                                                .bg(move || {
                                                    if r == cur_rad {
                                                        t.accent()
                                                    } else {
                                                        t.control_bg()
                                                    }
                                                })
                                                .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                                    t,
                                                    format!("{r} px"),
                                                ))
                                                .child(
                                                    svg(ImageSrc::svg_markup(&corner_svg(
                                                        r,
                                                        Rgba8::rgb(0xD0D0D0),
                                                    )))
                                                    .size(px(20.0)),
                                                ),
                                        );
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(grid)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Font family
                if vis.font_family {
                    let family = std::sync::Arc::new(o.text_style_for(tool).font_family);
                    let family_btn = (*family).clone();
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::FontFamily) {
                                                None
                                            } else {
                                                Some(Popup::FontFamily)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .min_w(px(120.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Fontfamily),
                                    ))
                                    .child(
                                        text(family_btn)
                                            .text_size(px(12.0))
                                            .text_color(move || t.text()),
                                    )
                                    .child(
                                        view()
                                            .text_color(move || t.text_secondary())
                                            .child(icon(ia::CHEVRON_DOWN, 12.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::FontFamily),
                                move || {
                                    let fam = family.clone();
                                    font_family_picker_panel(
                                        t,
                                        move || (*fam).clone(),
                                        move |picked| {
                                            apply_edit(Box::new(move |e| {
                                                let t0 = effective_tool(e);
                                                e.options.update_text_style_for(t0, |ts| {
                                                    ts.font_family = picked.clone()
                                                });
                                                let ch = e.modify_selected(|a| {
                                                    if let Some(ts) = a.text_style_mut() {
                                                        ts.font_family = picked.clone();
                                                    }
                                                });
                                                ch | Changes::SELECTION
                                            }));
                                            popup.set(None);
                                        },
                                    )
                                },
                            ))
                            .into_element(),
                    );
                }

                // Text horizontal alignment
                if vis.text_alignment {
                    let align = o.text_style_for(tool).alignment;
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next = if popup.get_untracked()
                                            == Some(Popup::TextAlignment)
                                        {
                                            None
                                        } else {
                                            Some(Popup::TextAlignment)
                                        };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Horizontalalignment),
                                    ))
                                    .child(
                                        view()
                                            .text_color(move || t.text())
                                            .child(icon(alignment_icon(align), 16.0)),
                                    )
                                    .child(
                                        view()
                                            .text_color(move || t.text_secondary())
                                            .child(icon(ia::CHEVRON_DOWN, 12.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::TextAlignment),
                                move || {
                                    let mut list = view().gap_1();
                                    for opt in [
                                        TextAlignment::Left,
                                        TextAlignment::Center,
                                        TextAlignment::Right,
                                    ] {
                                        list = list.child(
                                            button()
                                                .on_press(move || {
                                                    apply_edit(Box::new(move |e| {
                                                        let t0 = effective_tool(e);
                                                        e.options.update_text_style_for(t0, |ts| {
                                                            ts.alignment = opt
                                                        });
                                                        let ch = e.modify_selected(|a| {
                                                            if let Some(ts) = a.text_style_mut() {
                                                                ts.alignment = opt;
                                                            }
                                                        });
                                                        ch | Changes::SELECTION
                                                    }));
                                                    popup.set(None);
                                                })
                                                .h(px(28.0))
                                                .px_2()
                                                .rounded(px(4.0))
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .bg(move || {
                                                    if opt == align {
                                                        t.accent()
                                                    } else {
                                                        Hsla::transparent_black()
                                                    }
                                                })
                                                .child(
                                                    view()
                                                        .text_color(move || {
                                                            if opt == align {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        })
                                                        .child(icon(alignment_icon(opt), 14.0)),
                                                )
                                                .child(
                                                    text(alignment_name(opt))
                                                        .text_size(px(12.0))
                                                        .text_color(move || {
                                                            if opt == align {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        }),
                                                ),
                                        );
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(list)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Arrow style
                if vis.arrow_style {
                    let cur_arrow = sel_arrow.unwrap_or(o.arrow_style);
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::ArrowStyle) {
                                                None
                                            } else {
                                                Some(Popup::ArrowStyle)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Arrowstyle),
                                    ))
                                    .child(
                                        text(arrow_style_name(cur_arrow))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(
                                        svg(ImageSrc::svg_markup(&arrow_svg(
                                            cur_arrow,
                                            Rgba8::rgb(0xA0A0A0),
                                        )))
                                        .w(px(36.0))
                                        .h(px(14.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::ArrowStyle),
                                move || {
                                    let mut list = view().gap_1();
                                    for opt in [
                                        ArrowStyle::Classic,
                                        ArrowStyle::Double,
                                        ArrowStyle::Modern,
                                        ArrowStyle::Basic,
                                        ArrowStyle::Line,
                                    ] {
                                        list = list.child(
                                            button()
                                                .on_press(move || {
                                                    apply_edit(Box::new(move |e| {
                                                        e.options.arrow_style = opt;
                                                        let ch = e.modify_selected(|a| {
                                                            if let Kind::Arrow {
                                                                style,
                                                                curve,
                                                                ..
                                                            } = &mut a.kind
                                                            {
                                                                *style = opt;
                                                                if opt == ArrowStyle::Modern {
                                                                    curve.activated = false;
                                                                }
                                                            }
                                                        });
                                                        ch | Changes::SELECTION
                                                    }));
                                                    popup.set(None);
                                                })
                                                .h(px(28.0))
                                                .px_2()
                                                .rounded(px(4.0))
                                                .flex_row()
                                                .items_center()
                                                .justify_between()
                                                .gap_3()
                                                .bg(move || {
                                                    if opt == cur_arrow {
                                                        t.accent()
                                                    } else {
                                                        Hsla::transparent_black()
                                                    }
                                                })
                                                .child(
                                                    text(arrow_style_name(opt))
                                                        .text_size(px(12.0))
                                                        .text_color(move || {
                                                            if opt == cur_arrow {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    svg(ImageSrc::svg_markup(&arrow_svg(
                                                        opt,
                                                        Rgba8::WHITE,
                                                    )))
                                                    .w(px(36.0))
                                                    .h(px(14.0)),
                                                ),
                                        );
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(list)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Cursor type
                if vis.cursor_type {
                    let cur_ct = o.cursor_type;
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::CursorType) {
                                                None
                                            } else {
                                                Some(Popup::CursorType)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Cursortype),
                                    ))
                                    .child(
                                        text(cursors::display_name(cur_ct))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .children(
                                        cursors::preview_src(cur_ct, 20)
                                            .map(|src| nsh_image(src).size(px(18.0))),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::CursorType),
                                move || {
                                    cursor_type_picker_panel(
                                        t,
                                        move || cur_ct,
                                        move |picked| {
                                            apply_edit(Box::new(move |e| {
                                                e.options.cursor_type = picked;
                                                let img = cursors::cursor_image(picked);
                                                let ch = e.modify_selected(|a| {
                                                    if a.tool == EditorTool::Cursor
                                                        && let (
                                                            Kind::Image { image: cur, .. },
                                                            Some(new_img),
                                                        ) = (&mut a.kind, img.clone())
                                                    {
                                                        let (w, h) = (
                                                            new_img.width() as f32,
                                                            new_img.height() as f32,
                                                        );
                                                        *cur = sharex_annotate::SharedImage::new(
                                                            new_img,
                                                        );
                                                        a.end = sharex_annotate::Point::new(
                                                            a.start.x + w,
                                                            a.start.y + h,
                                                        );
                                                    }
                                                });
                                                ch | Changes::SELECTION
                                            }));
                                            popup.set(None);
                                        },
                                    )
                                },
                            ))
                            .into_element(),
                    );
                }

                // Font size
                if vis.font_size {
                    let fsz = o.text_style_for(tool).font_size;
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next = if popup.get_untracked() == Some(Popup::FontSize)
                                        {
                                            None
                                        } else {
                                            Some(Popup::FontSize)
                                        };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Fontsize),
                                    ))
                                    .child(
                                        text(format!("{fsz} pt"))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(
                                        view()
                                            .text_color(move || t.text_secondary())
                                            .child(icon(ia::CHEVRON_DOWN, 12.0)),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::FontSize),
                                move || {
                                    font_size_picker_panel(
                                        t,
                                        move || fsz,
                                        move |picked| {
                                            apply_edit(Box::new(move |e| {
                                                let t0 = effective_tool(e);
                                                e.options.update_text_style_for(t0, |ts| {
                                                    ts.font_size = picked
                                                });
                                                let ch = e.modify_selected(|a| {
                                                    if let Some(ts) = a.text_style_mut() {
                                                        ts.font_size = picked;
                                                    }
                                                });
                                                ch | Changes::SELECTION
                                            }));
                                            popup.set(None);
                                        },
                                    )
                                },
                            ))
                            .into_element(),
                    );
                }

                // Bold & Italic
                if vis.text_style {
                    let bold = o.text_style_for(tool).bold;
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            ia::BOLD,
                            tr(s::AnnotationToolbar_Togglebold).to_owned(),
                            move || bold,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    let t0 = effective_tool(e);
                                    e.options.update_text_style_for(t0, |ts| ts.bold = !bold);
                                    let ch = e.modify_selected(|a| {
                                        if let Some(ts) = a.text_style_mut() {
                                            ts.bold = !bold;
                                        }
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }
                if vis.text_style && tool != EditorTool::Step {
                    let italic = o.text_style_for(tool).italic;
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            ia::ITALIC,
                            tr(s::AnnotationToolbar_Toggleitalic).to_owned(),
                            move || italic,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    let t0 = effective_tool(e);
                                    e.options
                                        .update_text_style_for(t0, |ts| ts.italic = !italic);
                                    let ch = e.modify_selected(|a| {
                                        if let Some(ts) = a.text_style_mut() {
                                            ts.italic = !italic;
                                        }
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }

                // Step type & start value
                if vis.step_type {
                    let cur_st = o.step_type;
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next = if popup.get_untracked() == Some(Popup::StepType)
                                        {
                                            None
                                        } else {
                                            Some(Popup::StepType)
                                        };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Steptype),
                                    ))
                                    .child(
                                        text(cur_st.preview_text())
                                            .text_size(px(12.0))
                                            .text_color(move || t.text()),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::StepType),
                                move || {
                                    let mut list = view().gap_1();
                                    for st_opt in StepType::ALL {
                                        list = list.child(choice_chip(
                                            t,
                                            st_opt.preview_text(),
                                            move || st_opt == cur_st,
                                            move || {
                                                apply_edit(Box::new(move |e| {
                                                    e.options.step_type = st_opt;
                                                    Changes::SELECTION
                                                }));
                                                popup.set(None);
                                            },
                                        ));
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(list)
                                },
                            ))
                            .into_element(),
                    );
                }
                if vis.step_start {
                    items.push(
                        view()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || {
                                        let next =
                                            if popup.get_untracked() == Some(Popup::StepStart) {
                                                None
                                            } else {
                                                Some(Popup::StepStart)
                                            };
                                        popup.set(next);
                                    })
                                    .h(px(m.button()))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .tooltip(sharex_nsh_ui::styled_tooltip_bottom(
                                        t,
                                        tr(s::AnnotationToolbar_Startingnumber),
                                    ))
                                    .child(
                                        text(format!("{step_start}..."))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text()),
                                    ),
                            )
                            .child(when(
                                move || popup.get() == Some(Popup::StepStart),
                                move || {
                                    let mut list =
                                        view().flex_row().flex_wrap().w(px(160.0)).gap_1();
                                    for n in 1..=10 {
                                        list = list.child(choice_chip(
                                            t,
                                            n.to_string(),
                                            move || n == step_start,
                                            move || {
                                                apply_edit(Box::new(move |e| {
                                                    e.set_step_start_number(n);
                                                    Changes::SELECTION
                                                }));
                                                popup.set(None);
                                            },
                                        ));
                                    }
                                    view()
                                        .p_2()
                                        .rounded(px(6.0))
                                        .bg(move || t.bg_popup())
                                        .border_1()
                                        .border_color(move || t.border())
                                        .child(list)
                                },
                            ))
                            .into_element(),
                    );
                }

                // Spotlight blur
                if vis.spotlight_blur {
                    let blur_val = sel_blur.unwrap_or(o.spotlight_blur);
                    items.push(
                        view()
                            .w(px(160.0))
                            .child(setting_slider(
                                t,
                                tr(s::AnnotationToolbar_Bluramount),
                                0.0,
                                200.0,
                                1.0,
                                move || blur_val as f64,
                                move |v| {
                                    let vf = v as f32;
                                    apply_edit(Box::new(move |e| {
                                        e.options.spotlight_blur = vf;
                                        let ch = e.modify_selected_coalesced(
                                            SPOTLIGHT_BLUR_GROUP,
                                            |a| {
                                                if let Kind::Spotlight { blur, .. } = &mut a.kind {
                                                    *blur = vf;
                                                }
                                            },
                                        );
                                        ch | Changes::SELECTION
                                    }));
                                },
                            ))
                            .into_element(),
                    );
                }

                // Effect ellipse toggle
                if vis.effect_ellipse {
                    let on = o.effect_ellipse_for(tool);
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            ie::ELLIPSE,
                            tr(s::AnnotationToolbar_Toggleellipseshape).to_owned(),
                            move || on,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    let t0 = effective_tool(e);
                                    match t0 {
                                        EditorTool::Magnify => e.options.magnifier_ellipse = !on,
                                        EditorTool::Spotlight => e.options.spotlight_ellipse = !on,
                                        _ => {}
                                    }
                                    let ch = e.modify_selected(|a| match &mut a.kind {
                                        Kind::Magnify { ellipse, .. }
                                        | Kind::Spotlight { ellipse, .. } => *ellipse = !on,
                                        _ => {}
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }

                // Arrow rounded corners & freehand arrow
                if vis.arrow_rounded_corners {
                    let on = sel_arrow_round.unwrap_or(o.arrow_rounded_corners);
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            sharex_icons::image_effect::ROUNDED_CORNER,
                            tr(s::AnnotationToolbar_Roundedcorners).to_owned(),
                            move || on,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    e.options.arrow_rounded_corners = !on;
                                    let ch = e.modify_selected(|a| {
                                        if let Kind::Arrow {
                                            rounded_corners, ..
                                        } = &mut a.kind
                                        {
                                            *rounded_corners = !on;
                                        }
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }
                if vis.freehand_arrow {
                    let on = o.freehand_arrow;
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            ie::ARROW,
                            tr(s::AnnotationToolbar_Freehandarrow).to_owned(),
                            move || on,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    e.options.freehand_arrow = !on;
                                    Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }

                // Speech balloon / Step tail toggle
                if vis.speech_balloon_tail {
                    let on = sel_tail.unwrap_or(if tool == EditorTool::SpeechBalloon {
                        o.speech_balloon_tail
                    } else {
                        o.step_tail
                    });
                    items.push(
                        toolbar_icon_btn(
                            t,
                            m,
                            ia::MESSAGE_CHECK,
                            tr(s::AnnotationToolbar_Toggletail).to_owned(),
                            move || on,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    if tool == EditorTool::SpeechBalloon {
                                        e.options.speech_balloon_tail = !on;
                                    } else {
                                        e.options.step_tail = !on;
                                    }
                                    let ch = e.modify_selected(|a| match &mut a.kind {
                                        Kind::Step { tail_enabled, .. }
                                        | Kind::SpeechBalloon { tail_enabled, .. } => {
                                            *tail_enabled = !on
                                        }
                                        _ => {}
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        )
                        .into_element(),
                    );
                }

                // Shadow toggle + right-click ShadowOptionsPopup
                if vis.shadow {
                    let on = sel_shadow.unwrap_or(o.shadow);
                    let set_shadow_color = move |c: Rgba8| {
                        apply_edit(Box::new(move |e| {
                            e.options.shadow_color = c;
                            let ss = e.options.shadow_settings();
                            let ch = e.modify_selected_coalesced(SHADOW_GROUP, |a| {
                                if a.shadow.is_some() {
                                    a.shadow = Some(ss);
                                }
                            });
                            ch | Changes::SELECTION
                        }));
                    };
                    let screen_pick = crate::screen_pick::pick_screen(set_shadow_color);
                    let shadow_btn = view()
                        .on_context_menu(move |_: &nsh_core::ContextMenuEvent| {
                            let next = if popup.get_untracked() == Some(Popup::Shadow) {
                                None
                            } else {
                                Some(Popup::Shadow)
                            };
                            popup.set(next);
                        })
                        .child(toolbar_icon_btn(
                            t,
                            m,
                            ia::THEME,
                            tr(s::AnnotationToolbar_ToggleshadowShadowoptionsRightclick).to_owned(),
                            move || on,
                            move || {
                                apply_edit(Box::new(move |e| {
                                    e.options.shadow = !on;
                                    let ss = e.options.shadow_settings();
                                    let ch = e.modify_selected(|a| {
                                        a.shadow = (!on).then_some(ss);
                                    });
                                    ch | Changes::SELECTION
                                }));
                            },
                        ));
                    let (sh_c, sh_blur, sh_op, sh_ox, sh_oy) = (
                        o.shadow_color,
                        o.shadow_blur_radius,
                        o.shadow_opacity,
                        o.shadow_offset_x,
                        o.shadow_offset_y,
                    );
                    items.push(
                        view()
                            .gap_1()
                            .child(shadow_btn)
                            .child(when(
                                move || popup.get() == Some(Popup::Shadow),
                                move || {
                                    shadow_options_panel(
                                        t,
                                        move || sh_c,
                                        move || sh_blur,
                                        move || sh_op,
                                        move || sh_ox,
                                        move || sh_oy,
                                        set_shadow_color,
                                        move |v| {
                                            apply_edit(Box::new(move |e| {
                                                e.options.shadow_blur_radius = (v as f64).max(0.0);
                                                let ss = e.options.shadow_settings();
                                                let ch = e.modify_selected_coalesced(
                                                    SHADOW_GROUP,
                                                    |a| {
                                                        if a.shadow.is_some() {
                                                            a.shadow = Some(ss);
                                                        }
                                                    },
                                                );
                                                ch | Changes::SELECTION
                                            }));
                                        },
                                        move |v| {
                                            apply_edit(Box::new(move |e| {
                                                e.options.shadow_opacity = v as f64;
                                                let ss = e.options.shadow_settings();
                                                let ch = e.modify_selected_coalesced(
                                                    SHADOW_GROUP,
                                                    |a| {
                                                        if a.shadow.is_some() {
                                                            a.shadow = Some(ss);
                                                        }
                                                    },
                                                );
                                                ch | Changes::SELECTION
                                            }));
                                        },
                                        move |v| {
                                            apply_edit(Box::new(move |e| {
                                                e.options.shadow_offset_x = v as f64;
                                                let ss = e.options.shadow_settings();
                                                let ch = e.modify_selected_coalesced(
                                                    SHADOW_GROUP,
                                                    |a| {
                                                        if a.shadow.is_some() {
                                                            a.shadow = Some(ss);
                                                        }
                                                    },
                                                );
                                                ch | Changes::SELECTION
                                            }));
                                        },
                                        move |v| {
                                            apply_edit(Box::new(move |e| {
                                                e.options.shadow_offset_y = v as f64;
                                                let ss = e.options.shadow_settings();
                                                let ch = e.modify_selected_coalesced(
                                                    SHADOW_GROUP,
                                                    |a| {
                                                        if a.shadow.is_some() {
                                                            a.shadow = Some(ss);
                                                        }
                                                    },
                                                );
                                                ch | Changes::SELECTION
                                            }));
                                        },
                                        screen_pick,
                                    )
                                },
                            ))
                            .into_element(),
                    );
                }

                items
            }));

            view()
                .bg(move || t.bg_toolbar())
                .border_1()
                .border_color(move || t.border())
                .rounded(px(4.0))
                .p_1()
                .child(row)
        },
    )
}

fn apply_color_to_editor(e: &mut Editor, which: Popup, c: Rgba8) -> Changes {
    let tool = effective_tool(e);
    let ch = match which {
        Popup::BorderColor => {
            e.options.set_border_color_for(tool, c);
            e.modify_selected(|a| a.stroke_color = c)
        }
        Popup::FillColor => {
            e.options.set_fill_color_for(tool, c);
            e.modify_selected(|a| a.fill_color = c)
        }
        Popup::TextColor => {
            e.options.set_text_color_for(tool, c);
            e.modify_selected(|a| {
                if let Kind::Step { text, .. } | Kind::SpeechBalloon { style: text, .. } =
                    &mut a.kind
                {
                    text.color = c;
                }
            })
        }
        _ => Changes::NONE,
    };
    ch | Changes::SELECTION
}

/// Bottom action toolbar: Zoom picker, Task Continue/Cancel buttons (when hosted by a task),
/// Copy, Save, Save As, Pin, Print, Upload.
#[allow(clippy::too_many_arguments)]
pub fn bottom_toolbar(
    t: ShareXTheme,
    zoom: Signal<f32>,
    popup: Signal<Option<Popup>>,
    shows_task_buttons: bool,
    continue_workflow: bool,
    has_pin: bool,
    has_print: bool,
    has_upload: bool,
    can_undo: impl Fn() -> bool + Copy + 'static,
    can_redo: impl Fn() -> bool + Copy + 'static,
    on_undo: impl Fn() + Copy + 'static,
    on_redo: impl Fn() + Copy + 'static,
    on_zoom: impl Fn(f32) + Copy + 'static,
    on_zoom_fit: impl Fn() + Copy + 'static,
    on_continue: impl Fn() + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
    on_copy: impl Fn() + Copy + 'static,
    on_save: impl Fn() + Copy + 'static,
    on_save_as: impl Fn() + Copy + 'static,
    on_pin: impl Fn() + Copy + 'static,
    on_print: impl Fn() + Copy + 'static,
    on_upload: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let zoom_btn = view()
        .gap_1()
        .child(when(
            move || popup.get() == Some(Popup::Zoom),
            move || {
                let mut list = view()
                    .p_2()
                    .rounded(px(6.0))
                    .bg(move || t.bg_popup())
                    .border_1()
                    .border_color(move || t.border())
                    .gap_1();
                for z in ZOOM_LEVELS {
                    list = list.child(
                        button()
                            .on_press(move || {
                                popup.set(None);
                                on_zoom(z);
                            })
                            .h(px(28.0))
                            .px_3()
                            .rounded(px(4.0))
                            .items_center()
                            .justify_center()
                            .bg(move || {
                                if (zoom.get() - z).abs() < 0.01 {
                                    t.accent()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .child(
                                text(format!("{} %", (z * 100.0) as i32))
                                    .text_size(px(12.0))
                                    .text_color(move || {
                                        if (zoom.get() - z).abs() < 0.01 {
                                            t.accent_fg()
                                        } else {
                                            t.text()
                                        }
                                    }),
                            ),
                    );
                }
                list = list.child(view().h(px(1.0)).my_1().bg(move || t.border()));
                list = list.child(
                    button()
                        .on_press(move || {
                            popup.set(None);
                            on_zoom_fit();
                        })
                        .h(px(28.0))
                        .px_3()
                        .rounded(px(4.0))
                        .items_center()
                        .justify_center()
                        .child(
                            text(tr(s::ZoomPickerDropdown_ZoomtoFit))
                                .text_size(px(12.0))
                                .text_color(move || t.text()),
                        ),
                );
                list
            },
        ))
        .child(
            button()
                .on_press(move || {
                    let next = if popup.get_untracked() == Some(Popup::Zoom) {
                        None
                    } else {
                        Some(Popup::Zoom)
                    };
                    popup.set(next);
                })
                .h(px(40.0))
                .min_w(px(88.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .flex_row()
                .items_center()
                .gap_1()
                .tooltip(sharex_nsh_ui::styled_tooltip(
                    t,
                    shortcut_text(tr(s::EditorView_ZoomCtrlWheel)).into_owned(),
                ))
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(icon(ia::ZOOM_IN, 16.0)),
                )
                .child(
                    text(move || format!("{} %", (zoom.get() * 100.0).round() as i32))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(
                    view()
                        .text_color(move || t.text_secondary())
                        .child(icon(ia::CHEVRON_DOWN, 12.0)),
                ),
        );

    let action_btn =
        |icon_key: &'static str, tip: &'static str, disabled: bool, on_press: Box<dyn Fn()>| {
            let cb = std::rc::Rc::new(on_press);
            let tip_label = shortcut_text(tip).into_owned();
            button()
                .on_press(move || {
                    if !disabled {
                        cb();
                    }
                })
                .disabled(disabled)
                .accessibility_label(tip_label.clone())
                .size(px(40.0))
                .rounded(px(4.0))
                .items_center()
                .justify_center()
                .bg(move || {
                    if disabled {
                        Hsla::transparent_black()
                    } else {
                        t.control_bg()
                    }
                })
                .tooltip(sharex_nsh_ui::styled_tooltip(t, tip_label))
                .child(
                    view()
                        .text_color(move || {
                            if disabled {
                                t.text_secondary()
                            } else {
                                t.text()
                            }
                        })
                        .child(icon(icon_key, 20.0)),
                )
        };

    let continue_tip = if continue_workflow {
        tr(s::MainViewModel_ContinueEnter)
    } else {
        tr(s::MainViewModel_RunAfterCaptureTasksEnter)
    };

    let undo_tip = shortcut_text(&format!("{} (Ctrl+Z)", tr(s::EditorView_Undo))).into_owned();
    let redo_tip = shortcut_text(&format!("{} (Ctrl+Y)", tr(s::EditorView_Redo))).into_owned();

    let undo_btn = button()
        .on_press(move || {
            if can_undo() {
                on_undo();
            }
        })
        .disabled(move || !can_undo())
        .accessibility_label(tr(s::EditorView_Undo))
        .size(px(40.0))
        .rounded(px(4.0))
        .items_center()
        .justify_center()
        .bg(move || {
            if can_undo() {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .tooltip(sharex_nsh_ui::styled_tooltip(t, undo_tip))
        .child(
            view()
                .text_color(move || {
                    if can_undo() {
                        t.text()
                    } else {
                        t.text_secondary()
                    }
                })
                .child(icon(ia::UNDO, 20.0)),
        );

    let redo_btn = button()
        .on_press(move || {
            if can_redo() {
                on_redo();
            }
        })
        .disabled(move || !can_redo())
        .accessibility_label(tr(s::EditorView_Redo))
        .size(px(40.0))
        .rounded(px(4.0))
        .items_center()
        .justify_center()
        .bg(move || {
            if can_redo() {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .tooltip(sharex_nsh_ui::styled_tooltip(t, redo_tip))
        .child(
            view()
                .text_color(move || {
                    if can_redo() {
                        t.text()
                    } else {
                        t.text_secondary()
                    }
                })
                .child(icon(ia::REDO, 20.0)),
        );

    view()
        .bg(move || t.bg_toolbar())
        .border_1()
        .border_color(move || t.border())
        .rounded(px(4.0))
        .p_1()
        .flex_row()
        .flex_wrap()
        .justify_center()
        .items_center()
        .gap_1()
        .child(zoom_btn)
        .child(view().w(px(1.0)).h(px(32.0)).mx_1().bg(move || t.border()))
        .child(undo_btn)
        .child(redo_btn)
        .child(view().w(px(1.0)).h(px(32.0)).mx_1().bg(move || t.border()))
        .child(when(
            move || shows_task_buttons,
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .mr_2()
                    .child(
                        button()
                            .on_press(on_continue)
                            .accessibility_label(continue_tip)
                            .h(px(40.0))
                            .px_3()
                            .rounded(px(20.0))
                            .bg(Rgba8::rgb(0x10B981).to_hsla())
                            .border_1()
                            .border_color(Rgba8::rgb(0x13DD9A).to_hsla())
                            .items_center()
                            .justify_center()
                            .tooltip(sharex_nsh_ui::styled_tooltip(t, continue_tip))
                            .child(
                                view()
                                    .text_color(Rgba8::WHITE.to_hsla())
                                    .child(icon(ia::PLAY, 18.0)),
                            ),
                    )
                    .child(
                        button()
                            .on_press(on_cancel)
                            .accessibility_label(tr(s::EditorView_CancelEsc))
                            .h(px(40.0))
                            .px_3()
                            .rounded(px(4.0))
                            .bg(Rgba8::rgb(0xDC2626).to_hsla())
                            .border_1()
                            .border_color(Rgba8::rgb(0xEF4444).to_hsla())
                            .items_center()
                            .justify_center()
                            .tooltip(sharex_nsh_ui::styled_tooltip(
                                t,
                                tr(s::EditorView_CancelEsc),
                            ))
                            .child(
                                view()
                                    .text_color(Rgba8::WHITE.to_hsla())
                                    .child(icon(ia::CLOSE, 18.0)),
                            ),
                    )
            },
        ))
        .child(action_btn(
            ia::CLIPBOARD,
            tr(s::EditorView_CopyimagetoclipboardCtrlC),
            false,
            Box::new(on_copy),
        ))
        .child(action_btn(
            ia::SAVE,
            tr(s::EditorView_SaveimageCtrlS),
            false,
            Box::new(on_save),
        ))
        .child(action_btn(
            ia::SAVE_AS,
            tr(s::EditorView_SaveimageasEllipsisCtrlShiftS),
            false,
            Box::new(on_save_as),
        ))
        .child(action_btn(
            ia::PIN,
            tr(s::EditorView_PinimagetoscreenCtrlP),
            !has_pin,
            Box::new(on_pin),
        ))
        .child(action_btn(
            ia::PRINTER,
            tr(s::EditorView_PrintimageEllipsisCtrlShiftP),
            !has_print,
            Box::new(on_print),
        ))
        .child(action_btn(
            ia::CLOUD_UPLOAD,
            tr(s::EditorView_UploadimageCtrlU),
            !has_upload,
            Box::new(on_upload),
        ))
}

#[cfg(test)]
mod tooltip_tests {
    use super::*;

    #[component]
    fn TopToolbarTooltip() -> impl IntoElement {
        let theme = ShareXTheme::new(true);
        view()
            .flex_col()
            .pt(px(40.0))
            .items_center()
            .child(toolbar_icon_btn(
                theme,
                ToolbarMetrics::default(),
                sharex_icons::app::IMAGE,
                "Ellipse (E, NumPad2)".into(),
                || false,
                || (),
            ))
    }

    #[test]
    fn top_toolbar_tooltip_prefers_bottom_with_room_above() {
        let mut config =
            nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<TopToolbarTooltip>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.settle();
        let label = "Ellipse (E, NumPad2)";
        let button = format!("role:button[{label}]");
        let button_bounds = app.screen().layout(&button).unwrap().unwrap().bounds;
        assert!(button_bounds.origin.y.0 >= 40.0);
        app.hover(&button).unwrap();
        app.wait_for(&format!("text:{label}")).unwrap();
        let tooltip = app
            .screen()
            .layout(&format!("text:{label}"))
            .unwrap()
            .unwrap();
        assert!(!tooltip.clipped);
        assert!(
            tooltip.bounds.origin.y.0 >= button_bounds.origin.y.0 + button_bounds.size.height.0,
            "{tooltip:?}"
        );
    }
}
