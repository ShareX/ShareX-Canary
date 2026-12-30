//! Hotkeys: `InputKey` (the Windows Forms `Keys` values ShareX stores) and `HotkeyInfo`.

use sharex_l10n::{helpers as h, tr};

/// A key code (low 16 bits) with modifier flags, as `ShareX.HelpersLib.InputKey`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputKey(pub i32);

/// Key names by value. Where ShareX's enum has several names for a value, the one .NET prints comes first.
const KEY_NAMES: &[(i32, &str)] = &[
    (0, "None"),
    (1, "LButton"),
    (2, "RButton"),
    (3, "Cancel"),
    (4, "MButton"),
    (5, "XButton1"),
    (6, "XButton2"),
    (8, "Back"),
    (9, "Tab"),
    (10, "LineFeed"),
    (12, "Clear"),
    (13, "Return"),
    (13, "Enter"),
    (16, "ShiftKey"),
    (17, "ControlKey"),
    (18, "Menu"),
    (19, "Pause"),
    (20, "Capital"),
    (20, "CapsLock"),
    (21, "KanaMode"),
    (21, "HangulMode"),
    (21, "HanguelMode"),
    (23, "JunjaMode"),
    (24, "FinalMode"),
    (25, "HanjaMode"),
    (25, "KanjiMode"),
    (27, "Escape"),
    (28, "IMEConvert"),
    (29, "IMENonconvert"),
    (30, "IMEAccept"),
    (30, "IMEAceept"),
    (31, "IMEModeChange"),
    (32, "Space"),
    (33, "PageUp"),
    (33, "Prior"),
    (34, "Next"),
    (34, "PageDown"),
    (35, "End"),
    (36, "Home"),
    (37, "Left"),
    (38, "Up"),
    (39, "Right"),
    (40, "Down"),
    (41, "Select"),
    (42, "Print"),
    (43, "Execute"),
    (44, "PrintScreen"),
    (44, "Snapshot"),
    (45, "Insert"),
    (46, "Delete"),
    (47, "Help"),
    (48, "D0"),
    (49, "D1"),
    (50, "D2"),
    (51, "D3"),
    (52, "D4"),
    (53, "D5"),
    (54, "D6"),
    (55, "D7"),
    (56, "D8"),
    (57, "D9"),
    (65, "A"),
    (66, "B"),
    (67, "C"),
    (68, "D"),
    (69, "E"),
    (70, "F"),
    (71, "G"),
    (72, "H"),
    (73, "I"),
    (74, "J"),
    (75, "K"),
    (76, "L"),
    (77, "M"),
    (78, "N"),
    (79, "O"),
    (80, "P"),
    (81, "Q"),
    (82, "R"),
    (83, "S"),
    (84, "T"),
    (85, "U"),
    (86, "V"),
    (87, "W"),
    (88, "X"),
    (89, "Y"),
    (90, "Z"),
    (91, "LWin"),
    (92, "RWin"),
    (93, "Apps"),
    (95, "Sleep"),
    (96, "NumPad0"),
    (97, "NumPad1"),
    (98, "NumPad2"),
    (99, "NumPad3"),
    (100, "NumPad4"),
    (101, "NumPad5"),
    (102, "NumPad6"),
    (103, "NumPad7"),
    (104, "NumPad8"),
    (105, "NumPad9"),
    (106, "Multiply"),
    (107, "Add"),
    (108, "Separator"),
    (109, "Subtract"),
    (110, "Decimal"),
    (111, "Divide"),
    (112, "F1"),
    (113, "F2"),
    (114, "F3"),
    (115, "F4"),
    (116, "F5"),
    (117, "F6"),
    (118, "F7"),
    (119, "F8"),
    (120, "F9"),
    (121, "F10"),
    (122, "F11"),
    (123, "F12"),
    (124, "F13"),
    (125, "F14"),
    (126, "F15"),
    (127, "F16"),
    (128, "F17"),
    (129, "F18"),
    (130, "F19"),
    (131, "F20"),
    (132, "F21"),
    (133, "F22"),
    (134, "F23"),
    (135, "F24"),
    (144, "NumLock"),
    (145, "Scroll"),
    (160, "LShiftKey"),
    (161, "RShiftKey"),
    (162, "LControlKey"),
    (163, "RControlKey"),
    (164, "LMenu"),
    (165, "RMenu"),
    (166, "BrowserBack"),
    (167, "BrowserForward"),
    (168, "BrowserRefresh"),
    (169, "BrowserStop"),
    (170, "BrowserSearch"),
    (171, "BrowserFavorites"),
    (172, "BrowserHome"),
    (173, "VolumeMute"),
    (174, "VolumeDown"),
    (175, "VolumeUp"),
    (176, "MediaNextTrack"),
    (177, "MediaPreviousTrack"),
    (178, "MediaStop"),
    (179, "MediaPlayPause"),
    (180, "LaunchMail"),
    (181, "SelectMedia"),
    (182, "LaunchApplication1"),
    (183, "LaunchApplication2"),
    (186, "OemSemicolon"),
    (186, "Oem1"),
    (187, "Oemplus"),
    (188, "Oemcomma"),
    (189, "OemMinus"),
    (190, "OemPeriod"),
    (191, "OemQuestion"),
    (191, "Oem2"),
    (192, "Oemtilde"),
    (192, "Oem3"),
    (219, "OemOpenBrackets"),
    (219, "Oem4"),
    (220, "OemPipe"),
    (220, "Oem5"),
    (221, "OemCloseBrackets"),
    (221, "Oem6"),
    (222, "OemQuotes"),
    (222, "Oem7"),
    (223, "Oem8"),
    (226, "OemBackslash"),
    (226, "Oem102"),
    (229, "ProcessKey"),
    (231, "Packet"),
    (246, "Attn"),
    (247, "Crsel"),
    (248, "Exsel"),
    (249, "EraseEof"),
    (250, "Play"),
    (251, "Zoom"),
    (252, "NoName"),
    (253, "Pa1"),
    (254, "OemClear"),
];

impl InputKey {
    pub const NONE: InputKey = InputKey(0);
    pub const SHIFT: i32 = 0x10000;
    pub const CONTROL: i32 = 0x20000;
    pub const ALT: i32 = 0x40000;
    pub const KEY_CODE: i32 = 0xFFFF;

    pub const PRINT_SCREEN: i32 = 44;
    pub const SHIFT_KEY: i32 = 16;
    pub const CONTROL_KEY: i32 = 17;
    pub const MENU: i32 = 18;

    pub fn new(key_code: i32, control: bool, shift: bool, alt: bool) -> Self {
        let mut v = key_code & Self::KEY_CODE;
        if control {
            v |= Self::CONTROL;
        }
        if shift {
            v |= Self::SHIFT;
        }
        if alt {
            v |= Self::ALT;
        }
        InputKey(v)
    }

    pub fn key_code(self) -> i32 {
        self.0 & Self::KEY_CODE
    }

    pub fn control(self) -> bool {
        self.0 & Self::CONTROL != 0
    }

    pub fn shift(self) -> bool {
        self.0 & Self::SHIFT != 0
    }

    pub fn alt(self) -> bool {
        self.0 & Self::ALT != 0
    }

    pub fn key_name(code: i32) -> Option<&'static str> {
        KEY_NAMES.iter().find(|(v, _)| *v == code).map(|(_, n)| *n)
    }

    pub fn key_from_name(name: &str) -> Option<i32> {
        KEY_NAMES
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(v, _)| *v)
    }

    /// The JSON form: the key name, then the modifiers in ascending order (`"PrintScreen, Control"`).
    pub fn to_names(self) -> String {
        let mut parts = Vec::new();
        let code = self.key_code();
        if code != 0 || self.0 == 0 {
            parts.push(
                Self::key_name(code)
                    .map(str::to_string)
                    .unwrap_or_else(|| code.to_string()),
            );
        }
        if self.shift() {
            parts.push("Shift".into());
        }
        if self.control() {
            parts.push("Control".into());
        }
        if self.alt() {
            parts.push("Alt".into());
        }
        parts.join(", ")
    }

    pub fn from_names(s: &str) -> Self {
        let mut v = 0;
        for part in s.split(',').map(str::trim) {
            v |= match part {
                "Shift" => Self::SHIFT,
                "Control" => Self::CONTROL,
                "Alt" => Self::ALT,
                p => Self::key_from_name(p)
                    .or_else(|| p.parse().ok())
                    .unwrap_or(0),
            };
        }
        InputKey(v)
    }
}

impl serde::Serialize for InputKey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_names())
    }
}

impl<'de> serde::Deserialize<'de> for InputKey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(s) => InputKey::from_names(&s),
            serde_json::Value::Number(n) => InputKey(n.as_i64().unwrap_or(0) as i32),
            _ => InputKey(0),
        })
    }
}

/// A hotkey (`HotkeyInfo`): the key with Ctrl/Shift/Alt flags, plus the Windows key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HotkeyInfo {
    pub hotkey: InputKey,
    pub win: bool,
}

impl HotkeyInfo {
    pub fn new(hotkey: InputKey) -> Self {
        Self { hotkey, win: false }
    }

    pub fn is_only_modifiers(&self) -> bool {
        let k = self.hotkey.key_code();
        k == InputKey::CONTROL_KEY
            || k == InputKey::SHIFT_KEY
            || k == InputKey::MENU
            || (k == 0 && self.win)
    }

    pub fn is_valid(&self) -> bool {
        self.hotkey.key_code() != 0 && !self.is_only_modifiers()
    }

    /// The text shown for the hotkey (`HotkeyInfo.ToString`): `Ctrl + Shift + Print Screen`, using `Cmd` and `Option`
    /// in place of `Win` and `Alt` on macOS (D167).
    pub fn display(&self) -> String {
        self.display_on(crate::sys::MACOS_LABELS)
    }

    fn display_on(&self, macos: bool) -> String {
        let mut text = String::new();
        let k = self.hotkey;
        if k.control() {
            text += &format!("{} + ", tr(h::HotkeyInfo_Ctrl));
        }
        if k.shift() {
            text += &format!("{} + ", tr(h::HotkeyInfo_Shift));
        }
        if k.alt() {
            let alt = if macos {
                "Option"
            } else {
                tr(h::HotkeyInfo_Alt)
            };
            text += &format!("{alt} + ");
        }
        if self.win {
            let win = if macos { "Cmd" } else { tr(h::HotkeyInfo_Win) };
            text += &format!("{win} + ");
        }
        let code = k.key_code();
        if self.is_only_modifiers() {
            text += "...";
        } else if code == 8 {
            text += tr(h::HotkeyInfo_Backspace);
        } else if code == 13 {
            text += tr(h::HotkeyInfo_Enter);
        } else if code == 20 {
            text += tr(h::HotkeyInfo_Caps_lock);
        } else if code == 34 {
            text += tr(h::HotkeyInfo_Page_down);
        } else if code == 145 {
            text += tr(h::HotkeyInfo_Scroll_lock);
        } else if (48..=57).contains(&code) {
            text += &(code - 48).to_string();
        } else if (96..=105).contains(&code) {
            text += &format!("{} {}", tr(h::HotkeyInfo_Numpad), code - 96);
        } else {
            let name = InputKey::key_name(code).unwrap_or("None");
            for (i, c) in name.chars().enumerate() {
                if i > 0 && c.is_uppercase() {
                    text.push(' ');
                }
                text.push(c);
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let k = InputKey::new(InputKey::PRINT_SCREEN, true, true, false);
        assert_eq!(k.to_names(), "PrintScreen, Shift, Control");
        assert_eq!(InputKey::from_names("PrintScreen, Shift, Control"), k);
        assert_eq!(InputKey::from_names("Snapshot, Control").key_code(), 44);
        assert_eq!(HotkeyInfo::new(k).display(), "Ctrl + Shift + Print Screen");
        assert_eq!(InputKey(0).to_names(), "None");
    }

    #[test]
    fn macos_hotkey_labels_show_cmd_and_option() {
        let cmd_w = HotkeyInfo {
            hotkey: InputKey::new(87, false, false, false),
            win: true,
        };
        assert_eq!(cmd_w.display_on(true), "Cmd + W");
        assert_eq!(cmd_w.display_on(false), "Win + W");
        assert_eq!(cmd_w.display(), cmd_w.display_on(crate::sys::MACOS_LABELS));

        let alt_print = HotkeyInfo::new(InputKey::new(InputKey::PRINT_SCREEN, false, false, true));
        assert_eq!(alt_print.display_on(true), "Option + Print Screen");
        assert_eq!(alt_print.display_on(false), "Alt + Print Screen");
        assert_eq!(
            alt_print.display(),
            alt_print.display_on(crate::sys::MACOS_LABELS)
        );

        let all = HotkeyInfo {
            hotkey: InputKey::new(65, true, true, true),
            win: true,
        };
        assert_eq!(all.display_on(true), "Ctrl + Shift + Option + Cmd + A");
        assert_eq!(all.display_on(false), "Ctrl + Shift + Alt + Win + A");

        let only_cmd = HotkeyInfo {
            hotkey: InputKey::NONE,
            win: true,
        };
        assert_eq!(only_cmd.display_on(true), "Cmd + ...");
        assert_eq!(only_cmd.display_on(false), "Win + ...");

        let only_alt = HotkeyInfo::new(InputKey::new(InputKey::MENU, false, false, true));
        assert_eq!(only_alt.display_on(true), "Option + ...");
        assert_eq!(only_alt.display_on(false), "Alt + ...");

        assert_eq!(HotkeyInfo::default().display_on(true), "None");
        assert_eq!(HotkeyInfo::default().display_on(false), "None");
    }

    #[test]
    fn hotkey_json_serialization_keeps_csharp_names_regardless_of_display_labels() {
        let info = HotkeyInfo {
            hotkey: InputKey::new(87, false, false, true),
            win: true,
        };
        let json = serde_json::to_string(&info).unwrap();
        assert_eq!(json, r#"{"Hotkey":"W, Alt","Win":true}"#);
        let parsed: HotkeyInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, info);
        assert_eq!(parsed.display_on(true), "Option + Cmd + W");
        assert_eq!(parsed.display_on(false), "Alt + Win + W");
    }
}
