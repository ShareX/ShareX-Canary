//! The toolbar items in their default order (`ToolbarCustomizationItemViewModel.ItemDefinitions`).

use sharex_annotate::EditorTool;
use sharex_icons::{app, image_editor as ie};
use sharex_l10n::{Key, image_editor as s};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarItem {
    File,
    Tool(EditorTool),
    CanvasSize,
    Background,
    ImageEffects,
}

impl ToolbarItem {
    pub fn tool(self) -> Option<EditorTool> {
        match self {
            ToolbarItem::Tool(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ItemDefinition {
    pub item: ToolbarItem,
    pub name: Key,
    pub icon: &'static str,
    pub hotkey: &'static str,
    pub secondary_hotkey: &'static str,
    pub begin_group: bool,
}

const fn tool(
    t: EditorTool,
    name: Key,
    icon: &'static str,
    hotkey: &'static str,
    secondary: &'static str,
    begin_group: bool,
) -> ItemDefinition {
    ItemDefinition {
        item: ToolbarItem::Tool(t),
        name,
        icon,
        hotkey,
        secondary_hotkey: secondary,
        begin_group,
    }
}

pub static DEFAULT_ITEMS: &[ItemDefinition] = &[
    ItemDefinition {
        item: ToolbarItem::File,
        name: s::ToolbarCustomizationItemViewModel_File,
        icon: app::FILE,
        hotkey: "",
        secondary_hotkey: "",
        begin_group: false,
    },
    tool(
        EditorTool::Select,
        s::ToolbarCustomizationItemViewModel_Select,
        ie::SELECT,
        "V",
        "",
        true,
    ),
    tool(
        EditorTool::Rectangle,
        s::ToolbarCustomizationItemViewModel_Rectangle,
        ie::RECTANGLE,
        "R",
        "NumPad1",
        false,
    ),
    tool(
        EditorTool::Ellipse,
        s::ToolbarCustomizationItemViewModel_Ellipse,
        ie::ELLIPSE,
        "E",
        "NumPad2",
        false,
    ),
    tool(
        EditorTool::Line,
        s::ToolbarCustomizationItemViewModel_Line,
        ie::LINE,
        "L",
        "NumPad4",
        false,
    ),
    tool(
        EditorTool::Arrow,
        s::ToolbarCustomizationItemViewModel_Arrow,
        ie::ARROW,
        "A",
        "NumPad5",
        false,
    ),
    tool(
        EditorTool::Freehand,
        s::ToolbarCustomizationItemViewModel_Freehand,
        ie::FREEHAND,
        "F",
        "NumPad3",
        false,
    ),
    tool(
        EditorTool::Text,
        s::ToolbarCustomizationItemViewModel_Text,
        ie::TEXT,
        "T",
        "NumPad6",
        false,
    ),
    tool(
        EditorTool::SpeechBalloon,
        s::ToolbarCustomizationItemViewModel_SpeechBalloon,
        ie::SPEECH_BALLOON,
        "O",
        "",
        false,
    ),
    tool(
        EditorTool::Step,
        s::ToolbarCustomizationItemViewModel_Step,
        ie::STEP,
        "N",
        "NumPad7",
        false,
    ),
    tool(
        EditorTool::Image,
        s::ToolbarCustomizationItemViewModel_Image,
        ie::IMAGE,
        "I",
        "",
        false,
    ),
    tool(
        EditorTool::Clone,
        s::ToolbarCustomizationItemViewModel_Clone,
        ie::CLONE,
        "D",
        "",
        false,
    ),
    tool(
        EditorTool::Emoji,
        s::ToolbarCustomizationItemViewModel_Emoji,
        ie::EMOJI,
        "J",
        "",
        false,
    ),
    tool(
        EditorTool::Cursor,
        s::ToolbarCustomizationItemViewModel_Cursor,
        ie::CURSOR,
        "K",
        "",
        false,
    ),
    tool(
        EditorTool::Highlight,
        s::ToolbarCustomizationItemViewModel_Highlight,
        ie::HIGHLIGHT,
        "H",
        "",
        false,
    ),
    tool(
        EditorTool::SmartEraser,
        s::ToolbarCustomizationItemViewModel_SmartEraser,
        ie::SMART_ERASER,
        "W",
        "",
        false,
    ),
    tool(
        EditorTool::Blur,
        s::ToolbarCustomizationItemViewModel_Blur,
        ie::BLUR,
        "B",
        "NumPad8",
        false,
    ),
    tool(
        EditorTool::Pixelate,
        s::ToolbarCustomizationItemViewModel_Pixelate,
        ie::PIXELATE,
        "P",
        "NumPad9",
        false,
    ),
    tool(
        EditorTool::Magnify,
        s::ToolbarCustomizationItemViewModel_Magnify,
        ie::MAGNIFY,
        "M",
        "",
        false,
    ),
    tool(
        EditorTool::Spotlight,
        s::ToolbarCustomizationItemViewModel_Spotlight,
        ie::SPOTLIGHT,
        "S",
        "",
        false,
    ),
    tool(
        EditorTool::Crop,
        s::ToolbarCustomizationItemViewModel_Crop,
        ie::CROP,
        "C",
        "",
        true,
    ),
    tool(
        EditorTool::CutOut,
        s::ToolbarCustomizationItemViewModel_CutOut,
        ie::CUT_OUT,
        "U",
        "",
        false,
    ),
    ItemDefinition {
        item: ToolbarItem::CanvasSize,
        name: s::ToolbarCustomizationItemViewModel_CanvasSize,
        icon: app::EXPAND,
        hotkey: "X",
        secondary_hotkey: "",
        begin_group: false,
    },
    ItemDefinition {
        item: ToolbarItem::Background,
        name: s::ToolbarCustomizationItemViewModel_Background,
        icon: app::WALLPAPER,
        hotkey: "",
        secondary_hotkey: "",
        begin_group: false,
    },
    ItemDefinition {
        item: ToolbarItem::ImageEffects,
        name: s::ToolbarCustomizationItemViewModel_ImageEffects,
        icon: app::SPARKLES,
        hotkey: "",
        secondary_hotkey: "",
        begin_group: false,
    },
];

pub fn item_for_tool(t: EditorTool) -> &'static ItemDefinition {
    DEFAULT_ITEMS
        .iter()
        .find(|d| d.item == ToolbarItem::Tool(t))
        .unwrap_or(&DEFAULT_ITEMS[1])
}
