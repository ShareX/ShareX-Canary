//! `HistorySettings` and `ImageHistorySettings` (ShareX.HistoryLib), stored in `ApplicationConfig`.

use crate::drawing::{DPoint, DSize};
use crate::named_enum;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// `ShareX.HelpersLib.WindowState`: a window's normal bounds and whether it is maximized.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct WindowState {
    pub location: DPoint,
    pub size: DSize,
    pub is_maximized: bool,
}

/// A column of the history list (`HistoryColumnSettings`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HistoryColumnSettings {
    pub name: String,
    pub visible: bool,
    pub width: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HistorySettings {
    pub remember_window_state: bool,
    pub window_state: WindowState,
    pub splitter_distance: i32,
    pub remember_search_text: bool,
    pub search_text: String,
    pub favorites: bool,
    pub history_list_width: f64,
    /// Rust only (D246): the preview sits below the list, which takes the window's whole width, instead of beside it.
    pub preview_below_list: bool,
    /// Rust only (D246): the list's height when the preview is below it.
    pub history_list_height: f64,
    pub columns: Option<Vec<HistoryColumnSettings>>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            remember_window_state: true,
            window_state: WindowState::default(),
            splitter_distance: 550,
            remember_search_text: false,
            search_text: String::new(),
            favorites: false,
            history_list_width: 720.0,
            preview_below_list: false,
            history_list_height: 360.0,
            columns: None,
            other: Map::new(),
        }
    }
}

named_enum! {
    pub enum ImageHistoryThumbnailHeaderPosition { None, Top, Bottom }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ImageHistorySettings {
    pub remember_window_state: bool,
    pub window_state: WindowState,
    pub thumbnail_size: DSize,
    pub thumbnail_header_position: ImageHistoryThumbnailHeaderPosition,
    pub max_item_count: i32,
    pub auto_load_more_items: bool,
    pub filter_missing_files: bool,
    pub image_only: bool,
    pub remember_search_text: bool,
    pub search_text: String,
    pub favorites: bool,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for ImageHistorySettings {
    fn default() -> Self {
        Self {
            remember_window_state: true,
            window_state: WindowState::default(),
            thumbnail_size: DSize {
                width: 250,
                height: 150,
            },
            thumbnail_header_position: ImageHistoryThumbnailHeaderPosition::Top,
            max_item_count: 500,
            auto_load_more_items: true,
            filter_missing_files: false,
            image_only: true,
            remember_search_text: false,
            search_text: String::new(),
            favorites: false,
            other: Map::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HistorySettings;

    /// A config written before D246 keeps the preview beside the list; the new keys are written PascalCase.
    #[test]
    fn preview_below_list_defaults_off_and_round_trips() {
        let old: HistorySettings = serde_json::from_str(r#"{"HistoryListWidth": 640.0}"#).unwrap();
        assert!(!old.preview_below_list);
        assert_eq!(old.history_list_height, 360.0);
        assert_eq!(old.history_list_width, 640.0);

        let below = HistorySettings {
            preview_below_list: true,
            history_list_height: 500.0,
            ..Default::default()
        };
        let json = serde_json::to_value(&below).unwrap();
        assert_eq!(json["PreviewBelowList"], true);
        assert_eq!(json["HistoryListHeight"], 500.0);
        assert_eq!(
            serde_json::from_value::<HistorySettings>(json).unwrap(),
            below
        );
    }
}
