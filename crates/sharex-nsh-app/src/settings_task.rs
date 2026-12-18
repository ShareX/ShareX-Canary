//! Task settings page: the default task's settings, as tabs, ported from the GPUI app's `task_settings.rs` (#2009).
//!
//! The rows are described by tables (label key, JSON path into `TaskSettings`, editor kind), the same paths the
//! GPUI page uses, so both apps read and write the same `ApplicationConfig.json`. A row edit changes the page's
//! working copy and the saved config's default task settings at that one path only: the after-capture and
//! after-upload jobs and the destinations stay owned by the store.

use nsh_base::input;
use nsh_core::{geometry::px, prelude::*};
use serde_json::Value;
use sharex_core::{
    enums::{AfterCaptureTasks, AfterUploadTasks},
    settings::TaskSettings,
    text::{after_capture_task_description, after_upload_task_description, enum_description},
};
use sharex_l10n::{Key, main as m, tr};
use sharex_nsh_ui::{ShareXTheme, card, choice_chip, section_heading, setting_toggle_row};

use crate::{
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
};

/// When a row is shown.
#[derive(Clone, Copy)]
enum Show {
    Always,
    /// The value at the path is one of these names.
    Is(&'static str, &'static [&'static str]),
    /// The bool at the path has this value.
    Flag(&'static str, bool),
}

/// When a row can be edited, besides the page being the default task's own.
#[derive(Clone, Copy)]
enum Gate {
    Always,
    /// The bool at the path is true.
    Flag(&'static str),
}

/// The texts of a combo box's choices.
#[derive(Clone, Copy)]
enum Choices {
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
enum Kind {
    Check,
    /// An `int`: a typed fraction is dropped.
    Int(f64, f64),
    Float(f64, f64),
    Text,
    /// A text box without a label, across the card.
    Bare,
    Combo(Choices),
    /// Part `index` of `parts` in a `"a, b, c"` string (a size is 2 parts, a region 4).
    Part { index: usize, parts: usize, min: f64, max: f64 },
    /// A `List<string>` typed as comma separated entries.
    List,
}

#[derive(Clone, Copy)]
struct Row {
    label: Option<Key>,
    path: &'static str,
    kind: Kind,
    show: Show,
    gate: Gate,
}

impl Row {
    const fn new(label: Option<Key>, path: &'static str, kind: Kind) -> Self {
        Self { label, path, kind, show: Show::Always, gate: Gate::Always }
    }
    const fn show(mut self, show: Show) -> Self {
        self.show = show;
        self
    }
    const fn gate(mut self, path: &'static str) -> Self {
        self.gate = Gate::Flag(path);
        self
    }
}

const fn check(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Check)
}
const fn int(label: Key, path: &'static str, min: f64, max: f64) -> Row {
    Row::new(Some(label), path, Kind::Int(min, max))
}
const fn float(label: Key, path: &'static str, min: f64, max: f64) -> Row {
    Row::new(Some(label), path, Kind::Float(min, max))
}
const fn text_row(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::Text)
}
const fn bare(path: &'static str) -> Row {
    Row::new(None, path, Kind::Bare)
}
const fn combo(label: Key, path: &'static str, choices: Choices) -> Row {
    Row::new(Some(label), path, Kind::Combo(choices))
}
const fn part(label: Key, path: &'static str, index: usize, parts: usize, min: f64, max: f64) -> Row {
    Row::new(Some(label), path, Kind::Part { index, parts, min, max })
}
const fn list_row(label: Key, path: &'static str) -> Row {
    Row::new(Some(label), path, Kind::List)
}

struct Card {
    title: Key,
    show: Show,
    rows: &'static [Row],
}

struct Tab {
    title: Key,
    cards: &'static [Card],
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
const TOAST_SIZE: &str = "GeneralSettings.ToastWindowSize";
const REGION: &str = "CaptureSettings.CaptureCustomRegion";

const NOTIFICATIONS: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_Sounds,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_PlaySoundAfterCaptureIsMade, "GeneralSettings.PlaySoundAfterCapture"),
            check(m::TaskSettingsWindow_PlaySoundAfterTaskIsCompleted, "GeneralSettings.PlaySoundAfterUpload"),
            check(m::TaskSettingsWindow_PlaySoundAfterActionIsCompleted, "GeneralSettings.PlaySoundAfterAction"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_ToastNotification,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_ShowToastNotificationAfterTaskIsCompleted, TOAST_ON),
            float(m::TaskSettingsWindow_DurationSeconds, "GeneralSettings.ToastWindowDuration", 0.0, 60.0).gate(TOAST_ON),
            float(m::TaskSettingsWindow_FadeDurationSeconds, "GeneralSettings.ToastWindowFadeDuration", 0.0, 10.0).gate(TOAST_ON),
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
            part(m::TaskSettingsWindow_Width, TOAST_SIZE, 0, 2, 100.0, 2000.0).gate(TOAST_ON),
            part(m::TaskSettingsWindow_Height, TOAST_SIZE, 1, 2, 50.0, 2000.0).gate(TOAST_ON),
            combo(m::TaskSettingsWindow_LeftClickAction, "GeneralSettings.ToastWindowLeftClickAction", TOAST_ACTIONS).gate(TOAST_ON),
            combo(m::TaskSettingsWindow_RightClickAction, "GeneralSettings.ToastWindowRightClickAction", TOAST_ACTIONS).gate(TOAST_ON),
            combo(m::TaskSettingsWindow_MiddleClickAction, "GeneralSettings.ToastWindowMiddleClickAction", TOAST_ACTIONS).gate(TOAST_ON),
            int(m::TaskSettingsWindow_NotificationButtonSize, "GeneralSettings.ToastWindowButtonSize", 16.0, 128.0).gate(TOAST_ON),
            check(m::TaskSettingsWindow_AutomaticallyHideOnScreenCapture, "GeneralSettings.ToastWindowAutoHide").gate(TOAST_ON),
            check(m::TaskSettingsWindow_DisableToastNotificationsOnFullscreen, "GeneralSettings.DisableNotificationsOnFullscreen").gate(TOAST_ON),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_CustomSounds,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_UseCustomCaptureSound, "GeneralSettings.UseCustomCaptureSound"),
            bare("GeneralSettings.CustomCaptureSoundPath").gate("GeneralSettings.UseCustomCaptureSound"),
            check(m::TaskSettingsWindow_UseCustomTaskCompletedSound, "GeneralSettings.UseCustomTaskCompletedSound"),
            bare("GeneralSettings.CustomTaskCompletedSoundPath").gate("GeneralSettings.UseCustomTaskCompletedSound"),
            check(m::TaskSettingsWindow_UseCustomActionCompletedSound, "GeneralSettings.UseCustomActionCompletedSound"),
            bare("GeneralSettings.CustomActionCompletedSoundPath").gate("GeneralSettings.UseCustomActionCompletedSound"),
            check(m::TaskSettingsWindow_UseCustomErrorSound, "GeneralSettings.UseCustomErrorSound"),
            bare("GeneralSettings.CustomErrorSoundPath").gate("GeneralSettings.UseCustomErrorSound"),
        ],
    },
];

const IMAGE: &[Card] = &[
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
            combo(m::TaskSettingsWindow_PNGFilter, "ImageSettings.ImagePNGFilter", PNG_FILTERS).show(Show::Is(IMAGE_FORMAT, &["PNG"])),
            int(m::TaskSettingsWindow_JPEGQuality, "ImageSettings.ImageJPEGQuality", 0.0, 100.0).show(Show::Is(IMAGE_FORMAT, &["JPEG"])),
            combo(m::TaskSettingsWindow_JPEGSubsampling, "ImageSettings.ImageJPEGSubsampling", JPEG_SUBSAMPLING)
                .show(Show::Is(IMAGE_FORMAT, &["JPEG"])),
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

const CAPTURE: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_Screenshots,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_ShowCursorInScreenshots, "CaptureSettings.ShowCursor"),
            float(m::TaskSettingsWindow_ScreenshotDelaySeconds, "CaptureSettings.ScreenshotDelay", 0.0, 60.0),
            check(m::TaskSettingsWindow_CaptureWindowWithTransparency, "CaptureSettings.CaptureTransparent"),
            check(m::TaskSettingsWindow_CaptureWindowWithShadow, "CaptureSettings.CaptureShadow").gate("CaptureSettings.CaptureTransparent"),
            int(m::TaskSettingsWindow_ShadowOffset, "CaptureSettings.CaptureShadowOffset", 0.0, 1000.0).gate("CaptureSettings.CaptureTransparent"),
            check(m::TaskSettingsWindow_CaptureClientAreaForWindowCaptures, "CaptureSettings.CaptureClientArea"),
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
        ],
    },
    Card {
        title: m::TaskSettingsWindow_PreconfiguredWindow,
        show: Show::Always,
        rows: &[text_row(m::TaskSettingsWindow_WindowTitle, "CaptureSettings.CaptureCustomWindow")],
    },
];

const FILE_NAMING: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_NamePatterns,
        show: Show::Always,
        rows: &[
            text_row(m::TaskSettingsWindow_CaptureOrClipboardUpload, "UploadSettings.NameFormatPattern"),
            text_row(m::TaskSettingsWindow_WindowCapture, "UploadSettings.NameFormatPatternActiveWindow"),
            check(m::TaskSettingsWindow_UseNamePatternForFileUploads, "UploadSettings.FileUploadUseNamePattern"),
            check(m::TaskSettingsWindow_ReplaceURLProblematicCharactersWithUnderscores, "UploadSettings.FileUploadReplaceProblematicCharacters"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_TimeZone,
        show: Show::Always,
        rows: &[check(m::TaskSettingsWindow_UseCustomTimeZone, "UploadSettings.UseCustomTimeZone")],
    },
    Card {
        title: m::TaskSettingsWindow_URLReplacement,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_ReplaceResultURLUsingARegularExpression, "UploadSettings.URLRegexReplace"),
            text_row(m::TaskSettingsWindow_Pattern, "UploadSettings.URLRegexReplacePattern").gate("UploadSettings.URLRegexReplace"),
            text_row(m::TaskSettingsWindow_Replacement, "UploadSettings.URLRegexReplaceReplacement").gate("UploadSettings.URLRegexReplace"),
        ],
    },
];

/// `TaskSettingsAdvanced`'s properties in the C# order, one card per `[Category]`.
const ADVANCED: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_General,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_ProcessImagesDuringFileUpload, "AdvancedSettings.ProcessImagesDuringFileUpload"),
            check(m::TaskSettingsWindow_ProcessImagesDuringClipboardUpload, "AdvancedSettings.ProcessImagesDuringClipboardUpload"),
            check(m::TaskSettingsWindow_ProcessImagesDuringExtensionUpload, "AdvancedSettings.ProcessImagesDuringExtensionUpload"),
            check(m::TaskSettingsWindow_UseAfterCaptureTasksDuringFileUpload, "AdvancedSettings.UseAfterCaptureTasksDuringFileUpload"),
            check(m::TaskSettingsWindow_TextTaskSaveAsFile, "AdvancedSettings.TextTaskSaveAsFile"),
            check(m::TaskSettingsWindow_AutoClearClipboard, "AdvancedSettings.AutoClearClipboard"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_Capture,
        show: Show::Always,
        rows: &[check(m::TaskSettingsWindow_RegionCaptureDisableAnnotation, "AdvancedSettings.RegionCaptureDisableAnnotation")],
    },
    Card {
        title: m::TaskSettingsWindow_Upload,
        show: Show::Always,
        rows: &[
            list_row(m::TaskSettingsWindow_ImageExtensions, "AdvancedSettings.ImageExtensions"),
            list_row(m::TaskSettingsWindow_TextExtensions, "AdvancedSettings.TextExtensions"),
            check(m::TaskSettingsWindow_EarlyCopyURL, "AdvancedSettings.EarlyCopyURL"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_UploadText,
        show: Show::Always,
        rows: &[
            text_row(m::TaskSettingsWindow_TextFileExtension, "AdvancedSettings.TextFileExtension"),
            text_row(m::TaskSettingsWindow_TextFormat, "AdvancedSettings.TextFormat"),
            text_row(m::TaskSettingsWindow_TextCustom, "AdvancedSettings.TextCustom"),
            check(m::TaskSettingsWindow_TextCustomEncodeInput, "AdvancedSettings.TextCustomEncodeInput"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_AfterUpload,
        show: Show::Always,
        rows: &[
            check(m::TaskSettingsWindow_ResultForceHTTPS, "AdvancedSettings.ResultForceHTTPS"),
            text_row(m::TaskSettingsWindow_ClipboardContentFormat, "AdvancedSettings.ClipboardContentFormat"),
            text_row(m::TaskSettingsWindow_BalloonTipContentFormat, "AdvancedSettings.BalloonTipContentFormat"),
            text_row(m::TaskSettingsWindow_OpenURLFormat, "AdvancedSettings.OpenURLFormat"),
            int(m::TaskSettingsWindow_AutoShortenURLLength, "AdvancedSettings.AutoShortenURLLength", i32::MIN as f64, i32::MAX as f64),
            check(m::TaskSettingsWindow_AutoCloseAfterUploadForm, "AdvancedSettings.AutoCloseAfterUploadForm"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_NamePattern,
        show: Show::Always,
        rows: &[
            int(m::TaskSettingsWindow_NamePatternMaxLength, "AdvancedSettings.NamePatternMaxLength", i32::MIN as f64, i32::MAX as f64),
            int(m::TaskSettingsWindow_NamePatternMaxTitleLength, "AdvancedSettings.NamePatternMaxTitleLength", i32::MIN as f64, i32::MAX as f64),
        ],
    },
];

/// The tabs after the first one (the after-capture and after-upload tasks, which the store owns).
const TABS: &[Tab] = &[
    Tab { title: m::TaskSettingsWindow_Notifications, cards: NOTIFICATIONS },
    Tab { title: m::TaskSettingsWindow_Image, cards: IMAGE },
    Tab { title: m::TaskSettingsWindow_Capture, cards: CAPTURE },
    Tab { title: m::TaskSettingsWindow_FileNaming, cards: FILE_NAMING },
    Tab { title: m::TaskSettingsWindow_Advanced, cards: ADVANCED },
];

type Working = Signal<TaskSettings>;

fn value_at(ts: Working, path: &str) -> Value {
    ts.with(|t| t.get_path(path))
}

fn flag(ts: Working, path: &str) -> bool {
    let webp = || value_at(ts, IMAGE_FORMAT).as_str() == Some("WEBP");
    match path {
        IMAGE_IS_JPEG => return value_at(ts, IMAGE_FORMAT).as_str() == Some("JPEG"),
        WEBP_LOSSY => return webp() && !flag(ts, WEBP_LOSSLESS),
        WEBP_LOSSLESS_FORMAT => return webp() && flag(ts, WEBP_LOSSLESS),
        _ => {}
    }
    value_at(ts, path).as_bool().unwrap_or(false)
}

/// Whether the row is shown for the current values.
fn shown(ts: Working, show: Show) -> bool {
    match show {
        Show::Always => true,
        Show::Is(path, names) => value_at(ts, path).as_str().is_some_and(|v| names.contains(&v)),
        Show::Flag(path, want) => flag(ts, path) == want,
    }
}

fn enabled(ts: Working, gate: Gate) -> bool {
    match gate {
        Gate::Always => true,
        Gate::Flag(path) => flag(ts, path),
    }
}

/// Changes one value in the working copy and in the saved default task settings.
fn write(ts: Working, path: &'static str, value: Value) {
    ts.update(|t| {
        t.ensure_section(path, &TaskSettings::default());
        t.set_path(path, value.clone());
    });
    update_app_config(move |cfg| {
        let task = &mut cfg.default_task_settings;
        task.ensure_section(path, &TaskSettings::default());
        task.set_path(path, value);
    });
}

fn parts_of(text: &str, parts: usize) -> Vec<i64> {
    let mut v: Vec<i64> = text.split(',').map(|p| p.trim().parse().unwrap_or(0)).collect();
    v.resize(parts, 0);
    v
}

fn list_text(v: &Value) -> String {
    v.as_array()
        .map(|a| a.iter().filter_map(|e| e.as_str()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

/// `Split(',', RemoveEmptyEntries | TrimEntries)`.
fn split_list(text: &str) -> Vec<Value> {
    text.split(',').map(str::trim).filter(|e| !e.is_empty()).map(|e| Value::String(e.to_owned())).collect()
}

pub(crate) fn format_number(n: f64) -> String {
    if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") }
}

/// The text and value name of each choice.
fn choice_list(choices: Choices) -> Vec<(String, &'static str)> {
    match choices {
        Choices::Enum(ty, names) => names.iter().map(|n| (enum_description(ty, n).to_owned(), *n)).collect(),
        Choices::ImageFormat => ["PNG", "JPEG", "WEBP", "GIF", "BMP"]
            .into_iter()
            .map(|n| {
                let label = if n == "WEBP" { sharex_l10n::enum_description("EImageFormat", n, "WebP") } else { enum_description("EImageFormat", n) };
                (label.to_owned(), n)
            })
            .collect(),
        Choices::Keys(keys) => keys.iter().map(|(n, k)| (tr(*k).to_owned(), *n)).collect(),
        Choices::Digits => ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"].into_iter().map(|n| (n.to_owned(), n)).collect(),
    }
}

pub(crate) fn label_text(t: ShareXTheme, key: Key) -> impl IntoElement {
    text(tr(key)).text_size(px(13.0)).text_color(move || t.text())
}

pub(crate) fn text_box(t: ShareXTheme, width: Option<f32>, value: impl Fn() -> String + Copy + 'static, on_change: impl Fn(String) + 'static) -> impl IntoElement {
    input()
        .value(value)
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
        Some(key) => view().flex_row().items_center().justify_between().gap_4().py_1().child(label_text(t, key)).child(control),
        None => view().flex_row().items_center().py_1().child(control),
    }
}

/// One row's editor.
fn row_view(t: ShareXTheme, ts: Working, row: Row) -> View {
    let path = row.path;
    let ok = move || enabled(ts, row.gate);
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
            if matches!(row.kind, Kind::Bare) {
                view().child(labelled(t, None, control))
            } else {
                view().child(labelled(t, row.label, control))
            }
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
            let control = text_box(t, Some(120.0), move || draft.get(), move |v| {
                draft.set(v.clone());
                if !ok() {
                    return;
                }
                let Ok(n) = v.trim().parse::<f64>() else { return };
                let n = n.clamp(min, max);
                let value = if parts > 1 {
                    let mut all = parts_of(value_at(ts, path).as_str().unwrap_or_default(), parts);
                    all[index] = n as i64;
                    Value::String(all.iter().map(i64::to_string).collect::<Vec<_>>().join(", "))
                } else if is_float {
                    Value::from(n)
                } else {
                    Value::from(n.trunc() as i64)
                };
                write(ts, path, value);
            });
            view().child(labelled(t, row.label, control))
        }
        Kind::List => {
            let draft = signal(list_text(&value_at(ts, path)));
            let control = text_box(t, None, move || draft.get(), move |v| {
                draft.set(v.clone());
                if ok() {
                    write(ts, path, Value::Array(split_list(&v)));
                }
            });
            view().child(labelled(t, row.label, control))
        }
        Kind::Combo(choices) => {
            let mut group = view().flex_row().flex_wrap().gap_1().justify_end();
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
                        let value = if numeric { Value::from(name.parse::<i64>().unwrap_or(0)) } else { Value::String(name.to_owned()) };
                        write(ts, path, value);
                    }
                }));
            }
            view().child(labelled(t, row.label, group))
        }
    };
    body.opacity(move || if ok() { 1.0_f32 } else { 0.45_f32 })
}

fn card_view(t: ShareXTheme, ts: Working, c: &'static Card) -> View {
    let mut body = card(t).child(section_heading(t, tr(c.title)));
    for row in c.rows {
        let row = *row;
        let show = row.show;
        body = body.child(when(move || shown(ts, show), move || row_view(t, ts, row)));
    }
    body
}

/// The after-capture and after-upload tasks, switched on the store like the main window's toggles.
fn tasks_tab(store: AppStore) -> View {
    let t = store.theme;
    let mut after_capture = card(t).child(section_heading(t, tr(m::MainMenuBuilder_AfterCaptureTasks)));
    for flag in [
        AfterCaptureTasks::CopyImageToClipboard,
        AfterCaptureTasks::SaveImageToFile,
        AfterCaptureTasks::AnnotateImage,
        AfterCaptureTasks::UploadImageToHost,
    ] {
        after_capture = after_capture.child(setting_toggle_row(
            t,
            after_capture_task_description(flag),
            move || store.after_capture.get().contains(flag),
            move |_| store.toggle_after_capture(flag),
        ));
    }
    let mut after_upload = card(t).child(section_heading(t, tr(m::MainMenuBuilder_AfterUploadTasks)));
    for flag in [AfterUploadTasks::CopyURLToClipboard, AfterUploadTasks::UseURLShortener, AfterUploadTasks::OpenURL] {
        after_upload = after_upload.child(setting_toggle_row(
            t,
            after_upload_task_description(flag),
            move || store.after_upload.get().contains(flag),
            move |_| store.toggle_after_upload(flag),
        ));
    }
    view().gap_4().child(after_capture).child(after_upload)
}

/// Task settings page: the default task's settings in tabs.
pub(crate) fn task_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let ts: Working = signal(load_app_config().default_task_settings);
    // Tab 0 is the after-capture and after-upload tasks; the table tabs follow.
    let tab = signal(0usize);

    let mut chips = view().flex_row().flex_wrap().gap_1();
    chips = chips.child(choice_chip(t, tr(m::TaskSettingsWindow_General), move || tab.get() == 0, move || tab.set(0)));
    for (i, entry) in TABS.iter().enumerate() {
        let id = i + 1;
        chips = chips.child(choice_chip(t, tr(entry.title), move || tab.get() == id, move || tab.set(id)));
    }

    let mut pages = view().gap_4().child(when(move || tab.get() == 0, move || tasks_tab(store)));
    for (i, entry) in TABS.iter().enumerate() {
        let id = i + 1;
        pages = pages.child(when(move || tab.get() == id, move || {
            let mut page = view().gap_4();
            for c in entry.cards {
                let show = c.show;
                page = page.child(when(move || shown(ts, show), move || card_view(t, ts, c)));
            }
            page
        }));
    }

    scroll().flex_1().child(view().gap_4().child(section_heading(t, tr(m::MainMenuBuilder_TaskSettings))).child(chips).child(pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mistyped path would read as `null` and silently do nothing: every row must name a real setting.
    #[test]
    fn every_row_path_exists_in_the_default_task_settings() {
        let defaults = TaskSettings::default();
        for tab in TABS {
            for c in tab.cards {
                for row in c.rows {
                    let v = defaults.get_path(row.path);
                    assert!(!v.is_null(), "{} is not a task setting", row.path);
                    let ok = match row.kind {
                        Kind::Check => v.is_boolean(),
                        Kind::Int(..) | Kind::Float(..) => v.is_number(),
                        Kind::Text | Kind::Bare => v.is_string(),
                        Kind::Part { parts, .. } => v.as_str().is_some_and(|s| s.split(',').count() == parts),
                        Kind::List => v.is_array(),
                        Kind::Combo(_) => v.is_string() || v.is_number(),
                    };
                    assert!(ok, "{} has the wrong type: {v}", row.path);
                }
            }
        }
    }

    #[test]
    fn a_combo_choice_is_a_name_the_setting_accepts() {
        let mut t = TaskSettings::default();
        for tab in TABS {
            for c in tab.cards {
                for row in c.rows {
                    if let Kind::Combo(choices) = row.kind {
                        let before = t.get_path(row.path);
                        for (_, name) in choice_list(choices) {
                            let value = if matches!(choices, Choices::Digits) { Value::from(name.parse::<i64>().unwrap()) } else { Value::String(name.to_owned()) };
                            t.set_path(row.path, value.clone());
                            assert_eq!(t.get_path(row.path), value, "{} {name}", row.path);
                        }
                        t.set_path(row.path, before);
                    }
                }
            }
        }
    }
}
