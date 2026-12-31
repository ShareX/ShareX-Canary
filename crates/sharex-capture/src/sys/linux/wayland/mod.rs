//! Wayland backends, one module per protocol or interface. [`wlr_screencopy`] grabs the outputs directly where the
//! compositor offers it; everything else still reaches Wayland through xcap and the portal, the last rung of the
//! ladder.

pub(crate) mod ext_copy;
pub(crate) mod hyprland_ipc;
pub(crate) mod kwin;
pub(crate) mod kwin_windows;
pub(crate) mod niri_ipc;
pub(crate) mod portal;
pub(crate) mod wlr_screencopy;
pub(crate) mod xdg_output;
