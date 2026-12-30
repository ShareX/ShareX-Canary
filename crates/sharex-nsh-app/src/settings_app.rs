//! Application settings page, ported from the GPUI app's `app_settings.rs` (#2009).
//!
//! The pages are tables of rows (label key, JSON path into `ApplicationConfig.json`, editor kind), the same paths
//! the GPUI page reads, so both apps share one file. The page keeps the config as a JSON document; an edit
//! changes that document and saves the one path into the config on disk, so the fields the store owns (after
//! capture, after upload, destinations) are never overwritten.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use nsh_base::{button, input};
use nsh_core::{geometry::px, prelude::*};
use serde_json::Value;
use sharex_core::{
    HotkeyType, SupportedLanguage, settings::ApplicationConfig, text::enum_description,
};
use sharex_icons::app as i;
use sharex_l10n::{Key, helpers as h, main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, color_picker_panel,
    dropdown, nav_item, section_heading, setting_slider, setting_toggle_row,
    settings_search_placeholder,
};
use sharex_theme::density::{
    COMPACT_SPACING, DEFAULT_SPACING, MAXIMUM_SPACING, SPACING_STEP, Spacing, SpacingArea,
    snap_spacing,
};

use crate::{
    settings_task::{
        Codes, code_button, code_panel, format_number, hint_text, labelled, text_box, text_box_with,
    },
    store::AppStore,
    store_settings::{headless, load_app_config, update_app_config},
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
    /// Choices made from the current value (the tray click jobs keep the one set even when not offered).
    Fn(fn(&Value) -> Vec<(String, &'static str)>),
}

/// `Automatic` and the languages, each in its own words (`LanguageOption`).
fn languages(_: &Value) -> Vec<(String, &'static str)> {
    SupportedLanguage::ALL
        .iter()
        .enumerate()
        .map(|(n, l)| {
            (
                if n == 0 {
                    enum_description("SupportedLanguage", "Automatic").to_owned()
                } else {
                    LANGUAGE_NAMES[n].to_owned()
                },
                l.name(),
            )
        })
        .collect()
}

/// The jobs a tray click offers: those that run here, and the one set now, so a job set elsewhere still shows.
fn tray_jobs(current: &Value) -> Vec<(String, &'static str)> {
    let now = current.as_str().and_then(HotkeyType::from_name);
    HotkeyType::ALL
        .iter()
        .copied()
        .filter(|j| crate::settings_hotkeys::job_offered(*j) || Some(*j) == now)
        .map(|j| {
            (
                sharex_core::text::hotkey_type_description(j).to_owned(),
                j.name(),
            )
        })
        .collect()
}

/// `LanguageNames` of the GPUI window: each language in its own words, `Automatic` first.
const LANGUAGE_NAMES: [&str; 30] = [
    "",
    "العربية (Arabic)",
    "Čeština (Czech)",
    "Dansk (Danish)",
    "Nederlands (Dutch)",
    "English",
    "Français (French)",
    "Deutsch (German)",
    "עִברִית (Hebrew)",
    "हिन्दी (Hindi)",
    "Magyar (Hungarian)",
    "Bahasa Indonesia (Indonesian)",
    "Italiano (Italian)",
    "日本語 (Japanese)",
    "한국어 (Korean)",
    "Español mexicano (Mexican Spanish)",
    "فارسی (Persian)",
    "Polski (Polish)",
    "Português (Portuguese)",
    "Português-Brasil (Portuguese-Brazil)",
    "Română (Romanian)",
    "Русский (Russian)",
    "简体中文 (Simplified Chinese)",
    "Español (Spanish)",
    "Svenska (Swedish)",
    "ไทย (Thai)",
    "繁體中文 (Traditional Chinese)",
    "Türkçe (Turkish)",
    "Українська (Ukrainian)",
    "Tiếng Việt (Vietnamese)",
];

/// The RESX culture of a language (`LanguageHelper.GetCultureName`); `Automatic` is the system's.
fn language_code(name: &str) -> String {
    match name {
        "Arabic" => "ar-YE",
        "Czech" => "cs",
        "Danish" => "da",
        "Dutch" => "nl-NL",
        "English" => "en",
        "French" => "fr",
        "German" => "de",
        "Hebrew" => "he-IL",
        "Hindi" => "hi",
        "Hungarian" => "hu",
        "Indonesian" => "id-ID",
        "Italian" => "it-IT",
        "Japanese" => "ja-JP",
        "Korean" => "ko-KR",
        "MexicanSpanish" => "es-MX",
        "Persian" => "fa-IR",
        "Polish" => "pl",
        "Portuguese" => "pt-PT",
        "PortugueseBrazil" => "pt-BR",
        "Romanian" => "ro",
        "Russian" => "ru",
        "SimplifiedChinese" => "zh-CN",
        "Spanish" => "es",
        "Swedish" => "sv",
        "Thai" => "th",
        "TraditionalChinese" => "zh-TW",
        "Turkish" => "tr",
        "Ukrainian" => "uk",
        "Vietnamese" => "vi-VN",
        _ => return system_language(),
    }
    .to_owned()
}

/// The language of the messages locale: `LC_ALL`, `LC_MESSAGES`, then `LANG`, without the codeset and modifier; `C`,
/// `POSIX` or nothing is English.
fn system_language() -> String {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let raw = var("LC_ALL")
        .or_else(|| var("LC_MESSAGES"))
        .or_else(|| var("LANG"))
        .unwrap_or_default();
    let base = raw
        .split(['.', '@'])
        .next()
        .unwrap_or_default()
        .replace('_', "-");
    if base.is_empty() || base == "C" || base == "POSIX" {
        "en".to_owned()
    } else {
        base
    }
}

/// `ApplyLanguage`: the texts built from now on are in the language chosen, and what shows texts is built again.
/// Headless, `Automatic` is skipped so that the texts are the test's English; a named language is applied.
fn apply_language(t: ShareXTheme, name: &str) {
    if !headless() || name != "Automatic" {
        sharex_l10n::set_language(&language_code(name));
    }
    t.language.update(|n| *n += 1);
}

/// What a button's row opens or does.
#[derive(Clone, Copy)]
enum Kind {
    Check(bool),
    /// A check that shows the opposite of a stored flag ("Don't show the Windows print dialog" over `ShowPrintDialog`).
    NotCheck(bool),
    Int(i64, i64, i64),
    Text,
    /// Text that is `null` while empty (`Option<String>` settings).
    OptText,
    /// A text box that shows bullets (`PasswordChar`).
    Password,
    Combo(Choices),
    Dropdown(Choices),
    /// A text box with a Browse button that picks a folder, titled with the key.
    Folder(Key),
    /// A text box with the filename code menu, leaving out these patterns.
    Pattern(&'static [&'static str]),
    /// The personal folder: its own file (`PersonalPath.cfg`), a preview of the folder and a note.
    PersonalFolder,
    /// The previewed screenshots folder with an Open button.
    ScreenshotsPreview,
    /// The thumbnail width and height, with Reset.
    ThumbnailSize,
    /// An accent color: its hex text and a swatch with a visual picker.
    Accent,
    /// Spacing sliders, Compact mode, Reset and live preview (`app_settings/spacing.rs`).
    Spacing,
    /// Export, import and reset settings (`app_settings/backup.rs`).
    Backup,
    /// Opens the Image print settings dialog (`ApplicationSettingsWindow_ImagePrintSettings`).
    PrintSettings,
    /// Opens the Quick task menu editor dialog (`ApplicationSettingsWindow_EditQuickTaskMenu`).
    QuickTaskMenuEditor,
}

#[derive(Clone, Copy)]
struct Row {
    label: Key,
    path: &'static str,
    kind: Kind,
    show: Test,
    /// The row can be edited only while this holds.
    gate: Test,
    /// A note after a number box (`ZeroDisablesTheLimit`).
    suffix: Option<Key>,
}

impl Row {
    const fn new(label: Key, path: &'static str, kind: Kind) -> Self {
        Self {
            label,
            path,
            kind,
            show: always,
            gate: always,
            suffix: None,
        }
    }
    const fn show(mut self, show: Test) -> Self {
        self.show = show;
        self
    }
    const fn gate(mut self, gate: Test) -> Self {
        self.gate = gate;
        self
    }
    const fn suffix(mut self, suffix: Key) -> Self {
        self.suffix = Some(suffix);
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
const fn dropdown_row(label: Key, path: &'static str, choices: Choices) -> Row {
    Row::new(label, path, Kind::Dropdown(choices))
}
const fn enum_combo(
    label: Key,
    path: &'static str,
    ty: &'static str,
    names: &'static [&'static str],
) -> Row {
    Row::new(label, path, Kind::Combo(Choices::Enum(ty, names)))
}
const fn enum_dropdown(
    label: Key,
    path: &'static str,
    ty: &'static str,
    names: &'static [&'static str],
) -> Row {
    Row::new(label, path, Kind::Dropdown(Choices::Enum(ty, names)))
}

struct Card {
    title: Option<Key>,
    rows: &'static [Row],
    /// Shown only while the update check is allowed (`UpdatesVisible`).
    update_check: bool,
}

const fn titled(title: Key, rows: &'static [Row]) -> Card {
    Card {
        title: Some(title),
        rows,
        update_check: false,
    }
}
const fn untitled(rows: &'static [Row]) -> Card {
    Card {
        title: None,
        rows,
        update_check: false,
    }
}

enum PageBody {
    Cards(&'static [Card]),
    Integration,
    ClipboardFormats,
}

struct Page {
    title: Key,
    icon: &'static str,
    body: PageBody,
}

const SHOW_TRAY: &str = "ShowTray";
const USE_SYSTEM_THEME: &str = "ThemeOptions.UseSystemTheme";
const USE_SYSTEM_ACCENT: &str = "ThemeOptions.UseSystemAccentColor";
const THEME: &str = "ThemeOptions.Theme";
const ACCENT: &str = "ThemeOptions.AccentColorHex";
const LANGUAGE: &str = "Language";
const PROXY_METHOD: &str = "ProxySettings.ProxyMethod";
const SHOW_PRINT_DIALOG: &str = "PrintSettings.ShowPrintDialog";
const THUMBNAIL_SIZE: &str = "ThumbnailSize";

fn is_on(doc: &Value, path: &str) -> bool {
    at(doc, path).as_bool().unwrap_or(false)
}

/// The Windows print dialog is shown unless the setting says otherwise (`ShowPrintDialog` defaults to true).
fn print_dialog_skipped(doc: &Value) -> bool {
    !at(doc, SHOW_PRINT_DIALOG).as_bool().unwrap_or(true)
}

const GENERAL: &[Card] = &[
    titled(
        m::ApplicationSettingsWindow_Application,
        &[
            dropdown_row(
                m::ApplicationSettingsWindow_LanguageLabel,
                LANGUAGE,
                Choices::Fn(languages),
            ),
            check(m::ApplicationSettingsWindow_ShowTrayIcon, SHOW_TRAY),
            check(
                m::ApplicationSettingsWindow_MinimizeToTrayOnStart,
                "SilentRun",
            )
            .gate(|d| is_on(d, SHOW_TRAY)),
            check(
                m::ApplicationSettingsWindow_ShowProgressInTrayIcon,
                "TrayIconProgressEnabled",
            ),
            check(
                m::ApplicationSettingsWindow_ShowProgressInTaskbarButton,
                "TaskbarProgressEnabled",
            ),
            check(
                m::ApplicationSettingsWindow_UseWhiteShareXIcon,
                "UseWhiteShareXIcon",
            ),
            check(
                m::ApplicationSettingsWindow_RememberMainWindowPosition,
                "RememberMainFormPosition",
            ),
            check(
                m::ApplicationSettingsWindow_RememberMainWindowSize,
                "RememberMainFormSize",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_TrayActions,
        &[
            dropdown_row(
                m::ApplicationSettingsWindow_OnTrayIconDoubleLeftClickLabel,
                "TrayLeftDoubleClickAction",
                Choices::Fn(tray_jobs),
            ),
            dropdown_row(
                m::ApplicationSettingsWindow_OnTrayIconLeftClickLabel,
                "TrayLeftClickAction",
                Choices::Fn(tray_jobs),
            ),
            dropdown_row(
                m::ApplicationSettingsWindow_OnTrayIconMiddleClickLabel,
                "TrayMiddleClickAction",
                Choices::Fn(tray_jobs),
            ),
            Row::new(
                m::ApplicationSettingsWindow_EditQuickTaskMenu,
                "",
                Kind::QuickTaskMenuEditor,
            ),
        ],
    ),
    Card {
        title: Some(m::ApplicationSettingsWindow_Updates),
        rows: &[
            check(
                m::ApplicationSettingsWindow_AutomaticallyCheckForUpdates,
                "AutoCheckUpdate",
            ),
            enum_dropdown(
                m::ApplicationSettingsWindow_UpdateChannelLabel,
                "UpdateChannel",
                "UpdateChannel",
                &["Release", "PreRelease"],
            ),
        ],
        update_check: true,
    },
];

const THEME_PAGE: &[Card] = &[
    titled(
        m::ApplicationSettingsWindow_ApplicationTheme,
        &[
            check(
                m::ApplicationSettingsWindow_FollowSystemTheme,
                USE_SYSTEM_THEME,
            ),
            combo(
                m::ApplicationSettingsWindow_ThemeLabel,
                THEME,
                Choices::Keys(&[
                    ("Dark", m::ApplicationSettingsWindow_Dark),
                    ("Light", m::ApplicationSettingsWindow_Light),
                ]),
            )
            .show(|d| !is_on(d, USE_SYSTEM_THEME)),
            check(
                m::ApplicationSettingsWindow_FollowSystemAccentColor,
                USE_SYSTEM_ACCENT,
            ),
            Row::new(
                m::ApplicationSettingsWindow_AccentColorLabel,
                ACCENT,
                Kind::Accent,
            )
            .show(|d| !is_on(d, USE_SYSTEM_ACCENT)),
            check(
                m::ApplicationSettingsWindow_AlwaysExpandScrollBars,
                "ThemeOptions.AlwaysExpandScrollBars",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_Icons,
        &[combo(
            m::ApplicationSettingsWindow_IconPackLabel,
            "ThemeOptions.IconPack",
            Choices::Keys(&[
                ("Modern", m::ApplicationSettingsWindow_IconPackModern),
                ("Legacy", m::ApplicationSettingsWindow_IconPackLegacy),
            ]),
        )],
    ),
    titled(
        m::ApplicationSettingsWindow_Spacing,
        &[Row::new(
            m::ApplicationSettingsWindow_Spacing,
            "",
            Kind::Spacing,
        )],
    ),
];

const PATHS: &[Card] = &[
    titled(
        m::ApplicationSettingsWindow_ShareXPersonalFolder,
        &[Row::new(
            m::ApplicationSettingsWindow_ShareXPersonalFolder,
            "",
            Kind::PersonalFolder,
        )],
    ),
    titled(
        m::ApplicationSettingsWindow_ScreenshotsFolder,
        &[
            check(
                m::ApplicationSettingsWindow_UseCustomScreenshotsFolder,
                "UseCustomScreenshotsPath",
            ),
            Row::new(
                m::ApplicationSettingsWindow_ChooseScreenshotsFolderPath,
                "CustomScreenshotsPath",
                Kind::Folder(m::ApplicationSettingsWindow_ChooseScreenshotsFolderPath),
            ),
            Row::new(
                m::ApplicationSettingsWindow_SubFolderPatternLabel,
                "SaveImageSubFolderPattern",
                Kind::Pattern(&["%t", "%pn", "%i", "%width", "%height", "%n"]),
            ),
            Row::new(
                m::ApplicationSettingsWindow_SubFolderPatternForWindowLabel,
                "SaveImageSubFolderPatternWindow",
                Kind::Pattern(&["%i", "%n"]),
            ),
            Row::new(
                m::ApplicationSettingsWindow_ScreenshotsFolder,
                "",
                Kind::ScreenshotsPreview,
            ),
        ],
    ),
];

const SETTINGS: &[Card] = &[
    untitled(&[Row::new(
        m::ApplicationSettingsWindow_ExportAndImport,
        "",
        Kind::Backup,
    )]),
    titled(
        m::ApplicationSettingsWindow_AutomaticCleanup,
        &[
            check(
                m::ApplicationSettingsWindow_AutomaticallyCleanupOldBackupFiles,
                "AutoCleanupBackupFiles",
            ),
            check(
                m::ApplicationSettingsWindow_AutomaticallyCleanupOldLogFiles,
                "AutoCleanupLogFiles",
            ),
            int(
                m::ApplicationSettingsWindow_NumberOfFilesToKeepLabel,
                "CleanupKeepFileCount",
                1,
                10000,
                10,
            ),
        ],
    ),
];

const MAIN_WINDOW: &[Card] = &[
    untitled(&[
        enum_combo(
            m::ApplicationSettingsWindow_TaskViewModeLabel,
            "TaskViewMode",
            "TaskViewMode",
            &["ListView", "ThumbnailView"],
        ),
        check_on(m::ApplicationSettingsWindow_ShowTaskBar, "ShowTaskBar"),
    ]),
    titled(
        m::ApplicationSettingsWindow_ListView,
        &[
            check_on(m::ApplicationSettingsWindow_ShowColumns, "ShowColumns"),
            enum_dropdown(
                m::ApplicationSettingsWindow_ImagePreviewLabel,
                "ImagePreview",
                "ImagePreviewVisibility",
                &["Show", "Hide", "Automatic"],
            ),
            enum_dropdown(
                m::ApplicationSettingsWindow_ImagePreviewLocationLabel,
                "ImagePreviewLocation",
                "ImagePreviewLocation",
                &["Side", "Bottom"],
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_ThumbnailView,
        &[
            check_on(m::ApplicationSettingsWindow_ShowTitle, "ShowThumbnailTitle"),
            enum_dropdown(
                m::ApplicationSettingsWindow_TitleLocationLabel,
                "ThumbnailTitleLocation",
                "ThumbnailTitleLocation",
                &["Top", "Bottom"],
            ),
            Row::new(
                m::ApplicationSettingsWindow_ThumbnailSizeLabel,
                THUMBNAIL_SIZE,
                Kind::ThumbnailSize,
            ),
            enum_dropdown(
                m::ApplicationSettingsWindow_ThumbnailClickActionLabel,
                "ThumbnailClickAction",
                "ThumbnailViewClickAction",
                &[
                    "Default",
                    "Select",
                    "OpenImageViewer",
                    "OpenFile",
                    "OpenFolder",
                    "OpenURL",
                    "EditImage",
                ],
            ),
        ],
    ),
];

const UPLOAD: &[Card] = &[untitled(&[
    int(
        m::ApplicationSettingsWindow_SimultaneousUploadLimitLabel,
        "UploadLimit",
        0,
        25,
        0,
    )
    .suffix(m::ApplicationSettingsWindow_ZeroDisablesTheLimit),
    dropdown_row(
        m::ApplicationSettingsWindow_BufferSizeLabel,
        "BufferSizePower",
        Choices::BufferSizes,
    ),
    int(
        m::ApplicationSettingsWindow_NumberOfTimesToRetryIfUploadFailsLabel,
        "MaxUploadFailRetry",
        0,
        5,
        1,
    ),
])];

const HISTORY: &[Card] = &[
    titled(
        m::ApplicationSettingsWindow_History,
        &[
            check(
                m::ApplicationSettingsWindow_SaveTasksToHistory,
                "HistorySaveTasks",
            ),
            check(
                m::ApplicationSettingsWindow_OnlySaveIfUrlIsNotEmpty,
                "HistoryCheckURL",
            ),
            check(
                m::ApplicationSettingsWindow_SaveOCRTextToHistory,
                "HistorySaveOCRText",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_RecentTasks,
        &[
            check(
                m::ApplicationSettingsWindow_SaveRecentTasks,
                "RecentTasksSave",
            ),
            int(
                m::ApplicationSettingsWindow_MaximumNumberOfTasksToSaveLabel,
                "RecentTasksMaxCount",
                1,
                10000,
                10,
            ),
            check(
                m::ApplicationSettingsWindow_ShowRecentTasksInMainWindowOnStartup,
                "RecentTasksShowInMainWindow",
            ),
            check(
                m::ApplicationSettingsWindow_ShowRecentTasksInTrayMenu,
                "RecentTasksShowInTrayMenu",
            ),
            check(
                m::ApplicationSettingsWindow_InTrayMenuShowMostRecentTasksFirst,
                "RecentTasksTrayMenuMostRecentFirst",
            ),
        ],
    ),
];

const PRINT: &[Card] = &[untitled(&[
    check(
        m::ApplicationSettingsWindow_DontShowImagePrintSettingsDialog,
        "DontShowPrintSettingsDialog",
    ),
    Row::new(
        m::ApplicationSettingsWindow_ImagePrintSettings,
        "",
        Kind::PrintSettings,
    ),
    Row::new(
        m::ApplicationSettingsWindow_DontShowWindowsPrintDialog,
        SHOW_PRINT_DIALOG,
        Kind::NotCheck(true),
    ),
    opt_text(
        m::ApplicationSettingsWindow_DefaultPrinterOverrideLabel,
        "PrintSettings.DefaultPrinterOverride",
    )
    .show(print_dialog_skipped),
])];

const PROXY: &[Card] = &[untitled(&[
    enum_dropdown(
        m::ApplicationSettingsWindow_ProxyConfigurationLabel,
        PROXY_METHOD,
        "ProxyMethod",
        &["None", "Manual", "Automatic"],
    ),
    text_row(
        m::ApplicationSettingsWindow_UsernameLabel,
        "ProxySettings.Username",
    ),
    Row::new(
        m::ApplicationSettingsWindow_PasswordLabel,
        "ProxySettings.Password",
        Kind::Password,
    ),
    text_row(m::ApplicationSettingsWindow_HostLabel, "ProxySettings.Host"),
    int(
        m::ApplicationSettingsWindow_PortLabel,
        "ProxySettings.Port",
        0,
        65535,
        0,
    ),
])];

const DROP_ALIGNMENTS: &[(&str, Key)] = &[
    ("TopLeft", m::ApplicationSettingsWindow_TopLeft),
    ("TopCenter", m::ApplicationSettingsWindow_TopCenter),
    ("TopRight", m::ApplicationSettingsWindow_TopRight),
    ("MiddleLeft", m::ApplicationSettingsWindow_MiddleLeft),
    ("MiddleCenter", m::ApplicationSettingsWindow_MiddleCenter),
    ("MiddleRight", m::ApplicationSettingsWindow_MiddleRight),
    ("BottomLeft", m::ApplicationSettingsWindow_BottomLeft),
    ("BottomCenter", m::ApplicationSettingsWindow_BottomCenter),
    ("BottomRight", m::ApplicationSettingsWindow_BottomRight),
];

const ADVANCED: &[Card] = &[
    titled(
        m::ApplicationSettingsWindow_AdvancedApplication,
        &[
            check(m::ApplicationSettingsWindow_BinaryUnits, "BinaryUnits"),
            check(
                m::ApplicationSettingsWindow_ShowMostRecentTaskFirst,
                "ShowMostRecentTaskFirst",
            ),
            check(
                m::ApplicationSettingsWindow_WorkflowsOnlyShowEdited,
                "WorkflowsOnlyShowEdited",
            ),
            check(
                m::ApplicationSettingsWindow_TrayAutoExpandCaptureMenu,
                "TrayAutoExpandCaptureMenu",
            ),
            check(
                m::ApplicationSettingsWindow_ShowFileDeleteConfirmation,
                "ShowFileDeleteConfirmation",
            ),
            opt_text(m::ApplicationSettingsWindow_BrowserPath, "BrowserPath"),
            check(
                m::ApplicationSettingsWindow_SaveSettingsAfterTaskCompleted,
                "SaveSettingsAfterTaskCompleted",
            ),
            check(m::ApplicationSettingsWindow_DevMode, "DevMode"),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedHotkeys,
        &[
            check(
                m::ApplicationSettingsWindow_DisableHotkeys,
                "DisableHotkeys",
            ),
            check(
                m::ApplicationSettingsWindow_DisableHotkeysOnFullscreen,
                "DisableHotkeysOnFullscreen",
            ),
            int(
                m::ApplicationSettingsWindow_HotkeyRepeatLimit,
                "HotkeyRepeatLimit",
                200,
                i32::MAX as i64,
                500,
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedClipboard,
        &[
            check(
                m::ApplicationSettingsWindow_ShowClipboardContentViewer,
                "ShowClipboardContentViewer",
            ),
            check_on(
                m::ApplicationSettingsWindow_DefaultClipboardCopyImageFillBackground,
                "DefaultClipboardCopyImageFillBackground",
            ),
            check(
                m::ApplicationSettingsWindow_UseAlternativeClipboardCopyImage,
                "UseAlternativeClipboardCopyImage",
            ),
            check(
                m::ApplicationSettingsWindow_UseAlternativeClipboardGetImage,
                "UseAlternativeClipboardGetImage",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedImage,
        &[
            check_on(
                m::ApplicationSettingsWindow_RotateImageByExifOrientationData,
                "RotateImageByExifOrientationData",
            ),
            check(
                m::ApplicationSettingsWindow_PNGStripColorSpaceInformation,
                "PNGStripColorSpaceInformation",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedUpload,
        &[
            check(m::ApplicationSettingsWindow_DisableUpload, "DisableUpload"),
            check_on(
                m::ApplicationSettingsWindow_URLEncodeIgnoreEmoji,
                "URLEncodeIgnoreEmoji",
            ),
            check(
                m::ApplicationSettingsWindow_ShowMultiUploadWarning,
                "ShowMultiUploadWarning",
            ),
            int(
                m::ApplicationSettingsWindow_ShowLargeFileSizeWarning,
                "ShowLargeFileSizeWarning",
                0,
                i32::MAX as i64,
                100,
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedPaths,
        &[
            check(
                m::ApplicationSettingsWindow_UseMachineSpecificUploadersConfig,
                "UseMachineSpecificUploadersConfig",
            ),
            opt_text(
                m::ApplicationSettingsWindow_CustomUploadersConfigPath,
                "CustomUploadersConfigPath",
            ),
            opt_text(
                m::ApplicationSettingsWindow_CustomHotkeysConfigPath,
                "CustomHotkeysConfigPath",
            ),
            opt_text(
                m::ApplicationSettingsWindow_CustomScreenshotsPath2,
                "CustomScreenshotsPath2",
            ),
        ],
    ),
    titled(
        m::ApplicationSettingsWindow_AdvancedDragAndDropWindow,
        &[
            int(
                m::ApplicationSettingsWindow_DropSize,
                "DropSize",
                1,
                i32::MAX as i64,
                150,
            ),
            int(
                m::ApplicationSettingsWindow_DropOffset,
                "DropOffset",
                i32::MIN as i64,
                i32::MAX as i64,
                5,
            ),
            dropdown_row(
                m::ApplicationSettingsWindow_DropAlignment,
                "DropAlignment",
                Choices::Keys(DROP_ALIGNMENTS),
            ),
            int(
                m::ApplicationSettingsWindow_DropOpacity,
                "DropOpacity",
                0,
                255,
                100,
            ),
            int(
                m::ApplicationSettingsWindow_DropHoverOpacity,
                "DropHoverOpacity",
                0,
                255,
                255,
            ),
        ],
    ),
];

/// The pages, in the GPUI window's order.
const PAGES: &[Page] = &[
    Page {
        title: m::ApplicationSettingsWindow_General,
        icon: i::SETTINGS,
        body: PageBody::Cards(GENERAL),
    },
    Page {
        title: m::ApplicationSettingsWindow_Theme,
        icon: i::PALETTE,
        body: PageBody::Cards(THEME_PAGE),
    },
    Page {
        title: m::ApplicationSettingsWindow_Integration,
        icon: i::PLUG,
        body: PageBody::Integration,
    },
    Page {
        title: m::ApplicationSettingsWindow_Paths,
        icon: i::FOLDER,
        body: PageBody::Cards(PATHS),
    },
    Page {
        title: m::ApplicationSettingsWindow_BackupAndReset,
        icon: i::DATABASE_BACKUP,
        body: PageBody::Cards(SETTINGS),
    },
    Page {
        title: m::ApplicationSettingsWindow_MainWindow,
        icon: i::MONITOR,
        body: PageBody::Cards(MAIN_WINDOW),
    },
    Page {
        title: m::ApplicationSettingsWindow_ClipboardFormats,
        icon: i::CLIPBOARD_LIST,
        body: PageBody::ClipboardFormats,
    },
    Page {
        title: m::ApplicationSettingsWindow_Upload,
        icon: i::UPLOAD,
        body: PageBody::Cards(UPLOAD),
    },
    Page {
        title: m::ApplicationSettingsWindow_History,
        icon: i::HISTORY,
        body: PageBody::Cards(HISTORY),
    },
    Page {
        title: m::ApplicationSettingsWindow_Print,
        icon: i::PRINTER,
        body: PageBody::Cards(PRINT),
    },
    Page {
        title: m::ApplicationSettingsWindow_Proxy,
        icon: i::NETWORK,
        body: PageBody::Cards(PROXY),
    },
    Page {
        title: m::ApplicationSettingsWindow_Advanced,
        icon: i::SLIDERS,
        body: PageBody::Cards(ADVANCED),
    },
];

/// The value at a dotted path, or `null`.
fn at(doc: &Value, path: &str) -> Value {
    path.split('.')
        .try_fold(doc, |v, key| v.get(key))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Sets the value at a dotted path, making the objects on the way.
fn set_at(doc: &mut Value, path: &str, value: Value) {
    let mut node = doc;
    for key in path.split('.') {
        if !node.is_object() {
            *node = Value::Object(Default::default());
        }
        node = node
            .as_object_mut()
            .expect("object")
            .entry(key.to_owned())
            .or_insert(Value::Null);
    }
    *node = value;
}

/// Saves one setting into `ApplicationConfig.json`. A value the config does not accept is dropped.
fn persist(path: &'static str, value: Value) {
    update_app_config(move |cfg| {
        let Ok(mut doc) = serde_json::to_value(&*cfg) else {
            return;
        };
        set_at(&mut doc, path, value);
        if let Ok(next) = serde_json::from_value::<ApplicationConfig>(doc) {
            *cfg = next;
        }
    });
}

/// The system's accent color in the shade of the appearance shown, if it says one.
fn system_accent() -> Option<sharex_theme::Rgba8> {
    let c = accent_color()
        .map(|a| if dark() { a.dark } else { a.light })?
        .to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(sharex_theme::Rgba8 {
        r: byte(c.r),
        g: byte(c.g),
        b: byte(c.b),
        a: 0xFF,
    })
}

/// `ThemeManager.Apply`: the theme, accent, and spacing the options ask for.
fn apply_theme(t: ShareXTheme, doc: &Value) {
    let dark_now = if is_on(doc, USE_SYSTEM_THEME) {
        dark()
    } else {
        at(doc, THEME).as_str() != Some("Light")
    };
    t.dark.set(dark_now);
    let accent = if is_on(doc, USE_SYSTEM_ACCENT) {
        system_accent()
    } else {
        None
    }
    .unwrap_or_else(|| sharex_theme::accent_color(at(doc, ACCENT).as_str().unwrap_or_default()));
    t.accent.set(Some(accent));
    let opt_int = |path: &str| at(doc, path).as_i64().map(|n| n as i32);
    let spacing = Spacing::resolve(
        opt_int("ThemeOptions.SidebarSpacing"),
        opt_int("ThemeOptions.MenuSpacing"),
        opt_int("ThemeOptions.ToolMenuSpacing"),
        opt_int("ThemeOptions.SettingsSpacing"),
        is_on(doc, "ThemeOptions.CompactMode"),
    );
    t.spacing.set(spacing);
}

/// Applies `ApplicationConfig.BrowserPath` to the program links open in; empty or missing for the default browser.
fn apply_browser_path(path: Option<&str>) {
    sharex_core::shell::set_browser_path(path.unwrap_or_default());
}

/// Applies the saved language and theme at startup, and keeps the theme following the system while the options say
/// so (`ThemeManager` reads the system's theme and accent color as they change).
pub(crate) fn apply_saved(t: ShareXTheme) {
    let config = load_app_config();
    apply_browser_path(config.browser_path.as_deref());
    let doc = serde_json::to_value(&config).unwrap_or(Value::Null);
    apply_language(t, at(&doc, LANGUAGE).as_str().unwrap_or("Automatic"));
    effect(move || {
        let doc = serde_json::to_value(load_app_config()).unwrap_or(Value::Null);
        if is_on(&doc, USE_SYSTEM_THEME) || is_on(&doc, USE_SYSTEM_ACCENT) {
            apply_theme(t, &doc);
        }
    });
    apply_theme(t, &doc);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SettingsSelection {
    App(usize),
    Task(usize),
}

#[derive(Clone, Copy)]
struct Ctx {
    t: ShareXTheme,
    store: AppStore,
    doc: Signal<Value>,
    /// The update check is not disabled by the system's options.
    updates: bool,
    reload: Signal<u64>,
    current: Signal<SettingsSelection>,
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
        self.doc.update(|d| set_at(d, path, value.clone()));
        persist(path, value.clone());
        if path.starts_with("ThemeOptions.") {
            self.doc.with(|d| apply_theme(self.t, d));
        }
        if path == LANGUAGE {
            apply_language(self.t, value.as_str().unwrap_or("Automatic"));
        }
        if path == "BrowserPath" {
            apply_browser_path(value.as_str());
        }
        if path == "DisableUpload" {
            self.store
                .disable_upload
                .set(value.as_bool().unwrap_or(false));
        }
        if matches!(path, "AutoCheckUpdate" | "UpdateChannel") {
            self.store.on_update_settings_changed(path);
        }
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
fn choice_list(choices: Choices, binary: bool, current: &Value) -> Vec<(String, Pick)> {
    match choices {
        Choices::Enum(ty, names) => names
            .iter()
            .map(|n| (enum_description(ty, n).to_owned(), Pick::Name(n)))
            .collect(),
        Choices::Keys(keys) => keys
            .iter()
            .map(|(n, k)| (tr(*k).to_owned(), Pick::Name(n)))
            .collect(),
        Choices::BufferSizes => (0..14)
            .map(|power| {
                (
                    size_string((1u64 << power) * 1024, binary),
                    Pick::Num(power),
                )
            })
            .collect(),
        Choices::Fn(list) => list(current)
            .into_iter()
            .map(|(label, name)| (label, Pick::Name(name)))
            .collect(),
    }
}

/// `ToSizeString` with decimal (1000) or binary (1024) units.
fn size_string(bytes: u64, binary: bool) -> String {
    let base = if binary { 1024.0 } else { 1000.0 };
    let units = if binary {
        ["B", "KiB", "MiB", "GiB", "TiB"]
    } else {
        ["B", "KB", "MB", "GB", "TB"]
    };
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= base && u < units.len() - 1 {
        v /= base;
        u += 1;
    }
    format!("{} {}", v.round(), units[u])
}

/// A folder picked by the system's dialog, titled `title`, handed to `apply`.
fn pick_folder(title: Key, apply: impl Fn(String) + 'static) {
    let picked = pick_paths(OpenDialog::folders().title(tr(title)));
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(p) = paths.into_iter().next()
        {
            apply(p.display().to_string());
        }
    });
}

/// The personal folder the program runs in, or the one the saved path names.
fn paths_now(personal_text: &str) -> sharex_core::paths::AppPaths {
    let settings = crate::capture_service::process_app_settings();
    let personal_folder = crate::store_settings::config_dir().unwrap_or_else(|| {
        sharex_core::paths::personal_folder_preview(personal_text, settings.portable)
    });
    sharex_core::paths::AppPaths {
        personal_folder,
        portable: settings.portable,
        sandbox: settings.sandbox,
    }
}

/// `UpdateScreenshotsFolderPreview`: the screenshots folder with the sub folder pattern, or the error prefix and
/// the message when the path cannot be built.
fn screenshots_folder_preview(config: &ApplicationConfig, error_prefix: &str) -> String {
    let paths = paths_now(&sharex_core::paths::read_personal_path_config(
        &sharex_core::paths::personal_path_config_file(),
    ));
    let folder = sharex_core::task_helpers::get_screenshots_folder(
        &paths,
        config,
        &sharex_core::settings::TaskSettings::default(),
        &sharex_core::task_helpers::TaskMetadata::default(),
    );
    // `Path.GetFullPath` throws on a null character, which the preview shows instead of a path.
    if folder.to_string_lossy().contains('\0') {
        return format!("{error_prefix} Null character in path.");
    }
    folder.display().to_string()
}

/// `PersonalPathManager.WriteConfig`'s message: the file cannot be accessed, or the error itself.
fn personal_path_error(e: &std::io::Error, file: &std::path::Path) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        tr(m::Program_WritePersonalPathConfig_Cant_access_to_file)
            .replace("{0}", &file.display().to_string())
    } else {
        e.to_string()
    }
}

/// A text box that shows bullets for what is typed (`PasswordChar`).
fn password_box(
    t: ShareXTheme,
    value: impl Fn() -> String + Copy + 'static,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    input()
        .value(value)
        .masked(true)
        .on_change(move |v: &str| on_change(v.to_owned()))
        .w(px(280.0))
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

/// "w, h" of a `DSize` setting.
fn size_parts(v: &Value) -> (i64, i64) {
    let text = v.as_str().unwrap_or_default();
    let mut parts = text.split(',').map(|p| p.trim().parse::<i64>().ok());
    let w = parts.next().flatten().unwrap_or(200);
    let h = parts.next().flatten().unwrap_or(150);
    (w, h)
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
        Kind::NotCheck(default) => view().child(setting_toggle_row(
            t,
            tr(row.label),
            move || !p.value(path).as_bool().unwrap_or(default),
            move |v| {
                if ok() {
                    p.write(path, Value::Bool(!v));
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
                        p.write(
                            path,
                            if optional && v.is_empty() {
                                Value::Null
                            } else {
                                Value::String(v)
                            },
                        );
                    }
                },
            );
            view().child(labelled(t, Some(row.label), control))
        }
        Kind::Password => {
            let control = password_box(
                t,
                move || p.value(path).as_str().unwrap_or_default().to_owned(),
                move |v| {
                    if ok() {
                        p.write(path, Value::String(v));
                    }
                },
            );
            view().child(labelled(t, Some(row.label), control))
        }
        Kind::Int(min, max, default) => {
            // What was typed stays as typed; only a parsable number is stored.
            let draft = signal(format_number(
                p.value(path).as_i64().unwrap_or(default) as f64
            ));
            let control = text_box(
                t,
                Some(120.0),
                move || draft.get(),
                move |v| {
                    draft.set(v.clone());
                    if !ok() {
                        return;
                    }
                    if let Ok(n) = v.trim().parse::<f64>() {
                        p.write(path, Value::from((n.trunc() as i64).clamp(min, max)));
                    }
                },
            );
            match row.suffix {
                Some(note) => view().child(labelled(
                    t,
                    Some(row.label),
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(control)
                        .child(hint_text(t, move || tr(note).to_owned())),
                )),
                None => view().child(labelled(t, Some(row.label), control)),
            }
        }
        Kind::Combo(choices) => {
            let binary = p.doc.with(|d| is_on(d, "BinaryUnits"));
            let mut group = view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .justify_end();
            for (label, pick) in choice_list(choices, binary, &p.value(path)) {
                group = group.child(choice_chip(
                    t,
                    label,
                    move || pick.is(&p.value(path)),
                    move || {
                        if ok() {
                            p.write(path, pick.value());
                        }
                    },
                ));
            }
            view().child(labelled(t, Some(row.label), group))
        }
        Kind::Dropdown(choices) => {
            let binary = p.doc.with(|d| is_on(d, "BinaryUnits"));
            let list = choice_list(choices, binary, &p.value(path));
            let items: Vec<(String, String)> = list
                .iter()
                .enumerate()
                .map(|(idx, (label, _))| (idx.to_string(), label.clone()))
                .collect();
            let list_cur = list.clone();
            let current = move || {
                let cur = p.value(path);
                list_cur
                    .iter()
                    .position(|(_, pick)| pick.is(&cur))
                    .unwrap_or(0)
                    .to_string()
            };
            let control = dropdown(t, tr(row.label), items, current, move |picked| {
                if ok()
                    && let Ok(idx) = picked.parse::<usize>()
                    && let Some((_, pick)) = list.get(idx)
                {
                    p.write(path, pick.value());
                }
            });
            view().child(labelled(t, Some(row.label), control))
        }
        Kind::Folder(title) => {
            let control = text_box_with(
                t,
                None,
                tr(title),
                move || p.value(path).as_str().unwrap_or_default().to_owned(),
                move |v| {
                    if ok() {
                        p.write(path, Value::String(v));
                    }
                },
            );
            let browse = action_button(
                t,
                tr(m::ApplicationSettingsWindow_Browse),
                ActionVariant::Secondary,
                move || {
                    if ok() {
                        pick_folder(title, move |v| p.write(path, Value::String(v)));
                    }
                },
            );
            view().child(labelled(
                t,
                None,
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(control)
                    .child(browse),
            ))
        }
        Kind::Pattern(ignored) => {
            let open = signal(false);
            let control = text_box(
                t,
                None,
                move || p.value(path).as_str().unwrap_or_default().to_owned(),
                move |v| {
                    if ok() {
                        p.write(path, Value::String(v));
                    }
                },
            );
            let line = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(code_button(t, open))
                .child(control);
            view().child(labelled(t, Some(row.label), line)).child(when(
                move || open.get(),
                move || {
                    code_panel(t, Codes::Filename(ignored), move |pattern| {
                        if ok() {
                            let now = p.value(path).as_str().unwrap_or_default().to_owned();
                            p.write(path, Value::String(format!("{now}{pattern}")));
                        }
                    })
                },
            ))
        }
        Kind::PersonalFolder => personal_folder_view(t),
        Kind::ScreenshotsPreview => {
            let preview = move || {
                let config = p.doc.with(|d| {
                    serde_json::from_value::<ApplicationConfig>(d.clone()).unwrap_or_default()
                });
                screenshots_folder_preview(&config, tr(m::ApplicationSettingsWindow_ErrorPrefix))
            };
            let open = action_button(
                t,
                tr(m::ApplicationSettingsWindow_Open),
                ActionVariant::Secondary,
                move || {
                    let folder = std::path::PathBuf::from(preview());
                    let _ = std::fs::create_dir_all(&folder);
                    sharex_core::shell::open_path(&folder);
                },
            );
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().flex_1().child(hint_text(t, preview)))
                .child(open)
        }
        Kind::ThumbnailSize => {
            let (w0, h0) = size_parts(&p.value(path));
            let (w, h) = (signal(w0.to_string()), signal(h0.to_string()));
            let store = move |width: Option<i64>, height: Option<i64>| {
                if !ok() {
                    return;
                }
                let (cw, ch) = size_parts(&p.value(path));
                let (nw, nh) = (
                    width.unwrap_or(cw).clamp(50, 500),
                    height.unwrap_or(ch).clamp(50, 500),
                );
                p.write(path, Value::String(format!("{nw}, {nh}")));
            };
            let width = text_box_with(
                t,
                Some(80.0),
                "Width",
                move || w.get(),
                move |v| {
                    w.set(v.clone());
                    if let Ok(n) = v.trim().parse::<i64>() {
                        store(Some(n), None);
                    }
                },
            );
            let height = text_box_with(
                t,
                Some(80.0),
                "Height",
                move || h.get(),
                move |v| {
                    h.set(v.clone());
                    if let Ok(n) = v.trim().parse::<i64>() {
                        store(None, Some(n));
                    }
                },
            );
            let reset = action_button(
                t,
                tr(m::ApplicationSettingsWindow_Reset),
                ActionVariant::Secondary,
                move || {
                    w.set("200".into());
                    h.set("150".into());
                    if ok() {
                        p.write(path, Value::String("200, 150".into()));
                    }
                },
            );
            view().child(labelled(
                t,
                Some(row.label),
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(width)
                    .child(text("x").text_color(move || t.text_secondary()))
                    .child(height)
                    .child(reset),
            ))
        }
        Kind::Accent => {
            let picker_open = signal(false);
            let draft = signal(p.value(path).as_str().unwrap_or_default().to_owned());
            let swatch = button()
                .on_press(move || picker_open.update(|v| *v = !*v))
                .w(px(32.0))
                .h(px(32.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(move || t.control_border())
                .bg(move || {
                    let hex = p.value(path);
                    sharex_theme::Rgba8::parse(hex.as_str().unwrap_or_default())
                        .map(|c| c.to_hsla())
                        .unwrap_or_else(Hsla::transparent_black)
                });
            let control = text_box_with(
                t,
                Some(140.0),
                "#AARRGGBB",
                move || draft.get(),
                move |v| {
                    draft.set(v.clone());
                    // `AccentColor`'s setter: `#AARRGGBB`; a text that is no color changes nothing.
                    if ok()
                        && let Some(c) = sharex_theme::Rgba8::parse(&v)
                    {
                        p.write(path, Value::String(c.to_hex_argb()));
                    }
                },
            );
            const ACCENT_PRESETS: [sharex_theme::Rgba8; 6] = [
                sharex_theme::Rgba8 {
                    r: 0x09,
                    g: 0xAA,
                    b: 0xFF,
                    a: 0xFF,
                },
                sharex_theme::Rgba8 {
                    r: 0x00,
                    g: 0x78,
                    b: 0xD7,
                    a: 0xFF,
                },
                sharex_theme::Rgba8 {
                    r: 0xE7,
                    g: 0x48,
                    b: 0x56,
                    a: 0xFF,
                },
                sharex_theme::Rgba8 {
                    r: 0x00,
                    g: 0xCC,
                    b: 0x6A,
                    a: 0xFF,
                },
                sharex_theme::Rgba8 {
                    r: 0xFF,
                    g: 0xB9,
                    b: 0x00,
                    a: 0xFF,
                },
                sharex_theme::Rgba8 {
                    r: 0x87,
                    g: 0x64,
                    b: 0xB8,
                    a: 0xFF,
                },
            ];
            view()
                .gap_2()
                .child(labelled(
                    t,
                    Some(row.label),
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(swatch)
                        .child(control),
                ))
                .child(when(
                    move || picker_open.get(),
                    move || {
                        color_picker_panel(
                            t,
                            move || {
                                sharex_theme::accent_color(
                                    p.value(path).as_str().unwrap_or_default(),
                                )
                            },
                            &ACCENT_PRESETS,
                            move |picked| {
                                let hex = picked.to_hex_argb();
                                draft.set(hex.clone());
                                if ok() {
                                    p.write(path, Value::String(hex));
                                }
                            },
                        )
                    },
                ))
        }
        Kind::Spacing => spacing_view(p),
        Kind::Backup => crate::settings_backup::backup_card(t, p.store, move || {
            let next = serde_json::to_value(load_app_config()).unwrap_or(Value::Null);
            p.doc.set(next);
            p.current.set(SettingsSelection::App(0));
            p.reload.update(|n| *n += 1);
        }),
        Kind::PrintSettings => view().flex_row().py_1().child(action_button(
            t,
            tr(row.label),
            ActionVariant::Secondary,
            move || crate::flow_quick_actions::open_print_settings_dialog(p.store),
        )),
        Kind::QuickTaskMenuEditor => view().flex_row().py_1().child(action_button(
            t,
            tr(row.label),
            ActionVariant::Secondary,
            move || crate::flow_quick_actions::open_quick_task_menu_editor(p.store),
        )),
    };
    body.opacity(move || if ok() { 1.0_f32 } else { 0.45_f32 })
}

fn format_spacing(spacing: i32) -> String {
    match spacing {
        COMPACT_SPACING => tr(m::ApplicationSettingsWindow_SpacingCompact).to_owned(),
        DEFAULT_SPACING => tr(m::ApplicationSettingsWindow_SpacingDefault).to_owned(),
        s => format!("{s}%"),
    }
}

fn spacing_view(p: Ctx) -> View {
    let t = p.t;
    let preview_area = signal(SpacingArea::Sidebar);
    let areas: [(SpacingArea, &'static str, Key); 4] = [
        (
            SpacingArea::Sidebar,
            "ThemeOptions.SidebarSpacing",
            m::ApplicationSettingsWindow_SpacingSidebarLabel,
        ),
        (
            SpacingArea::Menus,
            "ThemeOptions.MenuSpacing",
            m::ApplicationSettingsWindow_SpacingMenusLabel,
        ),
        (
            SpacingArea::ToolMenus,
            "ThemeOptions.ToolMenuSpacing",
            m::ApplicationSettingsWindow_SpacingToolMenusLabel,
        ),
        (
            SpacingArea::SettingsWindows,
            "ThemeOptions.SettingsSpacing",
            m::ApplicationSettingsWindow_SpacingSettingsWindowsLabel,
        ),
    ];

    let mut sliders = view().gap_2();
    for (area, path, label) in areas {
        let current_val = move || p.t.spacing.get().get(area);
        sliders = sliders.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .child(
                    view().w(px(160.0)).child(
                        text(tr(label))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    ),
                )
                .child(view().flex_1().child(setting_slider(
                    t,
                    tr(label),
                    COMPACT_SPACING as f64,
                    MAXIMUM_SPACING as f64,
                    SPACING_STEP as f64,
                    move || current_val() as f64,
                    move |v| {
                        let snapped = snap_spacing(v);
                        if current_val() != snapped {
                            p.write(path, Value::from(snapped));
                            if matches!(
                                area,
                                SpacingArea::Sidebar | SpacingArea::Menus | SpacingArea::ToolMenus
                            ) {
                                preview_area.set(area);
                            }
                        }
                    },
                )))
                .child(
                    view().w(px(70.0)).child(
                        text(move || format_spacing(current_val()))
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    ),
                ),
        );
    }

    let previews: [(SpacingArea, Key); 3] = [
        (
            SpacingArea::Sidebar,
            m::ApplicationSettingsWindow_SpacingSidebar,
        ),
        (
            SpacingArea::Menus,
            m::ApplicationSettingsWindow_SpacingMenus,
        ),
        (
            SpacingArea::ToolMenus,
            m::ApplicationSettingsWindow_SpacingToolMenus,
        ),
    ];
    let mut preview_chips = view().flex_row().gap_1();
    for (area, label) in previews {
        preview_chips = preview_chips.child(choice_chip(
            t,
            tr(label),
            move || preview_area.get() == area,
            move || preview_area.set(area),
        ));
    }

    let preview_gap = move || {
        let density = t.density();
        match preview_area.get() {
            SpacingArea::Sidebar => {
                density.nav_button_padding.top + density.nav_button_padding.bottom
            }
            SpacingArea::Menus => density.menu_item_padding.top + density.menu_item_padding.bottom,
            SpacingArea::ToolMenus | SpacingArea::SettingsWindows => density.tool_grid_item_spacing,
        }
        .max(2.0)
    };
    let preview_sample = move || match preview_area.get() {
        SpacingArea::Sidebar => vec![
            tr(m::MainMenuBuilder_Capture),
            tr(m::MainMenuBuilder_Upload),
            tr(m::MainMenuBuilder_Tools),
            tr(m::MainMenuBuilder_History),
        ],
        SpacingArea::Menus => vec![
            tr(m::MainMenuBuilder_Fullscreen),
            tr(m::MainMenuBuilder_Capture),
            tr(m::MainMenuBuilder_LastRegion),
            tr(m::MainMenuBuilder_ScreenRecording),
        ],
        SpacingArea::ToolMenus | SpacingArea::SettingsWindows => vec![
            tr(m::MainMenuBuilder_ColorPicker),
            tr(m::MainMenuBuilder_QRCode),
            tr(m::MainMenuBuilder_HashChecker),
            tr(m::MainMenuBuilder_OCR),
        ],
    };
    let preview_box = view()
        .p_3()
        .rounded(px(6.0))
        .bg(move || t.bg_main())
        .border_1()
        .border_color(move || t.border())
        .child(view().gap(move || px(preview_gap())).child(each(
            preview_sample,
            |s| *s,
            move |item, _| {
                view()
                    .px_2()
                    .py(move || px((preview_gap() * 0.35).max(2.0)))
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .child(
                        text(item.get())
                            .text_size(px(12.0))
                            .text_color(move || t.text()),
                    )
            },
        )));

    view()
        .gap_3()
        .child(setting_toggle_row(
            t,
            tr(m::ApplicationSettingsWindow_CompactMode),
            move || {
                p.value("ThemeOptions.CompactMode")
                    .as_bool()
                    .unwrap_or(false)
            },
            move |v| {
                for path in [
                    "ThemeOptions.SidebarSpacing",
                    "ThemeOptions.MenuSpacing",
                    "ThemeOptions.ToolMenuSpacing",
                    "ThemeOptions.SettingsSpacing",
                ] {
                    p.write(path, Value::Null);
                }
                p.write("ThemeOptions.CompactMode", Value::Bool(v));
            },
        ))
        .child(sliders)
        .child(view().flex_row().child(action_button(
            t,
            tr(m::ApplicationSettingsWindow_Reset),
            ActionVariant::Secondary,
            move || {
                for path in [
                    "ThemeOptions.SidebarSpacing",
                    "ThemeOptions.MenuSpacing",
                    "ThemeOptions.ToolMenuSpacing",
                    "ThemeOptions.SettingsSpacing",
                ] {
                    p.write(path, Value::Null);
                }
                p.write("ThemeOptions.CompactMode", Value::Bool(false));
            },
        )))
        .child(labelled(
            t,
            Some(m::ApplicationSettingsWindow_SpacingPreviewLabel),
            preview_chips,
        ))
        .child(preview_box)
}

/// The personal folder card: the typed path (`PersonalPath.cfg`) with Browse and Open, the folder it names, and
/// the note that a change takes effect after a restart. The path is stored as it is typed.
fn personal_folder_view(t: ShareXTheme) -> View {
    let file = sharex_core::paths::personal_path_config_file();
    let text = signal(sharex_core::paths::read_personal_path_config(&file));
    let notice = signal(String::new());
    let portable = crate::capture_service::process_app_settings().portable;
    let preview = move || sharex_core::paths::personal_folder_preview(&text.get(), portable);
    let store = {
        let file = file.clone();
        move |v: String| {
            text.set(v.clone());
            notice.set(String::new());
            if headless() {
                return;
            }
            match sharex_core::paths::write_personal_path_config(
                &file,
                &sharex_core::paths::sanitize_personal_path(&v),
            ) {
                Ok(_) => {}
                Err(e) => notice.set(personal_path_error(&e, &file)),
            }
        }
    };
    let control = {
        let store = store.clone();
        text_box_with(
            t,
            None,
            tr(m::ApplicationSettingsWindow_ChooseShareXPersonalFolderPath),
            move || text.get(),
            move |v| store(v),
        )
    };
    let browse = action_button(
        t,
        tr(m::ApplicationSettingsWindow_Browse),
        ActionVariant::Secondary,
        move || {
            let store = store.clone();
            pick_folder(
                m::ApplicationSettingsWindow_ChooseShareXPersonalFolderPath,
                move |v| store(v),
            );
        },
    );
    let open = action_button(
        t,
        tr(m::ApplicationSettingsWindow_Open),
        ActionVariant::Secondary,
        move || {
            let folder = preview();
            if folder.is_dir() {
                notice.set(String::new());
                sharex_core::shell::open_path(&folder);
            } else {
                notice.set(format!(
                    "{}\n{}",
                    tr(h::Helpers_OpenFolder_Folder_not_exist_),
                    folder.display()
                ));
            }
        },
    );
    view()
        .gap_1()
        .child(labelled(t, None, view().flex_row().items_center().gap_2().child(control).child(browse).child(open)))
        .child(hint_text(t, move || preview().display().to_string()))
        .child(hint_text(t, || tr(m::ApplicationSettingsWindow_ChangesToThePersonalFolderAreStoredImmediatelyAndTakeEffectAfterRestart).to_owned()))
        .child(when(move || !notice.get().is_empty(), move || hint_text(t, move || notice.get())))
}

fn search_terms(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn text_matches_terms(haystack: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let lower = haystack.to_lowercase();
    terms.iter().all(|term| lower.contains(term))
}

fn row_matches_terms(
    page_title: &str,
    card_title: Option<&str>,
    row: &Row,
    terms: &[String],
) -> bool {
    let combined = match card_title {
        Some(ct) => format!("{page_title} {ct} {}", tr(row.label)),
        None => format!("{page_title} {}", tr(row.label)),
    };
    text_matches_terms(&combined, terms)
}

fn card_matches_terms(page_title: &str, c: &Card, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let ct = c.title.map(tr);
    if let Some(title) = ct
        && text_matches_terms(&format!("{page_title} {title}"), terms)
    {
        return true;
    }
    c.rows
        .iter()
        .any(|r| row_matches_terms(page_title, ct, r, terms))
}

fn page_matches_terms(page: &Page, terms: &[String], updates: bool) -> bool {
    let page_title = tr(page.title);
    if terms.is_empty() || text_matches_terms(page_title, terms) {
        return true;
    }
    match page.body {
        PageBody::Cards(cards) => cards
            .iter()
            .filter(|c| !c.update_check || updates)
            .any(|c| card_matches_terms(page_title, c, terms)),
        PageBody::Integration | PageBody::ClipboardFormats => false,
    }
}

fn card_view(p: Ctx, page_title: &'static str, c: &'static Card, terms: &[String]) -> View {
    let mut body = card(p.t);
    let ct = c.title.map(tr);
    if let Some(title) = ct {
        body = body.child(section_heading(p.t, title));
    }
    let header_matches = !terms.is_empty()
        && ct.is_some_and(|title| text_matches_terms(&format!("{page_title} {title}"), terms));
    for row in c.rows {
        let row = *row;
        if !terms.is_empty() && !header_matches && !row_matches_terms(page_title, ct, &row, terms) {
            continue;
        }
        body = body.child(when(move || p.test(row.show), move || row_view(p, row)));
    }
    body
}

fn any_app_page_matches_terms(terms: &[String], updates: bool) -> bool {
    PAGES
        .iter()
        .any(|pg| page_matches_terms(pg, terms, updates))
}

fn any_task_tab_matches_terms(terms: &[String]) -> bool {
    crate::settings_task_pages::PAGES
        .iter()
        .enumerate()
        .any(|(idx, tab)| crate::settings_task::task_tab_matches_terms(idx, tab, terms))
}

fn selection_matches_terms(sel: SettingsSelection, terms: &[String], updates: bool) -> bool {
    match sel {
        SettingsSelection::App(i) => PAGES
            .get(i)
            .is_some_and(|pg| page_matches_terms(pg, terms, updates)),
        SettingsSelection::Task(i) => crate::settings_task_pages::PAGES
            .get(i)
            .is_some_and(|tab| crate::settings_task::task_tab_matches_terms(i, tab, terms)),
    }
}

fn first_matching_selection(terms: &[String], updates: bool) -> Option<SettingsSelection> {
    for (i, pg) in PAGES.iter().enumerate() {
        if page_matches_terms(pg, terms, updates) {
            return Some(SettingsSelection::App(i));
        }
    }
    for (i, tab) in crate::settings_task_pages::PAGES.iter().enumerate() {
        if crate::settings_task::task_tab_matches_terms(i, tab, terms) {
            return Some(SettingsSelection::Task(i));
        }
    }
    None
}

/// Application settings page: two top-level peer groups ("Application" and "Default task settings")
/// sharing one navigation column and search box over the page shown.
pub(crate) fn app_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let config = load_app_config();
    let doc = signal(serde_json::to_value(&config).unwrap_or(Value::Null));
    let current = signal(SettingsSelection::App(0));
    let app_expanded = signal(true);
    let task_expanded = signal(true);
    let search_query = signal(String::new());
    let reload = signal(0u64);
    let p = Ctx {
        t,
        store,
        doc,
        updates: !config.disable_update_check(),
        reload,
        current,
    };
    let ts = crate::settings_task::default_task_ctx(store);
    let task_pages = crate::settings_task_pages::PAGES;

    let search_box = input()
        .value(move || search_query.get())
        .on_change(move |val: &str| {
            let owned = val.to_owned();
            search_query.set(owned.clone());
            let terms = search_terms(&owned);
            let cur = current.get_untracked();
            if !selection_matches_terms(cur, &terms, p.updates)
                && let Some(first_match) = first_matching_selection(&terms, p.updates)
            {
                match first_match {
                    SettingsSelection::App(_) => app_expanded.set(true),
                    SettingsSelection::Task(_) => task_expanded.set(true),
                }
                current.set(first_match);
            }
        })
        .placeholder(settings_search_placeholder())
        .w_full()
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text());

    let mut nav_list = view().gap_1();
    let mut body = view().flex_1().gap_4();

    // Top-level group 1: Application
    nav_list = nav_list.child(when(
        move || {
            let q = search_query.get();
            let terms = search_terms(&q);
            terms.is_empty() || any_app_page_matches_terms(&terms, p.updates)
        },
        move || {
            nav_item(
                t,
                tr(m::ApplicationSettingsWindow_Application),
                i::SETTINGS,
                true,
                move || matches!(current.get(), SettingsSelection::App(_)),
                move || {
                    let next = !app_expanded.get_untracked();
                    app_expanded.set(next);
                    if next && !matches!(current.get_untracked(), SettingsSelection::App(_)) {
                        current.set(SettingsSelection::App(0));
                    }
                },
            )
        },
    ));
    for (n, page) in PAGES.iter().enumerate() {
        nav_list = nav_list.child(when(
            move || {
                let q = search_query.get();
                let terms = search_terms(&q);
                let show_group = app_expanded.get() || !terms.is_empty();
                show_group && page_matches_terms(page, &terms, p.updates)
            },
            move || {
                view()
                    .flex_row()
                    .child(view().w(px(12.0)).flex_shrink_0())
                    .child(view().flex_1().child(nav_item(
                        t,
                        tr(page.title),
                        page.icon,
                        false,
                        move || current.get() == SettingsSelection::App(n),
                        move || {
                            app_expanded.set(true);
                            current.set(SettingsSelection::App(n));
                        },
                    )))
            },
        ));
        body = body.child(when(
            move || current.get() == SettingsSelection::App(n),
            move || {
                let _ = reload.get();
                let q = search_query.get();
                let terms = search_terms(&q);
                match page.body {
                    PageBody::Cards(cards) => {
                        let page_title = tr(page.title);
                        let mut shown = view().gap_4().child(section_heading(t, page_title));
                        let page_title_hit =
                            !terms.is_empty() && text_matches_terms(page_title, &terms);
                        for c in cards.iter().filter(|c| !c.update_check || p.updates) {
                            if !terms.is_empty()
                                && !page_title_hit
                                && !card_matches_terms(page_title, c, &terms)
                            {
                                continue;
                            }
                            let card_terms: &[String] = if page_title_hit { &[] } else { &terms };
                            shown = shown.child(card_view(p, page_title, c, card_terms));
                        }
                        shown
                    }
                    PageBody::Integration => crate::settings_integration::integration_page(t),
                    PageBody::ClipboardFormats => {
                        crate::settings_clipboard_formats::clipboard_formats_page(t)
                    }
                }
            },
        ));
    }

    // Top-level group 2: Default task settings (peer to Application, sharing the same search)
    nav_list = nav_list.child(when(
        move || {
            let q = search_query.get();
            let terms = search_terms(&q);
            terms.is_empty() || any_task_tab_matches_terms(&terms)
        },
        move || {
            nav_item(
                t,
                tr(m::ApplicationSettingsWindow_DefaultTaskSettings),
                i::SLIDERS,
                true,
                move || matches!(current.get(), SettingsSelection::Task(_)),
                move || {
                    let next = !task_expanded.get_untracked();
                    task_expanded.set(next);
                    if next && !matches!(current.get_untracked(), SettingsSelection::Task(_)) {
                        current.set(SettingsSelection::Task(0));
                    }
                },
            )
        },
    ));
    for (idx, tab) in task_pages.iter().enumerate() {
        nav_list = nav_list.child(when(
            move || {
                let q = search_query.get();
                let terms = search_terms(&q);
                let show_group = task_expanded.get() || !terms.is_empty();
                show_group && crate::settings_task::task_tab_matches_terms(idx, tab, &terms)
            },
            move || {
                let indent = if tab.level > 0 { 24.0 } else { 12.0 };
                view()
                    .flex_row()
                    .child(view().w(px(indent)).flex_shrink_0())
                    .child(view().flex_1().child(nav_item(
                        t,
                        tr(tab.title),
                        tab.icon,
                        false,
                        move || current.get() == SettingsSelection::Task(idx),
                        move || {
                            task_expanded.set(true);
                            current.set(SettingsSelection::Task(idx));
                        },
                    )))
            },
        ));
        body = body.child(when(
            move || current.get() == SettingsSelection::Task(idx),
            move || {
                let _ = reload.get();
                let q = search_query.get();
                let terms = search_terms(&q);
                crate::settings_task::render_default_task_tab(store, ts, idx, tab, &terms)
            },
        ));
    }

    let nav = view()
        .gap_2()
        .w(px(220.0))
        .flex_shrink_0()
        .child(search_box)
        .child(nav_list);

    view()
        .flex_1()
        .relative()
        .child(
            scroll().flex_1().child(
                view()
                    .gap_4()
                    .child(section_heading(
                        t,
                        tr(m::MainMenuBuilder_ApplicationSettings)
                            .trim_end_matches("...")
                            .trim_end_matches('…')
                            .to_owned(),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .gap_4()
                            .items_start()
                            .child(nav)
                            .child(body),
                    ),
            ),
        )
        .child(crate::settings_task::toolbar_customize_overlay(t, ts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> impl Iterator<Item = &'static Row> {
        PAGES
            .iter()
            .filter_map(|p| match p.body {
                PageBody::Cards(cards) => Some(cards.iter()),
                PageBody::Integration | PageBody::ClipboardFormats => None,
            })
            .flatten()
            .flat_map(|c| c.rows.iter())
    }

    /// A mistyped path or a value the config rejects would save nothing: every row must write a value that the
    /// config keeps and reads back from the same path.
    #[test]
    fn every_row_saves_a_value_the_config_keeps() {
        for row in rows() {
            let probes: Vec<Value> = match row.kind {
                Kind::Check(_) | Kind::NotCheck(_) => vec![Value::Bool(true), Value::Bool(false)],
                Kind::Int(min, max, _) => vec![Value::from(min), Value::from(max)],
                Kind::Text
                | Kind::OptText
                | Kind::Password
                | Kind::Folder(_)
                | Kind::Pattern(_) => vec![Value::String("x".into())],
                Kind::Accent => vec![Value::String("#FF112233".into())],
                Kind::ThumbnailSize => vec![Value::String("60, 70".into())],
                Kind::PersonalFolder
                | Kind::ScreenshotsPreview
                | Kind::Spacing
                | Kind::Backup
                | Kind::PrintSettings
                | Kind::QuickTaskMenuEditor => continue,
                Kind::Combo(choices) | Kind::Dropdown(choices) => {
                    choice_list(choices, false, &Value::Null)
                        .into_iter()
                        .map(|(_, v)| v.value())
                        .collect()
                }
            };
            for probe in probes {
                let mut doc = serde_json::to_value(ApplicationConfig::default()).unwrap();
                set_at(&mut doc, row.path, probe.clone());
                let config: ApplicationConfig = serde_json::from_value(doc)
                    .unwrap_or_else(|e| panic!("{} {probe}: {e}", row.path));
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
                    let n = v
                        .as_i64()
                        .unwrap_or_else(|| panic!("{} is not a whole number", row.path));
                    assert!((min..=max).contains(&n), "{} is {n}", row.path);
                }
                Kind::Text | Kind::Password if !v.is_null() => {
                    assert!(v.is_string(), "{}", row.path)
                }
                _ => {}
            }
        }
    }

    #[test]
    fn browser_path_setting_reaches_the_link_opener() {
        apply_browser_path(Some("firefox"));
        assert_eq!(
            sharex_core::shell::browser_path().as_deref(),
            Some("firefox")
        );
        apply_browser_path(None);
        assert_eq!(sharex_core::shell::browser_path(), None);
    }

    #[test]
    fn settings_search_filters_matching_pages_and_rows() {
        let terms = search_terms("proxy port");
        assert!(page_matches_terms(&PAGES[10], &terms, true));
        assert!(!page_matches_terms(&PAGES[0], &terms, true));
        assert_eq!(
            first_matching_selection(&terms, true),
            Some(SettingsSelection::App(10))
        );

        let lang_terms = search_terms("language");
        assert!(page_matches_terms(&PAGES[0], &lang_terms, true));
        assert_eq!(
            first_matching_selection(&lang_terms, true),
            Some(SettingsSelection::App(0))
        );

        // Shared search also matches Default task settings tabs and their controls.
        let mag_terms = search_terms("magnifier");
        assert!(any_task_tab_matches_terms(&mag_terms));
        assert_eq!(
            first_matching_selection(&mag_terms, true),
            Some(SettingsSelection::Task(6))
        );

        let jpeg_terms = search_terms("jpeg quality");
        assert_eq!(
            first_matching_selection(&jpeg_terms, true),
            Some(SettingsSelection::Task(2))
        );

        let after_cap_terms = search_terms("after capture");
        assert_eq!(
            first_matching_selection(&after_cap_terms, true),
            Some(SettingsSelection::Task(0))
        );
    }
}
