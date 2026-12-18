//! ShareX-Canary's Native Shell (NSH) UI foundation.
//!
//! `nsh-base` supplies unstyled behavior, focus, keyboard navigation and accessibility; this crate
//! supplies ShareX's semantic tokens, SVG icon bridge and styled controls so feature screens never
//! style raw `nsh-base` widgets ad hoc.

pub mod controls;
pub mod icons;
pub mod theme;

pub use controls::{
    ActionVariant, action_button, card, nav_item, section_heading, setting_switch_row, status_badge,
};
pub use icons::icon;
pub use theme::{MotionTokens, Rgba8Ext};
