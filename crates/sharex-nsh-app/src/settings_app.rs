//! Application settings page, ported from the GPUI app's `app_settings.rs` (#2009).
//!
//! The pages are tables of rows (label key, JSON path into `ApplicationConfig.json`, editor kind), the same paths
//! the GPUI page reads, so both apps share one file. The page keeps the config as a JSON document; an edit
//! changes that document and saves the one path into the config on disk, so the fields the store owns (after
//! capture, after upload, destinations) are never overwritten.

use nsh_core::prelude::*;
use serde_json::Value;
use sharex_core::{settings::ApplicationConfig, text::enum_description};
use sharex_l10n::{Key, main as m, tr};
use sharex_nsh_ui::{ShareXTheme, card, choice_chip, section_heading, setting_toggle_row};

use crate::{
    settings_task::{format_number, labelled, text_box},
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
};

type Test = fn(&Value) -> bool;

fn always(_: &Value) -> bool {
    true
}

/// The texts and values of a combo box's choices.
#[derive(Clone, Copy)]
enum Choices {
    /// A localized enum: its C# type name and the value names.
    Enum(&'static str, &'static [&'static str]),
    /// Value names with the text key of each.
    Keys(&'static [(&'static str, Key)]),
    /// The upload buffer sizes: `1 KB` to `8 MB`, stored as the power of two.
    BufferSizes,
}

#[derive(Clone, Copy)]
enum Kind {
    /// A switch; the value used while the file has none.
    Check(bool),
    /// A whole number in a range; the value used while the file has none.
    Int(i64, i64, i64),
    Text,
    /// Text that is `null` while empty (`Option<String>` settings).
    OptText,
    Combo(Choices),
}

#[derive(Clone, Copy)]
struct Row {
    label: Key,
    path: &'static str,
    kind: Kind,
    show: Test,
    /// The row can be edited only while this holds.
    gate: Test,
}

impl Row {
    const fn new(label: Key, path: &'static str, kind: Kind) -> Self {
        Self { label, path, kind, show: always, gate: always }
    }
    const fn show(mut self, show: Test) -> Self {
        self.show = show;
        self
    }
    const fn gate(mut self, gate: Test) -> Self {
        self.gate = gate;
        self
    }
}

const fn check(label: Key, path: &'static str) -> Row {
    Row::new(label, path, Kind::Check(false))
}
const fn check_on(label: Key, path: &'static str) -> Row {
    Row::new(label, path, Kind::Check(true))
}
const fn int(label: Key, path: &'static str, min: i64, max: i64, default: i64) -> Row {
    Row::new(label, path, Kind::Int(min, max, default))
}
const fn text_row(label: Key, path: &'static str) -> Row {
    Row::new(label, path, Kind::Text)
}
const fn opt_text(label: Key, path: &'static str) -> Row {
    Row::new(label, path, Kind::OptText)
}
const fn combo(label: Key, path: &'static str, choices: Choices) -> Row {
    Row::new(label, path, Kind::Combo(choices))
}

struct Card {
    title: Key,
    rows: &'static [Row],
}

struct Page {
    title: Key,
    cards: &'static [Card],
}

const SHOW_TRAY: &str = "ShowTray";
const USE_SYSTEM_THEME: &str = "ThemeOptions.UseSystemTheme";
const USE_SYSTEM_ACCENT: &str = "ThemeOptions.UseSystemAccentColor";
const THEME: &str = "ThemeOptions.Theme";
const PROXY_METHOD: &str = "ProxySettings.ProxyMethod";

fn is_on(doc: &Value, path: &str) -> bool {
    at(doc, path).as_bool().unwrap_or(false)
}

const GENERAL: &[Card] = &[
    Card {
        title: m::ApplicationSettingsWindow_Application,
        rows: &[
            check(m::ApplicationSettingsWindow_ShowTrayIcon, SHOW_TRAY),
            check(m::ApplicationSettingsWindow_MinimizeToTrayOnStart, "SilentRun").gate(|d| is_on(d, SHOW_TRAY)),
            check(m::ApplicationSettingsWindow_ShowProgressInTrayIcon, "TrayIconProgressEnabled"),
            check(m::ApplicationSettingsWindow_ShowProgressInTaskbarButton, "TaskbarProgressEnabled"),
            check(m::ApplicationSettingsWindow_UseWhiteShareXIcon, "UseWhiteShareXIcon"),
            check(m::ApplicationSettingsWindow_RememberMainWindowPosition, "RememberMainFormPosition"),
            check(m::ApplicationSettingsWindow_RememberMainWindowSize, "RememberMainFormSize"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_Updates,
        rows: &[
            check(m::ApplicationSettingsWindow_AutomaticallyCheckForUpdates, "AutoCheckUpdate"),
            combo(m::ApplicationSettingsWindow_UpdateChannelLabel, "UpdateChannel", Choices::Enum("UpdateChannel", &["Release", "PreRelease"])),
        ],
    },
];

const THEME_PAGE: &[Card] = &[
    Card {
        title: m::ApplicationSettingsWindow_ApplicationTheme,
        rows: &[
            check(m::ApplicationSettingsWindow_FollowSystemTheme, USE_SYSTEM_THEME),
            combo(
                m::ApplicationSettingsWindow_ThemeLabel,
                THEME,
                Choices::Keys(&[("Dark", m::ApplicationSettingsWindow_Dark), ("Light", m::ApplicationSettingsWindow_Light)]),
            )
            .show(|d| !is_on(d, USE_SYSTEM_THEME)),
            check(m::ApplicationSettingsWindow_FollowSystemAccentColor, USE_SYSTEM_ACCENT),
            text_row(m::ApplicationSettingsWindow_AccentColorLabel, "ThemeOptions.AccentColorHex").show(|d| !is_on(d, USE_SYSTEM_ACCENT)),
            check(m::ApplicationSettingsWindow_AlwaysExpandScrollBars, "ThemeOptions.AlwaysExpandScrollBars"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_Icons,
        rows: &[combo(
            m::ApplicationSettingsWindow_IconPackLabel,
            "ThemeOptions.IconPack",
            Choices::Keys(&[("Modern", m::ApplicationSettingsWindow_IconPackModern), ("Legacy", m::ApplicationSettingsWindow_IconPackLegacy)]),
        )],
    },
];

const PATHS: &[Card] = &[Card {
    title: m::ApplicationSettingsWindow_ScreenshotsFolder,
    rows: &[
        check(m::ApplicationSettingsWindow_UseCustomScreenshotsFolder, "UseCustomScreenshotsPath"),
        text_row(m::ApplicationSettingsWindow_ChooseScreenshotsFolderPath, "CustomScreenshotsPath"),
        text_row(m::ApplicationSettingsWindow_SubFolderPatternLabel, "SaveImageSubFolderPattern"),
        text_row(m::ApplicationSettingsWindow_SubFolderPatternForWindowLabel, "SaveImageSubFolderPatternWindow"),
    ],
}];

const UPLOAD: &[Card] = &[Card {
    title: m::ApplicationSettingsWindow_Upload,
    rows: &[
        int(m::ApplicationSettingsWindow_SimultaneousUploadLimitLabel, "UploadLimit", 0, 25, 0),
        combo(m::ApplicationSettingsWindow_BufferSizeLabel, "BufferSizePower", Choices::BufferSizes),
        int(m::ApplicationSettingsWindow_NumberOfTimesToRetryIfUploadFailsLabel, "MaxUploadFailRetry", 0, 5, 1),
    ],
}];

const HISTORY: &[Card] = &[
    Card {
        title: m::ApplicationSettingsWindow_History,
        rows: &[
            check(m::ApplicationSettingsWindow_SaveTasksToHistory, "HistorySaveTasks"),
            check(m::ApplicationSettingsWindow_OnlySaveIfUrlIsNotEmpty, "HistoryCheckURL"),
            check(m::ApplicationSettingsWindow_SaveOCRTextToHistory, "HistorySaveOCRText"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_RecentTasks,
        rows: &[
            check(m::ApplicationSettingsWindow_SaveRecentTasks, "RecentTasksSave"),
            int(m::ApplicationSettingsWindow_MaximumNumberOfTasksToSaveLabel, "RecentTasksMaxCount", 1, 10000, 10),
            check(m::ApplicationSettingsWindow_ShowRecentTasksInMainWindowOnStartup, "RecentTasksShowInMainWindow"),
            check(m::ApplicationSettingsWindow_ShowRecentTasksInTrayMenu, "RecentTasksShowInTrayMenu"),
            check(m::ApplicationSettingsWindow_InTrayMenuShowMostRecentTasksFirst, "RecentTasksTrayMenuMostRecentFirst"),
        ],
    },
];

const PROXY: &[Card] = &[Card {
    title: m::ApplicationSettingsWindow_Proxy,
    rows: &[
        combo(m::ApplicationSettingsWindow_ProxyConfigurationLabel, PROXY_METHOD, Choices::Enum("ProxyMethod", &["None", "Manual", "Automatic"])),
        text_row(m::ApplicationSettingsWindow_UsernameLabel, "ProxySettings.Username"),
        text_row(m::ApplicationSettingsWindow_HostLabel, "ProxySettings.Host"),
        int(m::ApplicationSettingsWindow_PortLabel, "ProxySettings.Port", 0, 65535, 0),
    ],
}];

const ADVANCED: &[Card] = &[
    Card {
        title: m::ApplicationSettingsWindow_AdvancedApplication,
        rows: &[
            check(m::ApplicationSettingsWindow_BinaryUnits, "BinaryUnits"),
            check(m::ApplicationSettingsWindow_ShowMostRecentTaskFirst, "ShowMostRecentTaskFirst"),
            check(m::ApplicationSettingsWindow_WorkflowsOnlyShowEdited, "WorkflowsOnlyShowEdited"),
            check(m::ApplicationSettingsWindow_TrayAutoExpandCaptureMenu, "TrayAutoExpandCaptureMenu"),
            check(m::ApplicationSettingsWindow_ShowFileDeleteConfirmation, "ShowFileDeleteConfirmation"),
            opt_text(m::ApplicationSettingsWindow_BrowserPath, "BrowserPath"),
            check(m::ApplicationSettingsWindow_SaveSettingsAfterTaskCompleted, "SaveSettingsAfterTaskCompleted"),
            check(m::ApplicationSettingsWindow_DevMode, "DevMode"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_AdvancedHotkeys,
        rows: &[
            check(m::ApplicationSettingsWindow_DisableHotkeys, "DisableHotkeys"),
            check(m::ApplicationSettingsWindow_DisableHotkeysOnFullscreen, "DisableHotkeysOnFullscreen"),
            int(m::ApplicationSettingsWindow_HotkeyRepeatLimit, "HotkeyRepeatLimit", 200, i32::MAX as i64, 500),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_AdvancedClipboard,
        rows: &[
            check(m::ApplicationSettingsWindow_ShowClipboardContentViewer, "ShowClipboardContentViewer"),
            check_on(m::ApplicationSettingsWindow_DefaultClipboardCopyImageFillBackground, "DefaultClipboardCopyImageFillBackground"),
            check(m::ApplicationSettingsWindow_UseAlternativeClipboardCopyImage, "UseAlternativeClipboardCopyImage"),
            check(m::ApplicationSettingsWindow_UseAlternativeClipboardGetImage, "UseAlternativeClipboardGetImage"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_AdvancedImage,
        rows: &[
            check_on(m::ApplicationSettingsWindow_RotateImageByExifOrientationData, "RotateImageByExifOrientationData"),
            check(m::ApplicationSettingsWindow_PNGStripColorSpaceInformation, "PNGStripColorSpaceInformation"),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_AdvancedUpload,
        rows: &[
            check(m::ApplicationSettingsWindow_DisableUpload, "DisableUpload"),
            check_on(m::ApplicationSettingsWindow_URLEncodeIgnoreEmoji, "URLEncodeIgnoreEmoji"),
            check(m::ApplicationSettingsWindow_ShowMultiUploadWarning, "ShowMultiUploadWarning"),
            int(m::ApplicationSettingsWindow_ShowLargeFileSizeWarning, "ShowLargeFileSizeWarning", 0, i32::MAX as i64, 100),
        ],
    },
    Card {
        title: m::ApplicationSettingsWindow_AdvancedPaths,
        rows: &[
            check(m::ApplicationSettingsWindow_UseMachineSpecificUploadersConfig, "UseMachineSpecificUploadersConfig"),
            opt_text(m::ApplicationSettingsWindow_CustomUploadersConfigPath, "CustomUploadersConfigPath"),
            opt_text(m::ApplicationSettingsWindow_CustomHotkeysConfigPath, "CustomHotkeysConfigPath"),
        ],
    },
];

const PAGES: &[Page] = &[
    Page { title: m::ApplicationSettingsWindow_General, cards: GENERAL },
    Page { title: m::ApplicationSettingsWindow_Theme, cards: THEME_PAGE },
    Page { title: m::ApplicationSettingsWindow_Paths, cards: PATHS },
    Page { title: m::ApplicationSettingsWindow_Upload, cards: UPLOAD },
    Page { title: m::ApplicationSettingsWindow_History, cards: HISTORY },
    Page { title: m::ApplicationSettingsWindow_Proxy, cards: PROXY },
    Page { title: m::ApplicationSettingsWindow_Advanced, cards: ADVANCED },
];

/// The value at a dotted path, or `null`.
fn at(doc: &Value, path: &str) -> Value {
    path.split('.').try_fold(doc, |v, key| v.get(key)).cloned().unwrap_or(Value::Null)
}

/// Sets the value at a dotted path, making the objects on the way.
fn set_at(doc: &mut Value, path: &str, value: Value) {
    let mut node = doc;
    for key in path.split('.') {
        if !node.is_object() {
            *node = Value::Object(Default::default());
        }
        node = node.as_object_mut().expect("object").entry(key.to_owned()).or_insert(Value::Null);
    }
    *node = value;
}

/// Saves one setting into `ApplicationConfig.json`. A value the config does not accept is dropped.
fn persist(path: &'static str, value: Value) {
    update_app_config(move |cfg| {
        let Ok(mut doc) = serde_json::to_value(&*cfg) else { return };
        set_at(&mut doc, path, value);
        if let Ok(next) = serde_json::from_value::<ApplicationConfig>(doc) {
            *cfg = next;
        }
    });
}

#[derive(Clone, Copy)]
struct Ctx {
    t: ShareXTheme,
    doc: Signal<Value>,
}

impl Ctx {
    /// The setting as the page shows it: the theme is the shell's own switch.
    fn value(self, path: &str) -> Value {
        if path == THEME {
            return Value::String(if self.t.dark.get() { "Dark" } else { "Light" }.to_owned());
        }
        self.doc.with(|d| at(d, path))
    }

    fn test(self, test: Test) -> bool {
        self.doc.with(|d| test(d))
    }

    fn write(self, path: &'static str, value: Value) {
        if path == THEME {
            self.t.dark.set(value.as_str() == Some("Dark"));
        }
        self.doc.update(|d| set_at(d, path, value.clone()));
        persist(path, value);
    }
}

/// A choice's stored value.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    Name(&'static str),
    Num(i64),
}

impl Pick {
    fn value(self) -> Value {
        match self {
            Pick::Name(n) => Value::String(n.to_owned()),
            Pick::Num(n) => Value::from(n),
        }
    }

    fn is(self, v: &Value) -> bool {
        match self {
            Pick::Name(n) => v.as_str() == Some(n),
            Pick::Num(n) => v.as_i64() == Some(n),
        }
    }
}

/// The text and value of each choice.
fn choice_list(choices: Choices, binary: bool) -> Vec<(String, Pick)> {
    match choices {
        Choices::Enum(ty, names) => names.iter().map(|n| (enum_description(ty, n).to_owned(), Pick::Name(n))).collect(),
        Choices::Keys(keys) => keys.iter().map(|(n, k)| (tr(*k).to_owned(), Pick::Name(n))).collect(),
        Choices::BufferSizes => (0..14).map(|power| (size_string((1u64 << power) * 1024, binary), Pick::Num(power))).collect(),
    }
}

/// `ToSizeString` with decimal (1000) or binary (1024) units.
fn size_string(bytes: u64, binary: bool) -> String {
    let base = if binary { 1024.0 } else { 1000.0 };
    let units = if binary { ["B", "KiB", "MiB", "GiB", "TiB"] } else { ["B", "KB", "MB", "GB", "TB"] };
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= base && u < units.len() - 1 {
        v /= base;
        u += 1;
    }
    format!("{} {}", v.round(), units[u])
}

fn row_view(p: Ctx, row: Row) -> View {
    let (t, path) = (p.t, row.path);
    let ok = move || p.test(row.gate);
    let body: View = match row.kind {
        Kind::Check(default) => view().child(setting_toggle_row(
            t,
            tr(row.label),
            move || p.value(path).as_bool().unwrap_or(default),
            move |v| {
                if ok() {
                    p.write(path, Value::Bool(v));
                }
            },
        )),
        Kind::Text | Kind::OptText => {
            let optional = matches!(row.kind, Kind::OptText);
            let control = text_box(
                t,
                None,
                move || p.value(path).as_str().unwrap_or_default().to_owned(),
                move |v| {
                    if ok() {
                        p.write(path, if optional && v.is_empty() { Value::Null } else { Value::String(v) });
                    }
                },
            );
            view().child(labelled(t, Some(row.label), control))
        }
        Kind::Int(min, max, default) => {
            // What was typed stays as typed; only a parsable number is stored.
            let draft = signal(format_number(p.value(path).as_i64().unwrap_or(default) as f64));
            let control = text_box(t, Some(120.0), move || draft.get(), move |v| {
                draft.set(v.clone());
                if !ok() {
                    return;
                }
                if let Ok(n) = v.trim().parse::<f64>() {
                    p.write(path, Value::from((n.trunc() as i64).clamp(min, max)));
                }
            });
            view().child(labelled(t, Some(row.label), control))
        }
        Kind::Combo(choices) => {
            let binary = p.doc.with(|d| is_on(d, "BinaryUnits"));
            let mut group = view().flex_row().flex_wrap().gap_1().justify_end();
            for (label, pick) in choice_list(choices, binary) {
                group = group.child(choice_chip(t, label, move || pick.is(&p.value(path)), move || {
                    if ok() {
                        p.write(path, pick.value());
                    }
                }));
            }
            view().child(labelled(t, Some(row.label), group))
        }
    };
    body.opacity(move || if ok() { 1.0_f32 } else { 0.45_f32 })
}

fn card_view(p: Ctx, c: &'static Card) -> View {
    let mut body = card(p.t).child(section_heading(p.t, tr(c.title)));
    for row in c.rows {
        let row = *row;
        body = body.child(when(move || p.test(row.show), move || row_view(p, row)));
    }
    body
}

/// Application settings page: the pages of the GPUI window as tabs.
pub(crate) fn app_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let doc = signal(serde_json::to_value(load_app_config()).unwrap_or(Value::Null));
    let p = Ctx { t, doc };
    let tab = signal(0usize);

    let mut chips = view().flex_row().flex_wrap().gap_1();
    for (i, page) in PAGES.iter().enumerate() {
        chips = chips.child(choice_chip(t, tr(page.title), move || tab.get() == i, move || tab.set(i)));
    }

    let mut pages = view().gap_4();
    for (i, page) in PAGES.iter().enumerate() {
        pages = pages.child(when(move || tab.get() == i, move || {
            let mut body = view().gap_4();
            for c in page.cards {
                body = body.child(card_view(p, c));
            }
            body
        }));
    }

    scroll().flex_1().child(view().gap_4().child(section_heading(t, tr(m::MainMenuBuilder_ApplicationSettings))).child(chips).child(pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> impl Iterator<Item = &'static Row> {
        PAGES.iter().flat_map(|p| p.cards.iter()).flat_map(|c| c.rows.iter())
    }

    /// A mistyped path or a value the config rejects would save nothing: every row must write a value that the
    /// config keeps and reads back from the same path.
    #[test]
    fn every_row_saves_a_value_the_config_keeps() {
        for row in rows() {
            let probes: Vec<Value> = match row.kind {
                Kind::Check(_) => vec![Value::Bool(true), Value::Bool(false)],
                Kind::Int(min, max, _) => vec![Value::from(min), Value::from(max)],
                Kind::Text | Kind::OptText => vec![Value::String("x".into())],
                Kind::Combo(choices) => choice_list(choices, false).into_iter().map(|(_, v)| v.value()).collect(),
            };
            for probe in probes {
                let mut doc = serde_json::to_value(ApplicationConfig::default()).unwrap();
                set_at(&mut doc, row.path, probe.clone());
                let config: ApplicationConfig = serde_json::from_value(doc).unwrap_or_else(|e| panic!("{} {probe}: {e}", row.path));
                let back = at(&serde_json::to_value(config).unwrap(), row.path);
                assert_eq!(back, probe, "{} did not keep {probe}", row.path);
            }
        }
    }

    /// A setting the config models always has a value of the row's type; the row's own default is for the
    /// settings the config keeps in its `other` map, which are missing until first set.
    #[test]
    fn a_modelled_setting_has_the_type_and_range_of_its_row() {
        let doc = serde_json::to_value(ApplicationConfig::default()).unwrap();
        for row in rows() {
            let v = at(&doc, row.path);
            match row.kind {
                Kind::Check(_) if !v.is_null() => assert!(v.is_boolean(), "{}", row.path),
                Kind::Int(min, max, _) if !v.is_null() => {
                    let n = v.as_i64().unwrap_or_else(|| panic!("{} is not a whole number", row.path));
                    assert!((min..=max).contains(&n), "{} is {n}", row.path);
                }
                Kind::Text if !v.is_null() => assert!(v.is_string(), "{}", row.path),
                _ => {}
            }
        }
    }
}
