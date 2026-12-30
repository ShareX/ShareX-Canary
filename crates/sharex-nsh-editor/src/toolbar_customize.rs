//! Toolbar customization model (`ToolbarCustomizationDialogViewModel`).

use crate::toolbar_items::{Hotkey, LayoutItem, MAX_SPACER_WIDTH, ToolbarLayout, normalize_hotkey};
use sharex_l10n::{image_editor as s, tr};

#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    Item(String),
    Spacer { width: i32, line: bool },
}

impl Slot {
    pub fn is_spacer(&self) -> bool {
        matches!(self, Slot::Spacer { .. })
    }
}

#[derive(Clone, Debug)]
pub struct CustomizeModel {
    pub items: Vec<LayoutItem>,
    defaults: Vec<LayoutItem>,
}

impl CustomizeModel {
    pub fn new(layout: &ToolbarLayout, defaults: &ToolbarLayout) -> Self {
        Self {
            items: layout.items.clone(),
            defaults: defaults.items.clone(),
        }
    }

    pub fn item(&self, id: &str) -> Option<&LayoutItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut LayoutItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn default_order(&self, id: &str) -> usize {
        self.defaults
            .iter()
            .position(|d| d.id.eq_ignore_ascii_case(id))
            .unwrap_or(usize::MAX)
    }

    pub fn toolbar_slots(&self) -> Vec<Slot> {
        let mut out = Vec::new();
        for item in self.items.iter().filter(|i| i.visible) {
            if item.begin_group {
                out.push(Slot::Spacer {
                    width: item.spacer_width,
                    line: item.show_spacer_line,
                });
            }
            out.push(Slot::Item(item.id.clone()));
        }
        out
    }

    pub fn palette_slots(&self) -> Vec<Slot> {
        let mut hidden: Vec<&LayoutItem> = self.items.iter().filter(|i| !i.visible).collect();
        hidden.sort_by_key(|i| self.default_order(&i.id));
        let mut out = vec![
            Slot::Spacer {
                width: 0,
                line: true,
            },
            Slot::Spacer {
                width: 0,
                line: false,
            },
        ];
        out.extend(hidden.into_iter().map(|i| Slot::Item(i.id.clone())));
        out
    }

    fn apply(&mut self, slots: Vec<Slot>) {
        let mut order: Vec<LayoutItem> = Vec::new();
        let (mut begin, mut width, mut line) = (false, 0, true);
        for slot in slots {
            match slot {
                Slot::Spacer { width: w, line: l } => {
                    width = if begin { width.max(w) } else { w };
                    line = if begin { line || l } else { l };
                    begin = true;
                }
                Slot::Item(id) => {
                    let Some(mut item) = self.item(&id).cloned() else {
                        continue;
                    };
                    item.visible = true;
                    item.begin_group = begin;
                    item.spacer_width = if begin { width } else { 0 };
                    item.show_spacer_line = !begin || line;
                    begin = false;
                    order.push(item);
                }
            }
        }
        let mut hidden: Vec<LayoutItem> = self
            .items
            .iter()
            .filter(|i| !order.iter().any(|o| o.id == i.id))
            .cloned()
            .collect();
        hidden.sort_by_key(|i| self.default_order(&i.id));
        for mut item in hidden {
            if !item.visibility_editable {
                item.visible = true;
                order.push(item);
                continue;
            }
            item.visible = false;
            item.begin_group = false;
            item.spacer_width = 0;
            item.show_spacer_line = true;
            order.push(item);
        }
        self.items = order;
    }

    pub fn place_item(&mut self, id: &str, index: usize) {
        let mut slots = self.toolbar_slots();
        let mut index = index;
        if let Some(old) = slots.iter().position(|s| *s == Slot::Item(id.to_string())) {
            slots.remove(old);
            if old < index {
                index -= 1;
            }
        }
        slots.insert(index.min(slots.len()), Slot::Item(id.to_string()));
        self.apply(slots);
    }

    pub fn place_spacer(
        &mut self,
        index: usize,
        from: Option<usize>,
        line: bool,
    ) -> Option<String> {
        let mut slots = self.toolbar_slots();
        let mut index = index;
        let mut spacer = Slot::Spacer { width: 0, line };
        if let Some(f) = from.filter(|&f| f < slots.len() && slots[f].is_spacer()) {
            spacer = slots.remove(f);
            if f < index {
                index -= 1;
            }
        }
        let index = index.min(slots.len());
        slots.insert(index, spacer);
        let next = slots[index + 1..].iter().find_map(|s| match s {
            Slot::Item(id) => Some(id.clone()),
            _ => None,
        });
        self.apply(slots);
        next
    }

    pub fn remove_slot(&mut self, index: usize) {
        let mut slots = self.toolbar_slots();
        if index >= slots.len() {
            return;
        }
        if let Slot::Item(id) = &slots[index]
            && self.item(id).is_some_and(|i| !i.visibility_editable)
        {
            return;
        }
        slots.remove(index);
        self.apply(slots);
    }

    pub fn move_item(&mut self, id: &str, delta: isize) {
        let slots = self.toolbar_slots();
        let Some(pos) = slots.iter().position(|s| *s == Slot::Item(id.to_string())) else {
            return;
        };
        let target = (pos as isize + delta).clamp(0, slots.len() as isize) as usize;
        if target != pos {
            self.place_item(id, if delta > 0 { target + 1 } else { target });
        }
    }

    pub fn set_spacer_width(&mut self, id: &str, width: i32) {
        if let Some(item) = self.item_mut(id)
            && item.begin_group
        {
            item.spacer_width = width.clamp(0, MAX_SPACER_WIDTH);
        }
    }

    pub fn set_spacer_line(&mut self, id: &str, line: bool) {
        if let Some(item) = self.item_mut(id)
            && item.begin_group
        {
            item.show_spacer_line = line;
        }
    }

    pub fn reset(&mut self) {
        self.items = self.defaults.clone();
    }

    pub fn validation(&self) -> Option<String> {
        let mut used: Vec<(String, &LayoutItem)> = Vec::new();
        for item in &self.items {
            for hotkey in item.hotkeys() {
                if Hotkey::parse(hotkey).is_none() {
                    return Some(
                        tr(s::ToolbarCustomizationDialogView_InvalidHotkey)
                            .replace("{0}", tr(item.name)),
                    );
                }
                let normalized = normalize_hotkey(hotkey);
                if let Some((_, other)) = used
                    .iter()
                    .find(|(h, other)| h.eq_ignore_ascii_case(&normalized) && other.id != item.id)
                {
                    return Some(
                        tr(s::ToolbarCustomizationDialogView_DuplicateHotkey)
                            .replace("{0}", tr(item.name))
                            .replace("{1}", tr(other.name))
                            .replace("{2}", &sharex_nsh_ui::shortcut_text(&normalized)),
                    );
                }
                used.push((normalized, item));
            }
        }
        None
    }

    pub fn finished(&self) -> ToolbarLayout {
        let mut items = self.items.clone();
        for item in items.iter_mut().filter(|i| i.hotkey_editable) {
            if !item.hotkey.trim().is_empty() {
                item.hotkey = normalize_hotkey(&item.hotkey);
            }
            if !item.secondary_hotkey.trim().is_empty() {
                item.secondary_hotkey = normalize_hotkey(&item.secondary_hotkey);
            }
        }
        ToolbarLayout { items }
    }
}
