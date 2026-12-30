//! NSH Toolbar Customization modal (`ToolbarCustomizationDialogView`).

use crate::toolbar_customize::{CustomizeModel, Slot};
use crate::toolbar_items::{
    Hotkey, HotkeyModifiers, MAX_SPACER_WIDTH, ToolbarLayout, normalize_hotkey,
};
use nsh_base::{button, input};
use nsh_core::{element::DragValue, geometry::px, prelude::*};
use sharex_annotate::ToolbarItemOptions;
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, icon, setting_toggle_row};
use std::cell::RefCell;

const SPACER_STEP: i32 = 4;

#[derive(Clone, Debug, PartialEq)]
enum SelectedSlot {
    None,
    Item(String),
    Spacer(String),
}

#[derive(Clone, Debug)]
struct DragSlotToken {
    slot: Slot,
    from_toolbar: Option<usize>,
}

/// Modal dialog for editing toolbar layout, spacers, visibility, and hotkeys.
pub fn toolbar_customize_modal(
    t: ShareXTheme,
    open: Signal<bool>,
    current_layout: Signal<ToolbarLayout>,
    default_layout: ToolbarLayout,
    on_save: impl Fn(Vec<ToolbarItemOptions>) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let model = stored(RefCell::new(CustomizeModel::new(
        &current_layout.get_untracked(),
        &default_layout,
    )));
    let version = signal(0u64);
    let selected = signal(SelectedSlot::None);
    let capturing = signal(Option::<bool>::None); // false = primary, true = secondary
    let initialized = signal(false);

    let sync_open = move || {
        if open.get() && !initialized.get_untracked() {
            let cur = current_layout.get_untracked();
            model.with(|cell| {
                *cell.borrow_mut() = CustomizeModel::new(&cur, &default_layout);
            });
            let first = cur
                .items
                .iter()
                .find(|i| i.visible)
                .map_or(SelectedSlot::None, |i| SelectedSlot::Item(i.id.clone()));
            selected.set(first);
            capturing.set(None);
            initialized.set(true);
            version.update(|v| *v += 1);
        } else if !open.get() && initialized.get_untracked() {
            initialized.set(false);
        }
    };

    when(
        move || {
            sync_open();
            open.get()
        },
        move || {
            let validation_error = computed(move || {
                let _ = version.get();
                model.with(|cell| cell.borrow().validation())
            });

            view()
            .absolute()
            .inset_0()
            .bg(Hsla { h: 0.0, s: 0.0, l: 0.0, a: 0.55 })
            .items_center()
            .justify_center()
            .p_6()
            .on_key_down(move |e: &KeyEvent| {
                    if let Some(secondary) = capturing.get_untracked() {
                        if e.key == "Escape" {
                            capturing.set(None);
                            return;
                        }
                        if e.key == "Backspace" || e.key == "Delete" {
                            if let SelectedSlot::Item(id) = selected.get_untracked() {
                                model.with(|cell| {
                                    if let Some(item) = cell.borrow_mut().item_mut(&id) {
                                        if secondary {
                                            item.secondary_hotkey.clear();
                                        } else {
                                            item.hotkey.clear();
                                        }
                                    }
                                });
                                version.update(|v| *v += 1);
                            }
                            capturing.set(None);
                            return;
                        }
                        let mods = HotkeyModifiers::cmd_as_ctrl_on(
                            &e.modifiers,
                            cfg!(target_os = "macos"),
                        );
                        if let Some(hk) = Hotkey::from_keystroke(&e.key, &e.code, mods) {
                            let formatted = hk.format();
                            if let SelectedSlot::Item(id) = selected.get_untracked() {
                                model.with(|cell| {
                                    if let Some(item) = cell.borrow_mut().item_mut(&id)
                                        && item.hotkey_editable
                                    {
                                        if secondary {
                                            item.secondary_hotkey = formatted;
                                        } else {
                                            item.hotkey = formatted;
                                        }
                                    }
                                });
                                version.update(|v| *v += 1);
                            }
                            capturing.set(None);
                        }
                        return;
                    }

                    match e.key.as_str() {
                        "Escape" => on_cancel(),
                        "Delete" | "Backspace" => {
                            let sel = selected.get_untracked();
                            model.with(|cell| {
                                let mut m = cell.borrow_mut();
                                let slots = m.toolbar_slots();
                                let idx = match &sel {
                                    SelectedSlot::Item(id) => slots
                                        .iter()
                                        .position(|sl| *sl == Slot::Item(id.clone())),
                                    SelectedSlot::Spacer(next_id) => {
                                        slots.iter().enumerate().find_map(|(i, sl)| {
                                            if sl.is_spacer()
                                                && slots[i + 1..].iter().find_map(|n| match n {
                                                    Slot::Item(id) => Some(id == next_id),
                                                    _ => None,
                                                }) == Some(true)
                                            {
                                                Some(i)
                                            } else {
                                                None
                                            }
                                        })
                                    }
                                    SelectedSlot::None => None,
                                };
                                if let Some(i) = idx {
                                    m.remove_slot(i);
                                }
                            });
                            version.update(|v| *v += 1);
                        }
                        "ArrowLeft" | "ArrowRight" => {
                            let delta = if e.key == "ArrowLeft" { -1 } else { 1 };
                            match selected.get_untracked() {
                                SelectedSlot::Item(id) if e.modifiers.ctrl || e.modifiers.cmd => {
                                    model.with(|cell| cell.borrow_mut().move_item(&id, delta));
                                    version.update(|v| *v += 1);
                                }
                                SelectedSlot::Spacer(id) if e.modifiers.shift => {
                                    model.with(|cell| {
                                        let mut m = cell.borrow_mut();
                                        let cur = m.item(&id).map_or(0, |i| i.spacer_width);
                                        m.set_spacer_width(&id, cur + delta as i32 * SPACER_STEP);
                                    });
                                    version.update(|v| *v += 1);
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                })
                .child(
                    card(t)
                        .w(px(820.0))
                        .h(px(560.0))
                        .p_0()
                        .gap_0()
                        .child(
                            // Header
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_4()
                                .py_3()
                                .bg(move || t.bg_toolbar())
                                .border_b_1()
                                .border_color(move || t.border())
                                .child(
                                    text(tr(s::ToolbarCustomizationDialogView_CustomizeToolbar))
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                )
                                .child(action_button(
                                    t,
                                    tr(s::ToolbarCustomizationDialogView_Resettoolbartodefault),
                                    ActionVariant::Secondary,
                                    move || {
                                        model.with(|cell| cell.borrow_mut().reset());
                                        capturing.set(None);
                                        version.update(|v| *v += 1);
                                    },
                                )),
                        )
                        .child(
                            // Body
                            scroll().flex_1().min_h(px(0.0)).child(
                                view()
                                    .p_4()
                                    .gap_4()
                                    // Mock toolbar strip
                                    .child(
                                        text(tr(s::ToolbarCustomizationDialogView_DragHint))
                                            .text_size(px(12.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(
                                        view()
                                            .p_2()
                                            .rounded(px(6.0))
                                            .bg(move || t.bg_toolbar())
                                            .border_1()
                                            .border_color(move || t.border())
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1()
                                            .can_drop(|v: &DragValue| v.downcast_ref::<DragSlotToken>().is_some())
                                            .on_drop(move |ev: &DragEvent| {
                                                if let Some(tok) = ev.value.downcast_ref::<DragSlotToken>() {
                                                    model.with(|cell| {
                                                        let mut m = cell.borrow_mut();
                                                        let len = m.toolbar_slots().len();
                                                        match &tok.slot {
                                                            Slot::Item(id) => m.place_item(id, len),
                                                            Slot::Spacer { line, .. } => {
                                                                m.place_spacer(len, tok.from_toolbar, *line);
                                                            }
                                                        }
                                                    });
                                                    version.update(|v| *v += 1);
                                                }
                                            })
                                            .child(dynamic(move || {
                                                let _ = version.get();
                                                let sel = selected.get();
                                                model.with(|cell| {
                                                    let m = cell.borrow();
                                                    let slots = m.toolbar_slots();
                                                    slots
                                                        .iter()
                                                        .enumerate()
                                                        .map(|(idx, slot)| {
                                                            toolbar_slot_tile(
                                                                t, &m, slot, idx, &slots, &sel,
                                                                model, version, selected, capturing,
                                                            )
                                                        })
                                                        .collect::<Vec<_>>()
                                                })
                                            })),
                                    )
                                    // Selected slot inspector
                                    .child(dynamic(move || {
                                        let _ = version.get();
                                        let sel = selected.get();
                                        let cap = capturing.get();
                                        vec![selected_slot_editor(
                                            t, &sel, cap, model, version, selected, capturing,
                                        )]
                                    }))
                                    // Palette of spacers + hidden items (drop here to hide)
                                    .child(
                                        view()
                                            .gap_2()
                                            .can_drop(|v: &DragValue| v.downcast_ref::<DragSlotToken>().is_some())
                                            .on_drop(move |ev: &DragEvent| {
                                                if let Some(tok) = ev.value.downcast_ref::<DragSlotToken>()
                                                    && let Some(from) = tok.from_toolbar
                                                {
                                                    model.with(|cell| cell.borrow_mut().remove_slot(from));
                                                    version.update(|v| *v += 1);
                                                }
                                            })
                                            .child(
                                                text(tr(s::ToolbarCustomizationDialogView_AvailableItems))
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || t.text()),
                                            )
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .flex_wrap()
                                                    .gap_2()
                                                    .p_2()
                                                    .rounded(px(6.0))
                                                    .bg(move || t.control_bg())
                                                    .border_1()
                                                    .border_color(move || t.border())
                                                    .child(dynamic(move || {
                                                        let _ = version.get();
                                                        model.with(|cell| {
                                                            let m = cell.borrow();
                                                            let palette_slots = m.palette_slots();
                                                            let has_hidden = palette_slots
                                                                .iter()
                                                                .any(|sl| !sl.is_spacer());
                                                            let mut els: Vec<AnyElement> = palette_slots
                                                                .into_iter()
                                                                .map(|slot| {
                                                                    palette_slot_tile(
                                                                        t, &m, slot, model, version, selected,
                                                                    )
                                                                })
                                                                .collect();
                                                            if !has_hidden {
                                                                els.push(
                                                                    view()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .px_2()
                                                                        .child(
                                                                            text(tr(s::ToolbarCustomizationDialogView_AllItemsOnToolbar))
                                                                                .text_size(px(12.0))
                                                                                .text_color(move || t.text_secondary()),
                                                                        )
                                                                        .into_element(),
                                                                );
                                                            }
                                                            els
                                                        })
                                                    })),
                                            ),
                                    ),
                            ),
                        )
                        // Validation error banner
                        .child(when(
                            move || validation_error.with(Option::is_some),
                            move || {
                                view()
                                    .px_4()
                                    .py_2()
                                    .bg(Hsla { h: 0.98, s: 0.72, l: 0.45, a: 0.16 })
                                    .child(
                                        text(move || validation_error.get().unwrap_or_default())
                                            .text_size(px(12.0))
                                            .text_color(Hsla { h: 0.98, s: 0.85, l: 0.65, a: 1.0 }),
                                    )
                            },
                        ))
                        // Footer
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .px_4()
                                .py_3()
                                .bg(move || t.bg_toolbar())
                                .border_t_1()
                                .border_color(move || t.border())
                                .child(action_button(
                                    t,
                                    tr(s::ToolbarCustomizationDialogView_OK),
                                    ActionVariant::Primary,
                                    move || {
                                        let valid = model.with(|cell| {
                                            let m = cell.borrow();
                                            if m.validation().is_some() {
                                                None
                                            } else {
                                                Some(m.finished().to_options())
                                            }
                                        });
                                        if let Some(opts) = valid {
                                            on_save(opts);
                                        }
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::ToolbarCustomizationDialogView_Cancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                )),
                        ),
                )
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn toolbar_slot_tile(
    t: ShareXTheme,
    model_ref: &CustomizeModel,
    slot: &Slot,
    idx: usize,
    all_slots: &[Slot],
    sel: &SelectedSlot,
    model: Stored<RefCell<CustomizeModel>>,
    version: Signal<u64>,
    selected: Signal<SelectedSlot>,
    capturing: Signal<Option<bool>>,
) -> AnyElement {
    let slot_clone = slot.clone();
    match slot {
        Slot::Item(id) => {
            let item = model_ref.item(id);
            let name = item.map_or("Item", |i| tr(i.name));
            let icon_key = item.map_or(sharex_icons::app::CIRCLE, |i| i.icon);
            let is_sel = *sel == SelectedSlot::Item(id.clone());
            let id_press = id.clone();
            let id_drop = id.clone();
            view()
                .drag_value(DragValue::new(DragSlotToken {
                    slot: slot_clone,
                    from_toolbar: Some(idx),
                }))
                .can_drop(|v: &DragValue| v.downcast_ref::<DragSlotToken>().is_some())
                .on_drop(move |ev: &DragEvent| {
                    if let Some(tok) = ev.value.downcast_ref::<DragSlotToken>() {
                        model.with(|cell| {
                            let mut m = cell.borrow_mut();
                            let target_idx = m
                                .toolbar_slots()
                                .iter()
                                .position(|s| *s == Slot::Item(id_drop.clone()))
                                .unwrap_or(idx);
                            match &tok.slot {
                                Slot::Item(src_id) => m.place_item(src_id, target_idx),
                                Slot::Spacer { line, .. } => {
                                    m.place_spacer(target_idx, tok.from_toolbar, *line);
                                }
                            }
                        });
                        version.update(|v| *v += 1);
                    }
                })
                .child(
                    button()
                        .on_press(move || {
                            capturing.set(None);
                            selected.set(SelectedSlot::Item(id_press.clone()));
                        })
                        .accessibility_label(name)
                        .tooltip(sharex_nsh_ui::styled_tooltip(t, name))
                        .size(px(38.0))
                        .rounded(px(4.0))
                        .items_center()
                        .justify_center()
                        .bg(move || if is_sel { t.accent() } else { t.control_bg() })
                        .border_1()
                        .border_color(move || {
                            if is_sel {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .child(
                            view()
                                .text_color(move || if is_sel { t.accent_fg() } else { t.text() })
                                .child(icon(icon_key, 18.0)),
                        ),
                )
                .into_element()
        }
        Slot::Spacer { width, line } => {
            let next_id = all_slots[idx + 1..]
                .iter()
                .find_map(|s| match s {
                    Slot::Item(id) => Some(id.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let is_sel = *sel == SelectedSlot::Spacer(next_id.clone());
            let w_px = (14.0 + *width as f32).clamp(14.0, 112.0);
            let show_line = *line;
            let next_click = next_id.clone();
            view()
                .drag_value(DragValue::new(DragSlotToken {
                    slot: slot_clone,
                    from_toolbar: Some(idx),
                }))
                .child(
                    button()
                        .on_press(move || {
                            capturing.set(None);
                            if !next_click.is_empty() {
                                selected.set(SelectedSlot::Spacer(next_click.clone()));
                            }
                        })
                        .accessibility_label(tr(s::ToolbarCustomizationDialogView_SpacerWidth))
                        .tooltip(sharex_nsh_ui::styled_tooltip(
                            t,
                            tr(s::ToolbarCustomizationDialogView_SpacerToolTip),
                        ))
                        .w(px(w_px))
                        .h(px(38.0))
                        .rounded(px(4.0))
                        .items_center()
                        .justify_center()
                        .bg(move || if is_sel { t.accent() } else { t.control_bg() })
                        .border_1()
                        .border_color(move || {
                            if is_sel {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .child(when(
                            move || show_line,
                            move || {
                                view()
                                    .w(px(2.0))
                                    .h(px(24.0))
                                    .bg(move || if is_sel { t.accent_fg() } else { t.separator() })
                            },
                        )),
                )
                .into_element()
        }
    }
}

fn palette_slot_tile(
    t: ShareXTheme,
    model_ref: &CustomizeModel,
    slot: Slot,
    model: Stored<RefCell<CustomizeModel>>,
    version: Signal<u64>,
    selected: Signal<SelectedSlot>,
) -> AnyElement {
    let slot_drag = slot.clone();
    match slot {
        Slot::Spacer { line, .. } => {
            let tip = if line {
                tr(s::ToolbarCustomizationDialogView_Spacer)
            } else {
                tr(s::ToolbarCustomizationDialogView_BlankSpacer)
            };
            let mark = if line {
                view()
                    .w(px(2.0))
                    .h(px(20.0))
                    .bg(move || t.text_secondary())
                    .into_element()
            } else {
                // Dashed vertical mark matching GPUI's blank spacer tile.
                view()
                    .gap(px(2.0))
                    .items_center()
                    .justify_center()
                    .child(view().w(px(2.0)).h(px(3.0)).bg(move || t.text_secondary()))
                    .child(view().w(px(2.0)).h(px(3.0)).bg(move || t.text_secondary()))
                    .child(view().w(px(2.0)).h(px(3.0)).bg(move || t.text_secondary()))
                    .child(view().w(px(2.0)).h(px(3.0)).bg(move || t.text_secondary()))
                    .into_element()
            };
            view()
                .drag_value(DragValue::new(DragSlotToken {
                    slot: slot_drag,
                    from_toolbar: None,
                }))
                .child(
                    button()
                        .on_press(move || {
                            model.with(|cell| {
                                let mut m = cell.borrow_mut();
                                let slots = m.toolbar_slots();
                                let idx = match selected.get_untracked() {
                                    SelectedSlot::Item(ref id) => slots
                                        .iter()
                                        .position(|sl| *sl == Slot::Item(id.clone()))
                                        .filter(|&p| p > 0)
                                        .unwrap_or_else(|| slots.len().saturating_sub(1)),
                                    _ => slots.len().saturating_sub(1),
                                };
                                if let Some(next_id) = m.place_spacer(idx, None, line) {
                                    selected.set(SelectedSlot::Spacer(next_id));
                                }
                            });
                            version.update(|v| *v += 1);
                        })
                        .accessibility_label(tip)
                        .tooltip(sharex_nsh_ui::styled_tooltip(t, tip))
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(36.0))
                        .px_3()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .border_1()
                        .border_color(move || t.control_border())
                        .child(mark)
                        .child(text(tip).text_size(px(12.0)).text_color(move || t.text())),
                )
                .into_element()
        }
        Slot::Item(id) => {
            let item = model_ref.item(&id);
            let name = item.map_or("Item", |i| tr(i.name));
            let icon_key = item.map_or(sharex_icons::app::CIRCLE, |i| i.icon);
            let id_click = id.clone();
            view()
                .drag_value(DragValue::new(DragSlotToken {
                    slot: slot_drag,
                    from_toolbar: None,
                }))
                .child(
                    button()
                        .on_press(move || {
                            model.with(|cell| {
                                let mut m = cell.borrow_mut();
                                let len = m.toolbar_slots().len();
                                m.place_item(&id_click, len);
                            });
                            selected.set(SelectedSlot::Item(id_click.clone()));
                            version.update(|v| *v += 1);
                        })
                        .accessibility_label(name)
                        .tooltip(sharex_nsh_ui::styled_tooltip(t, name))
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(36.0))
                        .px_3()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .border_1()
                        .border_color(move || t.control_border())
                        .child(
                            view()
                                .text_color(move || t.text())
                                .child(icon(icon_key, 16.0)),
                        )
                        .child(text(name).text_size(px(12.0)).text_color(move || t.text())),
                )
                .into_element()
        }
    }
}

fn selected_slot_editor(
    t: ShareXTheme,
    sel: &SelectedSlot,
    cap: Option<bool>,
    model: Stored<RefCell<CustomizeModel>>,
    version: Signal<u64>,
    selected: Signal<SelectedSlot>,
    capturing: Signal<Option<bool>>,
) -> AnyElement {
    match sel {
        SelectedSlot::None => view().into_element(),
        SelectedSlot::Spacer(next_id) => {
            let (width, line) = model.with(|cell| {
                let m = cell.borrow();
                m.item(next_id)
                    .map_or((0, true), |i| (i.spacer_width, i.show_spacer_line))
            });
            let id_w = next_id.clone();
            let id_m = next_id.clone();
            let id_p = next_id.clone();
            let id_l = next_id.clone();
            let id_rm = next_id.clone();
            card(t)
                .p_3()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            text(tr(s::ToolbarCustomizationDialogView_SpacerWidth))
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(action_button(t, "-", ActionVariant::Secondary, move || {
                                    model.with(|cell| {
                                        cell.borrow_mut()
                                            .set_spacer_width(&id_m, width - SPACER_STEP);
                                    });
                                    version.update(|v| *v += 1);
                                }))
                                .child(
                                    input()
                                        .value(format!("{width}"))
                                        .on_change(move |raw: &str| {
                                            if let Ok(parsed) = raw.trim().parse::<i32>() {
                                                model.with(|cell| {
                                                    cell.borrow_mut().set_spacer_width(
                                                        &id_w,
                                                        parsed.clamp(0, MAX_SPACER_WIDTH),
                                                    );
                                                });
                                                version.update(|v| *v += 1);
                                            }
                                        })
                                        .w(px(72.0))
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
                                        model.with(|cell| {
                                            cell.borrow_mut()
                                                .set_spacer_width(&id_p, width + SPACER_STEP);
                                        });
                                        version.update(|v| *v += 1);
                                    },
                                )),
                        ),
                )
                .child(setting_toggle_row(
                    t,
                    tr(s::ToolbarCustomizationDialogView_Spacer),
                    move || line,
                    move |next| {
                        model.with(|cell| cell.borrow_mut().set_spacer_line(&id_l, next));
                        version.update(|v| *v += 1);
                    },
                ))
                .child(view().flex_row().justify_end().child(action_button(
                    t,
                    tr(s::EditorView_Delete),
                    ActionVariant::Secondary,
                    move || {
                        model.with(|cell| {
                            let mut m = cell.borrow_mut();
                            let slots = m.toolbar_slots();
                            if let Some(idx) = slots.iter().enumerate().find_map(|(i, sl)| {
                                if sl.is_spacer()
                                    && slots[i + 1..].iter().find_map(|n| match n {
                                        Slot::Item(id) => Some(id == &id_rm),
                                        _ => None,
                                    }) == Some(true)
                                {
                                    Some(i)
                                } else {
                                    None
                                }
                            }) {
                                m.remove_slot(idx);
                            }
                        });
                        selected.set(SelectedSlot::None);
                        version.update(|v| *v += 1);
                    },
                )))
                .into_element()
        }
        SelectedSlot::Item(id) => {
            let item = model.with(|cell| cell.borrow().item(id).cloned());
            let Some(item) = item else {
                return view().into_element();
            };
            let id_rm = id.clone();
            let id_mv_l = id.clone();
            let id_mv_r = id.clone();
            let id_h1 = id.clone();
            let id_c1 = id.clone();
            let id_h2 = id.clone();
            let id_c2 = id.clone();

            card(t)
                .p_3()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(
                                    view()
                                        .text_color(move || t.text())
                                        .child(icon(item.icon, 16.0)),
                                )
                                .child(
                                    text(tr(item.name))
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    "<-",
                                    ActionVariant::Secondary,
                                    move || {
                                        model
                                            .with(|cell| cell.borrow_mut().move_item(&id_mv_l, -1));
                                        version.update(|v| *v += 1);
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    "->",
                                    ActionVariant::Secondary,
                                    move || {
                                        model.with(|cell| cell.borrow_mut().move_item(&id_mv_r, 1));
                                        version.update(|v| *v += 1);
                                    },
                                ))
                                .child(when(
                                    move || item.visibility_editable,
                                    move || {
                                        let id_r = id_rm.clone();
                                        action_button(
                                            t,
                                            tr(s::EditorView_Delete),
                                            ActionVariant::Secondary,
                                            move || {
                                                model.with(|cell| {
                                                    let mut m = cell.borrow_mut();
                                                    if let Some(pos) =
                                                        m.toolbar_slots().iter().position(|s| {
                                                            *s == Slot::Item(id_r.clone())
                                                        })
                                                    {
                                                        m.remove_slot(pos);
                                                    }
                                                });
                                                selected.set(SelectedSlot::None);
                                                version.update(|v| *v += 1);
                                            },
                                        )
                                    },
                                )),
                        ),
                )
                .child(when(
                    move || item.hotkey_editable,
                    move || {
                        view()
                            .gap_2()
                            .child(hotkey_row(
                                t,
                                tr(s::ToolbarCustomizationDialogView_Primary),
                                &item.hotkey,
                                cap == Some(false),
                                move || capturing.set(Some(false)),
                                {
                                    let id_edit = id_h1.clone();
                                    move |raw: String| {
                                        model.with(|cell| {
                                            if let Some(it) = cell.borrow_mut().item_mut(&id_edit) {
                                                it.hotkey = normalize_hotkey(&raw);
                                            }
                                        });
                                        version.update(|v| *v += 1);
                                    }
                                },
                                {
                                    let id_clr = id_c1.clone();
                                    move || {
                                        model.with(|cell| {
                                            if let Some(it) = cell.borrow_mut().item_mut(&id_clr) {
                                                it.hotkey.clear();
                                            }
                                        });
                                        capturing.set(None);
                                        version.update(|v| *v += 1);
                                    }
                                },
                            ))
                            .child(hotkey_row(
                                t,
                                tr(s::ToolbarCustomizationDialogView_Secondary),
                                &item.secondary_hotkey,
                                cap == Some(true),
                                move || capturing.set(Some(true)),
                                {
                                    let id_edit = id_h2.clone();
                                    move |raw: String| {
                                        model.with(|cell| {
                                            if let Some(it) = cell.borrow_mut().item_mut(&id_edit) {
                                                it.secondary_hotkey = normalize_hotkey(&raw);
                                            }
                                        });
                                        version.update(|v| *v += 1);
                                    }
                                },
                                {
                                    let id_clr = id_c2.clone();
                                    move || {
                                        model.with(|cell| {
                                            if let Some(it) = cell.borrow_mut().item_mut(&id_clr) {
                                                it.secondary_hotkey.clear();
                                            }
                                        });
                                        capturing.set(None);
                                        version.update(|v| *v += 1);
                                    }
                                },
                            ))
                    },
                ))
                .into_element()
        }
    }
}

fn hotkey_row(
    t: ShareXTheme,
    label: &'static str,
    value: &str,
    is_capturing: bool,
    on_capture: impl Fn() + 'static,
    on_change: impl Fn(String) + 'static,
    on_clear: impl Fn() + 'static,
) -> impl IntoElement {
    let display = if is_capturing {
        tr(s::ToolbarCustomizationDialogView_ClickandpressashortcutBackspaceorDeleteclearsit)
            .to_string()
    } else {
        sharex_nsh_ui::shortcut_text(value).into_owned()
    };
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(text(label).text_size(px(12.0)).text_color(move || t.text()))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    input()
                        .value(display)
                        .on_change(move |v: &str| {
                            if !is_capturing {
                                on_change(v.to_owned());
                            }
                        })
                        .w(px(160.0))
                        .h(px(30.0))
                        .px_2()
                        .rounded(px(4.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || {
                            if is_capturing {
                                t.accent()
                            } else {
                                t.control_border()
                            }
                        })
                        .text_color(move || t.text()),
                )
                .child(action_button(
                    t,
                    if is_capturing {
                        "..."
                    } else {
                        tr(s::ToolbarCustomizationDialogView_Primary)
                    },
                    ActionVariant::Secondary,
                    on_capture,
                ))
                .child(action_button(
                    t,
                    tr(s::EditorView_Delete),
                    ActionVariant::Ghost,
                    on_clear,
                )),
        )
}
