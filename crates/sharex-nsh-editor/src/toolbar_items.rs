//! Customizable toolbar layout (`ToolbarCustomizationItemViewModel`, `ToolbarHotkeyHelper`)
//! shared by NSH Image Editor and NSH Region Capture.

use crate::tools::{DEFAULT_ITEMS, ItemDefinition, ToolbarItem};
use nsh_core::keymap::Modifiers;
use sharex_annotate::{EditorTool, ToolbarItemOptions};
use sharex_l10n::{Key, image_editor as s, tr};

/// Maximum extra spacer width (`ToolbarCustomizationItemViewModel.MaxSpacerWidth`).
pub const MAX_SPACER_WIDTH: i32 = 96;

/// A host-specific toolbar button added before the editor's built-in tools (such as Region Capture items).
#[derive(Clone, Copy, Debug)]
pub struct HostItem {
    pub id: &'static str,
    pub name: Key,
    pub icon: &'static str,
    pub hotkey: &'static str,
    pub secondary_hotkey: &'static str,
    pub visible_by_default: bool,
    pub begin_group_by_default: bool,
}

/// Kind of item on the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Builtin(ToolbarItem),
    Host(&'static str),
}

impl ItemKind {
    pub fn tool(self) -> Option<EditorTool> {
        match self {
            ItemKind::Builtin(item) => item.tool(),
            ItemKind::Host(_) => None,
        }
    }
}

/// Stable serialization ID for a built-in toolbar item.
pub fn builtin_id(item: ToolbarItem) -> String {
    match item {
        ToolbarItem::File => "File".into(),
        ToolbarItem::Tool(t) => format!("{t:?}"),
        ToolbarItem::CanvasSize => "CanvasSize".into(),
        ToolbarItem::Background => "Background".into(),
        ToolbarItem::ImageEffects => "ImageEffects".into(),
    }
}

/// Single item in a toolbar layout.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutItem {
    pub kind: ItemKind,
    pub id: String,
    pub name: Key,
    pub icon: &'static str,
    pub hotkey: String,
    pub secondary_hotkey: String,
    pub visible: bool,
    pub begin_group: bool,
    pub spacer_width: i32,
    pub show_spacer_line: bool,
    pub hotkey_editable: bool,
    pub visibility_editable: bool,
}

impl LayoutItem {
    pub fn is_host_item(&self) -> bool {
        matches!(self.kind, ItemKind::Host(_))
    }

    pub fn hotkeys(&self) -> Vec<&str> {
        if !self.hotkey_editable {
            return Vec::new();
        }
        [self.hotkey.trim(), self.secondary_hotkey.trim()]
            .into_iter()
            .filter(|h| !h.is_empty())
            .collect()
    }

    /// Tooltip string including localized name, hotkeys, and favorite-effects right-click hint.
    pub fn tooltip(&self) -> String {
        let mut hotkeys: Vec<&str> = Vec::new();
        for h in self.hotkeys() {
            if !hotkeys.iter().any(|x| x.eq_ignore_ascii_case(h)) {
                hotkeys.push(h);
            }
        }
        let name = tr(self.name);
        let header = if hotkeys.is_empty() {
            name.to_string()
        } else {
            format!("{name} ({})", hotkeys.join(", "))
        };
        let header = sharex_nsh_ui::shortcut_text(&header).into_owned();
        if self.kind == ItemKind::Builtin(ToolbarItem::ImageEffects) {
            tr(s::ToolbarCustomizationItemViewModel_FavoriteImageEffectsRightClick)
                .replace("{0}", &header)
        } else {
            header
        }
    }

    pub fn shows_group_separator(&self) -> bool {
        self.visible && self.begin_group
    }

    pub fn spacer_margin(&self) -> (i32, i32) {
        (
            self.spacer_width / 2,
            self.spacer_width - self.spacer_width / 2,
        )
    }

    pub fn to_options(&self) -> ToolbarItemOptions {
        ToolbarItemOptions {
            id: self.id.clone(),
            begin_group: Some(self.begin_group),
            spacer_width: if self.begin_group {
                self.spacer_width
            } else {
                0
            },
            hide_spacer_line: self.begin_group && !self.show_spacer_line,
            is_visible: !self.visibility_editable || self.visible,
            hotkey: if self.hotkey_editable {
                self.hotkey.trim().to_string()
            } else {
                String::new()
            },
            secondary_hotkey: Some(if self.hotkey_editable {
                self.secondary_hotkey.trim().to_string()
            } else {
                String::new()
            }),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Definition {
    kind: ItemKind,
    name: Key,
    icon: &'static str,
    hotkey: &'static str,
    secondary_hotkey: &'static str,
    visible_by_default: bool,
    begin_group_by_default: bool,
    hotkey_editable: bool,
    visibility_editable: bool,
}

impl Definition {
    fn id(&self) -> String {
        match self.kind {
            ItemKind::Builtin(item) => builtin_id(item),
            ItemKind::Host(id) => id.to_string(),
        }
    }

    fn builtin(d: &ItemDefinition) -> Self {
        let file = d.item == ToolbarItem::File;
        Definition {
            kind: ItemKind::Builtin(d.item),
            name: d.name,
            icon: d.icon,
            hotkey: d.hotkey,
            secondary_hotkey: d.secondary_hotkey,
            visible_by_default: true,
            begin_group_by_default: d.begin_group,
            hotkey_editable: !file,
            visibility_editable: !file,
        }
    }

    fn host(h: &HostItem) -> Self {
        Definition {
            kind: ItemKind::Host(h.id),
            name: h.name,
            icon: h.icon,
            hotkey: h.hotkey,
            secondary_hotkey: h.secondary_hotkey,
            visible_by_default: h.visible_by_default,
            begin_group_by_default: h.begin_group_by_default,
            hotkey_editable: true,
            visibility_editable: true,
        }
    }

    fn create(&self, option: Option<&ToolbarItemOptions>) -> LayoutItem {
        let hotkey = if self.hotkey_editable {
            option.map_or(self.hotkey.to_string(), |o| o.hotkey.clone())
        } else {
            String::new()
        };
        let secondary_hotkey = if self.hotkey_editable {
            option
                .and_then(|o| o.secondary_hotkey.clone())
                .unwrap_or_else(|| self.secondary_hotkey.to_string())
        } else {
            String::new()
        };
        LayoutItem {
            kind: self.kind,
            id: self.id(),
            name: self.name,
            icon: self.icon,
            hotkey,
            secondary_hotkey,
            visible: if self.visibility_editable {
                option.map_or(self.visible_by_default, |o| o.is_visible)
            } else {
                true
            },
            begin_group: option
                .and_then(|o| o.begin_group)
                .unwrap_or(self.begin_group_by_default),
            spacer_width: option.map_or(0, |o| o.spacer_width.clamp(0, MAX_SPACER_WIDTH)),
            show_spacer_line: option.is_none_or(|o| !o.hide_spacer_line),
            hotkey_editable: self.hotkey_editable,
            visibility_editable: self.visibility_editable,
        }
    }
}

/// Ordered toolbar layout including hidden items (which still keep their hotkeys).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarLayout {
    pub items: Vec<LayoutItem>,
}

impl ToolbarLayout {
    pub fn editor(options: &[ToolbarItemOptions]) -> Self {
        Self::from_options(options, &[])
    }

    pub fn from_options(options: &[ToolbarItemOptions], hosts: &[HostItem]) -> Self {
        let definitions: Vec<Definition> = hosts
            .iter()
            .map(Definition::host)
            .chain(DEFAULT_ITEMS.iter().map(Definition::builtin))
            .collect();
        if options.is_empty() {
            return Self {
                items: definitions.iter().map(|d| d.create(None)).collect(),
            };
        }

        let mut items: Vec<LayoutItem> = Vec::new();
        for option in options {
            if let Some(d) = definitions
                .iter()
                .find(|d| d.id().eq_ignore_ascii_case(&option.id))
                && !items.iter().any(|i| i.id.eq_ignore_ascii_case(&option.id))
            {
                items.push(d.create(Some(option)));
            }
        }
        for (i, d) in definitions.iter().enumerate() {
            let id = d.id();
            if items.iter().any(|item| item.id.eq_ignore_ascii_case(&id)) {
                continue;
            }
            let at = if i > 0 {
                let previous = definitions[i - 1].id();
                items
                    .iter()
                    .position(|item| item.id.eq_ignore_ascii_case(&previous))
                    .map_or(0, |p| p + 1)
            } else {
                0
            };
            items.insert(at, d.create(None));
        }
        if items.is_empty() {
            return Self {
                items: definitions.iter().map(|d| d.create(None)).collect(),
            };
        }
        Self { items }
    }

    pub fn with_emoji_easter_egg(mut self) -> Self {
        use std::hash::{BuildHasher, Hasher};
        let roll = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        if roll % 10 == 0 {
            for item in &mut self.items {
                if item.kind == ItemKind::Builtin(ToolbarItem::Tool(EditorTool::Emoji)) {
                    item.icon = sharex_icons::image_editor::EMOJI_SUNGLASSES;
                }
            }
        }
        self
    }

    pub fn retain(mut self, keep: impl Fn(&LayoutItem) -> bool) -> Self {
        self.items.retain(|i| keep(i));
        self
    }

    pub fn visible(&self) -> impl Iterator<Item = &LayoutItem> {
        self.items.iter().filter(|i| i.visible)
    }

    pub fn item(&self, kind: ItemKind) -> Option<&LayoutItem> {
        self.items.iter().find(|i| i.kind == kind)
    }

    pub fn item_for_key(&self, key: &str, modifiers: HotkeyModifiers) -> Option<&LayoutItem> {
        self.items.iter().find(|i| {
            i.hotkeys()
                .into_iter()
                .any(|h| hotkey_matches(h, key, modifiers))
        })
    }

    pub fn item_for_nsh_key(
        &self,
        key: &str,
        code: &str,
        modifiers: &Modifiers,
    ) -> Option<&LayoutItem> {
        let macos = cfg!(target_os = "macos");
        let as_pressed = HotkeyModifiers::from(modifiers);
        let as_ctrl = HotkeyModifiers::cmd_as_ctrl_on(modifiers, macos);
        let pad = code_is_numpad(code);
        self.items.iter().find(|i| {
            i.hotkeys().into_iter().any(|h| {
                hotkey_matches_with(h, key, as_pressed, pad)
                    || (as_ctrl != as_pressed && hotkey_matches_with(h, key, as_ctrl, pad))
            })
        })
    }

    pub fn to_options(&self) -> Vec<ToolbarItemOptions> {
        self.items.iter().map(LayoutItem::to_options).collect()
    }
}

fn code_is_numpad(code: &str) -> Option<bool> {
    if code.is_empty() {
        None
    } else {
        Some(code.starts_with("Numpad"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotkeyModifiers {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

impl HotkeyModifiers {
    pub fn cmd_as_ctrl_on(m: &Modifiers, macos: bool) -> Self {
        let cmd = macos && m.cmd;
        HotkeyModifiers {
            control: m.ctrl || cmd,
            shift: m.shift,
            alt: m.alt,
            meta: m.cmd && !cmd,
        }
    }
}

impl From<&Modifiers> for HotkeyModifiers {
    fn from(m: &Modifiers) -> Self {
        HotkeyModifiers {
            control: m.ctrl,
            shift: m.shift,
            alt: m.alt,
            meta: m.cmd,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub key: String,
    pub modifiers: HotkeyModifiers,
}

impl Hotkey {
    pub fn parse(text: &str) -> Option<Hotkey> {
        let parts: Vec<&str> = text
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        let (key, mods) = parts.split_last()?;
        let mut modifiers = HotkeyModifiers::default();
        for m in mods {
            match m.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => modifiers.control = true,
                "SHIFT" => modifiers.shift = true,
                "ALT" => modifiers.alt = true,
                "WIN" | "META" | "CMD" => modifiers.meta = true,
                _ => return None,
            }
        }
        let key = canonical_key(key)?;
        Some(Hotkey { key, modifiers })
    }

    pub fn format(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.modifiers.control {
            parts.push("Ctrl");
        }
        if self.modifiers.shift {
            parts.push("Shift");
        }
        if self.modifiers.alt {
            parts.push("Alt");
        }
        if self.modifiers.meta {
            parts.push("Meta");
        }
        parts.push(&self.key);
        parts.join("+")
    }

    pub fn from_keystroke(key: &str, code: &str, modifiers: HotkeyModifiers) -> Option<Hotkey> {
        let (name, shifted) = key_name(key)?;
        let name = match row_digit(name).and_then(|d| {
            code_is_numpad(code).or_else(|| sharex_capture::input::number_pad_digit_down(d))
        }) {
            Some(true) => format!("NumPad{}", &name[1..]),
            _ => name.to_string(),
        };
        let mut modifiers = modifiers;
        if shifted {
            modifiers.shift = true;
        }
        Some(Hotkey {
            key: name,
            modifiers,
        })
    }
}

pub fn normalize_hotkey(text: &str) -> String {
    Hotkey::parse(text).map_or_else(|| text.trim().to_string(), |h| h.format())
}

fn row_digit(name: &str) -> Option<u8> {
    name.strip_prefix('D')
        .filter(|d| d.len() == 1)
        .and_then(|d| d.parse().ok())
}

pub fn hotkey_matches(hotkey: &str, key: &str, modifiers: HotkeyModifiers) -> bool {
    let pad = key_name(key)
        .and_then(|(name, _)| row_digit(name))
        .and_then(sharex_capture::input::number_pad_digit_down);
    hotkey_matches_with(hotkey, key, modifiers, pad)
}

fn hotkey_matches_with(
    hotkey: &str,
    key: &str,
    modifiers: HotkeyModifiers,
    pad: Option<bool>,
) -> bool {
    let Some(h) = Hotkey::parse(hotkey) else {
        return false;
    };
    let Some((name, shifted)) = key_name(key) else {
        return false;
    };
    let mut modifiers = modifiers;
    if shifted {
        modifiers.shift = true;
    }
    if h.modifiers != modifiers {
        return false;
    }
    let Some(digit) = row_digit(name) else {
        return h.key.eq_ignore_ascii_case(name);
    };
    let row = h.key.eq_ignore_ascii_case(name);
    let numpad = h.key.eq_ignore_ascii_case(&format!("NumPad{digit}"));
    match pad {
        Some(true) => numpad,
        Some(false) => row,
        None => row || numpad,
    }
}

fn canonical_key(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "return" | "enter" => "Enter",
        "prior" | "pageup" => "PageUp",
        "next" | "pagedown" => "PageDown",
        "back" | "backspace" => "Back",
        "escape" | "esc" => "Escape",
        "capital" | "capslock" => "CapsLock",
        "oem3" | "oemtilde" => "OemTilde",
        "oemminus" => "OemMinus",
        "oemplus" => "OemPlus",
        "oem4" | "oemopenbrackets" => "OemOpenBrackets",
        "oem6" | "oemclosebrackets" => "OemCloseBrackets",
        "oem5" | "oempipe" => "OemPipe",
        "oem1" | "oemsemicolon" => "OemSemicolon",
        "oem7" | "oemquotes" => "OemQuotes",
        "oemcomma" => "OemComma",
        "oemperiod" => "OemPeriod",
        "oem2" | "oemquestion" => "OemQuestion",
        "none" | "" => return None,
        _ => {
            if lower.len() == 1 && lower.as_bytes()[0].is_ascii_alphabetic() {
                return Some(lower.to_ascii_uppercase());
            }
            if let Some(n) = lower.strip_prefix("numpad") {
                return Some(format!("NumPad{n}"));
            }
            if lower.len() == 2 && lower.starts_with('d') && lower.as_bytes()[1].is_ascii_digit() {
                return Some(lower.to_ascii_uppercase());
            }
            if lower.len() == 1 && lower.as_bytes()[0].is_ascii_digit() {
                return Some(format!("D{lower}"));
            }
            if lower.starts_with('f')
                && lower[1..]
                    .parse::<u8>()
                    .is_ok_and(|n| (1..=24).contains(&n))
            {
                return Some(lower.to_ascii_uppercase());
            }
            let mut c = lower.chars();
            let first = c.next()?.to_ascii_uppercase();
            return Some(std::iter::once(first).chain(c).collect());
        }
    };
    Some(canonical.into())
}

fn key_name(key: &str) -> Option<(&'static str, bool)> {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "D8", "D9"];
    const NUMPAD: [&str; 10] = [
        "NumPad0", "NumPad1", "NumPad2", "NumPad3", "NumPad4", "NumPad5", "NumPad6", "NumPad7",
        "NumPad8", "NumPad9",
    ];
    const F: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
        "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    let lower = key.to_ascii_lowercase();
    let b = lower.as_bytes();
    if b.len() == 1 && b[0].is_ascii_lowercase() {
        return Some((LETTERS[(b[0] - b'a') as usize], false));
    }
    if b.len() == 1 && b[0].is_ascii_digit() {
        return Some((DIGITS[(b[0] - b'0') as usize], false));
    }
    if let Some(n) = lower
        .strip_prefix("numpad")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n < 10)
    {
        return Some((NUMPAD[n], false));
    }
    if let Some(n) = lower
        .strip_prefix('f')
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some((F[n - 1], false));
    }
    Some(match lower.as_str() {
        "tab" => ("Tab", false),
        "space" | " " => ("Space", false),
        "enter" => ("Enter", false),
        "backspace" => ("Back", false),
        "delete" => ("Delete", false),
        "insert" => ("Insert", false),
        "home" => ("Home", false),
        "end" => ("End", false),
        "pageup" => ("PageUp", false),
        "pagedown" => ("PageDown", false),
        "escape" => ("Escape", false),
        "arrowup" | "up" => ("Up", false),
        "arrowdown" | "down" => ("Down", false),
        "arrowleft" | "left" => ("Left", false),
        "arrowright" | "right" => ("Right", false),
        "`" => ("OemTilde", false),
        "~" => ("OemTilde", true),
        "-" => ("OemMinus", false),
        "_" => ("OemMinus", true),
        "=" => ("OemPlus", false),
        "+" => ("OemPlus", true),
        "[" => ("OemOpenBrackets", false),
        "{" => ("OemOpenBrackets", true),
        "]" => ("OemCloseBrackets", false),
        "}" => ("OemCloseBrackets", true),
        "\\" => ("OemPipe", false),
        "|" => ("OemPipe", true),
        ";" => ("OemSemicolon", false),
        ":" => ("OemSemicolon", true),
        "'" => ("OemQuotes", false),
        "\"" => ("OemQuotes", true),
        "," => ("OemComma", false),
        "<" => ("OemComma", true),
        "." => ("OemPeriod", false),
        ">" => ("OemPeriod", true),
        "/" => ("OemQuestion", false),
        "?" => ("OemQuestion", true),
        "!" => ("D1", true),
        "@" => ("D2", true),
        "#" => ("D3", true),
        "$" => ("D4", true),
        "%" => ("D5", true),
        "^" => ("D6", true),
        "&" => ("D7", true),
        "*" => ("D8", true),
        "(" => ("D9", true),
        ")" => ("D0", true),
        _ => return None,
    })
}
