//! ShareX-Canary's Native Shell (NSH) UI foundation.
//!
//! `nsh-base` supplies unstyled behavior, focus, keyboard navigation and accessibility; this crate
//! supplies ShareX's exact `sharex-theme::Palette` tokens, SVG icon bridge and styled controls.

pub mod controls;
pub mod date_picker;
pub mod icons;
pub mod theme;

pub use controls::{
    ActionVariant, action_button, card, check_item, choice_chip, color_picker_panel,
    color_picker_panel_with_screen, dropdown, edit_menu_labels, file_dialog_titles, flyout_item,
    header_button, image_file_filter_label, message_box_labels, nav_item, nav_separator,
    section_heading, setting_choice_row, setting_input_row, setting_select_row, setting_slider,
    setting_switch_row, setting_toggle_row, setting_toggle_row_live, settings_search_placeholder, shortcut_text,
    status_badge, styled_tooltip, styled_tooltip_bottom,
};
pub use date_picker::{calendar_item_class, calendar_item_label, date_range_picker, picked_range};
pub use icons::{icon, icon_in_pack};
pub use theme::{MotionTokens, Rgba8Ext, ShareXTheme};
