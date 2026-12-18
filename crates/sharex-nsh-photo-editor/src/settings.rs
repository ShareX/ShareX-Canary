//! `EditorSettings`: the Photo editor's preferences, shortcuts and workspace layout. The host keeps them in the task's
//! tools settings (`sharex_core::settings::photo_editor`) and hands them in through `PhotoEditorServices`.

pub use sharex_core::settings::photo_editor::*;

/// The dock's width as the layout uses it (`Math.Clamp(Settings.RightDockWidth, 220, 600)`).
pub fn dock_width(settings: &EditorSettings) -> f32 {
    use sharex_theme::photo_editor::metrics::{DOCK_MAX_WIDTH, DOCK_MIN_WIDTH};
    (settings.right_dock_width as f32).clamp(DOCK_MIN_WIDTH, DOCK_MAX_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_width_is_clamped_as_the_layout_does() {
        let mut s = EditorSettings::default();
        s.right_dock_width = 100.0;
        assert_eq!(dock_width(&s), 220.0);
        s.right_dock_width = 900.0;
        assert_eq!(dock_width(&s), 600.0);
    }
}
