//! Semantic theme bridge and motion tokens for ShareX-Canary on NSH.

use nsh_core::{color::hsla, prelude::Hsla};
use sharex_theme::Rgba8;

/// Converts `sharex-theme`'s [`Rgba8`] into NSH's [`Hsla`] color type.
pub trait Rgba8Ext {
    fn to_hsla(self) -> Hsla;
}

impl Rgba8Ext for Rgba8 {
    fn to_hsla(self) -> Hsla {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let a = self.a as f32 / 255.0;

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) * 0.5;

        if (max - min).abs() < f32::EPSILON {
            return hsla(0.0, 0.0, l, a);
        }

        let d = max - min;
        let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let mut h = if (max - r).abs() < f32::EPSILON {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if (max - g).abs() < f32::EPSILON {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h /= 6.0;
        hsla(h, s, l, a)
    }
}

/// Centralized motion constants for ShareX-Canary controls and overlays.
pub struct MotionTokens;

impl MotionTokens {
    /// Standard hover/press feedback duration in milliseconds.
    pub const INTERACTION_MS: u64 = 120;
    /// Panel / dialog entrance duration in milliseconds.
    pub const PANEL_MS: u64 = 180;
    /// Optical Aperture & Prism Shutter restart sweep duration in milliseconds.
    pub const RESTART_SWEEP_MS: u64 = 950;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_accent_converts_with_full_alpha() {
        let hsla = sharex_theme::DEFAULT_ACCENT.to_hsla();
        assert!((hsla.a - 1.0).abs() < 1e-5);
        assert!(hsla.s > 0.8);
    }
}
