//! Full-parity Image Effects window & Packager dialog (`image_effects_window/*`), #2009.
//!
//! Manages presets (New, Remove, Duplicate, Move up/down, Rename), effects (Add grouped by
//! Drawings/Manipulations/Adjustments/Filters, Enable/Disable, Custom name, Remove, Duplicate,
//! Move up/down, Clear with confirmation), dynamic property editors for every `PropKind` including
//! inline Gradient editor, live preview via `sharex_image_effects::apply_preset`, Open/Clipboard/
//! Save/Upload/Continue, and the `.sxie` Packager window (`sharex_image_effects::package`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use image::RgbaImage;
use nsh_base::button;
use nsh_core::{
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_core::image_effects::{
    self as fx, EFFECTS, EffectDef, EffectGroup, Font, Gradient, GradientMode, GradientStop,
    ImageEffectPreset, Margins, PresetEffect, PropDef, PropKind,
};
use sharex_icons::app as i;
use sharex_l10n::{image_effects as s, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, card, choice_chip};
use sharex_theme::Rgba8;

use crate::{
    main_task_menu::open_url_safe,
    store::AppStore,
    tool_windows::{
        body_text, caption, fit_rect, panel_heading, pick_any_file, pick_folder, pick_image_file,
        pick_save_file, read_clipboard_image, rgba_to_src, tool_btn, tool_checkbox, tool_icon_btn,
        tool_input_fn, tool_window,
    },
};

const IMAGE_EFFECTS_PAGE_URL: &str = "https://getsharex.com/image-effects";

/// Generates a clean checkerboard/gradient sample preview image when no external image is loaded.
fn sample_preview_image() -> RgbaImage {
    let (w, h) = (360u32, 240u32);
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let r = ((x as f32 / w as f32) * 180.0 + 40.0) as u8;
            let g = ((y as f32 / h as f32) * 160.0 + 50.0) as u8;
            let b = 210u8;
            img.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        }
    }
    img
}

fn preset_display_name(preset: &ImageEffectPreset) -> String {
    if preset.name.trim().is_empty() {
        tr(s::ImageEffectsWindow_Unnamed_preset).to_owned()
    } else {
        preset.name.clone()
    }
}

fn group_label(group: EffectGroup) -> &'static str {
    let key = format!("ImageEffectCategory_{}", group.key());
    sharex_l10n::tr_name(s::CATALOG, &key).unwrap_or(group.key())
}

fn format_float(v: f32) -> String {
    let s_val = format!("{v:.3}");
    let trimmed = s_val.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn parse_int(text: &str) -> Option<i32> {
    let v = text.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(v.round().clamp(-1_000_000.0, 1_000_000.0) as i32)
}

fn parse_float(text: &str) -> Option<f32> {
    let v = text.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some(v.clamp(-1_000_000.0, 1_000_000.0) as f32)
}

fn gradient_mode_label(mode: GradientMode) -> &'static str {
    let key = format!("ImageEffectEnum_LinearGradientMode_{}", mode.name());
    sharex_l10n::tr_name(s::CATALOG, &key).unwrap_or(mode.name())
}

#[derive(Clone, PartialEq)]
struct EffectsState {
    presets: Vec<ImageEffectPreset>,
    selected_preset: Option<usize>,
    selected_effect: Option<usize>,
}

impl EffectsState {
    fn from_store(store: AppStore) -> Self {
        let img_cfg = store.default_task_settings().image();
        let mut presets = img_cfg.image_effect_presets;
        if presets.is_empty() {
            presets = fx::default_presets();
        }
        if presets.is_empty() {
            presets.push(ImageEffectPreset::default());
        }
        let sel = (img_cfg.selected_image_effect_preset.max(0) as usize).min(presets.len() - 1);
        let eff = (!presets[sel].effects.is_empty()).then_some(0);
        Self {
            presets,
            selected_preset: Some(sel),
            selected_effect: eff,
        }
    }

    fn preset(&self) -> Option<&ImageEffectPreset> {
        self.presets.get(self.selected_preset?)
    }

    fn preset_mut(&mut self) -> Option<&mut ImageEffectPreset> {
        self.presets.get_mut(self.selected_preset?)
    }

    fn effect(&self) -> Option<&PresetEffect> {
        self.preset()?.effects.get(self.selected_effect?)
    }

    fn effect_mut(&mut self) -> Option<&mut PresetEffect> {
        let i = self.selected_effect?;
        self.preset_mut()?.effects.get_mut(i)
    }

    fn select_preset(&mut self, idx: usize) {
        if idx < self.presets.len() {
            self.selected_preset = Some(idx);
            self.selected_effect = (!self.presets[idx].effects.is_empty()).then_some(0);
        }
    }
}

pub(crate) fn image_effects_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let state = signal(EffectsState::from_store(store));
    let source_img = signal(Arc::new(sample_preview_image()));
    let preview_img = signal(Option::<(Arc<RgbaImage>, u128)>::None);
    let apply_failed = signal(false);
    let add_menu_open = signal(false);
    let add_menu_group = signal(EffectGroup::Drawings);
    let clear_confirm_open = signal(false);
    let open_gradient_prop = signal(Option::<&'static str>::None);
    let validation_error = signal(String::new());
    let status = signal(String::new());

    let refresh_preview = move || {
        let st = state.get_untracked();
        let src = source_img.get_untracked();
        if let Some(preset) = st.preset() {
            let started = Instant::now();
            match sharex_image_effects::apply_preset(preset, &src) {
                Some(out) => {
                    let ms = started.elapsed().as_millis();
                    preview_img.set(Some((Arc::new(out), ms)));
                    apply_failed.set(false);
                }
                None => {
                    preview_img.set(None);
                    apply_failed.set(true);
                }
            }
        } else {
            preview_img.set(Some((src, 0)));
            apply_failed.set(false);
        }
    };

    let persist_presets = move || {
        let st = state.get_untracked();
        let presets = st.presets.clone();
        let sel = st.selected_preset.unwrap_or(0) as i32;
        store.selected_image_effect_preset.set(sel);
        store
            .image_effect_presets
            .set(presets.iter().map(|p| preset_display_name(p)).collect());
        crate::store_settings::update_app_config(move |cfg| {
            let mut img = cfg.default_task_settings.image();
            img.image_effect_presets = presets;
            img.selected_image_effect_preset = sel;
            cfg.default_task_settings.image_settings = Some(img);
        });
    };

    let mutate = move |f: Box<dyn FnOnce(&mut EffectsState)>| {
        state.update(|m| f(m));
        persist_presets();
        refresh_preview();
    };

    let dynamic_title = move || {
        let base = tr(s::ImageEffectsWindow_Title);
        if let Some((ref img, ms)) = preview_img.get() {
            tr(s::ImageEffectsWindow_Title_with_preview)
                .replace("{0}", base)
                .replace("{1}", &img.width().to_string())
                .replace("{2}", &img.height().to_string())
                .replace("{3}", &ms.to_string())
        } else {
            base.to_owned()
        }
    };

    let last_presets_rev = signal(tools.image_effects_presets_rev.get_untracked());

    let reload_if_stale = move || {
        let cur_presets_rev = tools.image_effects_presets_rev.get_untracked();
        if cur_presets_rev == last_presets_rev.get_untracked() {
            return false;
        }
        last_presets_rev.set(cur_presets_rev);
        let cfg = crate::store_settings::load_app_config();
        let img_cfg = cfg.default_task_settings.image();
        let mut presets = img_cfg.image_effect_presets;
        if presets.is_empty() {
            presets = fx::default_presets();
        }
        if presets.is_empty() {
            presets.push(ImageEffectPreset::default());
        }
        let sel = (img_cfg.selected_image_effect_preset.max(0) as usize).min(presets.len() - 1);
        let eff = (!presets[sel].effects.is_empty()).then_some(0);
        state.set(EffectsState {
            presets,
            selected_preset: Some(sel),
            selected_effect: eff,
        });
        open_gradient_prop.set(None);
        validation_error.set(String::new());
        refresh_preview();
        true
    };

    tool_window(
        "image-effects-window",
        dynamic_title,
        1180.0,
        740.0,
        920.0,
        580.0,
        tools.image_effects_open,
        move || {
            // Never overwrite externally imported presets with a stale in-memory snapshot.
            if !reload_if_stale() {
                persist_presets();
            }
        },
        move || {
            // Keep presets/preview live when the browser or CLI imports while this window stays open.
            effect(move || {
                let _ = tools.image_effects_presets_rev.get();
                reload_if_stale();
            });
            effect(move || {
                let _ = tools.image_effects_rev.get();
                if let Some(init_img) = tools.image_effects_initial_image.get_untracked() {
                    tools.image_effects_initial_image.set(None);
                    source_img.set(init_img);
                    refresh_preview();
                } else if preview_img.with_untracked(|p| p.is_none()) {
                    refresh_preview();
                }
            });

            dynamic(move || {
                let st = state.get();
                let has_preset = st.selected_preset.is_some();
                let has_effect = st.effect().is_some();
                let has_effects_list = st.preset().is_some_and(|p| !p.effects.is_empty());

                // --- Presets panel ---
                let mut preset_chips = view().flex_row().flex_wrap().gap_1();
                for (idx, p) in st.presets.iter().enumerate() {
                    let lbl = preset_display_name(p);
                    preset_chips = preset_chips.child(choice_chip(
                        t,
                        lbl,
                        move || state.with(|s| s.selected_preset == Some(idx)),
                        move || {
                            open_gradient_prop.set(None);
                            validation_error.set(String::new());
                            mutate(Box::new(move |m| m.select_preset(idx)));
                        },
                    ));
                }
                let cur_preset_name = st.preset().map(|p| p.name.clone()).unwrap_or_default();

                let presets_panel = card(t)
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(panel_heading(t, tr(s::ImageEffectsWindow_Presets)))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_1()
                                    .child(tool_icon_btn(
                                        t,
                                        i::PLUS,
                                        tr(s::ImageEffectsWindow_New_preset),
                                        || true,
                                        move || {
                                            mutate(Box::new(|m| {
                                                m.presets.push(ImageEffectPreset::default());
                                                let last = m.presets.len() - 1;
                                                m.select_preset(last);
                                            }));
                                        },
                                    ))
                                    .child(tool_icon_btn(
                                        t,
                                        i::MINUS,
                                        tr(s::ImageEffectsWindow_Remove_preset),
                                        move || has_preset,
                                        move || {
                                            mutate(Box::new(|m| {
                                                if let Some(idx) = m.selected_preset {
                                                    m.presets.remove(idx);
                                                    if m.presets.is_empty() {
                                                        m.presets
                                                            .push(ImageEffectPreset::default());
                                                    }
                                                    let next = idx.min(m.presets.len() - 1);
                                                    m.select_preset(next);
                                                }
                                            }));
                                        },
                                    ))
                                    .child(tool_icon_btn(
                                        t,
                                        i::COPY,
                                        tr(s::ImageEffectsWindow_Duplicate_preset),
                                        move || has_preset,
                                        move || {
                                            mutate(Box::new(|m| {
                                                if let Some(copy) = m.preset().cloned() {
                                                    m.presets.push(copy);
                                                    let last = m.presets.len() - 1;
                                                    m.select_preset(last);
                                                }
                                            }));
                                        },
                                    ))
                                    .child(tool_icon_btn(
                                        t,
                                        i::ARROW_UP,
                                        tr(s::ImageEffectsWindow_Move_up),
                                        move || has_preset,
                                        move || {
                                            mutate(Box::new(|m| {
                                                if let Some(idx) = m.selected_preset
                                                    && idx > 0
                                                {
                                                    m.presets.swap(idx, idx - 1);
                                                    m.select_preset(idx - 1);
                                                }
                                            }));
                                        },
                                    ))
                                    .child(tool_icon_btn(
                                        t,
                                        i::ARROW_DOWN,
                                        tr(s::ImageEffectsWindow_Move_down),
                                        move || has_preset,
                                        move || {
                                            mutate(Box::new(|m| {
                                                if let Some(idx) = m.selected_preset
                                                    && idx + 1 < m.presets.len()
                                                {
                                                    m.presets.swap(idx, idx + 1);
                                                    m.select_preset(idx + 1);
                                                }
                                            }));
                                        },
                                    )),
                            ),
                    )
                    .child(preset_chips)
                    .child(tool_input_fn(
                        t,
                        move || cur_preset_name.clone(),
                        move |val| {
                            let owned = val.to_owned();
                            mutate(Box::new(move |m| {
                                if let Some(p) = m.preset_mut() {
                                    p.name = owned;
                                }
                            }));
                        },
                        tr(s::ImageEffectsWindow_Preset_name),
                        move || !has_preset,
                    ));

                // --- Effects list panel ---
                let cur_custom_name = st
                    .effect()
                    .map(|e| e.custom_name().to_owned())
                    .unwrap_or_default();
                let mut effects_rows = view().gap_1();
                if let Some(preset) = st.preset() {
                    for (idx, eff) in preset.effects.iter().enumerate() {
                        let is_sel = st.selected_effect == Some(idx);
                        let enabled = eff.enabled();
                        let label = eff.display_name();
                        effects_rows = effects_rows.child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .px_2()
                                .py_1()
                                .rounded(px(4.0))
                                .bg(move || {
                                    if is_sel {
                                        t.control_bg_hover()
                                    } else {
                                        t.control_bg()
                                    }
                                })
                                .child(tool_checkbox(
                                    t,
                                    "",
                                    move || enabled,
                                    move |on| {
                                        mutate(Box::new(move |m| {
                                            if let Some(p) = m.preset_mut()
                                                && let Some(e) = p.effects.get_mut(idx)
                                            {
                                                e.set_enabled(on);
                                            }
                                        }));
                                    },
                                ))
                                .child(
                                    button()
                                        .flex_1()
                                        .on_press(move || {
                                            open_gradient_prop.set(None);
                                            validation_error.set(String::new());
                                            state.update(|m| m.selected_effect = Some(idx));
                                        })
                                        .child(body_text(t, label)),
                                ),
                        );
                    }
                }

                let add_picker = when(
                    move || add_menu_open.get(),
                    move || {
                        let active_grp = add_menu_group.get();
                        let mut group_tabs = view().flex_row().flex_wrap().gap_1();
                        for g in EffectGroup::ALL {
                            group_tabs = group_tabs.child(choice_chip(
                                t,
                                group_label(g),
                                move || add_menu_group.get() == g,
                                move || add_menu_group.set(g),
                            ));
                        }
                        let mut defs_grid = view().flex_row().flex_wrap().gap_1();
                        for def in EFFECTS.iter().filter(|d| d.group == active_grp) {
                            let def_ref: &'static EffectDef = def;
                            defs_grid = defs_grid.child(tool_btn(
                                t,
                                None,
                                fx::effect_name(def_ref),
                                ActionVariant::Secondary,
                                || true,
                                move || {
                                    add_menu_open.set(false);
                                    mutate(Box::new(move |m| {
                                        let insert_at = m.selected_effect.map_or_else(
                                            || m.preset().map_or(0, |p| p.effects.len()),
                                            |i| i + 1,
                                        );
                                        if let Some(p) = m.preset_mut() {
                                            p.effects.insert(insert_at, PresetEffect::new(def_ref));
                                            m.selected_effect = Some(insert_at);
                                        }
                                    }));
                                },
                            ));
                        }
                        card(t).gap_2().child(group_tabs).child(defs_grid)
                    },
                );

                let clear_confirm = when(
                    move || clear_confirm_open.get(),
                    move || {
                        card(t)
                            .gap_2()
                            .child(panel_heading(
                                t,
                                tr(s::ImageEffectsConfirmationWindow_Title),
                            ))
                            .child(body_text(t, tr(s::ImageEffectsWindow_Clear_confirmation)))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(tool_btn(
                                        t,
                                        None,
                                        tr(s::ImageEffectsWindow_Clear_effects),
                                        ActionVariant::Primary,
                                        || true,
                                        move || {
                                            clear_confirm_open.set(false);
                                            open_gradient_prop.set(None);
                                            mutate(Box::new(|m| {
                                                if let Some(p) = m.preset_mut() {
                                                    p.effects.clear();
                                                }
                                                m.selected_effect = None;
                                            }));
                                        },
                                    ))
                                    .child(tool_btn(
                                        t,
                                        None,
                                        tr(s::ImageEffectsWindow_Cancel),
                                        ActionVariant::Secondary,
                                        || true,
                                        move || clear_confirm_open.set(false),
                                    )),
                            )
                    },
                );

                let effects_panel = card(t)
                    .flex_1()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(panel_heading(t, tr(s::ImageEffectsWindow_Effects)))
                            .child(tool_icon_btn(
                                t,
                                i::REFRESH,
                                tr(s::ImageEffectsWindow_Refresh_preview),
                                || true,
                                refresh_preview,
                            )),
                    )
                    .child(tool_input_fn(
                        t,
                        move || cur_custom_name.clone(),
                        move |val| {
                            let owned = val.to_owned();
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_custom_name(&owned);
                                }
                            }));
                        },
                        tr(s::ImageEffectsWindow_Custom_effect_name),
                        move || !has_effect,
                    ))
                    .child(scroll().flex_1().min_h(px(160.0)).child(effects_rows))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_1()
                            .child(tool_btn(
                                t,
                                Some(i::PLUS),
                                tr(s::ImageEffectsWindow_Add_effect),
                                ActionVariant::Primary,
                                move || has_preset,
                                move || add_menu_open.update(|v| *v = !*v),
                            ))
                            .child(tool_icon_btn(
                                t,
                                i::MINUS,
                                tr(s::ImageEffectsWindow_Remove_effect),
                                move || has_effect,
                                move || {
                                    open_gradient_prop.set(None);
                                    mutate(Box::new(|m| {
                                        if let Some(idx) = m.selected_effect
                                            && let Some(p) = m.preset_mut()
                                            && idx < p.effects.len()
                                        {
                                            p.effects.remove(idx);
                                            let len = p.effects.len();
                                            m.selected_effect = (len > 0).then(|| idx.min(len - 1));
                                        }
                                    }));
                                },
                            ))
                            .child(tool_icon_btn(
                                t,
                                i::COPY,
                                tr(s::ImageEffectsWindow_Duplicate_effect),
                                move || has_effect,
                                move || {
                                    mutate(Box::new(|m| {
                                        if let Some(copy) = m.effect().cloned() {
                                            let idx = m.selected_effect.map_or(0, |i| i + 1);
                                            if let Some(p) = m.preset_mut() {
                                                p.effects.insert(idx, copy);
                                                m.selected_effect = Some(idx);
                                            }
                                        }
                                    }));
                                },
                            ))
                            .child(tool_icon_btn(
                                t,
                                i::ARROW_UP,
                                tr(s::ImageEffectsWindow_Move_up),
                                move || has_effect,
                                move || {
                                    mutate(Box::new(|m| {
                                        if let Some(idx) = m.selected_effect
                                            && idx > 0
                                            && let Some(p) = m.preset_mut()
                                        {
                                            p.effects.swap(idx, idx - 1);
                                            m.selected_effect = Some(idx - 1);
                                        }
                                    }));
                                },
                            ))
                            .child(tool_icon_btn(
                                t,
                                i::ARROW_DOWN,
                                tr(s::ImageEffectsWindow_Move_down),
                                move || has_effect,
                                move || {
                                    mutate(Box::new(|m| {
                                        if let Some(idx) = m.selected_effect
                                            && let Some(p) = m.preset_mut()
                                            && idx + 1 < p.effects.len()
                                        {
                                            p.effects.swap(idx, idx + 1);
                                            m.selected_effect = Some(idx + 1);
                                        }
                                    }));
                                },
                            ))
                            .child(tool_icon_btn(
                                t,
                                i::TRASH,
                                tr(s::ImageEffectsWindow_Clear_effects),
                                move || has_effects_list,
                                move || clear_confirm_open.set(true),
                            )),
                    )
                    .child(add_picker)
                    .child(clear_confirm);

                // --- Dynamic Effect Options Panel ---
                let options_heading = match st.effect().and_then(PresetEffect::def) {
                    Some(def) => tr(s::ImageEffectOptionsPanel_Effect_options_format)
                        .replace("{0}", fx::effect_name(def)),
                    None => tr(s::ImageEffectOptionsPanel_Effect_options).to_owned(),
                };

                let mut options_body = view().gap_2();
                match st.effect() {
                    None => {
                        options_body = options_body
                            .child(caption(t, tr(s::ImageEffectOptionsPanel_Select_an_effect)));
                    }
                    Some(eff) => match eff.def() {
                        Some(def) if !def.props.is_empty() => {
                            for prop in def.props {
                                options_body = options_body.child(render_prop_editor(
                                    t,
                                    eff,
                                    prop,
                                    open_gradient_prop,
                                    validation_error,
                                    mutate,
                                ));
                            }
                        }
                        _ => {
                            options_body = options_body.child(caption(
                                t,
                                tr(s::ImageEffectOptionsPanel_No_configurable_properties),
                            ));
                        }
                    },
                }

                let options_panel = card(t)
                    .w(px(360.0))
                    .gap_2()
                    .child(panel_heading(t, options_heading))
                    .child(scroll().flex_1().child(options_body))
                    .child(caption(t, move || validation_error.get()));

                // --- Preview Panel ---
                let preview_panel = card(t)
                    .flex_1()
                    .gap_2()
                    .child(panel_heading(t, tr(s::ImageEffectsWindow_Preview_name)))
                    .child(
                        view()
                            .flex_1()
                            .min_h(px(380.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .bg(move || t.bg_panel())
                            .child(when(
                                move || apply_failed.get(),
                                move || body_text(t, tr(s::ImageEffectsWindow_Apply_failed)),
                            ))
                            .child(when(
                                move || !apply_failed.get() && preview_img.with(|p| p.is_some()),
                                move || {
                                    canvas(move || {
                                        let mut p = Painter::new();
                                        if let Some((ref img, _)) = preview_img.get() {
                                            let src = rgba_to_src(img);
                                            let (ox, oy, dw, dh) = fit_rect(
                                                img.width() as f32,
                                                img.height() as f32,
                                                420.0,
                                                420.0,
                                            );
                                            p = p.draw_image_src(
                                                &src,
                                                bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                            );
                                        }
                                        p
                                    })
                                    .size(px(420.0))
                                },
                            )),
                    );

                // --- Bottom bar ---
                let bottom_bar = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::FOLDER_OPEN),
                    tr(s::ImageEffectsWindow_Open_image),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        pick_image_file(tr(s::ImageEffectsWindow_Open_image).to_owned(), move |path| {
                            match sharex_imaging::load_image(&path) {
                                Ok(img) => {
                                    source_img.set(Arc::new(img));
                                    refresh_preview();
                                    status.set(path.display().to_string());
                                }
                                Err(e) => status.set(e.to_string()),
                            }
                        });
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::CLIPBOARD),
                    tr(s::ImageEffectsWindow_Load_from_clipboard),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        if let Some(img) = read_clipboard_image() {
                            source_img.set(Arc::new(img));
                            refresh_preview();
                            status.set("Loaded image from clipboard.".to_owned());
                        } else {
                            status.set("No image on clipboard.".to_owned());
                        }
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::FOLDER_OPEN),
                    tr(s::ImageEffectsWindow_Import_package),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        let task_owner = store
                            .app_owner
                            .filter(nsh_core::element::Owner::is_live)
                            .unwrap_or_else(nsh_core::element::Owner::current);
                        task_owner.run(|| {
                            let picked = crate::file_dialog_compat::pick_paths(
                                crate::file_dialog_compat::OpenDialog::files()
                                    .filter(FileFilter::new(
                                        tr(s::ImageEffectPackagerWindow_File_type),
                                        ["sxie"],
                                    ))
                                    .title(tr(s::ImageEffectsWindow_Import_package).to_owned()),
                            );
                            spawn(async move {
                                if let Ok(Some(paths)) = picked.await
                                    && let Some(path) = paths.into_iter().next()
                                {
                                    let eff_dir = crate::image_effects_browser::effects_folder();
                                    let mut outcome = Err("Import did not run.".to_owned());
                                    state.update(|m| {
                                        outcome = crate::image_effects_browser::import_sxie_file(
                                            &path,
                                            &mut m.presets,
                                            &eff_dir,
                                            crate::image_effects_browser::DuplicatePolicy::AddUnique,
                                        );
                                        if let Ok(
                                            crate::image_effects_browser::ImportOutcome::Added { index, .. }
                                            | crate::image_effects_browser::ImportOutcome::AlreadyLoaded { index, .. },
                                        ) = &outcome
                                        {
                                            m.select_preset(*index);
                                        }
                                    });
                                    match outcome {
                                        Ok(crate::image_effects_browser::ImportOutcome::Added { name, .. })
                                        | Ok(crate::image_effects_browser::ImportOutcome::AlreadyLoaded { name, .. }) => {
                                            open_gradient_prop.set(None);
                                            validation_error.set(String::new());
                                            persist_presets();
                                            refresh_preview();
                                            status.set(
                                                tr(s::ImageEffectsWindow_Imported_preset)
                                                    .replace("{0}", &name),
                                            );
                                        }
                                        Err(err) => {
                                            status.set(
                                                tr(s::ImageEffectsWindow_Import_failed)
                                                    .replace("{0}", &err),
                                            );
                                        }
                                    }
                                }
                            });
                        });
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SEARCH),
                    tr(s::ImageEffectsWindow_Browse_effects),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        tools.image_effects_browser_open.set(true);
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::PACKAGE),
                    tr(s::ImageEffectsWindow_Package_preset),
                    ActionVariant::Secondary,
                    move || has_preset,
                    move || {
                        let st_now = state.get_untracked();
                        let Some(preset) = st_now.preset().cloned() else { return };
                        if preset.name.trim().is_empty() {
                            status.set(tr(s::ImageEffectsWindow_Enter_preset_name).to_owned());
                            return;
                        }
                        tools.image_effects_packager_preset.set(Some(preset));
                        tools.image_effects_packager_open.set(true);
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::EXTERNAL_LINK),
                    tr(s::ImageEffectsWindow_Image_effects_page),
                    ActionVariant::Secondary,
                    || true,
                    || open_url_safe(IMAGE_EFFECTS_PAGE_URL),
                ))
                .child(tool_btn(
                    t,
                    Some(i::SAVE),
                    tr(s::ImageEffectsWindow_Save_image),
                    ActionVariant::Secondary,
                    move || preview_img.with(|p| p.is_some()),
                    move || {
                        let Some((img, _)) = preview_img.get_untracked() else { return };
                        pick_save_file(
                            "ImageEffects.png".to_owned(),
                            vec![FileFilter::new("PNG", ["png"]), FileFilter::new("JPEG", ["jpg", "jpeg"])],
                            move |path| {
                                status.set(match sharex_imaging::save_image(&img, &path) {
                                    Ok(()) => path.display().to_string(),
                                    Err(e) => e.to_string(),
                                });
                            },
                        );
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::UPLOAD),
                    tr(s::ImageEffectsWindow_Upload_image),
                    ActionVariant::Secondary,
                    move || preview_img.with(|p| p.is_some()),
                    move || {
                        if let Some((img, _)) = preview_img.get_untracked() {
                            let task = store.default_task_settings();
                            store.record_captured_image_with_task(
                                (*img).clone(),
                                tr(s::ImageEffectsWindow_Preview_name),
                                task,
                                true,
                            );
                            status.set("Uploaded preview image.".to_owned());
                        }
                    },
                ))
                .child(view().flex_1())
                .child(tool_btn(
                    t,
                    None,
                    tr(s::ImageEffectsWindow_Continue),
                    ActionVariant::Primary,
                    || true,
                    move || {
                        if !reload_if_stale() {
                            persist_presets();
                        }
                        tools.image_effects_open.set(false);
                    },
                ))
                .child(tool_btn(
                    t,
                    None,
                    tr(s::ImageEffectsWindow_Close),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        if !reload_if_stale() {
                            persist_presets();
                        }
                        tools.image_effects_open.set(false);
                    },
                ));

                view()
                    .flex_1()
                    .bg(move || t.bg_main())
                    .p_4()
                    .gap_3()
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .gap_3()
                            .child(
                                view()
                                    .w(px(320.0))
                                    .gap_3()
                                    .child(presets_panel)
                                    .child(effects_panel),
                            )
                            .child(options_panel)
                            .child(preview_panel),
                    )
                    .child(caption(t, move || status.get()))
                    .child(bottom_bar)
                    .into_element()
            })
        },
    )
}

fn render_prop_editor(
    t: ShareXTheme,
    eff: &PresetEffect,
    prop: &'static PropDef,
    open_gradient: Signal<Option<&'static str>>,
    validation_error: Signal<String>,
    mutate: impl Fn(Box<dyn FnOnce(&mut EffectsState)>) + Copy + 'static,
) -> AnyElement {
    let label = fx::prop_label(prop);
    let prop_name = prop.name;
    let invalid_msg = move |raw: &str| tr(s::ImageEffectsWindow_Invalid_number).replace("{0}", raw);

    match prop.kind {
        PropKind::Bool => {
            let val = eff.bool(prop_name);
            tool_checkbox(
                t,
                label,
                move || val,
                move |on| {
                    validation_error.set(String::new());
                    mutate(Box::new(move |m| {
                        if let Some(e) = m.effect_mut() {
                            e.set_bool(prop_name, on);
                        }
                    }));
                },
            )
            .into_element()
        }
        PropKind::Int { .. } | PropKind::Byte { .. } => {
            let cur = eff.int(prop_name).to_string();
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(120.0)).child(caption(t, label)))
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur.clone(),
                    move |raw| match parse_int(raw) {
                        Some(v) => {
                            validation_error.set(String::new());
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_int(prop_name, v);
                                }
                            }));
                        }
                        None => validation_error.set(invalid_msg(raw)),
                    },
                    label,
                    || false,
                )))
                .into_element()
        }
        PropKind::Float { .. } => {
            let cur = format_float(eff.float(prop_name));
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(120.0)).child(caption(t, label)))
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur.clone(),
                    move |raw| match parse_float(raw) {
                        Some(v) => {
                            validation_error.set(String::new());
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_float(prop_name, v);
                                }
                            }));
                        }
                        None => validation_error.set(invalid_msg(raw)),
                    },
                    label,
                    || false,
                )))
                .into_element()
        }
        PropKind::Enum {
            resource,
            flags,
            values,
        } => {
            let cur_val = eff.enum_value(prop_name);
            let mut chips = view().flex_row().flex_wrap().gap_1();
            for ev in values {
                let ev_val = ev.value;
                let ev_lbl = fx::enum_label(resource, ev);
                let active = if flags {
                    (cur_val & ev_val) != 0
                } else {
                    cur_val == ev_val
                };
                chips = chips.child(choice_chip(
                    t,
                    ev_lbl,
                    move || active,
                    move || {
                        let next = if flags { cur_val ^ ev_val } else { ev_val };
                        mutate(Box::new(move |m| {
                            if let Some(e) = m.effect_mut() {
                                e.set_enum_value(prop_name, next);
                            }
                        }));
                    },
                ));
            }
            view()
                .gap_1()
                .child(caption(t, label))
                .child(chips)
                .into_element()
        }
        PropKind::Color => {
            let cur = eff.color(prop_name);
            let cur_str = fx::values::format_color(cur);
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(120.0)).child(caption(t, label)))
                .child(
                    view()
                        .size(px(24.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(move || t.control_border())
                        .bg(move || cur.to_hsla()),
                )
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur_str.clone(),
                    move |raw| {
                        if let Some(c) = fx::values::parse_color(raw) {
                            validation_error.set(String::new());
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_color(prop_name, c);
                                }
                            }));
                        }
                    },
                    "#FFFFFFFF",
                    || false,
                )))
                .into_element()
        }
        PropKind::Point | PropKind::Size => {
            let (a, b) = eff.pair(prop_name);
            let (l1, l2) = if matches!(prop.kind, PropKind::Point) {
                (
                    tr(s::ImageEffectOptionsPanel_X_short),
                    tr(s::ImageEffectOptionsPanel_Y_short),
                )
            } else {
                (
                    tr(s::ImageEffectOptionsPanel_Width_short),
                    tr(s::ImageEffectOptionsPanel_Height_short),
                )
            };
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(110.0)).child(caption(t, label)))
                .child(caption(t, l1))
                .child(view().w(px(72.0)).child(tool_input_fn(
                    t,
                    move || a.to_string(),
                    move |raw| {
                        if let Some(na) = parse_int(raw) {
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    let (_, cur_b) = e.pair(prop_name);
                                    e.set_pair(prop_name, (na, cur_b));
                                }
                            }));
                        }
                    },
                    l1,
                    || false,
                )))
                .child(caption(t, l2))
                .child(view().w(px(72.0)).child(tool_input_fn(
                    t,
                    move || b.to_string(),
                    move |raw| {
                        if let Some(nb) = parse_int(raw) {
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    let (cur_a, _) = e.pair(prop_name);
                                    e.set_pair(prop_name, (cur_a, nb));
                                }
                            }));
                        }
                    },
                    l2,
                    || false,
                )))
                .into_element()
        }
        PropKind::Margins => {
            let m0 = eff.margins(prop_name);
            let parts = [
                (tr(s::ImageEffectOptionsPanel_Left_short), m0.left, 0usize),
                (tr(s::ImageEffectOptionsPanel_Top_short), m0.top, 1),
                (tr(s::ImageEffectOptionsPanel_Right_short), m0.right, 2),
                (tr(s::ImageEffectOptionsPanel_Bottom_short), m0.bottom, 3),
            ];
            let mut row = view().flex_row().flex_wrap().items_center().gap_1();
            row = row.child(view().w(px(90.0)).child(caption(t, label)));
            for (short_lbl, val, slot) in parts {
                row = row
                    .child(caption(t, short_lbl))
                    .child(view().w(px(46.0)).child(tool_input_fn(
                        t,
                        move || val.to_string(),
                        move |raw| {
                            if let Some(nv) = parse_int(raw) {
                                mutate(Box::new(move |m| {
                                    if let Some(e) = m.effect_mut() {
                                        let mut mg: Margins = e.margins(prop_name);
                                        match slot {
                                            0 => mg.left = nv,
                                            1 => mg.top = nv,
                                            2 => mg.right = nv,
                                            _ => mg.bottom = nv,
                                        }
                                        e.set_margins(prop_name, mg);
                                    }
                                }));
                            }
                        },
                        short_lbl,
                        || false,
                    )));
            }
            row.into_element()
        }
        PropKind::Gradient => {
            let grad = eff.gradient(prop_name);
            let is_open = open_gradient.get() == Some(prop_name);
            let mut col = view().gap_2().child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(caption(t, label))
                    .child(tool_btn(
                        t,
                        None,
                        tr(s::ImageEffectOptionsPanel_Edit_gradient),
                        ActionVariant::Secondary,
                        || true,
                        move || {
                            open_gradient.set(if is_open { None } else { Some(prop_name) });
                        },
                    )),
            );
            if is_open {
                let mut mode_chips = view().flex_row().flex_wrap().gap_1();
                for mode in GradientMode::ALL {
                    let g_clone = grad.clone();
                    let g_for_click = grad.clone();
                    mode_chips = mode_chips.child(choice_chip(
                        t,
                        gradient_mode_label(mode),
                        move || g_clone.mode == mode,
                        move || {
                            let mut next = g_for_click.clone();
                            next.mode = mode;
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_gradient(prop_name, &next);
                                }
                            }));
                        },
                    ));
                }
                let mut stops_col = view().gap_1();
                for (si, stop) in eff.gradient(prop_name).stops.iter().enumerate() {
                    let stop_color_str = fx::values::format_color(stop.color);
                    let stop_loc_str = format_float(stop.location);
                    let stop_color = stop.color;
                    let can_remove = eff.gradient(prop_name).stops.len() > 2;
                    stops_col = stops_col.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                view()
                                    .size(px(20.0))
                                    .rounded(px(3.0))
                                    .bg(move || stop_color.to_hsla()),
                            )
                            .child(view().w(px(96.0)).child(tool_input_fn(
                                t,
                                move || stop_color_str.clone(),
                                move |raw| {
                                    if let Some(c) = fx::values::parse_color(raw) {
                                        mutate(Box::new(move |m| {
                                            if let Some(e) = m.effect_mut() {
                                                let mut g: Gradient = e.gradient(prop_name);
                                                if let Some(st) = g.stops.get_mut(si) {
                                                    st.color = c;
                                                }
                                                e.set_gradient(prop_name, &g);
                                            }
                                        }));
                                    }
                                },
                                "#FFFFFFFF",
                                || false,
                            )))
                            .child(view().w(px(58.0)).child(tool_input_fn(
                                t,
                                move || stop_loc_str.clone(),
                                move |raw| {
                                    if let Some(loc) = parse_float(raw) {
                                        mutate(Box::new(move |m| {
                                            if let Some(e) = m.effect_mut() {
                                                let mut g = e.gradient(prop_name);
                                                if let Some(st) = g.stops.get_mut(si) {
                                                    st.location = loc.clamp(0.0, 100.0);
                                                }
                                                e.set_gradient(prop_name, &g);
                                            }
                                        }));
                                    }
                                },
                                "0",
                                || false,
                            )))
                            .child(tool_btn(
                                t,
                                None,
                                tr(s::GradientOptionsPanel_Remove),
                                ActionVariant::Secondary,
                                move || can_remove,
                                move || {
                                    mutate(Box::new(move |m| {
                                        if let Some(e) = m.effect_mut() {
                                            let mut g = e.gradient(prop_name);
                                            if g.stops.len() > 2 && si < g.stops.len() {
                                                g.stops.remove(si);
                                                e.set_gradient(prop_name, &g);
                                            }
                                        }
                                    }));
                                },
                            )),
                    );
                }
                col = col.child(
                    card(t)
                        .gap_2()
                        .child(caption(t, tr(s::GradientOptionsPanel_Direction)))
                        .child(mode_chips)
                        .child(caption(t, tr(s::GradientOptionsPanel_Color_stops)))
                        .child(stops_col)
                        .child(tool_btn(
                            t,
                            Some(i::PLUS),
                            tr(s::GradientOptionsPanel_Add_stop),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                mutate(Box::new(move |m| {
                                    if let Some(e) = m.effect_mut() {
                                        let mut g = e.gradient(prop_name);
                                        g.stops.push(GradientStop {
                                            color: Rgba8::WHITE,
                                            location: 50.0,
                                        });
                                        e.set_gradient(prop_name, &g);
                                    }
                                }));
                            },
                        )),
                );
            }
            col.into_element()
        }
        PropKind::Font => {
            let cur = eff.font(prop_name).format();
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(120.0)).child(caption(t, label)))
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur.clone(),
                    move |raw| match Font::parse(raw) {
                        Some(f) => {
                            validation_error.set(String::new());
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_font(prop_name, &f);
                                }
                            }));
                        }
                        None => validation_error.set(invalid_msg(raw)),
                    },
                    label,
                    || false,
                )))
                .into_element()
        }
        PropKind::Text => {
            let cur = eff.text(prop_name);
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(120.0)).child(caption(t, label)))
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur.clone(),
                    move |raw| {
                        let s_owned = raw.to_owned();
                        mutate(Box::new(move |m| {
                            if let Some(e) = m.effect_mut() {
                                e.set_text(prop_name, &s_owned);
                            }
                        }));
                    },
                    label,
                    || false,
                )))
                .into_element()
        }
        PropKind::File | PropKind::Folder => {
            let cur = eff.text(prop_name);
            let is_folder = matches!(prop.kind, PropKind::Folder);
            let dialog_title = tr(s::ImageEffectOptionsPanel_Select_property).replace("{0}", label);
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().w(px(100.0)).child(caption(t, label)))
                .child(view().flex_1().child(tool_input_fn(
                    t,
                    move || cur.clone(),
                    move |raw| {
                        let s_owned = raw.to_owned();
                        mutate(Box::new(move |m| {
                            if let Some(e) = m.effect_mut() {
                                e.set_text(prop_name, &s_owned);
                            }
                        }));
                    },
                    label,
                    || false,
                )))
                .child(tool_btn(
                    t,
                    None,
                    tr(s::ImageEffectOptionsPanel_Browse),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        let title = dialog_title.clone();
                        let apply = move |path: PathBuf| {
                            let p = path.display().to_string();
                            mutate(Box::new(move |m| {
                                if let Some(e) = m.effect_mut() {
                                    e.set_text(prop_name, &p);
                                }
                            }));
                        };
                        if is_folder {
                            pick_folder(title, apply);
                        } else {
                            pick_any_file(title, apply);
                        }
                    },
                ))
                .into_element()
        }
    }
}

/// Separate Packager sub-window (`ImageEffectPackagerWindow`).
pub(crate) fn image_effects_packager_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let effects_folder = crate::store_settings::config_dir()
        .unwrap_or_else(sharex_core::paths::default_personal_folder)
        .join("ImageEffects");
    let assets_path = signal(String::new());
    let package_path = signal(String::new());
    let overwrite = signal(false);
    let status = signal(String::new());
    let preset_json = signal(String::new());

    tool_window(
        "image-effects-packager-window",
        tr(s::ImageEffectPackagerWindow_Title),
        680.0,
        360.0,
        580.0,
        320.0,
        tools.image_effects_packager_open,
        || {},
        move || {
            if let Some(preset) = tools.image_effects_packager_preset.get_untracked() {
                tools.image_effects_packager_preset.set(None);
                let json = sharex_image_effects::package::package_json(&preset);
                preset_json.set(json);
                assets_path.set(effects_folder.join(&preset.name).display().to_string());
                package_path.set(
                    effects_folder
                        .join(format!("{}.sxie", preset.name))
                        .display()
                        .to_string(),
                );
                status.set(String::new());
            }

            let eff_dir_check = effects_folder.clone();
            let eff_dir_open = effects_folder.clone();

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_3()
                        .child(panel_heading(
                            t,
                            tr(s::ImageEffectPackagerWindow_Package_preset),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(view().w(px(110.0)).child(caption(
                                    t,
                                    tr(s::ImageEffectPackagerWindow_Assets_folder),
                                )))
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || assets_path.get(),
                                    move |v| assets_path.set(v.to_owned()),
                                    tr(s::ImageEffectPackagerWindow_Assets_folder),
                                    || false,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(s::ImageEffectPackagerWindow_Browse),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        pick_folder(
                                            tr(s::ImageEffectPackagerWindow_Select_assets_folder)
                                                .to_owned(),
                                            move |p| assets_path.set(p.display().to_string()),
                                        );
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(view().w(px(110.0)).child(caption(
                                    t,
                                    tr(s::ImageEffectPackagerWindow_Package_file),
                                )))
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || package_path.get(),
                                    move |v| package_path.set(v.to_owned()),
                                    tr(s::ImageEffectPackagerWindow_Package_file),
                                    || false,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(s::ImageEffectPackagerWindow_Browse),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        pick_save_file(
                                            "preset.sxie".to_owned(),
                                            vec![FileFilter::new(
                                                tr(s::ImageEffectPackagerWindow_File_type),
                                                ["sxie"],
                                            )],
                                            move |mut p| {
                                                if p.extension().is_none() {
                                                    p.set_extension("sxie");
                                                }
                                                package_path.set(p.display().to_string());
                                            },
                                        );
                                    },
                                )),
                        )
                        .child(tool_checkbox(
                            t,
                            tr(s::ImageEffectPackagerWindow_Overwrite_existing),
                            move || overwrite.get(),
                            move |v| overwrite.set(v),
                        )),
                )
                .child(caption(t, move || status.get()))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::FOLDER_OPEN),
                            tr(s::ImageEffectPackagerWindow_Open_effects_folder),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                let _ = std::fs::create_dir_all(&eff_dir_open);
                                sharex_core::shell::open_path(&eff_dir_open);
                            },
                        ))
                        .child(view().flex_1())
                        .child(tool_btn(
                            t,
                            Some(i::PACKAGE),
                            tr(s::ImageEffectPackagerWindow_Create_package),
                            ActionVariant::Primary,
                            || true,
                            move || {
                                let assets = assets_path.get_untracked().trim().to_owned();
                                let output = package_path.get_untracked().trim().to_owned();
                                let folder = eff_dir_check.to_string_lossy();
                                let prefix = format!(
                                    "{}{}",
                                    folder.trim_end_matches(['/', '\\']),
                                    std::path::MAIN_SEPARATOR
                                );
                                if !assets.is_empty()
                                    && !assets.to_lowercase().starts_with(&prefix.to_lowercase())
                                {
                                    status.set(
                                        tr(s::ImageEffectPackagerWindow_Assets_must_be_inside)
                                            .to_owned(),
                                    );
                                    return;
                                }
                                if output.is_empty() {
                                    status.set(
                                        tr(s::ImageEffectPackagerWindow_Choose_package_path)
                                            .to_owned(),
                                    );
                                    return;
                                }
                                if Path::new(&output).exists() && !overwrite.get_untracked() {
                                    status.set(
                                        tr(s::ImageEffectPackagerWindow_Already_exists).to_owned(),
                                    );
                                    return;
                                }
                                let assets_opt =
                                    (!assets.is_empty()).then(|| PathBuf::from(&assets));
                                let json = preset_json.get_untracked();
                                match sharex_image_effects::package::package(
                                    Path::new(&output),
                                    &json,
                                    assets_opt.as_deref(),
                                ) {
                                    Ok(()) => {
                                        sharex_core::shell::show_in_explorer(Path::new(&output));
                                        status.set(
                                            tr(s::ImageEffectPackagerWindow_Created_successfully)
                                                .to_owned(),
                                        );
                                    }
                                    Err(e) => status.set(e.to_string()),
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            None,
                            tr(s::ImageEffectPackagerWindow_Close),
                            ActionVariant::Secondary,
                            || true,
                            move || tools.image_effects_packager_open.set(false),
                        )),
                )
                .into_element()
        },
    )
}
