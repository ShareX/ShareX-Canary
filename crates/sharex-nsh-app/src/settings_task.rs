//! Task settings page: the default task's settings, as tabs, ported from the GPUI app's `task_settings.rs` (#2009).
//!
//! The rows are described by tables (label key, JSON path into `TaskSettings`, editor kind), the same paths the
//! GPUI page uses, so both apps read and write the same `ApplicationConfig.json`. A row edit changes the page's
//! working copy and the saved config's default task settings at that one path only: the after-capture and
//! after-upload jobs and the destinations stay owned by the store.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use nsh_base::{button, input};
use nsh_core::{file_dialog::FileFilter, geometry::px, prelude::*};
use serde_json::Value;
use sharex_core::{
    destinations_menu::{DestinationSectionKind, destinations_menu_model},
    enums::{AfterCaptureTasks, AfterUploadTasks, HotkeyType},
    settings::{TaskRouteOverride, TaskSettings},
    text::{
        after_capture_task_description, after_upload_task_description, enum_description,
        hotkey_type_description,
    },
};
use sharex_icons::app as i;
use sharex_l10n::{Key, main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, nav_item,
    section_heading, setting_toggle_row,
};
use sharex_uploaders::{instances::FileTypeRef, routes::FileTypeRouteTable};

use crate::{
    settings_task_lists::Lists,
    store::{AppStore, MainView},
    store_settings::{load_app_config, load_uploaders, open_route_store, update_app_config},
};

/// Whose settings a task settings page edits: the default task's, or one hotkey's own (`Target` in the GPUI app).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Default,
    Hotkey(usize),
}

/// What a page edits and reads: the target's own task settings (`raw`) and the default ones the hotkey's `UseDefault*`
/// sections fall back to (`defaults`). A default task reads and writes `raw` alone.
#[derive(Clone, Copy)]
pub(crate) struct Ctx {
    pub(crate) store: AppStore,
    pub(crate) target: Target,
    raw: Signal<TaskSettings>,
    defaults: Signal<TaskSettings>,
    /// `ApplicationConfig.NameParserAutoIncrementNumber`, shown by the file naming page.
    pub(crate) auto_increment: Signal<i64>,
    /// Toolbar customization modal state (shared by Region Capture and Image Editor pages).
    pub(crate) toolbar_customize_open: Signal<bool>,
    pub(crate) toolbar_customize_is_region: Signal<bool>,
    pub(crate) toolbar_customize_layout: Signal<sharex_nsh_editor::toolbar_items::ToolbarLayout>,
}

impl Ctx {
    pub(crate) fn new(store: AppStore, target: Target) -> Self {
        let defaults = load_app_config().default_task_settings;
        let raw = match target {
            Target::Default => defaults.clone(),
            Target::Hotkey(i) => store
                .hotkeys
                .with(|v| v.get(i).map(|h| h.task_settings.clone()))
                .unwrap_or_default(),
        };
        Self {
            store,
            target,
            raw: signal(raw),
            defaults: signal(defaults),
            auto_increment: signal(load_app_config().name_parser_auto_increment_number),
            toolbar_customize_open: signal(false),
            toolbar_customize_is_region: signal(false),
            toolbar_customize_layout: signal(
                sharex_nsh_editor::toolbar_items::ToolbarLayout::editor(&[]),
            ),
        }
    }

    /// The value shown at `path`: a hotkey's own section, or the default one while it uses those.
    pub(crate) fn get(&self, path: &str) -> Value {
        match self.target {
            Target::Default => self.raw.with(|t| t.get_path(path)),
            Target::Hotkey(_) => self
                .raw
                .with(|t| self.defaults.with(|d| t.resolved_path(d, path))),
        }
    }

    /// Whether the target edits a section itself (`UseDefault*` false); always for the default task.
    pub(crate) fn overrides(&self, use_default_flag: &str) -> bool {
        self.target == Target::Default
            || !self
                .raw
                .with(|t| t.get_path(use_default_flag))
                .as_bool()
                .unwrap_or(true)
    }

    /// Changes one value of the target and saves that one path only.
    pub(crate) fn write(&self, path: &'static str, value: Value) {
        let defaults = self.defaults.get_untracked();
        self.raw.update(|t| {
            t.ensure_section(path, &defaults);
            t.set_path(path, value.clone());
        });
        self.persist(move |task, defaults| {
            task.ensure_section(path, defaults);
            task.set_path(path, value);
        });
    }

    /// Runs an arbitrary mutation on the target's `TaskSettings` in both the live copy and the persisted store.
    pub(crate) fn edit_task(&self, edit: impl Fn(&mut TaskSettings, &TaskSettings) + 'static) {
        let edit = std::sync::Arc::new(edit);
        let defaults = self.defaults.get_untracked();
        let edit_raw = edit.clone();
        self.raw.update(move |t| edit_raw(t, &defaults));
        self.persist(move |task, defaults| edit(task, defaults));
    }

    /// Saves a change of the target's task settings: applied to the config's default task, or to the hotkey as it is
    /// now (its job and destinations are the store's and may have changed meanwhile).
    fn persist(&self, edit: impl FnOnce(&mut TaskSettings, &TaskSettings) + 'static) {
        match self.target {
            Target::Default => update_app_config(move |cfg| {
                let defaults = TaskSettings::default();
                edit(&mut cfg.default_task_settings, &defaults);
            }),
            Target::Hotkey(i) => {
                let defaults = self.defaults.get_untracked();
                self.store.edit_hotkeys(move |list| {
                    if let Some(h) = list.get_mut(i) {
                        edit(&mut h.task_settings, &defaults);
                    }
                });
            }
        }
    }

    /// The "Override ... settings" check: on, the section is the hotkey's own, starting from the default values.
    pub(crate) fn set_override(
        &self,
        use_default_flag: &'static str,
        section: &'static str,
        on: bool,
    ) {
        let defaults = self.defaults.get_untracked();
        let change = move |t: &mut TaskSettings, defaults: &TaskSettings| {
            t.set_path(use_default_flag, Value::Bool(!on));
            if on {
                t.ensure_section(section, defaults);
            }
        };
        self.raw.update(|t| change(t, &defaults));
        self.persist(change);
    }
}

/// When a row is shown.
#[derive(Clone, Copy)]
pub(crate) enum Show {
    Always,
    /// The value at the path is one of these names.
    Is(&'static str, &'static [&'static str]),
    /// The bool at the path has this value.
    Flag(&'static str, bool),
}

/// When a row can be edited, besides the page being the default task's own.
#[derive(Clone, Copy)]
pub(crate) enum Gate {
    Always,
    /// The bool at the path is true.
    Flag(&'static str),
    /// The bool at the path is false.
    Not(&'static str),
}

/// The texts of a combo box's choices.
#[derive(Clone, Copy)]
pub(crate) enum Choices {
    /// A localized enum: its C# type name and the value names.
    Enum(&'static str, &'static [&'static str]),
    /// The image formats (WebP has no localized text of its own).
    ImageFormat,
    /// Value names with the text key of each.
    Keys(&'static [(&'static str, Key)]),
    /// `0` to `9`.
    Digits,
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Check,
    /// An `int`: a typed fraction is dropped.
    Int(f64, f64),
    Float(f64, f64),
    Text,
    /// A text box without a label, across the card.
    Bare,
    Combo(Choices),
    /// Part `index` of `parts` in a `"a, b, c"` string (a size is 2 parts, a region 4).
    Part {
        index: usize,
        parts: usize,
        min: f64,
        max: f64,
    },
    /// A `List<string>` typed as comma separated entries.
    List,
    /// A text box over a "..." button that picks a file or a folder into it.
    Browse(Pick),
    /// A button that does something (`Act`), its text the label.
    Button(Act),
    /// A hint line: the label's text, no control.
    Hint,
    /// A hint with the setting's value inside: `prefix` (the label) + value + `suffix`.
    Sample(&'static str),
    /// The name pattern at `path` parsed with a sample image (the live "Preview:" line).
    NamePreview {
        window: bool,
    },
    /// `NameParserAutoIncrementNumber`: an application setting, edited here as in the GPUI page.
    AutoIncrement,
    /// A time zone list: the zones, one chosen.
    TimeZone,
    /// A color (`#AARRGGBB`) edited as hex text with a swatch.
    Color,
    /// A list of items edited with Add / Edit / Remove buttons (`settings_task_lists.rs`).
    Editor(Lists),
    /// A toast monitor picker (`TaskSettingsWindow_ToastMonitorScreen0123` / `NotConnected0`).
    ToastMonitor,
    /// The custom Screen recorder tab (`settings_task_recorder.rs`).
    ScreenRecorder,
}

/// What a browse button picks.
#[derive(Clone, Copy)]
pub(crate) enum Pick {
    /// A WAV file (`TaskSettingsWindow_ChooseAudioFile`).
    Sound,
    /// A program (`TaskSettingsWindow_ChooseProgram`).
    Program,
    /// A watch folder (`TaskSettingsWindow_ChooseWatchFolder`).
    WatchFolder,
    /// A screenshots folder (`TaskSettingsWindow_ChooseScreenshotsFolder`).
    ScreenshotsFolder,
}

/// What a button does.
#[derive(Clone, Copy)]
pub(crate) enum Act {
    /// "Image effects configuration...": opens the image effects tool.
    ImageEffects,
    /// "Select region...": opens the Region overlay in SelectOnly mode and stores `CaptureCustomRegion`.
    SelectRegion,
    /// "Customize toolbar..." on the Region Capture page.
    CustomizeRegionToolbar,
    /// "Customize toolbar..." on the Image Editor page.
    CustomizeEditorToolbar,
}

/// The variables a name or format box offers in its code menu (`code_menu.rs`).
#[derive(Clone, Copy)]
pub(crate) enum Codes {
    /// `code_menu::filename`, leaving these patterns out.
    Filename(&'static [&'static str]),
    PixelInfo,
    UploadInfo,
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    label: Option<Key>,
    path: &'static str,
    kind: Kind,
    show: Show,
    gate: Gate,
    codes: Option<Codes>,
}

impl Row {
    const fn new(label: Option<Key>, path: &'static str, kind: Kind) -> Self {
        Self {
            label,
            path,
            kind,
            show: Show::Always,
            gate: Gate::Always,
            codes: None,
        }
    }
    pub(crate) const fn show(mut self, show: Show) -> Self {
        self.show = show;
        self
    }
    pub(crate) const fn gate(mut self, path: &'static str) -> Self {
        self.gate = Gate::Flag(path);
        self
    }
    pub(crate) const fn gate_not(mut self, path: &'static str) -> Self {
        self.gate = Gate::Not(path);
        self
    }
    pub(crate) const fn codes(mut self, codes: Codes) -> Self {
        self.codes = Some(codes);
        self
    }
}

pub(crate) const fn check(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Check)
}
pub(crate) const fn int(label: Key, path: &'static str, min: f64, max: f64) -> Row {
    Row::new(Some(label), path, Kind::Int(min, max))
}
pub(crate) const fn float(label: Key, path: &'static str, min: f64, max: f64) -> Row {
    Row::new(Some(label), path, Kind::Float(min, max))
}
pub(crate) const fn text_row(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Text)
}
pub(crate) const fn bare(path: &'static str) -> Row {
    Row::new(None, path, Kind::Bare)
}
pub(crate) const fn combo(label: Key, path: &'static str, choices: Choices) -> Row {
    Row::new(Some(label), path, Kind::Combo(choices))
}
pub(crate) const fn part(
    label: Key,
    path: &'static str,
    index: usize,
    parts: usize,
    min: f64,
    max: f64,
) -> Row {
    Row::new(
        Some(label),
        path,
        Kind::Part {
            index,
            parts,
            min,
            max,
        },
    )
}
pub(crate) const fn list_row(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::List)
}
pub(crate) const fn browse(path: &'static str, pick: Pick) -> Row {
    Row::new(None, path, Kind::Browse(pick))
}
pub(crate) const fn action(label: Key, act: Act) -> Row {
    Row::new(Some(label), "", Kind::Button(act))
}
pub(crate) const fn hint(label: Key) -> Row {
    Row::new(Some(label), "", Kind::Hint)
}
/// The label, the value at `path` and `suffix` as one hint line.
pub(crate) const fn sample(label: Key, path: &'static str, suffix: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Sample(suffix))
}
pub(crate) const fn name_preview(label: Key, path: &'static str, window: bool) -> Row {
    Row::new(Some(label), path, Kind::NamePreview { window })
}
pub(crate) const fn auto_increment(label: Key) -> Row {
    Row::new(Some(label), "", Kind::AutoIncrement)
}
pub(crate) const fn time_zone(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::TimeZone)
}
pub(crate) const fn color(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Color)
}
/// A list editor at `path`; `label` is the text beside its single button, if any.
pub(crate) const fn editor(label: Option<Key>, path: &'static str, lists: Lists) -> Row {
    Row::new(label, path, Kind::Editor(lists))
}

/// The screen recorder tab (`settings_task_recorder.rs`).
pub(crate) const fn screen_recorder() -> Row {
    Row::new(None, "CaptureSettings", Kind::ScreenRecorder)
}

pub(crate) struct Card {
    pub(crate) title: Key,
    pub(crate) show: Show,
    pub(crate) rows: &'static [Row],
}

/// A page of the task settings: its place in the navigation (`level` 1 is under the page before), its icon and cards.
pub(crate) struct Tab {
    pub(crate) title: Key,
    pub(crate) icon: &'static str,
    pub(crate) level: u8,
    /// The `UseDefault*` flag and section a hotkey's page edits: the cards are editable only while the hotkey
    /// overrides that section.
    pub(crate) section: Option<Section>,
    /// Whether the page starts with the "Override ... settings" check of its section (a hotkey's page only).
    pub(crate) override_card: bool,
    pub(crate) cards: &'static [Card],
}

#[derive(Clone, Copy)]
pub(crate) struct Section {
    pub(crate) flag: &'static str,
    pub(crate) name: &'static str,
    pub(crate) label: Key,
}

const TOAST_ACTIONS: Choices = Choices::Enum(
    "ToastClickAction",
    &[
        "CloseNotification",
        "AnnotateImage",
        "CopyImageToClipboard",
        "CopyFile",
        "CopyFilePath",
        "CopyUrl",
        "OpenFile",
        "OpenFolder",
        "OpenUrl",
        "Upload",
        "PinToScreen",
        "DeleteFile",
    ],
);

const PNG_FILTERS: Choices = Choices::Keys(&[
    ("AllFilters", m::TaskSettingsWindow_PNGFilterAutomatic),
    ("None", m::TaskSettingsWindow_PNGFilterNone),
    ("Sub", m::TaskSettingsWindow_PNGFilterSub),
    ("Up", m::TaskSettingsWindow_PNGFilterUp),
    ("Avg", m::TaskSettingsWindow_PNGFilterAverage),
    ("Paeth", m::TaskSettingsWindow_PNGFilterPaeth),
]);

const JPEG_SUBSAMPLING: Choices = Choices::Keys(&[
    ("Downsample420", m::TaskSettingsWindow_JPEGSubsampling420),
    ("Downsample422", m::TaskSettingsWindow_JPEGSubsampling422),
    ("Downsample444", m::TaskSettingsWindow_JPEGSubsampling444),
]);

const IMAGE_FORMAT: &str = "ImageSettings.ImageFormat";
const WEBP_LOSSLESS: &str = "ImageSettings.ImageWebPLossless";
const TOAST_ON: &str = "GeneralSettings.ShowToastNotificationAfterTaskCompleted";
const TOAST_BUTTONS: &str = "GeneralSettings.ToastWindowButtons";
const TOAST_SIZE: &str = "GeneralSettings.ToastWindowSize";
const REGION: &str = "CaptureSettings.CaptureCustomRegion";

pub(crate) const NOTIFICATIONS: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_Sounds,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_PlaySoundAfterCaptureIsMade,
                "GeneralSettings.PlaySoundAfterCapture",
            ),
            check(
                m::TaskSettingsWindow_PlaySoundAfterTaskIsCompleted,
                "GeneralSettings.PlaySoundAfterUpload",
            ),
            check(
                m::TaskSettingsWindow_PlaySoundAfterActionIsCompleted,
                "GeneralSettings.PlaySoundAfterAction",
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_ToastNotification,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ShowToastNotificationAfterTaskIsCompleted,
                TOAST_ON,
            ),
            float(
                m::TaskSettingsWindow_DurationSeconds,
                "GeneralSettings.ToastWindowDuration",
                0.0,
                60.0,
            )
            .gate(TOAST_ON),
            float(
                m::TaskSettingsWindow_FadeDurationSeconds,
                "GeneralSettings.ToastWindowFadeDuration",
                0.0,
                10.0,
            )
            .gate(TOAST_ON),
            combo(
                m::TaskSettingsWindow_Placement,
                "GeneralSettings.ToastWindowPlacement",
                Choices::Enum(
                    "ImageContentAlignment",
                    &[
                        "TopLeft",
                        "TopCenter",
                        "TopRight",
                        "MiddleLeft",
                        "MiddleCenter",
                        "MiddleRight",
                        "BottomLeft",
                        "BottomCenter",
                        "BottomRight",
                    ],
                ),
            )
            .gate(TOAST_ON),
            Row::new(
                Some(m::TaskSettingsWindow_Monitor),
                "GeneralSettings.ToastWindowMonitor",
                Kind::ToastMonitor,
            )
            .gate(TOAST_ON),
            part(m::TaskSettingsWindow_Width, TOAST_SIZE, 0, 2, 100.0, 2000.0).gate(TOAST_ON),
            part(m::TaskSettingsWindow_Height, TOAST_SIZE, 1, 2, 50.0, 2000.0).gate(TOAST_ON),
            combo(
                m::TaskSettingsWindow_LeftClickAction,
                "GeneralSettings.ToastWindowLeftClickAction",
                TOAST_ACTIONS,
            )
            .gate(TOAST_ON),
            combo(
                m::TaskSettingsWindow_RightClickAction,
                "GeneralSettings.ToastWindowRightClickAction",
                TOAST_ACTIONS,
            )
            .gate(TOAST_ON),
            combo(
                m::TaskSettingsWindow_MiddleClickAction,
                "GeneralSettings.ToastWindowMiddleClickAction",
                TOAST_ACTIONS,
            )
            .gate(TOAST_ON),
            int(
                m::TaskSettingsWindow_NotificationButtonSize,
                "GeneralSettings.ToastWindowButtonSize",
                16.0,
                128.0,
            )
            .gate(TOAST_ON),
            editor(
                Some(m::TaskSettingsWindow_NotificationButtonsLabel),
                TOAST_BUTTONS,
                Lists::NotificationButtons,
            )
            .gate(TOAST_ON),
            check(
                m::TaskSettingsWindow_AutomaticallyHideOnScreenCapture,
                "GeneralSettings.ToastWindowAutoHide",
            )
            .gate(TOAST_ON),
            check(
                m::TaskSettingsWindow_DisableToastNotificationsOnFullscreen,
                "GeneralSettings.DisableNotificationsOnFullscreen",
            )
            .gate(TOAST_ON),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_CustomSounds,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_UseCustomCaptureSound,
                "GeneralSettings.UseCustomCaptureSound",
            ),
            browse("GeneralSettings.CustomCaptureSoundPath", Pick::Sound)
                .gate("GeneralSettings.UseCustomCaptureSound"),
            check(
                m::TaskSettingsWindow_UseCustomTaskCompletedSound,
                "GeneralSettings.UseCustomTaskCompletedSound",
            ),
            browse("GeneralSettings.CustomTaskCompletedSoundPath", Pick::Sound)
                .gate("GeneralSettings.UseCustomTaskCompletedSound"),
            check(
                m::TaskSettingsWindow_UseCustomActionCompletedSound,
                "GeneralSettings.UseCustomActionCompletedSound",
            ),
            browse(
                "GeneralSettings.CustomActionCompletedSoundPath",
                Pick::Sound,
            )
            .gate("GeneralSettings.UseCustomActionCompletedSound"),
            check(
                m::TaskSettingsWindow_UseCustomErrorSound,
                "GeneralSettings.UseCustomErrorSound",
            ),
            browse("GeneralSettings.CustomErrorSoundPath", Pick::Sound)
                .gate("GeneralSettings.UseCustomErrorSound"),
        ],
    },
];

pub(crate) const IMAGE: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_ImageQuality,
        show: Show::Always,
        rows: &[
            combo(m::TaskSettingsWindow_ImageFormat, IMAGE_FORMAT, Choices::ImageFormat),
            combo(
                m::TaskSettingsWindow_PNGBitDepth,
                "ImageSettings.ImagePNGBitDepth",
                Choices::Enum("PNGBitDepth", &["Default", "Automatic", "Bit32", "Bit24"]),
            )
            .show(Show::Is(IMAGE_FORMAT, &["PNG"])),
            combo(m::TaskSettingsWindow_PNGCompressionLevel, "ImageSettings.ImagePNGCompressionLevel", Choices::Digits)
                .show(Show::Is(IMAGE_FORMAT, &["PNG"])),
            hint(m::TaskSettingsWindow_PNGCompressionHint).show(Show::Is(IMAGE_FORMAT, &["PNG"])),
            combo(m::TaskSettingsWindow_PNGFilter, "ImageSettings.ImagePNGFilter", PNG_FILTERS).show(Show::Is(IMAGE_FORMAT, &["PNG"])),
            int(m::TaskSettingsWindow_JPEGQuality, "ImageSettings.ImageJPEGQuality", 0.0, 100.0).show(Show::Is(IMAGE_FORMAT, &["JPEG"])),
            combo(m::TaskSettingsWindow_JPEGSubsampling, "ImageSettings.ImageJPEGSubsampling", JPEG_SUBSAMPLING)
                .show(Show::Is(IMAGE_FORMAT, &["JPEG"])),
            hint(m::TaskSettingsWindow_JPEGSubsamplingHint).show(Show::Is(IMAGE_FORMAT, &["JPEG"])),
            combo(
                m::TaskSettingsWindow_GIFQuality,
                "ImageSettings.ImageGIFQuality",
                Choices::Enum("GIFQuality", &["Default", "Bit8", "Bit4", "Grayscale", "Adaptive"]),
            )
            .show(Show::Is(IMAGE_FORMAT, &["GIF"])),
            combo(
                m::TaskSettingsWindow_BMPBitDepth,
                "ImageSettings.ImageBMPBitDepth",
                Choices::Enum("BMPBitDepth", &["Automatic", "Bit32", "Bit24"]),
            )
            .show(Show::Is(IMAGE_FORMAT, &["BMP"])),
            check(m::TaskSettingsWindow_WebPLossless, WEBP_LOSSLESS).show(Show::Is(IMAGE_FORMAT, &["WEBP"])),
            int(m::TaskSettingsWindow_WebPQuality, "ImageSettings.ImageWebPQuality", 0.0, 100.0)
                .show(Show::Flag(WEBP_LOSSY, true)),
            int(m::TaskSettingsWindow_WebPCompressionEffort, "ImageSettings.ImageWebPCompressionEffort", 0.0, 100.0)
                .show(Show::Flag(WEBP_LOSSLESS_FORMAT, true)),
            hint(m::TaskSettingsWindow_WebPCompressionEffortHint).show(Show::Flag(WEBP_LOSSLESS_FORMAT, true)),
            combo(
                m::TaskSettingsWindow_IfFileExists,
                "ImageSettings.FileExistAction",
                Choices::Enum("FileExistAction", &["Ask", "Overwrite", "UniqueName", "Cancel"]),
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_AutomaticJPEG,
        show: Show::Flag(IMAGE_IS_JPEG, false),
        rows: &[
            check(m::TaskSettingsWindow_UseJPEGIfImageSizeIsBiggerThanTheSpecifiedSize, "ImageSettings.ImageAutoUseJPEG"),
            int(m::TaskSettingsWindow_SizeLimitKB, "ImageSettings.ImageAutoUseJPEGSize", 0.0, i32::MAX as f64)
                .gate("ImageSettings.ImageAutoUseJPEG"),
            check(
                m::TaskSettingsWindow_AdjustJPEGQualityAutomaticallyToKeepImageSizeNearTheSpecifiedSize,
                "ImageSettings.ImageAutoJPEGQuality",
            )
            .gate("ImageSettings.ImageAutoUseJPEG"),
        ],
    },
];

/// Stands for "the image format is JPEG" in [`Show::Flag`]: the Automatic JPEG card hides while it is.
const IMAGE_IS_JPEG: &str = "@ImageIsJpeg";
/// "The format is WebP and lossy" and "the format is WebP and lossless" in [`Show::Flag`].
const WEBP_LOSSY: &str = "@WebPLossy";
const WEBP_LOSSLESS_FORMAT: &str = "@WebPLossless";
const CAN_HIDE_TASKBAR: &str = "@CanHideTaskbar";
const CAN_HIDE_DESKTOP_ICONS: &str = "@CanHideDesktopIcons";
const CAN_CORRECT_HDR: &str = "@CanCorrectHdr";
pub(crate) const CAN_USE_OMASNAP: &str = "@CanUseOmaSnap";

pub(crate) const CAPTURE: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_Screenshots,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ShowCursorInScreenshots,
                "CaptureSettings.ShowCursor",
            ),
            float(
                m::TaskSettingsWindow_ScreenshotDelaySeconds,
                "CaptureSettings.ScreenshotDelay",
                0.0,
                60.0,
            ),
            check(
                m::TaskSettingsWindow_CaptureWindowWithTransparency,
                "CaptureSettings.CaptureTransparent",
            ),
            check(
                m::TaskSettingsWindow_CaptureWindowWithShadow,
                "CaptureSettings.CaptureShadow",
            )
            .gate("CaptureSettings.CaptureTransparent"),
            int(
                m::TaskSettingsWindow_ShadowOffset,
                "CaptureSettings.CaptureShadowOffset",
                0.0,
                1000.0,
            )
            .gate("CaptureSettings.CaptureTransparent"),
            check(
                m::TaskSettingsWindow_CaptureClientAreaForWindowCaptures,
                "CaptureSettings.CaptureClientArea",
            ),
            check(
                m::TaskSettingsWindow_HideTaskbarWhenItIntersectsACapturedWindow,
                "CaptureSettings.CaptureAutoHideTaskbar",
            )
            .show(Show::Flag(CAN_HIDE_TASKBAR, true)),
            check(
                m::TaskSettingsWindow_AutomaticallyHideDesktopIcons,
                "CaptureSettings.CaptureAutoHideDesktopIcons",
            )
            .show(Show::Flag(CAN_HIDE_DESKTOP_ICONS, true)),
            check(
                m::TaskSettingsWindow_HDRScreenshotColorCorrector,
                "CaptureSettings.HDRScreenshotColorCorrection",
            )
            .show(Show::Flag(CAN_CORRECT_HDR, true)),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_PreconfiguredRegion,
        show: Show::Always,
        rows: &[
            part(m::TaskSettingsWindow_X, REGION, 0, 4, -100000.0, 100000.0),
            part(m::TaskSettingsWindow_Y, REGION, 1, 4, -100000.0, 100000.0),
            part(m::TaskSettingsWindow_Width, REGION, 2, 4, 0.0, 100000.0),
            part(m::TaskSettingsWindow_Height, REGION, 3, 4, 0.0, 100000.0),
            action(
                m::TaskSettingsWindow_SelectRegionWithEllipsis,
                Act::SelectRegion,
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_PreconfiguredWindow,
        show: Show::Always,
        rows: &[text_row(
            m::TaskSettingsWindow_WindowTitle,
            "CaptureSettings.CaptureCustomWindow",
        )],
    },
];

/// `TaskSettingsAdvanced`'s properties in the C# order, one card per `[Category]`.
pub(crate) const ADVANCED: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_General,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ProcessImagesDuringFileUpload,
                "AdvancedSettings.ProcessImagesDuringFileUpload",
            ),
            check(
                m::TaskSettingsWindow_ProcessImagesDuringClipboardUpload,
                "AdvancedSettings.ProcessImagesDuringClipboardUpload",
            ),
            check(
                m::TaskSettingsWindow_ProcessImagesDuringExtensionUpload,
                "AdvancedSettings.ProcessImagesDuringExtensionUpload",
            ),
            check(
                m::TaskSettingsWindow_UseAfterCaptureTasksDuringFileUpload,
                "AdvancedSettings.UseAfterCaptureTasksDuringFileUpload",
            ),
            check(
                m::TaskSettingsWindow_TextTaskSaveAsFile,
                "AdvancedSettings.TextTaskSaveAsFile",
            ),
            check(
                m::TaskSettingsWindow_AutoClearClipboard,
                "AdvancedSettings.AutoClearClipboard",
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_Capture,
        show: Show::Always,
        rows: &[check(
            m::TaskSettingsWindow_RegionCaptureDisableAnnotation,
            "AdvancedSettings.RegionCaptureDisableAnnotation",
        )],
    },
    Card {
        title: m::TaskSettingsWindow_Upload,
        show: Show::Always,
        rows: &[
            list_row(
                m::TaskSettingsWindow_ImageExtensions,
                "AdvancedSettings.ImageExtensions",
            ),
            list_row(
                m::TaskSettingsWindow_TextExtensions,
                "AdvancedSettings.TextExtensions",
            ),
            check(
                m::TaskSettingsWindow_EarlyCopyURL,
                "AdvancedSettings.EarlyCopyURL",
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_UploadText,
        show: Show::Always,
        rows: &[
            text_row(
                m::TaskSettingsWindow_TextFileExtension,
                "AdvancedSettings.TextFileExtension",
            ),
            text_row(
                m::TaskSettingsWindow_TextFormat,
                "AdvancedSettings.TextFormat",
            ),
            text_row(
                m::TaskSettingsWindow_TextCustom,
                "AdvancedSettings.TextCustom",
            ),
            check(
                m::TaskSettingsWindow_TextCustomEncodeInput,
                "AdvancedSettings.TextCustomEncodeInput",
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_AfterUpload,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ResultForceHTTPS,
                "AdvancedSettings.ResultForceHTTPS",
            ),
            text_row(
                m::TaskSettingsWindow_ClipboardContentFormat,
                "AdvancedSettings.ClipboardContentFormat",
            ),
            text_row(
                m::TaskSettingsWindow_BalloonTipContentFormat,
                "AdvancedSettings.BalloonTipContentFormat",
            ),
            text_row(
                m::TaskSettingsWindow_OpenURLFormat,
                "AdvancedSettings.OpenURLFormat",
            ),
            int(
                m::TaskSettingsWindow_AutoShortenURLLength,
                "AdvancedSettings.AutoShortenURLLength",
                i32::MIN as f64,
                i32::MAX as f64,
            ),
            check(
                m::TaskSettingsWindow_AutoCloseAfterUploadForm,
                "AdvancedSettings.AutoCloseAfterUploadForm",
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_NamePattern,
        show: Show::Always,
        rows: &[
            int(
                m::TaskSettingsWindow_NamePatternMaxLength,
                "AdvancedSettings.NamePatternMaxLength",
                i32::MIN as f64,
                i32::MAX as f64,
            ),
            int(
                m::TaskSettingsWindow_NamePatternMaxTitleLength,
                "AdvancedSettings.NamePatternMaxTitleLength",
                i32::MIN as f64,
                i32::MAX as f64,
            ),
        ],
    },
];

type Working = Ctx;

fn value_at(ts: Working, path: &str) -> Value {
    ts.get(path)
}

fn flag(ts: Working, path: &str) -> bool {
    let webp = || value_at(ts, IMAGE_FORMAT).as_str() == Some("WEBP");
    match path {
        IMAGE_IS_JPEG => return value_at(ts, IMAGE_FORMAT).as_str() == Some("JPEG"),
        WEBP_LOSSY => return webp() && !flag(ts, WEBP_LOSSLESS),
        WEBP_LOSSLESS_FORMAT => return webp() && flag(ts, WEBP_LOSSLESS),
        CAN_HIDE_TASKBAR => return sharex_capture::CAN_HIDE_TASKBAR,
        CAN_HIDE_DESKTOP_ICONS => return sharex_capture::CAN_HIDE_DESKTOP_ICONS,
        CAN_CORRECT_HDR => return sharex_capture::CAN_CORRECT_HDR,
        CAN_USE_OMASNAP => return crate::omasnap::is_available(),
        _ => {}
    }
    value_at(ts, path).as_bool().unwrap_or(false)
}

/// Whether the row is shown for the current values.
fn shown(ts: Working, show: Show) -> bool {
    match show {
        Show::Always => true,
        Show::Is(path, names) => value_at(ts, path)
            .as_str()
            .is_some_and(|v| names.contains(&v)),
        Show::Flag(path, want) => flag(ts, path) == want,
    }
}

fn enabled(ts: Working, gate: Gate) -> bool {
    match gate {
        Gate::Always => true,
        Gate::Flag(path) => flag(ts, path),
        Gate::Not(path) => !flag(ts, path),
    }
}

/// Changes one value in the working copy and saves that one path.
fn write(ts: Working, path: &'static str, value: Value) {
    ts.write(path, value);
}

fn parts_of(text: &str, parts: usize) -> Vec<i64> {
    let mut v: Vec<i64> = text
        .split(',')
        .map(|p| p.trim().parse().unwrap_or(0))
        .collect();
    v.resize(parts, 0);
    v
}

fn list_text(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// `Split(',', RemoveEmptyEntries | TrimEntries)`.
fn split_list(text: &str) -> Vec<Value> {
    text.split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|e| Value::String(e.to_owned()))
        .collect()
}

pub(crate) fn format_number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// The text and value name of each choice.
fn choice_list(choices: Choices) -> Vec<(String, &'static str)> {
    match choices {
        Choices::Enum(ty, names) => names
            .iter()
            .map(|n| (enum_description(ty, n).to_owned(), *n))
            .collect(),
        Choices::ImageFormat => ["PNG", "JPEG", "WEBP", "GIF", "BMP"]
            .into_iter()
            .map(|n| {
                let label = if n == "WEBP" {
                    sharex_l10n::enum_description("EImageFormat", n, "WebP")
                } else {
                    enum_description("EImageFormat", n)
                };
                (label.to_owned(), n)
            })
            .collect(),
        Choices::Keys(keys) => keys.iter().map(|(n, k)| (tr(*k).to_owned(), *n)).collect(),
        Choices::Digits => ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
            .into_iter()
            .map(|n| (n.to_owned(), n))
            .collect(),
    }
}

pub(crate) fn label_text(t: ShareXTheme, key: Key) -> impl IntoElement {
    text(tr(key))
        .text_size(px(13.0))
        .text_color(move || t.text())
}

pub(crate) fn text_box(
    t: ShareXTheme,
    width: Option<f32>,
    value: impl Fn() -> String + Copy + 'static,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    text_box_with(t, width, "", value, on_change)
}

/// A text box that shows `placeholder` while empty (the field's name, which also names it to a screen reader).
pub(crate) fn text_box_with(
    t: ShareXTheme,
    width: Option<f32>,
    placeholder: &'static str,
    value: impl Fn() -> String + Copy + 'static,
    on_change: impl Fn(String) + 'static,
) -> impl IntoElement {
    input()
        .value(value)
        .placeholder(placeholder.to_owned())
        .on_change(move |v: &str| on_change(v.to_owned()))
        .w(px(width.unwrap_or(280.0)))
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

pub(crate) fn labelled(t: ShareXTheme, label: Option<Key>, control: impl IntoElement) -> View {
    match label {
        Some(key) => view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .py_1()
            .child(label_text(t, key))
            .child(control),
        None => view().flex_row().items_center().py_1().child(control),
    }
}

/// The entries a row's code menu lists.
fn code_entries(codes: Codes) -> Vec<crate::code_menu::CodeEntry> {
    match codes {
        Codes::Filename(ignored) => crate::code_menu::filename(ignored),
        Codes::PixelInfo => crate::code_menu::PIXEL_INFO.to_vec(),
        Codes::UploadInfo => crate::code_menu::upload_info(),
    }
}

/// The code menu as an open panel under its box: a heading per submenu (`Window`, `Date and time`...) over the
/// variables of it, each as `pattern - description`; one press adds the pattern to the box.
pub(crate) fn code_panel(
    t: ShareXTheme,
    codes: Codes,
    insert: impl Fn(&'static str) + Copy + 'static,
) -> View {
    let mut panel = view()
        .gap_2()
        .p_2()
        .rounded(px(4.0))
        .border_1()
        .border_color(move || t.control_border());
    for (category, entries) in crate::code_menu::groups(&code_entries(codes)) {
        let mut chips = view().flex_row().flex_wrap().gap_1();
        for e in entries {
            let pattern = e.pattern;
            chips = chips.child(choice_chip(
                t,
                crate::code_menu::header(&e),
                || false,
                move || insert(pattern),
            ));
        }
        let mut group = view().gap_1();
        if let Some(category) = category {
            group = group.child(
                text(tr(category))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            );
        }
        panel = panel.child(group.child(chips));
    }
    panel
}

/// `{}`: the button that opens a box's code menu.
pub(crate) fn code_button(t: ShareXTheme, open: Signal<bool>) -> impl IntoElement {
    choice_chip(
        t,
        "{}",
        move || open.get(),
        move || open.update(|v| *v = !*v),
    )
}

/// A file or folder picked into `value` (`Browse`'s "..." button).
pub(crate) fn pick_into(pick: Pick, apply: impl Fn(String) + 'static) {
    let dialog = match pick {
        Pick::Sound => OpenDialog::files()
            .title(tr(m::TaskSettingsWindow_ChooseAudioFile))
            .filter(FileFilter::new("WAV", ["wav"])),
        Pick::Program => OpenDialog::files().title(tr(m::TaskSettingsWindow_ChooseProgram)),
        Pick::WatchFolder => {
            OpenDialog::folders().title(tr(m::TaskSettingsWindow_ChooseWatchFolder))
        }
        Pick::ScreenshotsFolder => {
            OpenDialog::folders().title(tr(m::TaskSettingsWindow_ChooseScreenshotsFolder))
        }
    };
    let picked = pick_paths(dialog);
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(p) = paths.into_iter().next()
        {
            apply(p.display().to_string());
        }
    });
}

/// `NameParser` of the live file name previews: a 1920x1080 image, the window title "Window title" for the window
/// capture pattern (`build_file_naming_preview_parser`).
fn preview_name(ts: Working, pattern: &str, window: bool) -> String {
    use sharex_core::name_parser::{NameParser, NameParserType, TimeZone};
    let mut parser = NameParser::new(NameParserType::FileName);
    parser.auto_increment_number = ts.auto_increment.get();
    parser.image_width = 1920;
    parser.image_height = 1080;
    if flag(ts, "UploadSettings.UseCustomTimeZone") {
        parser.custom_time_zone =
            serde_json::from_value::<TimeZone>(value_at(ts, "UploadSettings.CustomTimeZone")).ok();
    }
    parser.allow_file_read = false;
    if window {
        parser.window_text = Some(tr(m::TaskSettingsWindow_WindowTitle).to_string());
        parser.process_name = Some("ShareX".into());
    }
    parser.parse(pattern)
}

/// The system's time zones (id, label), listed once.
fn time_zones() -> &'static [(String, String)] {
    static ZONES: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    ZONES.get_or_init(|| {
        sharex_core::name_parser::TimeZone::system_time_zones()
            .into_iter()
            .map(|(i, l)| (i.to_string(), l.to_string()))
            .collect()
    })
}

/// The id of the time zone a task keeps (its object's `Id`), else UTC.
fn time_zone_id(v: &Value) -> String {
    serde_json::from_value::<sharex_core::name_parser::TimeZone>(v.clone())
        .map(|z| z.id().to_owned())
        .unwrap_or_else(|_| "UTC".into())
}

pub(crate) fn hint_text(
    t: ShareXTheme,
    content: impl Fn() -> String + 'static,
) -> impl IntoElement {
    text(content)
        .text_size(px(12.0))
        .text_color(move || t.text_secondary())
}

/// One row's editor.
fn row_view(t: ShareXTheme, ts: Working, row: Row, section: Option<Section>) -> View {
    let path = row.path;
    let ok = move || enabled(ts, row.gate) && section.is_none_or(|s| ts.overrides(s.flag));
    let codes = row.codes;
    let body: View = match row.kind {
        Kind::Check => view().child(setting_toggle_row(
            t,
            tr(row.label.expect("check rows have a label")),
            move || flag(ts, path),
            move |v| {
                if ok() {
                    write(ts, path, Value::Bool(v));
                }
            },
        )),
        Kind::Text | Kind::Bare => {
            let open = signal(false);
            let control = text_box(
                t,
                None,
                move || value_at(ts, path).as_str().unwrap_or_default().to_owned(),
                move |v| {
                    if ok() {
                        write(ts, path, Value::String(v));
                    }
                },
            );
            let line = match codes {
                Some(_) => view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(code_button(t, open))
                    .child(control),
                None => view().flex_row().items_center().child(control),
            };
            let mut body = view().child(if matches!(row.kind, Kind::Bare) {
                labelled(t, None, line)
            } else {
                labelled(t, row.label, line)
            });
            if let Some(codes) = codes {
                body = body.child(when(
                    move || open.get(),
                    move || {
                        code_panel(t, codes, move |pattern| {
                            if ok() {
                                let now =
                                    value_at(ts, path).as_str().unwrap_or_default().to_owned();
                                write(ts, path, Value::String(format!("{now}{pattern}")));
                            }
                        })
                    },
                ));
            }
            body
        }
        Kind::Int(min, max) | Kind::Float(min, max) | Kind::Part { min, max, .. } => {
            let (index, parts) = match row.kind {
                Kind::Part { index, parts, .. } => (index, parts),
                _ => (0, 1),
            };
            let is_float = matches!(row.kind, Kind::Float(..));
            let read = move || -> f64 {
                let v = value_at(ts, path);
                if parts > 1 {
                    parts_of(v.as_str().unwrap_or_default(), parts)[index] as f64
                } else {
                    v.as_f64().unwrap_or(0.0)
                }
            };
            // What was typed stays as typed; only a parsable number is stored.
            let draft = signal(format_number(read()));
            let last_seen = stored(std::cell::RefCell::new(read()));
            let control = text_box(
                t,
                Some(120.0),
                move || {
                    let live = read();
                    let changed = last_seen.with(|c| {
                        let prev = *c.borrow();
                        if (prev - live).abs() > f64::EPSILON {
                            *c.borrow_mut() = live;
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        let next_s = format_number(live);
                        draft.set(next_s.clone());
                        next_s
                    } else {
                        draft.get()
                    }
                },
                move |v| {
                    draft.set(v.clone());
                    if !ok() {
                        return;
                    }
                    let Ok(n) = v.trim().parse::<f64>() else {
                        return;
                    };
                    let n = n.clamp(min, max);
                    let value = if parts > 1 {
                        let mut all =
                            parts_of(value_at(ts, path).as_str().unwrap_or_default(), parts);
                        all[index] = n as i64;
                        Value::String(
                            all.iter()
                                .map(i64::to_string)
                                .collect::<Vec<_>>()
                                .join(", "),
                        )
                    } else if is_float {
                        Value::from(n)
                    } else {
                        Value::from(n.trunc() as i64)
                    };
                    write(ts, path, value);
                },
            );
            view().child(labelled(t, row.label, control))
        }
        Kind::List => {
            let draft = signal(list_text(&value_at(ts, path)));
            let control = text_box(
                t,
                None,
                move || draft.get(),
                move |v| {
                    draft.set(v.clone());
                    if ok() {
                        write(ts, path, Value::Array(split_list(&v)));
                    }
                },
            );
            view().child(labelled(t, row.label, control))
        }
        Kind::Combo(choices) => {
            let mut group = view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .justify_end();
            for (label, name) in choice_list(choices) {
                let current = move || {
                    let v = value_at(ts, path);
                    match v.as_str() {
                        Some(s) => s == name,
                        None => v.as_u64().map(|i| i.to_string()).as_deref() == Some(name),
                    }
                };
                let numeric = matches!(choices, Choices::Digits);
                group = group.child(choice_chip(t, label, current, move || {
                    if ok() {
                        let value = if numeric {
                            Value::from(name.parse::<i64>().unwrap_or(0))
                        } else {
                            Value::String(name.to_owned())
                        };
                        write(ts, path, value);
                    }
                }));
            }
            view().child(labelled(t, row.label, group))
        }
        Kind::Browse(pick) => {
            let control = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text_box(
                    t,
                    Some(320.0),
                    move || value_at(ts, path).as_str().unwrap_or_default().to_owned(),
                    move |v| {
                        if ok() {
                            write(ts, path, Value::String(v));
                        }
                    },
                ))
                .child(action_button(
                    t,
                    "...",
                    ActionVariant::Secondary,
                    move || {
                        if ok() {
                            pick_into(pick, move |p| write(ts, path, Value::String(p)));
                        }
                    },
                ));
            view().child(labelled(t, row.label, control))
        }
        Kind::Button(act) => {
            let label = row.label.expect("button rows have a label");
            view().flex_row().py_1().child(action_button(
                t,
                tr(label),
                ActionVariant::Secondary,
                move || {
                    if ok() {
                        match act {
                            Act::ImageEffects => ts
                                .store
                                .open_tool(crate::tools_views::ActiveTool::ImageEffects),
                            Act::SelectRegion => ts.store.start_select_region(move |rect| {
                                let val = format!(
                                    "{}, {}, {}, {}",
                                    rect.x, rect.y, rect.width, rect.height
                                );
                                write(ts, REGION, Value::String(val));
                            }),
                            Act::CustomizeRegionToolbar => {
                                let saved_val =
                                    ts.get("CaptureSettings.RegionCaptureOptions.ToolbarItems");
                                let saved: Vec<sharex_annotate::ToolbarItemOptions> =
                                    serde_json::from_value(saved_val).unwrap_or_default();
                                ts.toolbar_customize_is_region.set(true);
                                ts.toolbar_customize_layout
                                    .set(sharex_nsh_region::region_toolbar_layout(&saved, true));
                                ts.toolbar_customize_open.set(true);
                            }
                            Act::CustomizeEditorToolbar => {
                                let saved_val =
                                    ts.get("ToolsSettings.ImageEditorOptions.ToolbarItems");
                                let saved: Vec<sharex_annotate::ToolbarItemOptions> =
                                    serde_json::from_value(saved_val).unwrap_or_default();
                                ts.toolbar_customize_is_region.set(false);
                                ts.toolbar_customize_layout.set(
                                    sharex_nsh_editor::toolbar_items::ToolbarLayout::editor(&saved),
                                );
                                ts.toolbar_customize_open.set(true);
                            }
                        }
                    }
                },
            ))
        }
        Kind::Hint => view().py_1().child(hint_text(t, move || {
            tr(row.label.expect("hint rows have a label")).to_owned()
        })),
        Kind::Sample(suffix) => view().py_1().child(hint_text(t, move || {
            format!(
                "{}{}{suffix}",
                tr(row.label.expect("sample rows have a label")),
                value_at(ts, path).as_str().unwrap_or_default()
            )
        })),
        Kind::NamePreview { window } => {
            let name =
                move || preview_name(ts, value_at(ts, path).as_str().unwrap_or_default(), window);
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .py_1()
                .child(label_text(t, row.label.expect("preview rows have a label")))
                .child(hint_text(t, name))
        }
        Kind::AutoIncrement => {
            let draft = signal(ts.auto_increment.get_untracked().to_string());
            let control = text_box(
                t,
                Some(120.0),
                move || draft.get(),
                move |v| {
                    draft.set(v.clone());
                    if !ok() {
                        return;
                    }
                    if let Ok(n) = v.trim().parse::<i64>() {
                        let n = n.clamp(0, i32::MAX as i64);
                        ts.auto_increment.set(n);
                        update_app_config(move |cfg| cfg.name_parser_auto_increment_number = n);
                    }
                },
            );
            view().child(labelled(t, row.label, control))
        }
        Kind::TimeZone => {
            // The zones are many: a search box over the first few matches, the chosen zone named beside the label.
            let zones = time_zones();
            let query = signal(String::new());
            let chosen = move || {
                let id = time_zone_id(&value_at(ts, path));
                zones
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, l)| l.clone())
                    .unwrap_or(id)
            };
            let matching = move || -> Vec<usize> {
                let q = query.get().to_lowercase();
                (0..zones.len())
                    .filter(|&n| {
                        q.is_empty()
                            || zones[n].1.to_lowercase().contains(&q)
                            || zones[n].0.to_lowercase().contains(&q)
                    })
                    .take(8)
                    .collect()
            };
            let list = list(
                move || matching().len(),
                move |at: Position| {
                    let item = computed(move || matching().get(at.index()).copied());
                    let on = move || {
                        item.get()
                            .is_some_and(|n| time_zone_id(&value_at(ts, path)) == zones[n].0)
                    };
                    button()
                        .on_press(move || {
                            if let Some(n) = item.get()
                                && ok()
                                && let Ok(v) = serde_json::to_value(
                                    sharex_core::name_parser::TimeZone::from_id(&zones[n].0),
                                )
                            {
                                write(ts, path, v);
                            }
                        })
                        .w_full()
                        .h(px(28.0))
                        .px_3()
                        .items_center()
                        .rounded(px(4.0))
                        .bg(move || {
                            if on() {
                                t.control_bg_hover()
                            } else {
                                Hsla::transparent_black()
                            }
                        })
                        .child(
                            text(move || {
                                item.get().map(|n| zones[n].1.clone()).unwrap_or_default()
                            })
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                        )
                },
            );
            view()
                .gap_1()
                .child(labelled(t, row.label, hint_text(t, chosen)))
                .child(labelled(
                    t,
                    None,
                    text_box(t, Some(320.0), move || query.get(), move |v| query.set(v)),
                ))
                .child(list)
        }
        Kind::Color => {
            // A color is `#AARRGGBB` text with its swatch; only a valid color is kept (`ColorPickerDropdown`).
            let draft = signal(value_at(ts, path).as_str().unwrap_or_default().to_owned());
            let swatch = view()
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(move || t.control_border())
                .bg(move || {
                    sharex_theme::Rgba8::parse(&draft.get())
                        .map(|c| c.to_hsla())
                        .unwrap_or_else(Hsla::transparent_black)
                });
            let control = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(swatch)
                .child(text_box(
                    t,
                    Some(160.0),
                    move || draft.get(),
                    move |v| {
                        draft.set(v.clone());
                        if ok()
                            && let Some(c) = sharex_theme::Rgba8::parse(&v)
                        {
                            write(ts, path, Value::String(c.to_hex_argb()));
                        }
                    },
                ));
            view().child(labelled(t, row.label, control))
        }
        Kind::Editor(lists) => {
            crate::settings_task_lists::editor(t, ts, lists, row.label, path, ok)
        }
        Kind::ToastMonitor => toast_monitor_view(t, ts, ok),
        Kind::ScreenRecorder => {
            return crate::settings_task_recorder::screen_recorder_view(t, ts, ok);
        }
    };
    body.opacity(move || if ok() { 1.0_f32 } else { 0.45_f32 })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToastScreen {
    pub device: String,
    pub display_name: String,
    pub primary: bool,
    pub bounds: (i32, i32, u32, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToastMonitorChoice {
    pub monitor: &'static str,
    pub device: String,
    pub title: String,
}

fn monitor_number(device: &str) -> String {
    let digits = device.len() - device.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 {
        device[device.len() - digits..].to_string()
    } else {
        device.to_string()
    }
}

pub(crate) fn toast_monitor_choices(
    screens: &[ToastScreen],
    saved: &(String, String),
) -> Vec<ToastMonitorChoice> {
    let named = |monitor: &'static str| ToastMonitorChoice {
        monitor,
        device: String::new(),
        title: sharex_core::text::enum_description("ToastWindowMonitor", monitor).to_owned(),
    };
    let mut choices = vec![named("ActiveMonitor"), named("PrimaryMonitor")];
    let mut others: Vec<&ToastScreen> = screens
        .iter()
        .filter(|s| !s.primary && !s.device.is_empty())
        .collect();
    others.sort_by_key(|s| format!("{:0>4}", monitor_number(&s.device)));
    for screen in others {
        let name = if screen.display_name.is_empty() {
            &screen.device
        } else {
            &screen.display_name
        };
        let (x, y, w, h) = screen.bounds;
        let title = tr(m::TaskSettingsWindow_ToastMonitorScreen0123)
            .replace("{0}", &monitor_number(&screen.device))
            .replace("{1}", name)
            .replace("{2}", &format!("{w}x{h}"))
            .replace("{3}", &format!("{x}, {y}"));
        choices.push(ToastMonitorChoice {
            monitor: "SpecificMonitor",
            device: screen.device.clone(),
            title,
        });
    }
    let (monitor, device) = saved;
    if monitor == "SpecificMonitor"
        && !device.is_empty()
        && !choices
            .iter()
            .any(|c| c.device.eq_ignore_ascii_case(device))
    {
        let title = tr(m::TaskSettingsWindow_ToastMonitorNotConnected0)
            .replace("{0}", &monitor_number(device));
        choices.push(ToastMonitorChoice {
            monitor: "SpecificMonitor",
            device: device.clone(),
            title,
        });
    }
    choices
}

fn toast_monitor_index(choices: &[ToastMonitorChoice], monitor: &str, device: &str) -> usize {
    choices
        .iter()
        .position(|c| {
            c.monitor == monitor
                && (c.monitor != "SpecificMonitor" || c.device.eq_ignore_ascii_case(device))
        })
        .unwrap_or(0)
}

fn toast_monitor_view(t: ShareXTheme, ts: Working, ok: impl Fn() -> bool + Copy + 'static) -> View {
    const MONITOR: &str = "GeneralSettings.ToastWindowMonitor";
    const DEVICE: &str = "GeneralSettings.ToastWindowMonitorDeviceName";
    let screens: Vec<ToastScreen> = if !crate::store_settings::headless() {
        let names = sharex_capture::monitor_display_names();
        sharex_capture::monitors()
            .unwrap_or_default()
            .into_iter()
            .map(|mon| {
                let display_name = names
                    .iter()
                    .find(|(d, _)| d.eq_ignore_ascii_case(&mon.name))
                    .map(|(_, n)| n.clone())
                    .unwrap_or_default();
                ToastScreen {
                    device: mon.name,
                    display_name,
                    primary: mon.primary,
                    bounds: (
                        mon.bounds.x,
                        mon.bounds.y,
                        mon.bounds.width,
                        mon.bounds.height,
                    ),
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let saved_mon = value_at(ts, MONITOR)
        .as_str()
        .unwrap_or("ActiveMonitor")
        .to_owned();
    let saved_dev = value_at(ts, DEVICE).as_str().unwrap_or_default().to_owned();
    let raw_choices = toast_monitor_choices(&screens, &(saved_mon, saved_dev));
    let len = raw_choices.len();
    let titles: Vec<String> = raw_choices.iter().map(|c| c.title.clone()).collect();
    let choices = stored(raw_choices);
    let mut group = view()
        .flex_1()
        .min_w_0()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .justify_end();
    for (idx, title) in titles.into_iter().enumerate().take(len) {
        let current = move || {
            let mon = value_at(ts, MONITOR)
                .as_str()
                .unwrap_or("ActiveMonitor")
                .to_owned();
            let dev = value_at(ts, DEVICE).as_str().unwrap_or_default().to_owned();
            choices.with(|list| toast_monitor_index(list, &mon, &dev)) == idx
        };
        group = group.child(choice_chip(t, title, current, move || {
            if ok() {
                choices.with(|list| {
                    if let Some(c) = list.get(idx) {
                        write(ts, MONITOR, Value::String(c.monitor.to_owned()));
                        write(ts, DEVICE, Value::String(c.device.clone()));
                    }
                });
            }
        }));
    }
    view().child(labelled(t, Some(m::TaskSettingsWindow_Monitor), group))
}

fn text_matches_terms(haystack: &str, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let lower = haystack.to_lowercase();
    terms.iter().all(|term| lower.contains(term))
}

fn task_row_matches_terms(page_title: &str, card_title: &str, row: &Row, terms: &[String]) -> bool {
    let combined = match row.label {
        Some(label) => format!("{page_title} {card_title} {}", tr(label)),
        None => format!("{page_title} {card_title}"),
    };
    text_matches_terms(&combined, terms)
}

fn task_card_matches_terms(page_title: &str, c: &Card, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let ct = tr(c.title);
    if text_matches_terms(&format!("{page_title} {ct}"), terms) {
        return true;
    }
    c.rows
        .iter()
        .any(|r| task_row_matches_terms(page_title, ct, r, terms))
}

/// Whether a default-task settings tab (or any of its cards/rows) matches all search `terms`.
pub(crate) fn task_tab_matches_terms(tab_index: usize, tab: &Tab, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let page_title = tr(tab.title);
    let group_title = tr(m::ApplicationSettingsWindow_DefaultTaskSettings);
    if text_matches_terms(&format!("{group_title} {page_title}"), terms) {
        return true;
    }
    if tab_index == 0 {
        let cap_heading = tr(m::TaskSettingsWindow_AfterCaptureTasks);
        if text_matches_terms(&format!("{page_title} {cap_heading}"), terms)
            || AfterCaptureTasks::ALL.iter().any(|&(flag, _)| {
                text_matches_terms(
                    &format!(
                        "{page_title} {cap_heading} {}",
                        after_capture_task_description(flag)
                    ),
                    terms,
                )
            })
        {
            return true;
        }
        let up_heading = tr(m::TaskSettingsWindow_AfterUploadTasks);
        if text_matches_terms(&format!("{page_title} {up_heading}"), terms)
            || AfterUploadTasks::ALL.iter().any(|&(flag, _)| {
                text_matches_terms(
                    &format!(
                        "{page_title} {up_heading} {}",
                        after_upload_task_description(flag)
                    ),
                    terms,
                )
            })
        {
            return true;
        }
    }
    if tab.title == m::TaskSettingsWindow_Upload {
        let routes_heading = tr(m::DestinationRoutesWindow_FileTypeRoutes);
        if text_matches_terms(&format!("{page_title} {routes_heading}"), terms) {
            return true;
        }
    }
    tab.cards
        .iter()
        .any(|c| task_card_matches_terms(page_title, c, terms))
}

fn card_view(t: ShareXTheme, ts: Working, c: &'static Card, section: Option<Section>) -> View {
    card_view_filtered(t, ts, "", c, section, &[])
}

fn card_view_filtered(
    t: ShareXTheme,
    ts: Working,
    page_title: &'static str,
    c: &'static Card,
    section: Option<Section>,
    terms: &[String],
) -> View {
    if c.rows.len() == 1 && matches!(c.rows[0].kind, Kind::ScreenRecorder) {
        return row_view(t, ts, c.rows[0], section);
    }
    let ct = tr(c.title);
    let mut body = card(t).child(section_heading(t, ct));
    let header_matches =
        !terms.is_empty() && text_matches_terms(&format!("{page_title} {ct}"), terms);
    for row in c.rows {
        let row = *row;
        if !terms.is_empty()
            && !header_matches
            && !task_row_matches_terms(page_title, ct, &row, terms)
        {
            continue;
        }
        let show = row.show;
        body = body.child(when(
            move || shown(ts, show),
            move || row_view(t, ts, row, section),
        ));
    }
    body
}

/// The "Override ... settings" check of a hotkey's page.
fn override_card(t: ShareXTheme, ts: Working, s: Section) -> View {
    card(t).child(setting_toggle_row(
        t,
        tr(s.label),
        move || ts.overrides(s.flag),
        move |v| ts.set_override(s.flag, s.name, v),
    ))
}

/// The after-capture and after-upload tasks, switched on the store like the main window's toggles.
fn tasks_tab(store: AppStore) -> View {
    tasks_tab_filtered(store, "", &[])
}

fn tasks_tab_filtered(store: AppStore, page_title: &str, terms: &[String]) -> View {
    let t = store.theme;
    let cap_heading = tr(m::TaskSettingsWindow_AfterCaptureTasks);
    let cap_header_hit =
        !terms.is_empty() && text_matches_terms(&format!("{page_title} {cap_heading}"), terms);
    let mut after_capture = card(t).child(section_heading(t, cap_heading));
    let mut cap_rows = 0usize;
    for &(flag, _) in AfterCaptureTasks::ALL {
        let desc = after_capture_task_description(flag);
        if !terms.is_empty()
            && !cap_header_hit
            && !text_matches_terms(&format!("{page_title} {cap_heading} {desc}"), terms)
        {
            continue;
        }
        cap_rows += 1;
        after_capture = after_capture.child(setting_toggle_row(
            t,
            desc,
            move || store.after_capture.get().contains(flag),
            move |_| store.toggle_after_capture(flag),
        ));
    }

    let up_heading = tr(m::TaskSettingsWindow_AfterUploadTasks);
    let up_header_hit =
        !terms.is_empty() && text_matches_terms(&format!("{page_title} {up_heading}"), terms);
    let mut after_upload = card(t).child(section_heading(t, up_heading));
    let mut up_rows = 0usize;
    for &(flag, _) in AfterUploadTasks::ALL {
        let desc = after_upload_task_description(flag);
        if !terms.is_empty()
            && !up_header_hit
            && !text_matches_terms(&format!("{page_title} {up_heading} {desc}"), terms)
        {
            continue;
        }
        up_rows += 1;
        after_upload = after_upload.child(setting_toggle_row(
            t,
            desc,
            move || store.after_upload.get().contains(flag),
            move |_| store.toggle_after_upload(flag),
        ));
    }

    let mut out = view().gap_4();
    if terms.is_empty() || cap_rows > 0 {
        out = out.child(after_capture);
    }
    if terms.is_empty() || up_rows > 0 {
        out = out.child(after_upload);
    }
    out
}

fn index_or_first(index: i32, count: usize) -> usize {
    if index >= 0 && (index as usize) < count {
        index as usize
    } else {
        0
    }
}

fn file_type_label(table: &FileTypeRouteTable, ft: &FileTypeRef) -> String {
    table.file_type_name(ft)
}

/// The `FileExtensionDestinationRoutes` card on the Upload page (matching GPUI `upload_routes_card`).
fn upload_routes_card(t: ShareXTheme, ts: Working) -> View {
    let table = open_route_store().snapshot();
    let summary = tr(m::TaskSettingsWindow_RoutesSummary)
        .replace("{0}", &table.file_type_overrides.len().to_string())
        .replace("{1}", &table.routes.len().to_string())
        .replace("{2}", &table.instances.len().to_string());
    let mut c = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_FileExtensionDestinationRoutes),
        ))
        .child(hint_text(t, move || summary.clone()))
        .child(action_button(
            t,
            tr(m::TaskSettingsWindow_EditRoutes),
            ActionVariant::Secondary,
            move || {
                ts.store.open_view(MainView::DestinationSettings);
            },
        ));

    if ts.target != Target::Default && !table.routes.is_empty() {
        let hint_line = tr(m::TaskSettingsWindow_RouteOverridesHint)
            .replace("{0}", tr(m::TaskSettingsWindow_UseDefaultRoute));
        c = c.child(hint_text(t, move || hint_line.clone()));

        for route in &table.routes {
            let ft_key = route.file_type.to_key();
            let ft_name = file_type_label(&table, &route.file_type);
            let compat = table.compatible_instances_for(&route.file_type);
            let default_label = match table.instance_by_id(&route.instance_id) {
                Some(inst) => {
                    tr(m::TaskSettingsWindow_UseDefaultRouteOf).replace("{0}", &inst.name)
                }
                None => tr(m::TaskSettingsWindow_UseDefaultRoute).to_owned(),
            };
            let mut choices: Vec<(String, Option<String>)> = Vec::with_capacity(compat.len() + 1);
            choices.push((default_label, None));
            for inst in compat {
                choices.push((
                    format!("{} [{}]", inst.name, inst.uploader),
                    Some(inst.id.clone()),
                ));
            }
            let mut group = view()
                .flex_1()
                .min_w_0()
                .flex_row()
                .flex_wrap()
                .gap_1()
                .justify_end();
            for (label, cand_id) in choices {
                let key_get = stored(ft_key.clone());
                let key_set = ft_key.clone();
                let id_get = stored(cand_id.clone());
                let id_set = cand_id;
                group = group.child(choice_chip(
                    t,
                    label,
                    move || {
                        key_get.with(|k| {
                            id_get.with(|want| {
                                ts.raw.with(|raw| {
                                    let cur = raw
                                        .route_overrides
                                        .iter()
                                        .find(|o| o.file_type.eq_ignore_ascii_case(k))
                                        .and_then(|o| o.instance_id.as_deref());
                                    cur == want.as_deref()
                                })
                            })
                        })
                    },
                    move || {
                        let key = key_set.clone();
                        let chosen = id_set.clone();
                        ts.edit_task(move |task, _| {
                            task.route_overrides
                                .retain(|o| !o.file_type.eq_ignore_ascii_case(&key));
                            if let Some(inst_id) = chosen.clone() {
                                task.route_overrides.push(TaskRouteOverride {
                                    file_type: key.clone(),
                                    instance_id: Some(inst_id),
                                });
                            }
                        });
                    },
                ));
            }
            c = c.child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .py_1()
                    .child(
                        text(ft_name)
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(group),
            );
        }
    }
    c
}

/// The `Task` page of a hotkey's own task settings (matching GPUI `Pages::task_page`).
fn hotkey_task_tab(store: AppStore, ts: Working) -> View {
    let t = store.theme;

    // 1. Task card (Job + Description)
    let job_picker_open = signal(false);
    let current_job_label = move || hotkey_type_description(ts.raw.with(|r| r.job)).to_owned();
    let mut job_chips = view().flex_row().flex_wrap().gap_1();
    for job in HotkeyType::ALL {
        let label = hotkey_type_description(*job).to_owned();
        let job_val = *job;
        job_chips = job_chips.child(choice_chip(
            t,
            label,
            move || ts.raw.with(|r| r.job == job_val),
            move || {
                ts.edit_task(move |task, _| task.job = job_val);
                job_picker_open.set(false);
            },
        ));
    }
    let desc_draft = signal(ts.raw.with_untracked(|r| r.description.clone()));
    let task_card = card(t)
        .child(section_heading(t, tr(m::TaskSettingsWindow_Task)))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .py_1()
                .child(label_text(t, m::TaskSettingsWindow_TaskLabel))
                .child(choice_chip(
                    t,
                    current_job_label,
                    move || job_picker_open.get(),
                    move || job_picker_open.update(|v| *v = !*v),
                )),
        )
        .child(when(
            move || job_picker_open.get(),
            move || {
                view()
                    .p_2()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(move || t.control_border())
                    .child(job_chips.clone())
            },
        ))
        .child(labelled(
            t,
            Some(m::TaskSettingsWindow_Description),
            text_box(
                t,
                Some(300.0),
                move || desc_draft.get(),
                move |v| {
                    desc_draft.set(v.clone());
                    ts.edit_task(move |task, _| task.description = v.clone());
                },
            ),
        ));

    // 2. After capture tasks card
    let ac_overridden = move || ts.overrides("UseDefaultAfterCaptureJob");
    let mut after_capture = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_AfterCaptureTasks),
        ))
        .child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideAfterCaptureTasks),
            ac_overridden,
            move |on| {
                ts.edit_task(move |task, defaults| {
                    task.use_default_after_capture_job = !on;
                    if on && task.after_capture_job.0 == 0 {
                        task.after_capture_job = defaults.after_capture_job;
                    }
                });
            },
        ));
    for &(flag, _) in AfterCaptureTasks::ALL {
        after_capture = after_capture.child(
            view()
                .opacity(move || if ac_overridden() { 1.0_f32 } else { 0.45_f32 })
                .child(setting_toggle_row(
                    t,
                    after_capture_task_description(flag),
                    move || {
                        if ac_overridden() {
                            ts.raw.with(|r| r.after_capture_job.contains(flag))
                        } else {
                            ts.defaults.with(|d| d.after_capture_job.contains(flag))
                        }
                    },
                    move |_| {
                        if ac_overridden() {
                            ts.edit_task(move |task, _| task.after_capture_job.toggle(flag));
                        }
                    },
                )),
        );
    }

    // 3. After upload tasks card
    let au_overridden = move || ts.overrides("UseDefaultAfterUploadJob");
    let mut after_upload = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_AfterUploadTasks),
        ))
        .child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideAfterUploadTasks),
            au_overridden,
            move |on| {
                ts.edit_task(move |task, defaults| {
                    task.use_default_after_upload_job = !on;
                    if on && task.after_upload_job.0 == 0 {
                        task.after_upload_job = defaults.after_upload_job;
                    }
                });
            },
        ));
    for &(flag, _) in AfterUploadTasks::ALL {
        after_upload = after_upload.child(
            view()
                .opacity(move || if au_overridden() { 1.0_f32 } else { 0.45_f32 })
                .child(setting_toggle_row(
                    t,
                    after_upload_task_description(flag),
                    move || {
                        if au_overridden() {
                            ts.raw.with(|r| r.after_upload_job.contains(flag))
                        } else {
                            ts.defaults.with(|d| d.after_upload_job.contains(flag))
                        }
                    },
                    move |_| {
                        if au_overridden() {
                            ts.edit_task(move |task, _| task.after_upload_job.toggle(flag));
                        }
                    },
                )),
        );
    }

    // 4. Destinations card
    let dest_overridden = move || !ts.raw.with(|r| r.use_default_destinations);
    let dest_model = destinations_menu_model(&ts.defaults.get_untracked());
    let mut destinations_card = card(t)
        .child(section_heading(t, tr(m::TaskSettingsWindow_Destinations)))
        .child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideDestinations),
            dest_overridden,
            move |on| {
                ts.edit_task(move |task, defaults| {
                    task.use_default_destinations = !on;
                    if on && task.image_destination.is_empty() {
                        task.image_destination = defaults.image_destination.clone();
                        task.text_destination = defaults.text_destination.clone();
                        task.file_destination = defaults.file_destination.clone();
                        task.url_shortener_destination = defaults.url_shortener_destination.clone();
                        task.url_sharing_service_destination =
                            defaults.url_sharing_service_destination.clone();
                    }
                });
            },
        ));
    for section in dest_model.sections {
        let kind = section.kind;
        fn destination_value(task: &TaskSettings, kind: DestinationSectionKind) -> &str {
            match kind {
                DestinationSectionKind::Image => &task.image_destination,
                DestinationSectionKind::Text => &task.text_destination,
                DestinationSectionKind::File => &task.file_destination,
                DestinationSectionKind::UrlShortener => &task.url_shortener_destination,
                DestinationSectionKind::UrlSharing => &task.url_sharing_service_destination,
            }
        }
        let mut group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for item in section.items {
            let wire_get = stored(item.value.clone());
            let wire_set = item.value;
            group = group.child(choice_chip(
                t,
                item.label,
                move || {
                    wire_get.with(|w| {
                        if dest_overridden() {
                            ts.raw.with(|r| destination_value(r, kind) == w.as_str())
                        } else {
                            ts.defaults
                                .with(|d| destination_value(d, kind) == w.as_str())
                        }
                    })
                },
                move || {
                    if dest_overridden() {
                        let v = wire_set.clone();
                        ts.edit_task(move |task, _| match kind {
                            DestinationSectionKind::Image => task.image_destination = v.clone(),
                            DestinationSectionKind::Text => task.text_destination = v.clone(),
                            DestinationSectionKind::File => task.file_destination = v.clone(),
                            DestinationSectionKind::UrlShortener => {
                                task.url_shortener_destination = v.clone()
                            }
                            DestinationSectionKind::UrlSharing => {
                                task.url_sharing_service_destination = v.clone()
                            }
                        });
                    }
                },
            ));
        }
        destinations_card = destinations_card.child(
            view()
                .opacity(move || if dest_overridden() { 1.0_f32 } else { 0.45_f32 })
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .py_1()
                .child(
                    text(section.header)
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
                .child(group),
        );
    }

    // 5. Uploader accounts card (FTP + Custom uploaders)
    let uploaders_cfg = load_uploaders();
    let mut accounts_card = card(t).child(section_heading(
        t,
        tr(m::TaskSettingsWindow_UploaderAccounts),
    ));
    if !uploaders_cfg.ftp_account_list.is_empty() {
        let count = uploaders_cfg.ftp_account_list.len();
        let ftp_on = move || ts.raw.with(|r| r.override_ftp);
        accounts_card = accounts_card.child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideDefaultFTPAccount),
            ftp_on,
            move |on| ts.edit_task(move |task, _| task.override_ftp = on),
        ));
        let mut ftp_group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for (idx, acct) in uploaders_cfg.ftp_account_list.iter().enumerate() {
            let label = acct
                .name
                .as_deref()
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("FTP {}", idx + 1));
            ftp_group = ftp_group.child(choice_chip(
                t,
                label,
                move || index_or_first(ts.raw.with(|r| r.ftp_index), count) == idx,
                move || {
                    if ftp_on() {
                        ts.edit_task(move |task, _| task.ftp_index = idx as i32);
                    }
                },
            ));
        }
        accounts_card = accounts_card.child(
            view()
                .opacity(move || if ftp_on() { 1.0_f32 } else { 0.45_f32 })
                .child(labelled(
                    t,
                    Some(m::TaskSettingsWindow_FTPAccount),
                    ftp_group,
                )),
        );
    }
    if !uploaders_cfg.custom_uploaders_list.is_empty() {
        let count = uploaders_cfg.custom_uploaders_list.len();
        let custom_on = move || ts.raw.with(|r| r.override_custom_uploader);
        accounts_card = accounts_card.child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideDefaultCustomUploader),
            custom_on,
            move |on| ts.edit_task(move |task, _| task.override_custom_uploader = on),
        ));
        let mut custom_group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for (idx, item) in uploaders_cfg.custom_uploaders_list.iter().enumerate() {
            let label = item.display_name();
            custom_group = custom_group.child(choice_chip(
                t,
                label,
                move || index_or_first(ts.raw.with(|r| r.custom_uploader_index), count) == idx,
                move || {
                    if custom_on() {
                        ts.edit_task(move |task, _| task.custom_uploader_index = idx as i32);
                    }
                },
            ));
        }
        accounts_card = accounts_card.child(
            view()
                .opacity(move || if custom_on() { 1.0_f32 } else { 0.45_f32 })
                .child(labelled(
                    t,
                    Some(m::TaskSettingsWindow_CustomUploader),
                    custom_group,
                )),
        );
    }

    // 6. Screenshots folder card
    let folder_on = move || ts.raw.with(|r| r.override_screenshots_folder);
    let folder_draft = signal(ts.raw.with_untracked(|r| r.screenshots_folder.clone()));
    let folder_card = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_ScreenshotsFolder),
        ))
        .child(setting_toggle_row(
            t,
            tr(m::TaskSettingsWindow_OverrideScreenshotsFolder),
            folder_on,
            move |on| ts.edit_task(move |task, _| task.override_screenshots_folder = on),
        ))
        .child(
            view()
                .opacity(move || if folder_on() { 1.0_f32 } else { 0.45_f32 })
                .flex_row()
                .items_center()
                .gap_2()
                .child(text_box(
                    t,
                    Some(320.0),
                    move || folder_draft.get(),
                    move |v| {
                        folder_draft.set(v.clone());
                        if folder_on() {
                            ts.edit_task(move |task, _| task.screenshots_folder = v.clone());
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_BrowseWithEllipsis),
                    ActionVariant::Secondary,
                    move || {
                        if folder_on() {
                            pick_into(Pick::ScreenshotsFolder, move |picked| {
                                folder_draft.set(picked.clone());
                                ts.edit_task(move |task, _| {
                                    task.screenshots_folder = picked.clone()
                                });
                            });
                        }
                    },
                )),
        );

    view()
        .gap_4()
        .child(task_card)
        .child(after_capture)
        .child(after_upload)
        .child(destinations_card)
        .child(accounts_card)
        .child(folder_card)
}

/// Creates a reactive context for editing the default task's settings.
pub(crate) fn default_task_ctx(store: AppStore) -> Working {
    Ctx::new(store, Target::Default)
}

/// Renders one default-task settings page, filtering cards and rows by `terms`.
pub(crate) fn render_default_task_tab(
    store: AppStore,
    ts: Working,
    tab_index: usize,
    tab: &'static Tab,
    terms: &[String],
) -> View {
    let t = store.theme;
    let page_title = tr(tab.title);
    let group_title = tr(m::ApplicationSettingsWindow_DefaultTaskSettings);
    let page_title_hit =
        !terms.is_empty() && text_matches_terms(&format!("{group_title} {page_title}"), terms);
    let effective_terms: &[String] = if page_title_hit { &[] } else { terms };

    let mut page = view().gap_4().child(section_heading(t, page_title));
    if tab_index == 0 {
        page = page.child(tasks_tab_filtered(store, page_title, effective_terms));
    }
    if tab.title == m::TaskSettingsWindow_Upload {
        let routes_heading = tr(m::DestinationRoutesWindow_FileTypeRoutes);
        if effective_terms.is_empty()
            || text_matches_terms(&format!("{page_title} {routes_heading}"), effective_terms)
        {
            page = page.child(upload_routes_card(t, ts));
        }
    }
    for c in tab.cards {
        if !effective_terms.is_empty() && !task_card_matches_terms(page_title, c, effective_terms) {
            continue;
        }
        let show = c.show;
        let owned_terms = effective_terms.to_vec();
        page = page.child(when(
            move || shown(ts, show),
            move || card_view_filtered(t, ts, page_title, c, tab.section, &owned_terms),
        ));
    }
    page
}

/// Modal overlay for customizing region-capture or image-editor toolbars.
pub(crate) fn toolbar_customize_overlay(t: ShareXTheme, ts: Working) -> impl IntoElement {
    dynamic(move || {
        let is_region = ts.toolbar_customize_is_region.get();
        let defaults = if is_region {
            sharex_nsh_region::region_toolbar_layout(&[], true)
        } else {
            sharex_nsh_editor::toolbar_items::ToolbarLayout::editor(&[])
        };
        sharex_nsh_editor::toolbar_customize_dialog::toolbar_customize_modal(
            t,
            ts.toolbar_customize_open,
            ts.toolbar_customize_layout,
            defaults,
            move |items| {
                if is_region {
                    if let Ok(value) = serde_json::to_value(&items) {
                        ts.write("CaptureSettings.RegionCaptureOptions.ToolbarItems", value);
                    }
                } else {
                    let items = items.clone();
                    ts.edit_task(move |task, defaults| {
                        task.ensure_section("ToolsSettings", defaults);
                        let mut o = task.image_editor_options();
                        o.toolbar_items = items.clone();
                        task.set_image_editor_options(&o);
                    });
                }
                ts.toolbar_customize_open.set(false);
            },
            move || ts.toolbar_customize_open.set(false),
        )
    })
}

/// The task settings of the default task (the main window's "Task settings" view).
pub(crate) fn task_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    scroll().flex_1().child(
        view()
            .gap_4()
            .child(section_heading(
                t,
                tr(m::TaskSettingsWindow_ShareXTaskSettings),
            ))
            .child(task_page(store, Target::Default)),
    )
}

/// The pages of a task's settings, a navigation column with their icons over the page shown (`pages()` of the GPUI
/// window): the default task's, or one hotkey's, whose sections it overrides one by one.
pub(crate) fn task_page(store: AppStore, target: Target) -> View {
    let t = store.theme;
    let ts: Working = Ctx::new(store, target);
    let pages = crate::settings_task_pages::PAGES;
    let has_task_tab = target != Target::Default;
    let offset = usize::from(has_task_tab);
    let current = signal(0usize);

    let mut nav = view().gap_1().w(px(220.0)).flex_shrink_0();
    let mut body = view().flex_1().gap_4();

    if has_task_tab {
        nav = nav.child(nav_item(
            t,
            tr(m::TaskSettingsWindow_Task),
            i::KEYBOARD,
            false,
            move || current.get() == 0,
            move || current.set(0),
        ));
        body = body.child(when(
            move || current.get() == 0,
            move || {
                view()
                    .gap_4()
                    .child(section_heading(t, tr(m::TaskSettingsWindow_Task)))
                    .child(hotkey_task_tab(store, ts))
            },
        ));
    }

    for (i, p) in pages.iter().enumerate() {
        let idx = i + offset;
        let row = view()
            .flex_row()
            .child(
                view()
                    .w(px(if p.level > 0 { 16.0 } else { 0.0 }))
                    .flex_shrink_0(),
            )
            .child(view().flex_1().child(nav_item(
                t,
                tr(p.title),
                p.icon,
                false,
                move || current.get() == idx,
                move || current.set(idx),
            )));
        nav = nav.child(row);
        body = body.child(when(
            move || current.get() == idx,
            move || {
                let mut page = view().gap_4().child(section_heading(t, tr(p.title)));
                if i == 0 && target == Target::Default {
                    page = page.child(tasks_tab(store));
                }
                if let Some(section) = p.section
                    && p.override_card
                    && target != Target::Default
                {
                    page = page.child(override_card(t, ts, section));
                }
                if p.title == m::TaskSettingsWindow_Upload {
                    page = page.child(upload_routes_card(t, ts));
                }
                for c in p.cards {
                    let show = c.show;
                    page = page.child(when(
                        move || shown(ts, show),
                        move || card_view(t, ts, c, p.section),
                    ));
                }
                page
            },
        ));
    }
    view()
        .flex_1()
        .relative()
        .child(
            view()
                .flex_row()
                .gap_4()
                .items_start()
                .child(nav)
                .child(body),
        )
        .child(toolbar_customize_overlay(t, ts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_task_pages::PAGES;

    fn rows() -> impl Iterator<Item = Row> {
        PAGES
            .iter()
            .flat_map(|p| p.cards.iter())
            .flat_map(|c| c.rows.iter().copied())
    }

    /// A mistyped path would read as `null` and silently do nothing: every row must name a real setting.
    #[test]
    fn every_row_path_exists_in_the_default_task_settings() {
        let defaults = TaskSettings::default();
        for row in rows() {
            if row.path.is_empty() {
                continue;
            }
            let v = defaults.get_path(row.path);
            assert!(!v.is_null(), "{} is not a task setting", row.path);
            let ok = match row.kind {
                Kind::Check => v.is_boolean(),
                Kind::Int(..) | Kind::Float(..) => v.is_number(),
                Kind::Text
                | Kind::Bare
                | Kind::Browse(_)
                | Kind::Sample(_)
                | Kind::NamePreview { .. }
                | Kind::Color => v.is_string(),
                Kind::Part { parts, .. } => {
                    v.as_str().is_some_and(|s| s.split(',').count() == parts)
                }
                Kind::List => v.is_array(),
                Kind::Combo(_) => v.is_string() || v.is_number(),
                Kind::TimeZone => v.is_object(),
                Kind::Button(_) | Kind::Hint | Kind::AutoIncrement => true,
                Kind::Editor(_) => v.is_array(),
                Kind::ToastMonitor => v.is_string(),
                Kind::ScreenRecorder => v.is_object(),
            };
            assert!(ok, "{} has the wrong type: {v}", row.path);
        }
    }

    #[test]
    fn a_gate_names_a_real_flag() {
        let defaults = TaskSettings::default();
        for row in rows() {
            if let Gate::Flag(p) | Gate::Not(p) = row.gate {
                assert!(
                    defaults.get_path(p).is_boolean(),
                    "{p} gates {} but is not a flag",
                    row.path
                );
            }
        }
    }

    #[test]
    fn a_combo_choice_is_a_name_the_setting_accepts() {
        let mut t = TaskSettings::default();
        for row in rows() {
            if let Kind::Combo(choices) = row.kind {
                let before = t.get_path(row.path);
                for (_, name) in choice_list(choices) {
                    let value = if matches!(choices, Choices::Digits) {
                        Value::from(name.parse::<i64>().unwrap())
                    } else {
                        Value::String(name.to_owned())
                    };
                    t.set_path(row.path, value.clone());
                    assert_eq!(t.get_path(row.path), value, "{} {name}", row.path);
                }
                t.set_path(row.path, before);
            }
        }
    }

    /// The `UseDefault*` flag a page is gated by names a real flag and its section a real section.
    #[test]
    fn a_page_section_names_real_flags() {
        let defaults = TaskSettings::default();
        for p in PAGES {
            if let Some(s) = p.section {
                assert!(defaults.get_path(s.flag).is_boolean(), "{}", s.flag);
            }
        }
    }

    #[test]
    fn a_time_zone_round_trips_through_its_id() {
        let zone = sharex_core::name_parser::TimeZone::from_id("UTC");
        let v = serde_json::to_value(&zone).unwrap();
        assert_eq!(time_zone_id(&v), "UTC");
    }

    #[test]
    fn toast_monitor_list_formats_connected_and_disconnected() {
        let screens = vec![
            ToastScreen {
                device: r"\\.\DISPLAY1".into(),
                display_name: "Primary".into(),
                primary: true,
                bounds: (0, 0, 1920, 1080),
            },
            ToastScreen {
                device: r"\\.\DISPLAY2".into(),
                display_name: "Studio".into(),
                primary: false,
                bounds: (1920, 0, 2560, 1440),
            },
        ];
        let choices = toast_monitor_choices(
            &screens,
            &("SpecificMonitor".into(), r"\\.\DISPLAY7".into()),
        );
        assert_eq!(choices[2].title, "Monitor 2: Studio (2560x1440 at 1920, 0)");
        assert_eq!(choices[3].title, "Monitor 7 (not connected)");
        assert_eq!(
            toast_monitor_index(&choices, "SpecificMonitor", r"\\.\display7"),
            3
        );
    }
}
