//! ShareX-Canary's Native Shell (NSH) UI foundation.
//!
//! `nsh-base` supplies unstyled behavior, focus, keyboard navigation and accessibility; this crate
//! supplies ShareX's exact `sharex-theme::Palette` tokens, SVG icon bridge and styled controls.

pub mod controls;
pub mod icons;
pub mod theme;

pub use controls::{
    ActionVariant, action_button, card, check_item, choice_chip, color_picker_panel, flyout_item, header_button, nav_item,
    nav_separator, section_heading, setting_choice_row, setting_input_row, setting_slider, setting_switch_row, setting_toggle_row, status_badge,
};
pub use icons::icon;
pub use theme::{MotionTokens, Rgba8Ext, ShareXTheme};
