//! Exact ShareX theme bridge (`sharex-theme::Palette`) and motion tokens for Native Shell.

use nsh_core::{color::hsla, prelude::*};
use sharex_theme::{Palette, Rgba8, ThemeKind, density::{Density, Spacing}};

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

/// Reactive ShareX theme signal (`Dark` / `Light` + `sharex_theme::Palette`).
#[derive(Clone, Copy)]
pub struct ShareXTheme {
    pub dark: Signal<bool>,
    /// The accent color the palette is derived from (`ThemeManager.ApplyAccentColor`); `None` is the default accent.
    pub accent: Signal<Option<Rgba8>>,
    /// The density spacing percentages (`ThemeManager.ApplySpacing`).
    pub spacing: Signal<Spacing>,
    /// Counts language changes: what reads it is built again in the new language (`ApplyLanguage`).
    pub language: Signal<u64>,
}

impl ShareXTheme {
    pub fn new(dark: bool) -> Self {
        Self { dark: signal(dark), accent: signal(None), spacing: signal(Spacing::default()), language: signal(0) }
    }

    pub fn density(&self) -> Density {
        Density::for_spacing(self.spacing.get())
    }

    pub fn toggle(&self) {
        self.dark.set(!self.dark.get_untracked());
    }

    pub fn kind(&self) -> ThemeKind {
        if self.dark.get() {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        }
    }

    pub fn palette(&self) -> Palette {
        match self.accent.get() {
            Some(accent) => Palette::with_kind_and_accent(self.kind(), accent),
            None => Palette::get(self.kind()),
        }
    }

    pub fn bg_main(&self) -> Hsla {
        self.palette().background_main.to_hsla()
    }

    pub fn bg_panel(&self) -> Hsla {
        self.palette().background_panel.to_hsla()
    }

    pub fn bg_popup(&self) -> Hsla {
        self.palette().background_popup.to_hsla()
    }

    pub fn bg_toolbar(&self) -> Hsla {
        self.palette().background_toolbar.to_hsla()
    }

    pub fn control_bg(&self) -> Hsla {
        self.palette().control_background.to_hsla()
    }

    pub fn control_bg_hover(&self) -> Hsla {
        self.palette().control_background_hover.to_hsla()
    }

    pub fn control_border(&self) -> Hsla {
        self.palette().control_border.to_hsla()
    }

    pub fn border(&self) -> Hsla {
        self.palette().border.to_hsla()
    }

    pub fn separator(&self) -> Hsla {
        self.palette().separator.to_hsla()
    }

    pub fn text(&self) -> Hsla {
        self.palette().text.to_hsla()
    }

    pub fn text_secondary(&self) -> Hsla {
        self.palette().text_secondary.to_hsla()
    }

    pub fn accent(&self) -> Hsla {
        self.palette().accent.to_hsla()
    }

    pub fn accent_fg(&self) -> Hsla {
        self.palette().accent_foreground.to_hsla()
    }

    pub fn accent_border(&self) -> Hsla {
        self.palette().accent_border.to_hsla()
    }

    pub fn link(&self) -> Hsla {
        self.palette().link.to_hsla()
    }

    pub fn status_success(&self) -> Hsla {
        self.palette().status_success.to_hsla()
    }

    pub fn status_error(&self) -> Hsla {
        self.palette().status_error.to_hsla()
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

    #[test]
    fn dark_and_light_palettes_differ() {
        assert_ne!(Palette::dark().background_main, Palette::light().background_main);
    }
}
