use super::*;
pub(super) fn icon_button(h: Handle, tip: Key, key: &'static str, size: f32, checked: bool, enabled: bool, press: impl Fn(&mut PhotoEditor) + 'static) -> View {
    view().opacity(if !enabled { 0.35 } else if checked { 1. } else { 0.7 }).child(
        nsh_base::button()
            .accessibility_label(tr(tip))
            .tooltip(nsh_base::tooltip().child(h.label(tr(tip))))
            .on_press(move || {
                if enabled {
                    h.run(&press)
                }
            })
            .child(icon(key, size)),
    )
}

/// A text button with a tooltip (the accessibility label).
pub(super) fn icon_text_button(h: Handle, tip: Key, text: &'static str, press: impl Fn(&mut PhotoEditor) + 'static) -> View {
    view().child(nsh_base::button().accessibility_label(tr(tip)).tooltip(nsh_base::tooltip().child(h.label(tr(tip)))).on_press(move || h.run(&press)).child(h.label(text)))
}

/// The footer's New fill or adjustment layer menu: the three fill kinds, then the adjustment kinds in their groups.
fn adjustment_menu(h: Handle, e: &PhotoEditor) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for (id, text) in [
        ("layer.fill.solid", s::EditorCommands_SolidColorEllipsis),
        ("layer.fill.gradient", s::EditorCommands_GradientEllipsis),
        ("layer.fill.pattern", s::EditorCommands_PatternEllipsis),
    ] {
        items.push(MenuItem::new(tr(text)).disabled(!e.can_execute(id)).on_select(move || h.run(|e| e.execute(id))));
    }
    items.push(MenuItem::separator());
    static IDS: std::sync::OnceLock<Vec<Vec<(&'static str, String)>>> = std::sync::OnceLock::new();
    let groups = IDS.get_or_init(|| {
        commands::ADJUSTMENT_LAYER_GROUPS
            .iter()
            .map(|g| {
                g.iter()
                    .map(|k| (&*Box::leak(format!("layer.adjust.{}", commands::kind_id(*k)).into_boxed_str()), format!("{}...", k.name())))
                    .collect()
            })
            .collect()
    });
    for (n, group) in groups.iter().enumerate() {
        if n > 0 {
            items.push(MenuItem::separator());
        }
        for (id, text) in group {
            let id: &'static str = id;
            items.push(MenuItem::new(text.clone()).disabled(!e.can_execute(id)).on_select(move || h.run(|e| e.execute(id))));
        }
    }
    items
}

/// The footer button ids in order: Link, Layer Style, Mask (from the selection when there is one), the fill and
/// adjustment menu, New Group, New Layer, Delete.
fn footer(h: Handle, e: &PhotoEditor) -> View {
    let has_selection = e.active_doc().is_some_and(|d| d.has_selection());
    let mask = if has_selection { "layer.mask.revealSelection" } else { "layer.mask.revealAll" };
    let on = |id: &'static str| e.can_execute(id);
    let run = |id: &'static str| move |e: &mut PhotoEditor| e.execute(id);
    let mut row = view().flex_row();
    row = row.child(icon_button(h, s::LayersPanel_LinkTip, icons::LINK, 16., false, on("layer.link"), run("layer.link")));
    row = row.child(icon_button(h, s::LayersPanel_AddLayerStyleTip, icons::EFFECTS, 16., false, on("layer.style"), run("layer.style")));
    row = row.child(icon_button(h, s::LayersPanel_AddLayerMaskTip, icons::MASK, 16., false, on(mask), run(mask)));
    let has_doc = e.active.is_some();
    row = row.child(view().opacity(if has_doc { 0.7 } else { 0.35 }).child(
        nsh_base::button()
            .accessibility_label(tr(s::LayersPanel_NewFillOrAdjustmentTip))
            .tooltip(nsh_base::tooltip().child(h.label(tr(s::LayersPanel_NewFillOrAdjustmentTip))))
            .on_press(move || {
                let mut items = vec![];
                h.run(|e| items = adjustment_menu(h, e));
                if has_doc {
                    let _ = popup_menu(items);
                }
            })
            .child(icon(icons::ADJUSTMENT, 16.)),
    ));
    row = row.child(icon_button(h, s::LayersPanel_NewGroupTip, icons::FOLDER, 16., false, on("layer.newGroup"), run("layer.newGroup")));
    row = row.child(icon_button(h, s::LayersPanel_NewLayerTip, icons::NEW_LAYER, 16., false, on("layer.new"), run("layer.new")));
    row.child(icon_button(h, s::LayersPanel_DeleteLayerTip, icons::TRASH, 16., false, on("layer.delete"), run("layer.delete")))
}

pub(super) fn render(h: Handle, e: &mut PhotoEditor, id: &str) -> View {
    if id == "properties" {
        return super::properties_view::render(h, e);
    }
    let mut v = view().flex_col();
    let Some(i) = e.active else { return v };
    let entry = &mut e.docs[i];
    let d = &entry.doc;
    if let Some(l) = d.active() {
        let modes = sharex_photo_editor::blend::layer_modes();
        v = v.child(h.choice(
            "".into(),
            modes.iter().map(|m| m.name().into()).collect(),
            modes.iter().position(|m| *m == l.blend_mode).unwrap_or(0),
            move |e, i| layer_change(e, tr(s::LayersPanel_BlendingChange), |l| l.blend_mode = modes[i]),
        ));
        for (title, history, value, fill) in [
            (tr(s::EditorCommands_OpacityColon), tr(s::LayersPanel_OpacityChange), l.opacity, false),
            (tr(s::PropertiesPanel_FillColon), tr(s::LayersPanel_FillOpacityChange), l.fill_opacity, true),
        ] {
            v = v.child(setting_slider(
                h.t,
                title.trim_end_matches(':'),
                0.,
                100.,
                1.,
                move || value as f64 * 100.,
                move |val| {
                    h.run(|e| {
                        layer_change(e, history, |l| {
                            if fill {
                                l.fill_opacity = val as f32 / 100.
                            } else {
                                l.opacity = val as f32 / 100.
                            }
                        })
                    })
                },
            ))
        }
        let mut locks = view().flex_row().child(h.label(tr(s::LayersPanel_LockColon).to_string()));
        for (n, (tip, key, b)) in [
            (s::LayersPanel_LockTransparentPixels, icons::LOCK_TRANSPARENCY, l.lock_transparency),
            (s::LayersPanel_LockImagePixels, icons::LOCK_PIXELS, l.lock_pixels),
            (s::LayersPanel_LockPosition, icons::LOCK_POSITION, l.lock_position),
            (s::LayersPanel_LockAll, icons::LOCK, l.lock_all),
        ]
        .into_iter()
        .enumerate()
        {
            locks = locks.child(icon_button(h, tip, key, 16., b, true, move |e| {
                layer_change(e, tr(s::LayersPanel_ChangeLayerLock), |l| match n {
                    0 => l.lock_transparency ^= true,
                    1 => l.lock_pixels ^= true,
                    2 => l.lock_position ^= true,
                    _ => l.lock_all ^= true,
                })
            }))
        }
        v = v.child(locks);
    }
    let doc_id = entry.id;
    for (key, depth) in d.layer_list_top_down() {
        let Some(l) = d.find_layer(key) else { continue };
        let src = entry.thumbs.layer(d, l).src;
        let group = l.is_group();
        let locked = l.lock_all || l.lock_pixels || l.lock_position || l.lock_transparency;
        let background = l.is_background && l.is_raster();
        let mut row = view()
            .flex_row()
            .child(view().w(px(depth as f32 * 10.)))
            .on_context_menu(move |_: &ContextMenuEvent| {
                let mut menu = vec![];
                h.run(|e| {
                    let Some(doc) = e.active_doc_mut() else { return };
                    if !is_selected(doc, key) {
                        select_layer(doc, key, false, false)
                    }
                    let background = doc.active().is_some_and(|l| l.is_background && l.is_raster());
                    for item in context_items(background) {
                        menu.push(match item {
                            None => MenuItem::separator(),
                            Some((title, id)) => MenuItem::new(tr(title)).disabled(!e.can_execute(id)).on_select(move || h.run(|e| e.execute(id))),
                        })
                    }
                });
                let _ = popup_menu(menu);
            })
            .on_drop(move |ev: &DragEvent| {
                let Some(&(doc, source)) = ev.value.downcast_ref::<(u64, LayerId)>() else { return };
                if source == key || doc != doc_id {
                    return;
                }
                let pos = drop_position(ev.position.y.0 / ev.size.height.0.max(1.), group);
                h.run(|e| if e.active_doc_id() == Some(doc) { e.run_panel(|d| Ok(d.move_layer(source, key, pos))) })
            })
            .child(
                nsh_base::button()
                    .accessibility_label(tr(s::LayersPanel_ToggleVisibilityTip))
                    .tooltip(nsh_base::tooltip().child(h.label(tr(s::LayersPanel_ToggleVisibilityTip))))
                    .on_press(move || {
                        h.run(|e| {
                            if let Some(d) = e.active_doc_mut() {
                                let shown = press_eye(d, key, false);
                                d.invalidate(None);
                                d.commit(tr(if shown { s::LayersPanel_ShowLayer } else { s::LayersPanel_HideLayer }))
                            }
                        })
                    })
                    .child(view().w(px(24.)).opacity(if l.visible { 1. } else { 0.3 }).child(icon(icons::EYE, 16.))),
            )
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .drag_value(nsh_core::element::DragValue::new((doc_id, key)))
                    .on_press(move |ev: &PressEvent| {
                        h.run(|e| {
                            if ev.clicks >= 2 {
                                e.rename_layer(Some(key), s::EditorCommands_RenameLayer)
                            } else if let Some(doc) = e.active_doc_mut() {
                                select_layer(doc, key, ev.modifiers.ctrl || ev.modifiers.cmd, ev.modifiers.shift)
                            }
                        })
                    })
                    .child(image(src).w(px(34.)).h(px(34.)))
                    .child(h.label(format!("{}{}", if is_selected(d, key) { "▸ " } else { "" }, l.name))),
            );
        if let Some(mask) = &l.mask {
            let thumb = entry.thumbs.mask(d, l, mask).src;
            let enabled = l.mask_enabled;
            row = row.child(icon(icons::LINK, 12.)).child(
                view()
                    .opacity(if enabled { 1. } else { 0.4 })
                    .on_press(move |ev: &PressEvent| {
                        h.run(|e| {
                            let Some(d) = e.active_doc_mut() else { return };
                            if ev.modifiers.shift {
                                let Some(l) = d.find_layer_mut(key) else { return };
                                l.mask_enabled = !l.mask_enabled;
                                let on = l.mask_enabled;
                                d.invalidate(None);
                                d.commit(tr(if on { s::EditorCommands_EnableLayerMask } else { s::EditorCommands_DisableLayerMask }))
                            } else if ev.modifiers.ctrl || ev.modifiers.cmd {
                                let Some(m) = d.find_layer(key).and_then(|l| l.mask.as_ref()).map(|m| m.deep_clone()) else { return };
                                d.set_selection(Some(m));
                                d.commit(tr(s::EditorCommands_LoadSelection))
                            } else {
                                d.active_layer = Some(key);
                                d.editing_mask = true;
                                d.notify_structure_changed()
                            }
                        })
                    })
                    .child(nsh_base::button().accessibility_label(tr(s::LayersPanel_MaskThumbnailTip)).tooltip(nsh_base::tooltip().child(h.label(tr(s::LayersPanel_MaskThumbnailTip)))).child(image(thumb).w(px(30.)).h(px(30.)))),
            )
        }
        if l.link_id != 0 {
            row = row.child(icon(icons::LINK, 12.))
        }
        if l.style.as_ref().is_some_and(|s| s.has_any()) {
            row = row.child(icon(icons::EFFECTS, 12.))
        }
        if matches!(l.content, sharex_photo_editor::layer::LayerContent::SmartObject(_)) {
            row = row.child(icon(icons::SMART_OBJECT, 12.))
        }
        if locked {
            let tip = tr(if l.lock_all { s::LayersPanel_FullyLockedTip } else { s::LayersPanel_PartiallyLockedTip });
            let badge = nsh_base::button().accessibility_label(tip).tooltip(nsh_base::tooltip().child(h.label(tip))).child(icon(icons::LOCK, 16.));
            // On the background layer a click makes it a normal layer.
            row = row.child(if background {
                badge.on_press(move || h.run(|e| if let Some(d) = e.active_doc_mut() {
                    d.active_layer = Some(key);
                    e.execute("layer.fromBackground")
                }))
            } else {
                badge
            })
        }
        v = v.child(row)
    }
    v.child(footer(h, e))
}

use sharex_photo_editor::{PhotoDocument,commands::DropPosition,layer::LayerId};
use sharex_l10n::Key;
/// `SelectLayer`: Ctrl adds or takes away the layer (the active one stays selected), Shift adds the rows from the
/// active one to it, otherwise the layer alone; it becomes the active layer, its pixels (not its mask) edited.
pub fn select_layer(doc: &mut PhotoDocument, id: LayerId, ctrl: bool, shift: bool) {
    if ctrl {
        if !doc.selected_layer_ids.insert(id) {
            doc.selected_layer_ids.remove(&id);
        }
        if let Some(active) = doc.active_layer {
            doc.selected_layer_ids.insert(active);
        }
    } else if shift && let Some(active) = doc.active_layer {
        let order: Vec<LayerId> = doc.layer_list_top_down().into_iter().map(|(l, _)| l).collect();
        if let (Some(a), Some(b)) = (order.iter().position(|l| *l == active), order.iter().position(|l| *l == id)) {
            doc.selected_layer_ids.extend(order[a.min(b)..=a.max(b)].iter().copied());
        }
    } else {
        doc.selected_layer_ids.clear();
        doc.selected_layer_ids.insert(id);
    }
    doc.active_layer = Some(id);
    doc.editing_mask = false;
    doc.active_channel = None;
}

/// Whether the layer is the active one or selected (`IsSelected`).
pub fn is_selected(doc: &PhotoDocument, id: LayerId) -> bool {
    doc.active_layer == Some(id) || doc.selected_layer_ids.contains(&id)
}

/// A press on the eye: shows or hides the layer; with Alt, shows only it among its siblings, or all of them again
/// when it already was the only one shown. Returns whether the layer shows now.
pub fn press_eye(doc: &mut PhotoDocument, id: LayerId, alt: bool) -> bool {
    if alt {
        let parent = doc.parent_of(id);
        let siblings: Vec<LayerId> = doc.all_layers().into_iter().filter(|l| l.id() != id && doc.parent_of(l.id()) == parent).map(|l| l.id()).collect();
        let visible = doc.find_layer(id).is_some_and(|l| l.visible);
        let solo = visible && siblings.iter().all(|s| doc.find_layer(*s).is_some_and(|l| !l.visible));
        for s in siblings {
            if let Some(l) = doc.find_layer_mut(s) {
                l.visible = solo;
            }
        }
        if let Some(l) = doc.find_layer_mut(id) {
            l.visible = true;
        }
    } else if let Some(l) = doc.find_layer_mut(id) {
        l.visible = !l.visible;
    }
    doc.find_layer(id).is_some_and(|l| l.visible)
}

/// Where a drag over a row at `t` (0 at its top, 1 at its bottom) drops: into a group in its middle 40%, else above
/// or below its middle (`UpdateDrop`).
pub fn drop_position(t: f32, group: bool) -> DropPosition {
    if group && t > 0.3 && t < 0.7 {
        DropPosition::Inside
    } else if t < 0.5 {
        DropPosition::Above
    } else {
        DropPosition::Below
    }
}
fn context_items(background: bool) -> Vec<Option<(Key, &'static str)>> {
    let mut items = Vec::new();
    if background {
        items.extend([Some((s::EditorCommands_LayerFromBackground, "layer.fromBackground")), None]);
    }
    items.extend([
        Some((s::LayersPanel_LayerPropertiesEllipsis, "layer.rename")),
        Some((s::LayersPanel_BlendingOptionsEllipsis, "layer.style")),
        None,
        Some((s::LayersPanel_DuplicateLayerEllipsis, "layer.duplicate")),
        Some((s::EditorCommands_DeleteLayer, "layer.delete")),
        Some((s::LayersPanel_GroupFromLayersEllipsis, "layer.group")),
        None,
        Some((s::EditorCommands_ConvertToSmartObject, "layer.smart.convert")),
        Some((s::EditorCommands_RasterizeLayer, "layer.rasterize")),
        Some((s::EditorCommands_RasterizeLayerStyle, "layer.rasterizeStyle")),
        None,
        Some((s::EditorCommands_AddLayerMask, "layer.mask.revealAll")),
        Some((s::EditorCommands_ApplyLayerMask, "layer.mask.apply")),
        Some((s::EditorCommands_DeleteLayerMask, "layer.mask.delete")),
        Some((s::EditorCommands_CreateClippingMask, "layer.clip")),
        None,
        Some((s::EditorCommands_CopyLayerStyle, "layer.style.copy")),
        Some((s::EditorCommands_PasteLayerStyle, "layer.style.paste")),
        Some((s::EditorCommands_ClearLayerStyle, "layer.style.clear")),
        None,
        Some((s::EditorCommands_LinkUnlinkLayers, "layer.link")),
        None,
        Some((s::EditorCommands_MergeDown, "layer.mergeDown")),
        Some((s::EditorCommands_MergeVisible, "layer.mergeVisible")),
        Some((s::EditorCommands_FlattenImage, "layer.flatten")),
    ]);
    items
}
#[test]
fn layer_stack_selection_solo_and_drop(){
let mut e=crate::editor_tests::editor_with_image(20,20);
e.execute("layer.new");e.execute("layer.new");
let d=e.active_doc_mut().unwrap();
let order=d.layer_list_top_down();let(top,next,last)=(order[0].0,order[1].0,order[2].0);
select_layer(d,top,false,false);select_layer(d,last,false,true);assert_eq!(d.selected_layers().len(),3);
select_layer(d,top,false,false);select_layer(d,next,true,false);assert_eq!(d.selected_layers().len(),2);
press_eye(d,top,true);assert!(!d.find_layer(next).unwrap().visible);press_eye(d,top,true);assert!(d.find_layer(next).unwrap().visible);
select_layer(d,top,false,false);
d.move_layer(top,next,drop_position(0.85,false));assert_eq!(d.layer_list_top_down()[0].0,next);
for (_,id) in context_items(true).into_iter().flatten(){assert!(commands::get(id).is_some(),"{id}")}
}
#[test]
fn footer_menu_lists_fills_then_adjustment_groups_and_visibility_names_history(){
use sharex_l10n::{photo_editor as s,tr};
let mut e=crate::editor_tests::editor_with_image(20,20);
e.execute("layer.new");
let d=e.active_doc_mut().unwrap();
let id=d.active_layer.unwrap();
assert!(!press_eye(d,id,false));d.commit(tr(s::LayersPanel_HideLayer));
assert_eq!(d.history().entries().last().map(|h|h.name.to_string()),Some(tr(s::LayersPanel_HideLayer).to_string()));
for kind in commands::ADJUSTMENT_LAYER_GROUPS.iter().flat_map(|g|g.iter()){
 let cid=format!("layer.adjust.{}",commands::kind_id(*kind));
 assert!(commands::get(&cid).is_some(),"{cid}");
}
for cid in ["layer.fill.solid","layer.fill.gradient","layer.fill.pattern","layer.mask.revealAll","layer.mask.revealSelection","layer.link","layer.style","layer.newGroup","layer.new","layer.delete"]{assert!(commands::get(cid).is_some(),"{cid}")}
}
