//! The ShareX Photo Editor on Native Shell (NSH): a port of `sharex-photo-editor-ui` (the GPUI window) onto the
//! `sharex-photo-editor` core. The window's state and behaviour live in [`editor::PhotoEditor`], which has no view and
//! tests without one; the NSH views draw it and hand it the pointer, keys and menu choices.
//!

pub mod legacy;
pub use legacy::{PhotoSession, PhotoTool};
mod canvas_menu;
mod doc_items;
mod window;
pub use window::{photo_editor_window, photo_editor_window_with_services};

pub mod adjustments;
pub mod replace_color;
pub mod brush_tip;
pub mod brushes_panel;
pub mod commands;
pub mod documents;
pub mod gfx;
pub mod settings;
pub mod util;
pub mod view;

pub mod clipboard_edits;
pub mod color_picker;
pub mod dialog;
pub mod display;
pub mod doc_commands;
pub mod dock;
pub mod edit_dialogs;
pub mod editor;
pub mod exec;
pub mod file_flow;
pub mod gradient_editor;
pub mod host;
pub mod image_dialogs;
pub mod layer_style;
pub mod layout;
pub mod panel_commands;
pub mod panels;
pub mod prefs;
pub mod properties_panel;
pub mod ruler;
pub mod select_commands;
pub mod select_dialogs;
pub mod side_panels;
pub mod start_screen;
pub mod text_editing;
pub mod thumbnails;
pub mod transform_commands;
pub mod type_commands;
pub mod wheel;

#[cfg(test)]
mod editor_tests;
#[cfg(test)]
mod replace_color_tests;
