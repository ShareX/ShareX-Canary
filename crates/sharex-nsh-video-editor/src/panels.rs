//! The sizes of the panels around the stage.

use sharex_theme::photo_editor::metrics as m;

/// The space between the panels.
pub const GUTTER: f32 = 4.0;
/// The transport under the stage.
pub const TRANSPORT_HEIGHT: f32 = 36.0;
/// The bar with what can be added, beside the stage.
pub const RAIL_WIDTH: f32 = 42.0;
/// The least the stage gets.
const STAGE_LEAST: (f32, f32) = (320.0, 140.0);

/// A panel that a gutter sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Shelf,
    Inspector,
    Timeline,
}

/// The panels' sizes, as they were last set.
pub struct Panels {
    shelf: f32,
    inspector: f32,
    timeline: f32,
    /// The gutter being dragged: where it was pressed, and the panel's size then.
    drag: Option<(Panel, f32, f32)>,
}

impl Default for Panels {
    fn default() -> Self {
        Self { shelf: 232.0, inspector: 300.0, timeline: 300.0, drag: None }
    }
}

impl Panels {
    pub fn set(&mut self, panel: Panel, size: f32) {
        match panel {
            Panel::Shelf => self.shelf = size.clamp(160.0, 480.0),
            Panel::Inspector => self.inspector = size.clamp(240.0, 520.0),
            Panel::Timeline => self.timeline = size.clamp(150.0, 900.0),
        }
    }

    /// The gutter of `panel`, `size` big as drawn, is pressed at `at` in the window, along the way it moves.
    pub fn press(&mut self, panel: Panel, at: f32, size: f32) {
        self.drag = Some((panel, at, size));
    }

    pub fn drag(&mut self, at: f32) {
        if let Some((panel, from, size)) = self.drag {
            // The shelf is before its gutter, the other two after theirs.
            let by = if panel == Panel::Shelf { at - from } else { from - at };
            self.set(panel, size + by);
        }
    }

    pub fn dragged(&self) -> Option<Panel> {
        self.drag.map(|(panel, ..)| panel)
    }

    pub fn release(&mut self) {
        self.drag = None;
    }

    /// The sizes in a window of `width` by `height`: what doesn't fit beside the least stage is taken off them, and comes
    /// back when the window grows.
    pub fn fitted(&self, width: f32, height: f32) -> (f32, f32, f32) {
        let room = (width - RAIL_WIDTH - GUTTER * 2.0 - STAGE_LEAST.0).max(0.0);
        let part = (room / (self.shelf + self.inspector)).min(1.0);
        let rest = height - m::TITLE_BAR_HEIGHT - m::STATUS_HEIGHT - m::STATUS_MARGIN_TOP - TRANSPORT_HEIGHT - GUTTER - STAGE_LEAST.1;
        (self.shelf * part, self.inspector * part, self.timeline.min(rest).max(100.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panels_leave_room_for_the_stage() {
        let mut p = Panels::default();
        assert_eq!(p.fitted(1440.0, 900.0), (232.0, 300.0, 300.0));
        p.set(Panel::Shelf, 9000.0);
        p.set(Panel::Timeline, 10.0);
        assert_eq!((p.shelf, p.timeline), (480.0, 150.0));
        // A small window takes as much off each as it needs, and gives it back.
        p.set(Panel::Timeline, 900.0);
        let (shelf, inspector, timeline) = p.fitted(1000.0, 640.0);
        assert!((1000.0 - shelf - inspector - RAIL_WIDTH - GUTTER * 2.0 - STAGE_LEAST.0).abs() < 0.01);
        assert!(timeline < 640.0 - STAGE_LEAST.1 && timeline > 200.0);
        assert_eq!(p.fitted(3000.0, 2000.0), (480.0, 300.0, 900.0));
    }

    #[test]
    fn a_gutter_sizes_the_panel_on_its_side() {
        let mut p = Panels::default();
        p.press(Panel::Shelf, 100.0, 232.0);
        p.drag(130.0);
        assert_eq!(p.shelf, 262.0);
        p.press(Panel::Timeline, 500.0, 300.0);
        p.drag(450.0);
        assert_eq!(p.timeline, 350.0);
        p.release();
        p.drag(0.0);
        assert_eq!((p.timeline, p.dragged()), (350.0, None));
    }
}
