//! macOS. Screen and window capture go through xcap (CoreGraphics) for now.
//!
//! Planned (R002 P3): ScreenCaptureKit as the first backend, `CGWindowList` as the fallback.
//!
//! `wallpaper.rs` here, the desktop wallpaper for the editor's background, is declared in `sys/mod.rs` instead, so its
//! parsers are built and tested on every system.

pub(crate) mod cursor;
pub(crate) mod hdr_capture;
pub(crate) mod input;
pub(crate) mod pointer;
pub(crate) mod process_name;
