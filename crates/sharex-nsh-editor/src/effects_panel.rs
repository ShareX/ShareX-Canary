//! NSH Image Effects browser (`EffectBrowserPanel`), schema-driven effect parameter panel
//! (`SchemaDrivenEffectDialog`), Recent/Favorites persistence, and favorites right-click menu.

#[path = "../../sharex-editor/src/effect_search.rs"]
pub mod effect_search;

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::{
    element::{
        desktop::{MenuItem, popup_menu_at},
        pick_paths,
    },
    file_dialog::OpenDialog,
    geometry::px,
    prelude::*,
};
use sharex_annotate::{Changes, Editor, EditorOptions, ImageTransform, Rect, Rgba8};
use sharex_imaging::effects::{
    self, EffectCategory, EffectDefinition, EffectKind, Operation, ParamKind, Value, Values,
};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, icon, section_heading,
    setting_slider, setting_toggle_row, status_badge,
};
use std::cell::RefCell;
use std::sync::Arc;

const MAX_RECENT: usize = 10;

pub fn effect_name(def: &EffectDefinition) -> &'static str {
    sharex_l10n::tr_name(s::CATALOG, &format!("EffectBrowserPanel_Effect_{}", def.id))
        .unwrap_or(def.name)
}

pub fn browser_label(def: &EffectDefinition) -> String {
    let name = effect_name(def);
    if def.opens_panel() {
        format!("{name}...")
    } else {
        name.to_string()
    }
}

pub fn category_name(c: EffectCategory) -> &'static str {
    sharex_l10n::tr_name(s::CATALOG, &format!("EffectBrowserPanel_Category_{}", c.name()))
        .unwrap_or(c.name())
}

pub fn format_value(v: f64) -> String {
    let st = format!("{:.2}", (v * 100.0).round() / 100.0);
    let st = st.trim_end_matches('0').trim_end_matches('.');
    if st == "-0" {
        "0".to_string()
    } else {
        st.to_string()
    }
}

pub fn push_recent(recent: &mut Vec<String>, id: &str) {
    recent.retain(|r| effects::normalize_id(r) != id);
    recent.insert(0, id.to_string());
    recent.truncate(MAX_RECENT);
}

pub fn toggle_favorite(favorites: &mut Vec<String>, id: &str) {
    let before = favorites.len();
    favorites.retain(|f| effects::find(f).is_none_or(|d| d.id != id));
    if favorites.len() == before {
        favorites.push(id.to_string());
    }
}

pub fn favorite_effects_menu_items(
    favorites: &[String],
    on_choose: impl Fn(&'static EffectDefinition) + Copy + 'static,
) -> Vec<MenuItem> {
    let mut defs: Vec<&'static EffectDefinition> = favorites
        .iter()
        .filter_map(|id| effects::find(id))
        .collect();
    defs.sort_by_key(|d| browser_label(d).to_lowercase());
    defs.dedup_by_key(|d| d.id);
    defs.into_iter()
        .map(|def| MenuItem::new(browser_label(def)).on_select(move || on_choose(def)))
        .collect()
}

/// Active effect parameter session for live preview + Apply/Cancel.
#[derive(Clone)]
pub struct EffectPanelSession {
    pub def: &'static EffectDefinition,
    pub values: Values,
    pub original: Arc<RgbaImage>,
    pub shown: Arc<RgbaImage>,
    pub version: u64,
}

impl EffectPanelSession {
    pub fn start(def: &'static EffectDefinition, doc_image: Arc<RgbaImage>) -> Self {
        let mut values = def.defaults();
        if matches!(def.kind, EffectKind::Operation(Operation::Crop | Operation::ResizeImage)) {
            values.set_key("width", Value::Number(doc_image.width() as f64));
            values.set_key("height", Value::Number(doc_image.height() as f64));
        }
        Self {
            def,
            values,
            original: doc_image.clone(),
            shown: doc_image,
            version: 1,
        }
    }
}

/// Applies `def` to `editor` as a single undo step and returns `(changes, optional_notification)`.
pub fn apply_effect_to_editor(
    editor: &mut Editor,
    def: &'static EffectDefinition,
    values: &Values,
    preview: Option<RgbaImage>,
) -> (Changes, Option<(&'static str, String)>) {
    use sharex_icons::{app, image_editor};
    let src = editor.document.image.clone();
    let size = src.dimensions();
    let result = || preview.clone().unwrap_or_else(|| def.apply(&src, values));
    match def.kind {
        EffectKind::Image => {
            let changes = editor.apply_image_operation(result(), ImageTransform::None);
            (changes, Some((app::SPARKLES, format!("Applied {}.", def.name))))
        }
        EffectKind::Operation(op) => match op {
            Operation::AutoCrop => {
                let (image, (x, y)) =
                    effects::auto_crop(&src, values.int("tolerance").clamp(0, 255) as u8);
                let changes = editor.apply_image_operation(
                    image,
                    ImageTransform::Translate { dx: -(x as f32), dy: -(y as f32) },
                );
                (
                    changes,
                    Some((
                        image_editor::CROP,
                        tr(s::MainViewModel_ImageAutoCropped).to_string(),
                    )),
                )
            }
            Operation::Crop => {
                let (w, h) = (values.int("width"), values.int("height"));
                if w <= 0 || h <= 0 {
                    (Changes::NONE, None)
                } else {
                    let rect = Rect::from_xywh(
                        values.int("x") as f32,
                        values.int("y") as f32,
                        w as f32,
                        h as f32,
                    );
                    let changes = editor.crop(rect);
                    let note = changes.any().then(|| {
                        let (nw, nh) = (editor.document.width(), editor.document.height());
                        let sz = tr(s::MainViewModel_SizeFormat)
                            .replace("{0}", &nw.to_string())
                            .replace("{1}", &nh.to_string());
                        (
                            image_editor::CROP,
                            format!("{}\n{sz}", tr(s::MainViewModel_ImageCropped)),
                        )
                    });
                    (changes, note)
                }
            }
            Operation::ResizeImage => {
                let image = result();
                let (sx, sy) = (
                    image.width() as f32 / size.0 as f32,
                    image.height() as f32 / size.1 as f32,
                );
                let changes =
                    editor.apply_image_operation(image, ImageTransform::Scale { sx, sy });
                (
                    changes,
                    Some((
                        image_editor::IMAGE,
                        tr(s::MainViewModel_ImageResized).to_string(),
                    )),
                )
            }
            Operation::ResizeCanvas
                if size.0 as i64 + values.int("left") as i64 + values.int("right") as i64 <= 0
                    || size.1 as i64 + values.int("top") as i64 + values.int("bottom") as i64
                        <= 0 =>
            {
                (Changes::NONE, None)
            }
            Operation::ResizeCanvas => {
                let (left, top) = (values.int("left") as f32, values.int("top") as f32);
                let changes = editor.apply_image_operation(
                    result(),
                    ImageTransform::Translate { dx: left, dy: top },
                );
                (
                    changes,
                    Some((
                        app::WALLPAPER,
                        tr(s::MainViewModel_CanvasResized).to_string(),
                    )),
                )
            }
            Operation::RotateCustomAngle => {
                let angle = values.f32("angle");
                let image = result();
                let tr_op = ImageTransform::turn(angle, size, image.dimensions());
                let changes = editor.apply_image_operation(image, tr_op);
                let degrees = format_value(angle as f64);
                (
                    changes,
                    Some((
                        app::ROTATE_RIGHT,
                        tr(s::MainViewModel_ImageRotatedByDegrees).replace("{0}", &degrees),
                    )),
                )
            }
            Operation::Rotate90Clockwise
            | Operation::Rotate90CounterClockwise
            | Operation::Rotate180 => {
                let (angle, ic, text) = match op {
                    Operation::Rotate90Clockwise => (
                        90.0,
                        app::ROTATE_RIGHT,
                        s::MainViewModel_ImageRotated90Clockwise,
                    ),
                    Operation::Rotate90CounterClockwise => (
                        -90.0,
                        app::ROTATE_LEFT,
                        s::MainViewModel_ImageRotated90CounterClockwise,
                    ),
                    _ => (180.0, app::ROTATE_RIGHT, s::MainViewModel_ImageRotated180),
                };
                let image = result();
                let tr_op = ImageTransform::turn(angle, size, image.dimensions());
                (
                    editor.apply_image_operation(image, tr_op),
                    Some((ic, tr(text).to_string())),
                )
            }
            Operation::FlipHorizontal | Operation::FlipVertical => {
                let horizontal = op == Operation::FlipHorizontal;
                let tr_op = ImageTransform::Flip {
                    horizontal,
                    vertical: !horizontal,
                    width: size.0 as f32,
                    height: size.1 as f32,
                };
                let text = if horizontal {
                    s::MainViewModel_ImageFlippedHorizontally
                } else {
                    s::MainViewModel_ImageFlippedVertically
                };
                (
                    editor.apply_image_operation(result(), tr_op),
                    Some((app::SPARKLES, tr(text).to_string())),
                )
            }
        },
    }
}

struct Group {
    title: String,
    hint: Option<&'static str>,
    is_recent: bool,
    effects: Vec<&'static EffectDefinition>,
}

fn build_groups(query: &str, recent: &[String], favorites: &[String]) -> Vec<Group> {
    let resolve = |ids: &[String]| -> Vec<&'static EffectDefinition> {
        let mut out: Vec<&'static EffectDefinition> = Vec::new();
        for id in ids {
            if let Some(d) = effects::find(id)
                && !out.iter().any(|o| o.id == d.id)
            {
                out.push(d);
            }
        }
        out
    };
    let mut recent_effects = resolve(recent);
    recent_effects.truncate(MAX_RECENT);

    let mut all = vec![
        Group {
            title: tr(s::EffectBrowserPanel_Recent).into(),
            hint: Some(tr(s::EffectBrowserPanel_RecentHint)),
            is_recent: true,
            effects: recent_effects,
        },
        Group {
            title: tr(s::EffectBrowserPanel_Favorites).into(),
            hint: Some(tr(s::EffectBrowserPanel_FavoritesHint)),
            is_recent: false,
            effects: resolve(favorites),
        },
    ];
    for c in EffectCategory::ALL {
        let mut list: Vec<&'static EffectDefinition> =
            effects::catalog().iter().filter(|d| d.category == c).collect();
        list.sort_by_key(|d| browser_label(d).to_uppercase());
        all.push(Group {
            title: category_name(c).into(),
            hint: None,
            is_recent: false,
            effects: list,
        });
    }

    for g in &mut all {
        g.title = format!("{} ({})", g.title, g.effects.len());
        if query.trim().is_empty() {
            continue;
        }
        let mut scored: Vec<(u32, &'static EffectDefinition)> = g
            .effects
            .iter()
            .map(|d| {
                (
                    effect_search::score(query, &browser_label(d), d.description, d.id),
                    *d,
                )
            })
            .filter(|(sc, _)| *sc > 0)
            .collect();
        scored.sort_by(|a, b| {
            let (la, lb) = (browser_label(a.1), browser_label(b.1));
            b.0.cmp(&a.0)
                .then(la.chars().count().cmp(&lb.chars().count()))
                .then(la.to_uppercase().cmp(&lb.to_uppercase()))
        });
        g.effects = scored.into_iter().map(|(_, d)| d).collect();
    }
    all.retain(|g| !g.effects.is_empty());
    all
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EffectBrowserTab {
    All,
    Favorites,
    Category(EffectCategory),
}

fn filter_groups(
    query: &str,
    recent: &[String],
    favorites: &[String],
    tab: EffectBrowserTab,
) -> Vec<Group> {
    match tab {
        EffectBrowserTab::All => build_groups(query, recent, favorites),
        EffectBrowserTab::Favorites => {
            let resolve = |ids: &[String]| -> Vec<&'static EffectDefinition> {
                let mut out: Vec<&'static EffectDefinition> = Vec::new();
                for id in ids {
                    if let Some(def) = effects::find(id)
                        && !out.iter().any(|d| d.id == def.id)
                    {
                        out.push(def);
                    }
                }
                out
            };
            let mut favs = resolve(favorites);
            if !query.trim().is_empty() {
                favs.retain(|d| {
                    effect_search::score(query, &browser_label(d), d.description, d.id) > 0
                });
            }
            vec![Group {
                title: format!("{} ({})", tr(s::EffectBrowserPanel_Favorites), favs.len()),
                hint: Some(tr(s::EffectBrowserPanel_FavoritesHint)),
                is_recent: false,
                effects: favs,
            }]
        }
        EffectBrowserTab::Category(cat) => {
            let mut list: Vec<&'static EffectDefinition> =
                effects::catalog().iter().filter(|d| d.category == cat).collect();
            list.sort_by_key(|d| browser_label(d).to_uppercase());
            let mut g = Group {
                title: format!("{} ({})", category_name(cat), list.len()),
                hint: None,
                is_recent: false,
                effects: list,
            };
            if !query.trim().is_empty() {
                let mut scored: Vec<(u32, &'static EffectDefinition)> = g
                    .effects
                    .iter()
                    .map(|d| {
                        (
                            effect_search::score(query, &browser_label(d), d.description, d.id),
                            *d,
                        )
                    })
                    .filter(|(sc, _)| *sc > 0)
                    .collect();
                scored.sort_by(|a, b| {
                    let (la, lb) = (browser_label(a.1), browser_label(b.1));
                    b.0.cmp(&a.0)
                        .then(la.chars().count().cmp(&lb.chars().count()))
                        .then(la.to_uppercase().cmp(&lb.to_uppercase()))
                });
                g.effects = scored.into_iter().map(|(_, d)| d).collect();
            }
            if g.effects.is_empty() {
                Vec::new()
            } else {
                vec![g]
            }
        }
    }
}

/// Floating Effect Browser overlay (`EffectBrowserPanel`).
pub fn effect_browser_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    options_ver: Signal<u64>,
    read_options: impl Fn() -> EditorOptions + Copy + 'static,
    mutate_options: impl Fn(&mut dyn FnMut(&mut EditorOptions)) + Copy + 'static,
    on_choose: impl Fn(&'static EffectDefinition) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let query = signal(String::new());
    let selected_tab = signal(EffectBrowserTab::All);

    when(move || open.get(), move || {
        view()
            .absolute()
            .inset_0()
            .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.45 })
            .items_center()
            .justify_center()
            .p_6()
            .on_key_down(move |e: &KeyEvent| {
                if e.key == "Escape" {
                    on_close();
                }
            })
            .child(
                card(t)
                    .w(px(780.0))
                    .h(px(480.0))
                    .max_h(px(560.0))
                    .p_4()
                    .gap_3()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                input()
                                    .value(move || query.get())
                                    .on_change(move |v: &str| query.set(v.to_owned()))
                                    .placeholder(
                                        tr(s::EffectBrowserPanel_SearchCount)
                                            .replace("{0}", &effects::catalog().len().to_string()),
                                    )
                                    .flex_1()
                                    .h(px(36.0))
                                    .px_3()
                                    .rounded(px(4.0))
                                    .bg(move || t.control_bg())
                                    .border_1()
                                    .border_color(move || t.control_border())
                                    .text_color(move || t.text()),
                            )
                            .child(action_button(
                                t,
                                tr(s::SchemaDrivenEffectDialog_Cancel),
                                ActionVariant::Secondary,
                                on_close,
                            )),
                    )
                    .child({
                        let mut tabs = view()
                            .flex_row()
                            .flex_wrap()
                            .gap_1()
                            .child(choice_chip(
                                t,
                                tr(sharex_l10n::main::MainWindow_FilterAll),
                                move || selected_tab.get() == EffectBrowserTab::All,
                                move || selected_tab.set(EffectBrowserTab::All),
                            ))
                            .child(choice_chip(
                                t,
                                tr(s::EffectBrowserPanel_Favorites),
                                move || selected_tab.get() == EffectBrowserTab::Favorites,
                                move || selected_tab.set(EffectBrowserTab::Favorites),
                            ));
                        for cat in EffectCategory::ALL {
                            tabs = tabs.child(choice_chip(
                                t,
                                category_name(cat),
                                move || selected_tab.get() == EffectBrowserTab::Category(cat),
                                move || selected_tab.set(EffectBrowserTab::Category(cat)),
                            ));
                        }
                        tabs
                    })
                    .child(
                        scroll().flex_1().child(
                            view().gap_3().child(dynamic(move || {
                                let _ = options_ver.get();
                                let q = query.get();
                                let tab = selected_tab.get();
                                let opts = read_options();
                                let groups = filter_groups(
                                    &q,
                                    &opts.recent_effects,
                                    &opts.favorite_effects,
                                    tab,
                                );
                                groups
                                    .into_iter()
                                    .map(|g| {
                                        let is_recent = g.is_recent;
                                        let mut items_wrap = view().flex_row().flex_wrap().gap_2();
                                        for def in g.effects {
                                            let lbl = browser_label(def);
                                            let desc = def.description;
                                            let is_fav = opts
                                                .favorite_effects
                                                .iter()
                                                .any(|f| effects::find(f).is_some_and(|d| d.id == def.id));
                                            items_wrap = items_wrap.child(
                                                button()
                                                    .on_press(move || on_choose(def))
                                                    .on_context_menu(move |ev: &ContextMenuEvent| {
                                                        let mut menu_items = Vec::new();
                                                        if is_recent {
                                                            menu_items.push(
                                                                MenuItem::new("Remove from Recent")
                                                                    .on_select(move || {
                                                                        mutate_options(&mut |o: &mut EditorOptions| {
                                                                            o.recent_effects.retain(|r| {
                                                                                effects::find(r)
                                                                                    .is_none_or(|d| {
                                                                                        d.id != def.id
                                                                                    })
                                                                            });
                                                                        });
                                                                    }),
                                                            );
                                                        }
                                                        let fav_label = if is_fav {
                                                            "Remove from Favorites"
                                                        } else {
                                                            "Add to Favorites"
                                                        };
                                                        menu_items.push(
                                                            MenuItem::new(fav_label).on_select(
                                                                move || {
                                                                    mutate_options(&mut |o: &mut EditorOptions| {
                                                                        toggle_favorite(
                                                                            &mut o.favorite_effects,
                                                                            def.id,
                                                                        );
                                                                    });
                                                                },
                                                            ),
                                                        );
                                                        let _ = popup_menu_at(
                                                            menu_items,
                                                            ev.page_position,
                                                        );
                                                    })
                                                    .accessibility_label(lbl.clone())
                                                    .tooltip(text(desc))
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_2()
                                                    .h(px(36.0))
                                                    .px_3()
                                                    .rounded(px(4.0))
                                                    .bg(move || t.control_bg())
                                                    .border_1()
                                                    .border_color(move || t.control_border())
                                                    .child(
                                                        view()
                                                            .text_color(move || t.text())
                                                            .child(icon(def.icon, 15.0)),
                                                    )
                                                    .child(
                                                        text(lbl)
                                                            .text_size(px(12.0))
                                                            .text_color(move || t.text()),
                                                    ),
                                            );
                                        }

                                        let mut header = view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                text(g.title)
                                                    .text_size(px(15.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || t.text_secondary()),
                                            );
                                        if let Some(hint) = g.hint {
                                            header = header.child(
                                                text(hint)
                                                    .text_size(px(11.0))
                                                    .text_color(move || t.text_secondary()),
                                            );
                                        }
                                        view().gap_2().child(header).child(items_wrap)
                                    })
                                    .collect::<Vec<_>>()
                            })),
                        ),
                    ),
            )
    })
}

/// Right-docked parameter panel for a live-previewed effect (`SchemaDrivenEffectDialog`).
pub fn effect_parameter_sidebar(
    t: ShareXTheme,
    session: Stored<RefCell<Option<EffectPanelSession>>>,
    panel_ver: Signal<u64>,
    on_param_change: impl Fn() + Copy + 'static,
    on_apply: impl Fn() + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let color_picker_param = signal(Option::<usize>::None);
    const PRESETS: &[Rgba8] = &[
        Rgba8::rgb(0xFFFFFF),
        Rgba8::rgb(0x000000),
        Rgba8::rgb(0xE81123),
        Rgba8::rgb(0x09AAFF),
        Rgba8::rgb(0x16C60C),
        Rgba8::rgb(0xFFF100),
    ];

    when(
        move || {
            let _ = panel_ver.get();
            session.with(|c| c.borrow().is_some())
        },
        move || {
            view()
                .w(px(290.0))
                .bg(move || t.bg_panel())
                .border_l_1()
                .border_color(move || t.border())
                .child(
                    view()
                        .flex_1()
                        .child(
                            scroll().flex_1().child(
                                view()
                                    .p_4()
                                    .gap_3()
                                    .child(dynamic(move || {
                                        let _ = panel_ver.get();
                                        let Some(s_clone) = session.with(|c| c.borrow().clone()) else {
                                            return Vec::new();
                                        };
                                        let mut rows = vec![
                                            section_heading(t, effect_name(s_clone.def))
                                                .into_element(),
                                        ];
                                        for (idx, param) in s_clone.def.params.iter().enumerate() {
                                            let val = s_clone.values.get(idx).clone();
                                            let el = match param.kind {
                                                ParamKind::Slider { min, max, tick, .. } => {
                                                    let cur = match val {
                                                        Value::Number(v) => v,
                                                        _ => min,
                                                    };
                                                    let step = if tick > 0.0 { tick } else { 1.0 };
                                                    view()
                                                        .gap_1()
                                                        .child(
                                                            view()
                                                                .flex_row()
                                                                .items_center()
                                                                .justify_between()
                                                                .child(
                                                                    text(param.label)
                                                                        .text_size(px(12.0))
                                                                        .text_color(move || t.text()),
                                                                )
                                                                .child(status_badge(t, move || {
                                                                    let _ = panel_ver.get();
                                                                    let v = session.with(|c| {
                                                                        c.borrow()
                                                                            .as_ref()
                                                                            .map(|es| match es.values.get(idx) {
                                                                                Value::Number(n) => *n,
                                                                                _ => cur,
                                                                            })
                                                                            .unwrap_or(cur)
                                                                    });
                                                                    param.display(v)
                                                                })),
                                                        )
                                                        .child(setting_slider(
                                                            t,
                                                            param.label,
                                                            min,
                                                            max,
                                                            step,
                                                            move || {
                                                                let _ = panel_ver.get();
                                                                session.with(|c| {
                                                                    c.borrow()
                                                                        .as_ref()
                                                                        .map(|es| match es.values.get(idx) {
                                                                            Value::Number(n) => *n,
                                                                            _ => cur,
                                                                        })
                                                                        .unwrap_or(cur)
                                                                })
                                                            },
                                                            move |v| {
                                                                session.with(|c| {
                                                                    if let Some(es) = c.borrow_mut().as_mut() {
                                                                        es.values.set(idx, Value::Number(v));
                                                                    }
                                                                });
                                                                on_param_change();
                                                            },
                                                        ))
                                                        .into_element()
                                                }
                                                ParamKind::Toggle { default } => {
                                                    setting_toggle_row(
                                                        t,
                                                        param.label,
                                                        move || {
                                                            let _ = panel_ver.get();
                                                            session.with(|c| {
                                                                c.borrow()
                                                                    .as_ref()
                                                                    .map(|es| match es.values.get(idx) {
                                                                        Value::Bool(b) => *b,
                                                                        _ => default,
                                                                    })
                                                                    .unwrap_or(default)
                                                            })
                                                        },
                                                        move |b| {
                                                            session.with(|c| {
                                                                if let Some(es) = c.borrow_mut().as_mut() {
                                                                    es.values.set(idx, Value::Bool(b));
                                                                }
                                                            });
                                                            on_param_change();
                                                        },
                                                    )
                                                    .into_element()
                                                }
                                                ParamKind::Choice { options, .. } => {
                                                    let mut chips = view().flex_row().flex_wrap().gap_1();
                                                    for (ci, opt) in options.iter().enumerate() {
                                                        chips = chips.child(choice_chip(
                                                            t,
                                                            *opt,
                                                            move || {
                                                                let _ = panel_ver.get();
                                                                session.with(|c| {
                                                                    c.borrow()
                                                                        .as_ref()
                                                                        .is_some_and(|es| matches!(es.values.get(idx), Value::Choice(v) if *v == ci))
                                                                })
                                                            },
                                                            move || {
                                                                session.with(|c| {
                                                                    if let Some(es) = c.borrow_mut().as_mut() {
                                                                        es.values.set(idx, Value::Choice(ci));
                                                                    }
                                                                });
                                                                on_param_change();
                                                            },
                                                        ));
                                                    }
                                                    view()
                                                        .gap_1()
                                                        .child(
                                                            text(param.label)
                                                                .text_size(px(12.0))
                                                                .text_color(move || t.text()),
                                                        )
                                                        .child(chips)
                                                        .into_element()
                                                }
                                                ParamKind::Color { default } => {
                                                    let col_fn = move || {
                                                        let _ = panel_ver.get();
                                                        let arr = session.with(|c| {
                                                            c.borrow()
                                                                .as_ref()
                                                                .map(|es| match es.values.get(idx) {
                                                                    Value::Color(a) => *a,
                                                                    _ => default,
                                                                })
                                                                .unwrap_or(default)
                                                        });
                                                        Rgba8 {
                                                            r: arr[0],
                                                            g: arr[1],
                                                            b: arr[2],
                                                            a: arr[3],
                                                        }
                                                    };
                                                    view()
                                                        .gap_2()
                                                        .child(
                                                            view()
                                                                .flex_row()
                                                                .items_center()
                                                                .justify_between()
                                                                .child(
                                                                    text(param.label)
                                                                        .text_size(px(12.0))
                                                                        .text_color(move || t.text()),
                                                                )
                                                                .child(
                                                                    button()
                                                                        .on_press(move || {
                                                                            let cur = color_picker_param.get_untracked();
                                                                            color_picker_param.set(if cur == Some(idx) {
                                                                                None
                                                                            } else {
                                                                                Some(idx)
                                                                            });
                                                                        })
                                                                        .w(px(48.0))
                                                                        .h(px(26.0))
                                                                        .rounded(px(4.0))
                                                                        .bg(move || col_fn().to_hsla())
                                                                        .border_1()
                                                                        .border_color(move || t.control_border()),
                                                                ),
                                                        )
                                                        .child(when(
                                                            move || color_picker_param.get() == Some(idx),
                                                            move || {
                                                                sharex_nsh_ui::color_picker_panel(
                                                                    t,
                                                                    col_fn,
                                                                    PRESETS,
                                                                    move |c| {
                                                                        session.with(|cell| {
                                                                            if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                es.values.set(
                                                                                    idx,
                                                                                    Value::Color(c.to_array()),
                                                                                );
                                                                            }
                                                                        });
                                                                        on_param_change();
                                                                    },
                                                                )
                                                            },
                                                        ))
                                                        .into_element()
                                                }
                                                ParamKind::Number { min, max, increment, .. } => {
                                                    let cur = match val {
                                                        Value::Number(n) => n,
                                                        _ => min,
                                                    };
                                                    let step = if increment > 0.0 { increment } else { 1.0 };
                                                    view()
                                                        .gap_1()
                                                        .child(
                                                            text(param.label)
                                                                .text_size(px(12.0))
                                                                .text_color(move || t.text()),
                                                        )
                                                        .child(
                                                            view()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .child(action_button(
                                                                    t,
                                                                    "-",
                                                                    ActionVariant::Secondary,
                                                                    move || {
                                                                        session.with(|cell| {
                                                                            if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                let c = match es.values.get(idx) {
                                                                                    Value::Number(n) => *n,
                                                                                    _ => cur,
                                                                                };
                                                                                es.values.set(
                                                                                    idx,
                                                                                    Value::Number((c - step).clamp(min, max)),
                                                                                );
                                                                            }
                                                                        });
                                                                        on_param_change();
                                                                    },
                                                                ))
                                                                .child(
                                                                    input()
                                                                        .value(move || {
                                                                            let _ = panel_ver.get();
                                                                            let c = session.with(|cell| {
                                                                                cell.borrow()
                                                                                    .as_ref()
                                                                                    .map(|es| match es.values.get(idx) {
                                                                                        Value::Number(n) => *n,
                                                                                        _ => cur,
                                                                                    })
                                                                                    .unwrap_or(cur)
                                                                            });
                                                                            param.display(c)
                                                                        })
                                                                        .on_change(move |raw: &str| {
                                                                            if let Ok(n) = raw.trim().parse::<f64>()
                                                                                && n.is_finite()
                                                                            {
                                                                                session.with(|cell| {
                                                                                    if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                        es.values.set(
                                                                                            idx,
                                                                                            Value::Number(n.clamp(min, max)),
                                                                                        );
                                                                                    }
                                                                                });
                                                                                on_param_change();
                                                                            }
                                                                        })
                                                                        .flex_1()
                                                                        .h(px(30.0))
                                                                        .px_2()
                                                                        .rounded(px(4.0))
                                                                        .bg(move || t.control_bg())
                                                                        .border_1()
                                                                        .border_color(move || t.control_border())
                                                                        .text_color(move || t.text()),
                                                                )
                                                                .child(action_button(
                                                                    t,
                                                                    "+",
                                                                    ActionVariant::Secondary,
                                                                    move || {
                                                                        session.with(|cell| {
                                                                            if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                let c = match es.values.get(idx) {
                                                                                    Value::Number(n) => *n,
                                                                                    _ => cur,
                                                                                };
                                                                                es.values.set(
                                                                                    idx,
                                                                                    Value::Number((c + step).clamp(min, max)),
                                                                                );
                                                                            }
                                                                        });
                                                                        on_param_change();
                                                                    },
                                                                )),
                                                        )
                                                        .into_element()
                                                }
                                                ParamKind::Text { default } => {
                                                    let txt = match val {
                                                        Value::Text(s) => s,
                                                        _ => default.to_string(),
                                                    };
                                                    view()
                                                        .gap_1()
                                                        .child(
                                                            text(param.label)
                                                                .text_size(px(12.0))
                                                                .text_color(move || t.text()),
                                                        )
                                                        .child(
                                                            input()
                                                                .value(txt)
                                                                .on_change(move |v: &str| {
                                                                    session.with(|cell| {
                                                                        if let Some(es) = cell.borrow_mut().as_mut() {
                                                                            es.values.set(idx, Value::Text(v.to_owned()));
                                                                        }
                                                                    });
                                                                    on_param_change();
                                                                })
                                                                .h(px(30.0))
                                                                .px_2()
                                                                .rounded(px(4.0))
                                                                .bg(move || t.control_bg())
                                                                .border_1()
                                                                .border_color(move || t.control_border())
                                                                .text_color(move || t.text()),
                                                        )
                                                        .into_element()
                                                }
                                                ParamKind::FilePath { default } => {
                                                    let txt = match val {
                                                        Value::Text(s) => s,
                                                        _ => default.to_string(),
                                                    };
                                                    let lbl = param.label;
                                                    view()
                                                        .gap_1()
                                                        .child(
                                                            text(lbl)
                                                                .text_size(px(12.0))
                                                                .text_color(move || t.text()),
                                                        )
                                                        .child(
                                                            view()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap_1()
                                                                .child(
                                                                    input()
                                                                        .value(txt)
                                                                        .on_change(move |v: &str| {
                                                                            session.with(|cell| {
                                                                                if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                    es.values.set(idx, Value::Text(v.to_owned()));
                                                                                }
                                                                            });
                                                                            on_param_change();
                                                                        })
                                                                        .flex_1()
                                                                        .h(px(30.0))
                                                                        .px_2()
                                                                        .rounded(px(4.0))
                                                                        .bg(move || t.control_bg())
                                                                        .border_1()
                                                                        .border_color(move || t.control_border())
                                                                        .text_color(move || t.text()),
                                                                )
                                                                .child(action_button(
                                                                    t,
                                                                    tr(s::SchemaDrivenEffectDialog_BrowseEllipsis),
                                                                    ActionVariant::Secondary,
                                                                    move || {
                                                                        let picked = pick_paths(
                                                                            OpenDialog::files()
                                                                                .title(format!("Select {lbl}")),
                                                                        );
                                                                        spawn(async move {
                                                                            if let Ok(Some(paths)) = picked.await
                                                                                && let Some(p) = paths.into_iter().next()
                                                                            {
                                                                                let text_p = p.to_string_lossy().into_owned();
                                                                                session.with(|cell| {
                                                                                    if let Some(es) = cell.borrow_mut().as_mut() {
                                                                                        es.values.set(idx, Value::Text(text_p));
                                                                                    }
                                                                                });
                                                                                on_param_change();
                                                                            }
                                                                        });
                                                                    },
                                                                )),
                                                        )
                                                        .into_element()
                                                }
                                            };
                                            rows.push(el);
                                        }
                                        rows
                                    })),
                            ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .p_3()
                                .bg(move || t.bg_toolbar())
                                .border_t_1()
                                .border_color(move || t.border())
                                .child(action_button(
                                    t,
                                    tr(s::SchemaDrivenEffectDialog_Apply),
                                    ActionVariant::Primary,
                                    on_apply,
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::SchemaDrivenEffectDialog_Cancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                )),
                        ),
                )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_groups_supports_favorites_and_category_tabs() {
        let favs = vec!["grayscale".to_owned()];
        let fav_groups = filter_groups("", &[], &favs, EffectBrowserTab::Favorites);
        assert_eq!(fav_groups.len(), 1);
        assert_eq!(fav_groups[0].effects.len(), 1);
        assert_eq!(fav_groups[0].effects[0].id, "grayscale");

        let cat = EffectCategory::ALL[0];
        let cat_groups = filter_groups("", &[], &favs, EffectBrowserTab::Category(cat));
        assert_eq!(cat_groups.len(), 1);
        assert!(cat_groups[0].effects.iter().all(|d| d.category == cat));
    }
}
