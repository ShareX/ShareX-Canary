//! The commands registered with a literal id in `EditorCommands.*.cs`, in their files' order: the id, the menu
//! text and the default key gestures. Generated from the C# sources; the ids built in loops are added in `mod.rs`.

use super::{CommandDef, Label};
use sharex_l10n::photo_editor as s;

pub(super) const TABLE: &[CommandDef] = &[
    CommandDef {
        id: "file.new",
        label: Label::Key(s::EditorCommands_NewEllipsis),
        gesture: Some("Ctrl+N"),
    },
    CommandDef {
        id: "file.open",
        label: Label::Key(s::EditorCommands_OpenEllipsis),
        gesture: Some("Ctrl+O"),
    },
    CommandDef {
        id: "file.newFromClipboard",
        label: Label::Key(s::EditorCommands_NewFromClipboard),
        gesture: Some("Ctrl+Alt+N"),
    },
    CommandDef {
        id: "file.newFromRegion",
        label: Label::Key(s::EditorCommands_NewFromScreenshotRegionEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "file.newFromScreen",
        label: Label::Key(s::EditorCommands_NewFromScreenshotFullScreen),
        gesture: None,
    },
    CommandDef {
        id: "file.close",
        label: Label::Key(s::EditorCommands_Close),
        gesture: Some("Ctrl+W"),
    },
    CommandDef {
        id: "file.closeAll",
        label: Label::Key(s::EditorCommands_CloseAll),
        gesture: Some("Ctrl+Alt+W"),
    },
    CommandDef {
        id: "file.save",
        label: Label::Key(s::EditorCommands_Save),
        gesture: Some("Ctrl+S"),
    },
    CommandDef {
        id: "file.saveAs",
        label: Label::Key(s::EditorCommands_SaveAsEllipsis),
        gesture: Some("Ctrl+Shift+S"),
    },
    CommandDef {
        id: "file.saveCopy",
        label: Label::Key(s::EditorCommands_SaveACopyEllipsis),
        gesture: Some("Ctrl+Alt+S"),
    },
    CommandDef {
        id: "file.revert",
        label: Label::Key(s::EditorCommands_Revert),
        gesture: Some("F12"),
    },
    CommandDef {
        id: "file.quickExport",
        label: Label::Key(s::EditorCommands_QuickExportAsPng),
        gesture: Some("Ctrl+Shift+Alt+Q"),
    },
    CommandDef {
        id: "file.exportAs",
        label: Label::Key(s::EditorCommands_ExportAsEllipsis),
        gesture: Some("Ctrl+Shift+Alt+W"),
    },
    CommandDef {
        id: "file.exportSlices",
        label: Label::Key(s::EditorCommands_SaveSlicesEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "file.exportLayers",
        label: Label::Key(s::EditorCommands_LayersToFilesEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "file.place",
        label: Label::Key(s::EditorCommands_PlaceEmbeddedEllipsis),
        gesture: Some("Ctrl+Shift+P"),
    },
    CommandDef {
        id: "file.upload",
        label: Label::Key(s::EditorCommands_UploadWithShareX),
        gesture: None,
    },
    CommandDef {
        id: "file.runTasks",
        label: Label::Key(s::EditorCommands_SendToShareX),
        gesture: Some("Ctrl+Shift+Alt+U"),
    },
    CommandDef {
        id: "file.pin",
        label: Label::Key(s::EditorCommands_PinToScreen),
        gesture: None,
    },
    CommandDef {
        id: "file.print",
        label: Label::Key(s::EditorCommands_PrintEllipsis),
        gesture: Some("Ctrl+P"),
    },
    CommandDef {
        id: "file.exit",
        label: Label::Key(s::EditorCommands_Exit),
        gesture: Some("Ctrl+Q"),
    },
    CommandDef {
        id: "edit.undo",
        label: Label::Key(s::EditorCommands_Undo),
        gesture: Some("Ctrl+Z"),
    },
    CommandDef {
        id: "edit.redo",
        label: Label::Key(s::EditorCommands_Redo),
        gesture: Some("Ctrl+Shift+Z, Ctrl+Y"),
    },
    CommandDef {
        id: "edit.stepBackward",
        label: Label::Key(s::EditorCommands_StepBackward),
        gesture: Some("Ctrl+Alt+Z"),
    },
    CommandDef {
        id: "edit.stepForward",
        label: Label::Key(s::EditorCommands_StepForward),
        gesture: Some("Ctrl+Shift+Alt+Z"),
    },
    CommandDef {
        id: "edit.fade",
        label: Label::Key(s::EditorCommands_FadeEllipsis),
        gesture: Some("Ctrl+Shift+F"),
    },
    CommandDef {
        id: "edit.cut",
        label: Label::Key(s::EditorCommands_Cut),
        gesture: Some("Ctrl+X"),
    },
    CommandDef {
        id: "edit.copy",
        label: Label::Key(s::EditorCommands_Copy),
        gesture: Some("Ctrl+C"),
    },
    CommandDef {
        id: "edit.copyMerged",
        label: Label::Key(s::EditorCommands_CopyMerged),
        gesture: Some("Ctrl+Shift+C"),
    },
    CommandDef {
        id: "edit.paste",
        label: Label::Key(s::EditorCommands_Paste),
        gesture: Some("Ctrl+V"),
    },
    CommandDef {
        id: "edit.pasteInPlace",
        label: Label::Key(s::EditorCommands_PasteInPlace),
        gesture: Some("Ctrl+Shift+V"),
    },
    CommandDef {
        id: "edit.pasteInto",
        label: Label::Key(s::EditorCommands_PasteInto),
        gesture: Some("Ctrl+Shift+Alt+V"),
    },
    CommandDef {
        id: "edit.pasteNew",
        label: Label::Key(s::EditorCommands_PasteAsNewDocument),
        gesture: None,
    },
    CommandDef {
        id: "edit.clear",
        label: Label::Key(s::EditorCommands_Clear),
        gesture: Some("Delete, Back"),
    },
    CommandDef {
        id: "edit.fill",
        label: Label::Key(s::EditorCommands_FillEllipsis),
        gesture: Some("Shift+F5, Shift+Back"),
    },
    CommandDef {
        id: "edit.fillForeground",
        label: Label::Key(s::EditorCommands_FillWithForeground),
        gesture: Some("Alt+Back"),
    },
    CommandDef {
        id: "edit.fillBackground",
        label: Label::Key(s::EditorCommands_FillWithBackground),
        gesture: Some("Ctrl+Back"),
    },
    CommandDef {
        id: "edit.stroke",
        label: Label::Key(s::EditorCommands_StrokeEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "edit.contentAwareFill",
        label: Label::Key(s::EditorCommands_ContentAwareFill),
        gesture: None,
    },
    CommandDef {
        id: "edit.freeTransform",
        label: Label::Key(s::EditorCommands_FreeTransform),
        gesture: Some("Ctrl+T"),
    },
    CommandDef {
        id: "edit.transform.again",
        label: Label::Key(s::EditorCommands_Again),
        gesture: Some("Ctrl+Shift+T"),
    },
    CommandDef {
        id: "edit.transform.scale",
        label: Label::Key(s::EditorCommands_Scale),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.rotate",
        label: Label::Key(s::EditorCommands_Rotate),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.skew",
        label: Label::Key(s::EditorCommands_Skew),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.distort",
        label: Label::Key(s::EditorCommands_Distort),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.perspective",
        label: Label::Key(s::EditorCommands_Perspective),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.rotate180",
        label: Label::Key(s::EditorCommands_Rotate180),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.rotate90cw",
        label: Label::Key(s::EditorCommands_Rotate90Clockwise),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.rotate90ccw",
        label: Label::Key(s::EditorCommands_Rotate90CounterClockwise),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.flipH",
        label: Label::Key(s::EditorCommands_FlipHorizontal),
        gesture: None,
    },
    CommandDef {
        id: "edit.transform.flipV",
        label: Label::Key(s::EditorCommands_FlipVertical),
        gesture: None,
    },
    CommandDef {
        id: "edit.defineBrush",
        label: Label::Key(s::EditorCommands_DefineBrushPresetEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "edit.definePattern",
        label: Label::Key(s::EditorCommands_DefinePatternEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "edit.defineShape",
        label: Label::Key(s::EditorCommands_DefineCustomShapeEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "edit.purge.history",
        label: Label::Key(s::EditorCommands_PurgeHistories),
        gesture: None,
    },
    CommandDef {
        id: "edit.purge.clipboard",
        label: Label::Key(s::EditorCommands_PurgeClipboard),
        gesture: None,
    },
    CommandDef {
        id: "edit.preferences",
        label: Label::Key(s::EditorCommands_PreferencesEllipsis),
        gesture: Some("Ctrl+K"),
    },
    CommandDef {
        id: "edit.shortcuts",
        label: Label::Key(s::EditorCommands_KeyboardShortcutsEllipsis),
        gesture: Some("Ctrl+Shift+Alt+K"),
    },
    CommandDef {
        id: "edit.toolbar",
        label: Label::Key(s::EditorCommands_ToolbarEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "color.swap",
        label: Label::Key(s::EditorCommands_SwitchColors),
        gesture: Some("X"),
    },
    CommandDef {
        id: "color.reset",
        label: Label::Key(s::EditorCommands_DefaultColors),
        gesture: Some("D"),
    },
    CommandDef {
        id: "select.quickMask",
        label: Label::Key(s::EditorCommands_EditInQuickMaskMode),
        gesture: Some("Q"),
    },
    CommandDef {
        id: "view.screenMode",
        label: Label::Key(s::EditorCommands_CycleScreenMode),
        gesture: Some("F"),
    },
    CommandDef {
        id: "image.mode.grayscale",
        label: Label::Key(s::EditorCommands_Grayscale),
        gesture: None,
    },
    CommandDef {
        id: "image.adjust.equalize",
        label: Label::Key(s::EditorCommands_Equalize),
        gesture: None,
    },
    CommandDef {
        id: "image.adjust.shadowsHighlights",
        label: Label::Key(s::EditorCommands_ShadowsHighlightsEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "image.autoTone",
        label: Label::Key(s::EditorCommands_AutoTone),
        gesture: Some("Ctrl+Shift+L"),
    },
    CommandDef {
        id: "image.autoContrast",
        label: Label::Key(s::EditorCommands_AutoContrast),
        gesture: Some("Ctrl+Shift+Alt+L"),
    },
    CommandDef {
        id: "image.autoColor",
        label: Label::Key(s::EditorCommands_AutoColor),
        gesture: Some("Ctrl+Shift+B"),
    },
    CommandDef {
        id: "image.imageSize",
        label: Label::Key(s::EditorCommands_ImageSizeEllipsis),
        gesture: Some("Ctrl+Alt+I"),
    },
    CommandDef {
        id: "image.canvasSize",
        label: Label::Key(s::EditorCommands_CanvasSizeEllipsis),
        gesture: Some("Ctrl+Alt+C"),
    },
    CommandDef {
        id: "image.rotate180",
        label: Label::Text("180°"),
        gesture: None,
    },
    CommandDef {
        id: "image.rotate90cw",
        label: Label::Key(s::EditorCommands_90Clockwise),
        gesture: None,
    },
    CommandDef {
        id: "image.rotate90ccw",
        label: Label::Key(s::EditorCommands_90CounterClockwise),
        gesture: None,
    },
    CommandDef {
        id: "image.rotateArbitrary",
        label: Label::Key(s::EditorCommands_ArbitraryEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "image.flipH",
        label: Label::Key(s::EditorCommands_FlipCanvasHorizontal),
        gesture: None,
    },
    CommandDef {
        id: "image.flipV",
        label: Label::Key(s::EditorCommands_FlipCanvasVertical),
        gesture: None,
    },
    CommandDef {
        id: "image.crop",
        label: Label::Key(s::EditorCommands_Crop),
        gesture: None,
    },
    CommandDef {
        id: "image.trim",
        label: Label::Key(s::EditorCommands_TrimEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "image.revealAll",
        label: Label::Key(s::EditorCommands_RevealAll),
        gesture: None,
    },
    CommandDef {
        id: "image.duplicate",
        label: Label::Key(s::EditorCommands_DuplicateEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.new",
        label: Label::Key(s::EditorCommands_NewLayerEllipsis),
        gesture: Some("Ctrl+Shift+N"),
    },
    CommandDef {
        id: "layer.newViaCopy",
        label: Label::Key(s::EditorCommands_LayerViaCopy),
        gesture: Some("Ctrl+J"),
    },
    CommandDef {
        id: "layer.newViaCut",
        label: Label::Key(s::EditorCommands_LayerViaCut),
        gesture: Some("Ctrl+Shift+J"),
    },
    CommandDef {
        id: "layer.newGroup",
        label: Label::Key(s::EditorCommands_NewGroup),
        gesture: None,
    },
    CommandDef {
        id: "layer.group",
        label: Label::Key(s::EditorCommands_GroupLayers),
        gesture: Some("Ctrl+G"),
    },
    CommandDef {
        id: "layer.ungroup",
        label: Label::Key(s::EditorCommands_UngroupLayers),
        gesture: Some("Ctrl+Shift+G"),
    },
    CommandDef {
        id: "layer.duplicate",
        label: Label::Key(s::EditorCommands_DuplicateLayer),
        gesture: None,
    },
    CommandDef {
        id: "layer.delete",
        label: Label::Key(s::EditorCommands_DeleteLayer),
        gesture: None,
    },
    CommandDef {
        id: "layer.rename",
        label: Label::Key(s::EditorCommands_RenameLayerEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.style",
        label: Label::Key(s::EditorCommands_LayerStyleEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.style.copy",
        label: Label::Key(s::EditorCommands_CopyLayerStyle),
        gesture: None,
    },
    CommandDef {
        id: "layer.style.paste",
        label: Label::Key(s::EditorCommands_PasteLayerStyle),
        gesture: None,
    },
    CommandDef {
        id: "layer.style.clear",
        label: Label::Key(s::EditorCommands_ClearLayerStyle),
        gesture: None,
    },
    CommandDef {
        id: "layer.rasterizeStyle",
        label: Label::Key(s::EditorCommands_RasterizeLayerStyle),
        gesture: None,
    },
    CommandDef {
        id: "layer.fill.solid",
        label: Label::Key(s::EditorCommands_SolidColorEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.fill.gradient",
        label: Label::Key(s::EditorCommands_GradientEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.fill.pattern",
        label: Label::Key(s::EditorCommands_PatternEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.revealAll",
        label: Label::Key(s::EditorCommands_RevealAll),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.hideAll",
        label: Label::Key(s::EditorCommands_HideAll),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.revealSelection",
        label: Label::Key(s::EditorCommands_RevealSelection),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.hideSelection",
        label: Label::Key(s::EditorCommands_HideSelection),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.fromTransparency",
        label: Label::Key(s::EditorCommands_FromTransparency),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.delete",
        label: Label::Key(s::EditorCommands_Delete),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.apply",
        label: Label::Key(s::EditorCommands_Apply),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.toggle",
        label: Label::Key(s::EditorCommands_Disable),
        gesture: None,
    },
    CommandDef {
        id: "layer.mask.edit",
        label: Label::Key(s::EditorCommands_EditMask),
        gesture: Some("Ctrl+OemBackslash"),
    },
    CommandDef {
        id: "layer.clip",
        label: Label::Key(s::EditorCommands_CreateClippingMask),
        gesture: Some("Ctrl+Alt+G"),
    },
    CommandDef {
        id: "layer.smart.convert",
        label: Label::Key(s::EditorCommands_ConvertToSmartObject),
        gesture: None,
    },
    CommandDef {
        id: "layer.rasterize",
        label: Label::Key(s::EditorCommands_Rasterize),
        gesture: None,
    },
    CommandDef {
        id: "layer.arrange.front",
        label: Label::Key(s::EditorCommands_BringToFront),
        gesture: Some("Ctrl+Shift+OemCloseBrackets"),
    },
    CommandDef {
        id: "layer.arrange.forward",
        label: Label::Key(s::EditorCommands_BringForward),
        gesture: Some("Ctrl+OemCloseBrackets"),
    },
    CommandDef {
        id: "layer.arrange.backward",
        label: Label::Key(s::EditorCommands_SendBackward),
        gesture: Some("Ctrl+OemOpenBrackets"),
    },
    CommandDef {
        id: "layer.arrange.back",
        label: Label::Key(s::EditorCommands_SendToBack),
        gesture: Some("Ctrl+Shift+OemOpenBrackets"),
    },
    CommandDef {
        id: "layer.align.left",
        label: Label::Key(s::EditorCommands_LeftEdges),
        gesture: None,
    },
    CommandDef {
        id: "layer.align.hcenter",
        label: Label::Key(s::EditorCommands_HorizontalCenters),
        gesture: None,
    },
    CommandDef {
        id: "layer.align.right",
        label: Label::Key(s::EditorCommands_RightEdges),
        gesture: None,
    },
    CommandDef {
        id: "layer.align.top",
        label: Label::Key(s::EditorCommands_TopEdges),
        gesture: None,
    },
    CommandDef {
        id: "layer.align.vcenter",
        label: Label::Key(s::EditorCommands_VerticalCenters),
        gesture: None,
    },
    CommandDef {
        id: "layer.align.bottom",
        label: Label::Key(s::EditorCommands_BottomEdges),
        gesture: None,
    },
    CommandDef {
        id: "layer.mergeDown",
        label: Label::Key(s::EditorCommands_MergeDown),
        gesture: Some("Ctrl+E"),
    },
    CommandDef {
        id: "layer.mergeVisible",
        label: Label::Key(s::EditorCommands_MergeVisible),
        gesture: Some("Ctrl+Shift+E"),
    },
    CommandDef {
        id: "layer.stampVisible",
        label: Label::Key(s::EditorCommands_StampVisible),
        gesture: Some("Ctrl+Shift+Alt+E"),
    },
    CommandDef {
        id: "layer.flatten",
        label: Label::Key(s::EditorCommands_FlattenImage),
        gesture: None,
    },
    CommandDef {
        id: "layer.lock",
        label: Label::Key(s::EditorCommands_LockAll),
        gesture: Some("Ctrl+OemQuestion"),
    },
    CommandDef {
        id: "layer.link",
        label: Label::Key(s::EditorCommands_LinkUnlinkLayers),
        gesture: None,
    },
    CommandDef {
        id: "layer.hide",
        label: Label::Key(s::EditorCommands_HideLayers),
        gesture: Some("Ctrl+OemComma"),
    },
    CommandDef {
        id: "layer.fromBackground",
        label: Label::Key(s::EditorCommands_LayerFromBackground),
        gesture: None,
    },
    CommandDef {
        id: "layer.toBackground",
        label: Label::Key(s::EditorCommands_BackgroundFromLayer),
        gesture: None,
    },
    CommandDef {
        id: "layer.selectNext",
        label: Label::Key(s::EditorCommands_SelectNextLayer),
        gesture: Some("Alt+OemCloseBrackets"),
    },
    CommandDef {
        id: "layer.selectPrevious",
        label: Label::Key(s::EditorCommands_SelectPreviousLayer),
        gesture: Some("Alt+OemOpenBrackets"),
    },
    CommandDef {
        id: "type.horizontal",
        label: Label::Key(s::EditorCommands_Horizontal),
        gesture: None,
    },
    CommandDef {
        id: "type.vertical",
        label: Label::Key(s::EditorCommands_Vertical),
        gesture: None,
    },
    CommandDef {
        id: "type.sizeUp",
        label: Label::Key(s::EditorCommands_IncreaseFontSize),
        gesture: Some("Ctrl+Shift+OemPeriod"),
    },
    CommandDef {
        id: "type.sizeDown",
        label: Label::Key(s::EditorCommands_DecreaseFontSize),
        gesture: Some("Ctrl+Shift+OemComma"),
    },
    CommandDef {
        id: "type.rasterize",
        label: Label::Key(s::EditorCommands_RasterizeTypeLayer),
        gesture: None,
    },
    CommandDef {
        id: "type.convertToShape",
        label: Label::Key(s::EditorCommands_ConvertToShape),
        gesture: None,
    },
    CommandDef {
        id: "type.createWorkPath",
        label: Label::Key(s::EditorCommands_CreateWorkPath),
        gesture: None,
    },
    CommandDef {
        id: "select.all",
        label: Label::Key(s::EditorCommands_All),
        gesture: Some("Ctrl+A"),
    },
    CommandDef {
        id: "select.deselect",
        label: Label::Key(s::EditorCommands_Deselect),
        gesture: Some("Ctrl+D"),
    },
    CommandDef {
        id: "select.reselect",
        label: Label::Key(s::EditorCommands_Reselect),
        gesture: Some("Ctrl+Shift+D"),
    },
    CommandDef {
        id: "select.inverse",
        label: Label::Key(s::EditorCommands_Inverse),
        gesture: Some("Ctrl+Shift+I"),
    },
    CommandDef {
        id: "select.allLayers",
        label: Label::Key(s::EditorCommands_AllLayers),
        gesture: Some("Ctrl+Alt+A"),
    },
    CommandDef {
        id: "select.colorRange",
        label: Label::Key(s::EditorCommands_ColorRangeEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.subject",
        label: Label::Key(s::EditorCommands_Subject),
        gesture: None,
    },
    CommandDef {
        id: "select.selectAndMask",
        label: Label::Key(s::EditorCommands_SelectAndMaskEllipsis),
        gesture: Some("Ctrl+Alt+R"),
    },
    CommandDef {
        id: "select.modify.border",
        label: Label::Key(s::EditorCommands_BorderEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.modify.smooth",
        label: Label::Key(s::EditorCommands_SmoothEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.modify.expand",
        label: Label::Key(s::EditorCommands_ExpandEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.modify.contract",
        label: Label::Key(s::EditorCommands_ContractEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.modify.feather",
        label: Label::Key(s::EditorCommands_FeatherEllipsis),
        gesture: Some("Shift+F6"),
    },
    CommandDef {
        id: "select.grow",
        label: Label::Key(s::EditorCommands_Grow),
        gesture: None,
    },
    CommandDef {
        id: "select.similar",
        label: Label::Key(s::EditorCommands_Similar),
        gesture: None,
    },
    CommandDef {
        id: "select.transform",
        label: Label::Key(s::EditorCommands_TransformSelectionEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.load",
        label: Label::Key(s::EditorCommands_LoadSelectionEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "select.save",
        label: Label::Key(s::EditorCommands_SaveSelectionEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "paths.fromSelection",
        label: Label::Key(s::EditorCommands_MakeWorkPath),
        gesture: None,
    },
    CommandDef {
        id: "filter.last",
        label: Label::Key(s::EditorCommands_LastFilter),
        gesture: Some("Ctrl+Alt+F"),
    },
    CommandDef {
        id: "filter.convertSmart",
        label: Label::Key(s::EditorCommands_ConvertForSmartFilters),
        gesture: None,
    },
    CommandDef {
        id: "view.zoomIn",
        label: Label::Key(s::EditorCommands_ZoomIn),
        gesture: Some("Ctrl+OemPlus, Ctrl+Add"),
    },
    CommandDef {
        id: "view.zoomOut",
        label: Label::Key(s::EditorCommands_ZoomOut),
        gesture: Some("Ctrl+OemMinus, Ctrl+Subtract"),
    },
    CommandDef {
        id: "view.fit",
        label: Label::Key(s::EditorCommands_FitOnScreen),
        gesture: Some("Ctrl+D0"),
    },
    CommandDef {
        id: "view.fill",
        label: Label::Key(s::EditorCommands_FillScreen),
        gesture: None,
    },
    CommandDef {
        id: "view.100",
        label: Label::Text("100%"),
        gesture: Some("Ctrl+D1, Ctrl+Alt+D0"),
    },
    CommandDef {
        id: "view.200",
        label: Label::Text("200%"),
        gesture: None,
    },
    CommandDef {
        id: "view.resetRotation",
        label: Label::Key(s::EditorCommands_ResetViewRotation),
        gesture: None,
    },
    CommandDef {
        id: "view.channel.rgb",
        label: Label::Text("RGB"),
        gesture: Some("Ctrl+D2"),
    },
    CommandDef {
        id: "view.channel.red",
        label: Label::Key(s::EditorCommands_Red),
        gesture: Some("Ctrl+D3"),
    },
    CommandDef {
        id: "view.channel.green",
        label: Label::Key(s::EditorCommands_Green),
        gesture: Some("Ctrl+D4"),
    },
    CommandDef {
        id: "view.channel.blue",
        label: Label::Key(s::EditorCommands_Blue),
        gesture: Some("Ctrl+D5"),
    },
    CommandDef {
        id: "view.extras",
        label: Label::Key(s::EditorCommands_Extras),
        gesture: Some("Ctrl+H"),
    },
    CommandDef {
        id: "view.show.selection",
        label: Label::Key(s::EditorCommands_SelectionEdges),
        gesture: None,
    },
    CommandDef {
        id: "view.show.grid",
        label: Label::Key(s::EditorCommands_Grid),
        gesture: Some("Ctrl+OemQuotes"),
    },
    CommandDef {
        id: "view.show.guides",
        label: Label::Key(s::EditorCommands_Guides),
        gesture: Some("Ctrl+OemSemicolon"),
    },
    CommandDef {
        id: "view.show.slices",
        label: Label::Key(s::EditorCommands_Slices),
        gesture: None,
    },
    CommandDef {
        id: "view.show.notes",
        label: Label::Key(s::EditorCommands_Notes),
        gesture: None,
    },
    CommandDef {
        id: "view.show.count",
        label: Label::Key(s::EditorCommands_Count),
        gesture: None,
    },
    CommandDef {
        id: "view.show.pixelGrid",
        label: Label::Key(s::EditorCommands_PixelGrid),
        gesture: None,
    },
    CommandDef {
        id: "view.rulers",
        label: Label::Key(s::EditorCommands_Rulers),
        gesture: Some("Ctrl+R"),
    },
    CommandDef {
        id: "view.snap",
        label: Label::Key(s::EditorCommands_Snap),
        gesture: Some("Ctrl+Shift+OemSemicolon"),
    },
    CommandDef {
        id: "view.snap.guides",
        label: Label::Key(s::EditorCommands_Guides),
        gesture: None,
    },
    CommandDef {
        id: "view.snap.grid",
        label: Label::Key(s::EditorCommands_Grid),
        gesture: None,
    },
    CommandDef {
        id: "view.snap.document",
        label: Label::Key(s::EditorCommands_DocumentBounds),
        gesture: None,
    },
    CommandDef {
        id: "view.lockGuides",
        label: Label::Key(s::EditorCommands_LockGuides),
        gesture: Some("Ctrl+Alt+OemSemicolon"),
    },
    CommandDef {
        id: "view.clearGuides",
        label: Label::Key(s::EditorCommands_ClearGuides),
        gesture: None,
    },
    CommandDef {
        id: "view.newGuide",
        label: Label::Key(s::EditorCommands_NewGuideEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "view.newGuideLayout",
        label: Label::Key(s::EditorCommands_NewGuideLayoutEllipsis),
        gesture: None,
    },
    CommandDef {
        id: "view.guidesFromShape",
        label: Label::Key(s::EditorCommands_NewGuidesFromShape),
        gesture: None,
    },
    CommandDef {
        id: "window.tools",
        label: Label::Key(s::EditorCommands_Tools),
        gesture: None,
    },
    CommandDef {
        id: "window.toolsTwoColumns",
        label: Label::Key(s::EditorCommands_TwoColumnToolbar),
        gesture: None,
    },
    CommandDef {
        id: "window.options",
        label: Label::Key(s::EditorCommands_Options),
        gesture: None,
    },
    CommandDef {
        id: "window.dock",
        label: Label::Key(s::EditorCommands_Panels),
        gesture: None,
    },
    CommandDef {
        id: "window.workspace.reset",
        label: Label::Key(s::EditorCommands_ResetEssentials),
        gesture: None,
    },
    CommandDef {
        id: "window.workspace.save",
        label: Label::Key(s::EditorCommands_SaveWorkspace),
        gesture: None,
    },
    CommandDef {
        id: "window.nextDocument",
        label: Label::Key(s::EditorCommands_NextDocument),
        gesture: Some("Ctrl+Tab"),
    },
    CommandDef {
        id: "window.previousDocument",
        label: Label::Key(s::EditorCommands_PreviousDocument),
        gesture: Some("Ctrl+Shift+Tab"),
    },
];
