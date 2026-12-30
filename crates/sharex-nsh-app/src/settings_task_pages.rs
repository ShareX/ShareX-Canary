//! The pages of the task settings window and the cards of the ones the first tabs did not have (#2009): the same
//! tree, order and icons as the GPUI window's `pages()`. The rows are tables read by `settings_task.rs`.

use sharex_icons::app as i;
use sharex_l10n::main as m;

use crate::settings_task::{
    ADVANCED, Act, CAN_USE_OMASNAP, CAPTURE, Card, Choices, Codes, IMAGE, NOTIFICATIONS, Section,
    Show, Tab, action, auto_increment, bare, check, color, combo, editor, hint, int, name_preview,
    sample, screen_recorder, text_row, time_zone,
};
use crate::settings_task_lists::Lists;

const GENERAL: Section = Section {
    flag: "UseDefaultGeneralSettings",
    name: "GeneralSettings",
    label: m::TaskSettingsWindow_OverrideGeneralSettings,
};
const IMAGE_SECTION: Section = Section {
    flag: "UseDefaultImageSettings",
    name: "ImageSettings",
    label: m::TaskSettingsWindow_OverrideImageSettings,
};
const CAPTURE_SECTION: Section = Section {
    flag: "UseDefaultCaptureSettings",
    name: "CaptureSettings",
    label: m::TaskSettingsWindow_OverrideCaptureSettings,
};
const UPLOAD: Section = Section {
    flag: "UseDefaultUploadSettings",
    name: "UploadSettings",
    label: m::TaskSettingsWindow_OverrideUploadSettings,
};
const TOOLS: Section = Section {
    flag: "UseDefaultToolsSettings",
    name: "ToolsSettings",
    label: m::TaskSettingsWindow_OverrideToolsSettings,
};
const ACTIONS: Section = Section {
    flag: "UseDefaultActions",
    name: "ExternalPrograms",
    label: m::TaskSettingsWindow_OverrideActions,
};
const ADVANCED_SECTION: Section = Section {
    flag: "UseDefaultAdvancedSettings",
    name: "AdvancedSettings",
    label: m::TaskSettingsWindow_OverrideAdvancedSettings,
};

macro_rules! region {
    ($name:literal) => {
        concat!("CaptureSettings.RegionCaptureOptions.", $name)
    };
}

const IMAGE_EFFECTS: &[Card] = &[Card {
    title: m::TaskSettingsWindow_ImageEffects,
    show: Show::Always,
    rows: &[
        check(m::TaskSettingsWindow_ShowImageEffectsWindowAfterCapture, "ImageSettings.ShowImageEffectsWindowAfterCapture"),
        check(m::TaskSettingsWindow_OnlyApplyEffectsToRegionCapture, "ImageSettings.ImageEffectOnlyRegionCapture"),
        check(m::TaskSettingsWindow_UseRandomImageEffect, "ImageSettings.UseRandomImageEffect"),
        action(m::TaskSettingsWindow_ImageEffectsConfigurationWithEllipsis, Act::ImageEffects),
        hint(m::TaskSettingsWindow_YouCanEnableOrDisableImageEffectsFromAfterCaptureTasksAddImageEffects),
    ],
}];

const THUMBNAIL: &[Card] = &[Card {
    title: m::TaskSettingsWindow_Thumbnail,
    show: Show::Always,
    rows: &[
        int(
            m::TaskSettingsWindow_Width,
            "ImageSettings.ThumbnailWidth",
            0.0,
            10000.0,
        ),
        int(
            m::TaskSettingsWindow_Height,
            "ImageSettings.ThumbnailHeight",
            0.0,
            10000.0,
        ),
        text_row(
            m::TaskSettingsWindow_ThumbnailName,
            "ImageSettings.ThumbnailName",
        ),
        sample(
            m::TaskSettingsWindow_ImageNameSample,
            "ImageSettings.ThumbnailName",
            ".jpg",
        ),
        check(
            m::TaskSettingsWindow_CreateThumbnailOnlyIfImageIsBiggerThanThumbnailSize,
            "ImageSettings.ThumbnailCheckSize",
        ),
    ],
}];

const REGION_ACTIONS: Choices = Choices::Enum(
    "RegionCaptureAction",
    &[
        "None",
        "CancelCapture",
        "RemoveShapeCancelCapture",
        "RemoveShape",
        "SwapToolType",
        "CaptureFullscreen",
        "CaptureActiveMonitor",
        "CaptureLastRegion",
        "CaptureSelection",
    ],
);

const REGION: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_Selection,
        show: Show::Always,
        rows: &[
            // Multi region mode keeps regions open for editing, so it always overrides quick capture.
            check(m::TaskSettingsWindow_QuickCapture, region!("QuickCapture"))
                .gate_not(region!("MultiRegionMode")),
            check(
                m::TaskSettingsWindow_MultiRegionMode,
                region!("MultiRegionMode"),
            ),
            check(
                m::TaskSettingsWindow_UseOmaSnapForRegionCapture,
                region!("UseOmaSnap"),
            )
            .show(Show::Flag(CAN_USE_OMASNAP, true))
            .gate_not(region!("MultiRegionMode")),
            check(
                m::TaskSettingsWindow_DetectWindowRegions,
                region!("DetectWindows"),
            ),
            check(
                m::TaskSettingsWindow_AlsoDetectControlsInsideWindows,
                region!("DetectControls"),
            )
            .gate(region!("DetectWindows")),
            check(
                m::TaskSettingsWindow_RestrictCaptureAndCursorToTheActiveMonitor,
                region!("ActiveMonitorMode"),
            ),
            int(
                m::TaskSettingsWindow_BackgroundDimStrengthPercent,
                region!("BackgroundDimStrength"),
                0.0,
                100.0,
            ),
            check(
                m::TaskSettingsWindow_DimHoveredWindowsAndControls,
                region!("DimAllExceptSelection"),
            ),
            check(
                m::TaskSettingsWindow_CompactRegionCaptureToolbar,
                region!("CompactToolbar"),
            ),
            check(
                m::TaskSettingsWindow_UseCustomToolbarButtonSize,
                region!("UseCustomToolbarButtonSize"),
            ),
            int(
                m::TaskSettingsWindow_ToolbarButtonSizePixels,
                region!("ToolbarButtonSize"),
                16.0,
                96.0,
            )
            .gate(region!("UseCustomToolbarButtonSize")),
            action(
                m::TaskSettingsWindow_CustomizeToolbarWithEllipsis,
                Act::CustomizeRegionToolbar,
            ),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_MouseActions,
        show: Show::Always,
        rows: &[
            combo(
                m::TaskSettingsWindow_RightClick,
                region!("RegionCaptureActionRightClick"),
                REGION_ACTIONS,
            ),
            combo(
                m::TaskSettingsWindow_MiddleClick,
                region!("RegionCaptureActionMiddleClick"),
                REGION_ACTIONS,
            ),
            combo(
                m::TaskSettingsWindow_Mouse4Click,
                region!("RegionCaptureActionX1Click"),
                REGION_ACTIONS,
            ),
            combo(
                m::TaskSettingsWindow_Mouse5Click,
                region!("RegionCaptureActionX2Click"),
                REGION_ACTIONS,
            ),
            combo(
                m::TaskSettingsWindow_MouseWheel,
                region!("MagnifierScrollAction"),
                Choices::Enum("RegionCaptureMagnifierScrollAction", &["Resize", "Zoom"]),
            ),
            hint(m::TaskSettingsWindow_MouseWheelTooltip),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_InformationAndMagnifier,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ShowPositionAndSizeInfo,
                region!("ShowInfo"),
            ),
            check(
                m::TaskSettingsWindow_UseCustomInfoText,
                region!("UseCustomInfoText"),
            ),
            bare(region!("CustomInfoText"))
                .gate(region!("UseCustomInfoText"))
                .codes(Codes::PixelInfo),
            check(
                m::TaskSettingsWindow_ShowMagnifierNearCursor,
                region!("ShowMagnifier"),
            ),
            check(
                m::TaskSettingsWindow_UseSquareMagnifier,
                region!("UseSquareMagnifier"),
            )
            .gate(region!("ShowMagnifier")),
            int(
                m::TaskSettingsWindow_MagnifierSize,
                region!("MagnifierSize"),
                50.0,
                500.0,
            )
            .gate(region!("ShowMagnifier")),
            int(
                m::TaskSettingsWindow_MagnifierPixelCount,
                region!("MagnifierPixelCount"),
                3.0,
                35.0,
            )
            .gate(region!("ShowMagnifier")),
            check(
                m::TaskSettingsWindow_ShowCenterCrosshair,
                region!("ShowCenterCrosshair"),
            ),
            check(
                m::TaskSettingsWindow_ShowScreenWideCrosshair,
                region!("ShowScreenCrosshair"),
            ),
            check(m::TaskSettingsWindow_ShowFPS, region!("ShowFPS")),
        ],
    },
];

const OCR: &[Card] = &[Card {
    title: m::TaskSettingsWindow_OpticalCharacterRecognition,
    show: Show::Always,
    rows: &[
        check(
            m::TaskSettingsWindow_ProcessOCRSilently,
            "CaptureSettings.OCROptions.Silent",
        ),
        // Copying the text automatically is the window's option, so it is disabled while OCR runs silently.
        check(
            m::TaskSettingsWindow_AutomaticallyCopyResultsToClipboard,
            "CaptureSettings.OCROptions.AutoCopy",
        )
        .gate_not("CaptureSettings.OCROptions.Silent"),
        check(
            m::TaskSettingsWindow_CloseOCRWindowAfterOpeningServiceLink,
            "CaptureSettings.OCROptions.CloseWindowAfterOpeningServiceLink",
        ),
    ],
}];

const FILE_NAMING_CODES: &[Card] = &[
    Card {
        title: m::TaskSettingsWindow_NamePatterns,
        show: Show::Always,
        rows: &[
            text_row(
                m::TaskSettingsWindow_CaptureOrClipboardUpload,
                "UploadSettings.NameFormatPattern",
            )
            .codes(Codes::Filename(&["%n", "%t", "%pn"])),
            name_preview(
                m::TaskSettingsWindow_Preview,
                "UploadSettings.NameFormatPattern",
                false,
            ),
            text_row(
                m::TaskSettingsWindow_WindowCapture,
                "UploadSettings.NameFormatPatternActiveWindow",
            )
            .codes(Codes::Filename(&["%n"])),
            name_preview(
                m::TaskSettingsWindow_Preview,
                "UploadSettings.NameFormatPatternActiveWindow",
                true,
            ),
            check(
                m::TaskSettingsWindow_UseNamePatternForFileUploads,
                "UploadSettings.FileUploadUseNamePattern",
            ),
            check(
                m::TaskSettingsWindow_ReplaceURLProblematicCharactersWithUnderscores,
                "UploadSettings.FileUploadReplaceProblematicCharacters",
            ),
            auto_increment(m::TaskSettingsWindow_AutoIncrementNumber),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_TimeZone,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_UseCustomTimeZone,
                "UploadSettings.UseCustomTimeZone",
            ),
            time_zone(
                m::TaskSettingsWindow_TimeZoneLabel,
                "UploadSettings.CustomTimeZone",
            )
            .gate("UploadSettings.UseCustomTimeZone"),
        ],
    },
    Card {
        title: m::TaskSettingsWindow_URLReplacement,
        show: Show::Always,
        rows: &[
            check(
                m::TaskSettingsWindow_ReplaceResultURLUsingARegularExpression,
                "UploadSettings.URLRegexReplace",
            ),
            text_row(
                m::TaskSettingsWindow_Pattern,
                "UploadSettings.URLRegexReplacePattern",
            )
            .gate("UploadSettings.URLRegexReplace"),
            text_row(
                m::TaskSettingsWindow_Replacement,
                "UploadSettings.URLRegexReplaceReplacement",
            )
            .gate("UploadSettings.URLRegexReplace"),
        ],
    },
];

const CLIPBOARD: &[Card] = &[Card {
    title: m::TaskSettingsWindow_ClipboardContent,
    show: Show::Always,
    rows: &[
        check(
            m::TaskSettingsWindow_IfClipboardContainsAFileURLDownloadAndUploadIt,
            "UploadSettings.ClipboardUploadURLContents",
        ),
        check(
            m::TaskSettingsWindow_IfClipboardContainsAURLUseURLShortener,
            "UploadSettings.ClipboardUploadShortenURL",
        ),
        check(
            m::TaskSettingsWindow_IfClipboardContainsAURLShareItUsingURLSharingService,
            "UploadSettings.ClipboardUploadShareURL",
        ),
        check(
            m::TaskSettingsWindow_IfClipboardContainsAFolderPathIndexAndUploadIt,
            "UploadSettings.ClipboardUploadAutoIndexFolder",
        ),
    ],
}];

const TOOLS_CARDS: &[Card] = &[Card {
    title: m::TaskSettingsWindow_ScreenColorPicker,
    show: Show::Always,
    rows: &[
        text_row(
            m::TaskSettingsWindow_Format,
            "ToolsSettings.ScreenColorPickerOptions.Format",
        )
        .codes(Codes::PixelInfo),
        text_row(
            m::TaskSettingsWindow_FormatCtrlPlusClick,
            "ToolsSettings.ScreenColorPickerOptions.FormatCtrl",
        )
        .codes(Codes::PixelInfo),
        text_row(
            m::TaskSettingsWindow_InfoText,
            "ToolsSettings.ScreenColorPickerOptions.InfoText",
        )
        .codes(Codes::PixelInfo),
        check(
            m::TaskSettingsWindow_ShowMagnifier,
            "ToolsSettings.ScreenColorPickerOptions.ShowMagnifier",
        ),
    ],
}];

const IMAGE_EDITOR: &[Card] = &[Card {
    title: m::TaskSettingsWindow_General,
    show: Show::Always,
    rows: &[
        check(
            m::TaskSettingsWindow_RememberWindowState,
            "ToolsSettings.ImageEditorOptions.RememberWindowState",
        ),
        check(
            m::TaskSettingsWindow_AutoSizeWindow,
            "ToolsSettings.ImageEditorOptions.AutoSizeWindow",
        ),
        check(
            m::TaskSettingsWindow_ShowExitConfirmation,
            "ToolsSettings.ImageEditorOptions.ShowExitConfirmation",
        ),
        check(
            m::TaskSettingsWindow_ZoomToFitOnOpen,
            "ToolsSettings.ImageEditorOptions.ZoomToFitOnOpen",
        ),
        check(
            m::TaskSettingsWindow_QuickCrop,
            "ToolsSettings.ImageEditorOptions.QuickCrop",
        ),
        check(
            m::TaskSettingsWindow_RightClickDeletesShape,
            "ToolsSettings.ImageEditorOptions.RightClickDeletesShape",
        ),
        check(
            m::TaskSettingsWindow_AutoCloseEditorOnTask,
            "ToolsSettings.ImageEditorOptions.AutoCloseEditorOnTask",
        ),
        check(
            m::TaskSettingsWindow_AutoCopyImageToClipboard,
            "ToolsSettings.ImageEditorOptions.AutoCopyImageToClipboard",
        ),
        check(
            m::TaskSettingsWindow_ShowInsertImageDialog,
            "ToolsSettings.ImageEditorOptions.ShowInsertImageDialog",
        ),
        check(
            m::TaskSettingsWindow_AutoExpandCanvas,
            "ToolsSettings.ImageEditorOptions.AutoExpandCanvas",
        ),
        color(
            m::TaskSettingsWindow_CanvasFillColor,
            "ToolsSettings.ImageEditorOptions.CanvasFillColorHex",
        ),
        check(
            m::TaskSettingsWindow_ShowNotifications,
            "ToolsSettings.ImageEditorOptions.ShowNotifications",
        ),
        action(
            m::TaskSettingsWindow_CustomizeToolbarWithEllipsis,
            Act::CustomizeEditorToolbar,
        ),
    ],
}];

/// The pages, in the order of the GPUI window. Page 0 is "General": the default task's after-capture and after-upload
/// tasks, and a hotkey's override check of the general settings. Not here yet: Screen recorder, Uploader filters,
/// Actions and Watch folders (each its own editor), and the Mouse highlighter page, which only appears where the
/// highlighter can run.
const FILTERS: &[Card] = &[Card {
    title: m::TaskSettingsWindow_Filters,
    show: Show::Always,
    rows: &[editor(
        None,
        "UploadSettings.UploaderFilters",
        Lists::UploaderFilters,
    )],
}];

const ACTIONS_CARDS: &[Card] = &[Card {
    title: m::TaskSettingsWindow_Actions,
    show: Show::Always,
    rows: &[
        editor(None, "ExternalPrograms", Lists::Actions),
        hint(m::TaskSettingsWindow_YouCanEnableOrDisableActionsFromAfterCaptureTasksPerformActions),
    ],
}];

const SCREEN_RECORDER: &[Card] = &[Card {
    title: m::TaskSettingsWindow_ScreenRecorder,
    show: Show::Always,
    rows: &[screen_recorder()],
}];

const WATCH_FOLDERS: &[Card] = &[Card {
    title: m::TaskSettingsWindow_WatchFolders,
    show: Show::Always,
    rows: &[
        check(
            m::TaskSettingsWindow_WatchFoldersAndUploadNewlyCreatedFiles,
            "WatchFolderEnabled",
        ),
        editor(None, "WatchFolderList", Lists::WatchFolders),
    ],
}];

pub(crate) const PAGES: &[Tab] = &[
    Tab {
        title: m::TaskSettingsWindow_General,
        icon: i::SETTINGS,
        level: 0,
        section: Some(GENERAL),
        override_card: true,
        cards: &[],
    },
    Tab {
        title: m::TaskSettingsWindow_Notifications,
        icon: i::BELL,
        level: 1,
        section: Some(GENERAL),
        override_card: false,
        cards: NOTIFICATIONS,
    },
    Tab {
        title: m::TaskSettingsWindow_Image,
        icon: i::IMAGE,
        level: 0,
        section: Some(IMAGE_SECTION),
        override_card: true,
        cards: IMAGE,
    },
    Tab {
        title: m::TaskSettingsWindow_Effects,
        icon: i::MAGIC_WAND,
        level: 1,
        section: Some(IMAGE_SECTION),
        override_card: false,
        cards: IMAGE_EFFECTS,
    },
    Tab {
        title: m::TaskSettingsWindow_Thumbnail,
        icon: i::IMAGES,
        level: 1,
        section: Some(IMAGE_SECTION),
        override_card: false,
        cards: THUMBNAIL,
    },
    Tab {
        title: m::TaskSettingsWindow_Capture,
        icon: i::CAMERA,
        level: 0,
        section: Some(CAPTURE_SECTION),
        override_card: true,
        cards: CAPTURE,
    },
    Tab {
        title: m::TaskSettingsWindow_RegionCapture,
        icon: i::CROP,
        level: 1,
        section: Some(CAPTURE_SECTION),
        override_card: false,
        cards: REGION,
    },
    Tab {
        title: m::TaskSettingsWindow_ScreenRecorder,
        icon: i::VIDEO,
        level: 1,
        section: Some(CAPTURE_SECTION),
        override_card: false,
        cards: SCREEN_RECORDER,
    },
    Tab {
        title: m::TaskSettingsWindow_OCR,
        icon: i::TEXT_RECOGNITION,
        level: 1,
        section: Some(CAPTURE_SECTION),
        override_card: false,
        cards: OCR,
    },
    Tab {
        title: m::TaskSettingsWindow_Upload,
        icon: i::UPLOAD,
        level: 0,
        section: Some(UPLOAD),
        override_card: true,
        cards: &[],
    },
    Tab {
        title: m::TaskSettingsWindow_FileNaming,
        icon: i::FILE_EDIT,
        level: 1,
        section: Some(UPLOAD),
        override_card: false,
        cards: FILE_NAMING_CODES,
    },
    Tab {
        title: m::TaskSettingsWindow_ClipboardUpload,
        icon: i::CLIPBOARD,
        level: 1,
        section: Some(UPLOAD),
        override_card: false,
        cards: CLIPBOARD,
    },
    Tab {
        title: m::TaskSettingsWindow_UploaderFilters,
        icon: i::FILTER,
        level: 1,
        section: Some(UPLOAD),
        override_card: false,
        cards: FILTERS,
    },
    Tab {
        title: m::TaskSettingsWindow_Tools,
        icon: i::WRENCH,
        level: 0,
        section: Some(TOOLS),
        override_card: true,
        cards: TOOLS_CARDS,
    },
    Tab {
        title: m::TaskSettingsWindow_ImageEditor,
        icon: i::IMAGE,
        level: 1,
        section: Some(TOOLS),
        override_card: false,
        cards: IMAGE_EDITOR,
    },
    Tab {
        title: m::TaskSettingsWindow_Actions,
        icon: i::ZAP,
        level: 0,
        section: Some(ACTIONS),
        override_card: true,
        cards: ACTIONS_CARDS,
    },
    Tab {
        title: m::TaskSettingsWindow_WatchFolders,
        icon: i::FOLDER_SEARCH,
        level: 0,
        section: None,
        override_card: false,
        cards: WATCH_FOLDERS,
    },
    Tab {
        title: m::TaskSettingsWindow_Advanced,
        icon: i::SLIDERS,
        level: 0,
        section: Some(ADVANCED_SECTION),
        override_card: true,
        cards: ADVANCED,
    },
];
