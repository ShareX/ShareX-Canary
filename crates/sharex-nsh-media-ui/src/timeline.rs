//! A timeline in pixels: what part of it is shown, its ruler, the playhead, the wheel and the levels of a sound.

use nsh_core::canvas::CanvasTextBaseline;
use nsh_core::element::View as Element;
use nsh_core::geometry::{Bounds, Points, bounds, point, px, size};
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{image_editor as im, photo_editor as ph, tr, video_editor as v};
use sharex_media::time::{FrameRate, TICKS, Time, format_time};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::Rgba8;
use sharex_theme::photo_editor::colors as c;

use crate::controls::{Tool, slider};
use crate::{Editor, Handle};

pub const RULER_HEIGHT: f32 = 26.0;
pub const RULER: Rgba8 = Rgba8::rgb(0x2C2C2C);

/// How far a video's timeline zooms, in pixels a second.
pub const ZOOMS: (f64, f64) = (0.05, 2000.0);
/// The bar at the bottom that shows all of the timeline.
pub const OVERVIEW_HEIGHT: f32 = 22.0;
/// How near a dragged edge must come to catch on something, in pixels.
pub const SNAP: f64 = 9.0;

/// Whether the pointer is still where it was pressed: a press that moves a little is a click.
pub fn is_click(dx: f32, dy: f32) -> bool {
    dx.abs().max(dy.abs()) < 4.0
}

/// The part of the timeline that is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Pixels a second.
    pub zoom: f64,
    /// Pixels from the start of the timeline to the left edge.
    pub scroll: f64,
    /// Pixels from the top of the first track.
    pub scroll_y: f32,
    /// The nearest it zooms in.
    pub most: f64,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 60.0,
            scroll: 0.0,
            scroll_y: 0.0,
            most: ZOOMS.1,
        }
    }
}

impl View {
    pub fn x(&self, time: Time) -> f32 {
        (time.seconds() * self.zoom - self.scroll) as f32
    }

    pub fn time(&self, x: f32) -> Time {
        Time::from_seconds((f64::from(x) + self.scroll) / self.zoom)
    }

    /// Zooms by `factor`, keeping what is at `x` in place.
    pub fn zoom_at(&mut self, factor: f64, x: f32) {
        let time = (f64::from(x) + self.scroll) / self.zoom;
        self.zoom = (self.zoom * factor).clamp(ZOOMS.0, self.most);
        self.scroll = (time * self.zoom - f64::from(x)).max(0.0);
    }

    /// Shows all of `duration` in `width`.
    pub fn fit(&mut self, duration: Time, width: f32) {
        let seconds = duration.seconds().max(1.0);
        self.zoom = (f64::from((width - 40.0).max(50.0)) / seconds).clamp(ZOOMS.0, self.most);
        self.scroll = 0.0;
    }

    /// Keeps the scrolling within the content, with some room after the end.
    pub fn clamp(&mut self, duration: Time, size: (f32, f32), content_height: f32) {
        let end = duration.seconds() * self.zoom + f64::from(size.0) * 0.5;
        self.scroll = self.scroll.clamp(0.0, (end - f64::from(size.0)).max(0.0));
        self.scroll_y = self.scroll_y.clamp(0.0, (content_height - size.1).max(0.0));
    }

    /// Scrolls so `time` can be seen: by a page when it runs out on the right.
    pub fn follow(&mut self, time: Time, width: f32) {
        let x = self.x(time);
        if x < 0.0 || x > width - 24.0 {
            self.scroll = (time.seconds() * self.zoom - f64::from(width) * 0.1).max(0.0);
        }
    }
}

/// The ruler's marks: the time between two labels and how many parts it is divided into, so the labels are at least 80
/// pixels apart.
pub fn ruler_step(zoom: f64, frame: Time) -> (Time, i64) {
    let f = frame.0;
    // Frames when zoomed in far, then seconds and minutes.
    let frames = [(1, 1), (2, 2), (5, 5), (10, 5)].map(|(n, parts)| (f * n, parts));
    let seconds = [
        (1, 5),
        (2, 4),
        (5, 5),
        (10, 5),
        (30, 6),
        (60, 6),
        (120, 4),
        (300, 5),
        (600, 5),
        (1800, 6),
        (3600, 6),
        (7200, 4),
        (18000, 5),
        (36000, 5),
    ]
    .map(|(s, parts)| (s * TICKS, parts));
    let pixels = |ticks: i64| ticks as f64 / TICKS as f64 * zoom;
    let step = frames
        .into_iter()
        .filter(|(t, _)| *t < TICKS)
        .chain(seconds)
        .find(|(t, _)| pixels(*t) >= 80.0);
    let (ticks, parts) = step.unwrap_or((36000 * TICKS, 5));
    (Time(ticks), parts)
}

/// `frames` past the second, when the ruler is that fine.
fn ruler_label(time: Time, frames: Option<i64>) -> String {
    let clock = format_time(time);
    let clock = clock.split('.').next().unwrap_or_default();
    frames.map_or_else(|| clock.to_owned(), |n| format!("{clock}:{n:02}"))
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Points> {
    bounds(point(px(x), px(y)), size(px(w), px(h)))
}

pub fn font(size: f32, weight: u32) -> String {
    format!("{weight} {size}px sans-serif")
}

/// A line of text in the middle of `height`.
pub fn write(
    p: Painter,
    line: &str,
    (x, y): (f32, f32),
    height: f32,
    size: f32,
    weight: u32,
    color: Rgba8,
) -> Painter {
    p.font(&font(size, weight))
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_color(color.to_hsla())
        .fill_text(line, x, y + height / 2.0)
}

/// The ruler over `width`, in frames of `rate` when zoomed in that far.
pub fn ruler(mut p: Painter, rate: FrameRate, view: &View, width: f32) -> Painter {
    p = p
        .fill_color(RULER.to_hsla())
        .fill_rect(0.0, 0.0, width, RULER_HEIGHT);
    let (step, parts) = ruler_step(view.zoom, rate.frame());
    for n in view.time(0.0).0.div_euclid(step.0)..=view.time(width).0.div_euclid(step.0) {
        let time = Time(n * step.0);
        for part in 0..parts {
            let x = view.x(Time(time.0 + step.0 * part / parts)).round();
            let (tall, color) = if part == 0 {
                (9.0, c::TEXT_DISABLED)
            } else {
                (4.0, c::FIELD_BORDER)
            };
            p = p
                .fill_color(color.to_hsla())
                .fill_rect(x, RULER_HEIGHT - tall, 1.0, tall);
        }
        let second = Time(time.0.div_euclid(TICKS) * TICKS);
        let frames = (step.0 < TICKS).then(|| rate.frame_at(time) - rate.frame_at(second));
        p = write(
            p,
            &ruler_label(time, frames),
            (view.x(time) + 4.0, 2.0),
            14.0,
            10.0,
            400,
            c::TEXT_DIM,
        );
    }
    p
}

/// The line of the playhead through everything, `height` tall, with its head on the ruler.
pub fn playhead(mut p: Painter, x: f32, (width, height): (f32, f32), color: Rgba8) -> Painter {
    if (-1.0..=width).contains(&x) {
        p = p
            .fill_color(color.to_hsla())
            .fill_rect(x - 0.75, 0.0, 1.5, height);
    }
    if !(-6.0..=width + 6.0).contains(&x) {
        return p;
    }
    let top = RULER_HEIGHT - 15.0;
    p.begin_path()
        .move_to(x - 5.5, top)
        .line_to(x + 5.5, top)
        .line_to(x + 5.5, top + 8.0)
        .line_to(x, top + 14.0)
        .line_to(x - 5.5, top + 8.0)
        .close_path()
        .fill_color(color.to_hsla())
        .fill()
}

/// Where the levels of a sound are drawn.
pub struct Levels<'a> {
    pub levels: &'a [u8],
    /// How many of them there are in a second.
    pub rate: usize,
    /// Where the sound starts, and pixels a second.
    pub left: f32,
    pub zoom: f64,
    /// What part of it is in sight.
    pub shown: (f32, f32),
    /// The line the bars stand on and the most they are tall.
    pub line: f32,
    pub height: f32,
    /// How much of a bar is above the line: all of it, or half.
    pub above: f32,
}

impl Levels<'_> {
    /// Bars 2 pixels wide. `source` gives the time of the file at a time after the start, and `gain` how loud it is there.
    pub fn paint(
        &self,
        mut p: Painter,
        color: Rgba8,
        source: impl Fn(Time) -> Time,
        gain: impl Fn(Time) -> f64,
    ) -> Painter {
        const BAR: f32 = 2.0;
        let first = ((self.shown.0 - self.left) / BAR).floor().max(0.0) as i64;
        let last = ((self.shown.1 - self.left).max(0.0) / BAR).ceil() as i64;
        let time_at = |bar: i64| Time::from_seconds(bar as f64 * f64::from(BAR) / self.zoom);
        let level_at =
            |bar: i64| (source(time_at(bar)).seconds() * self.rate as f64).max(0.0) as usize;
        p = p.begin_path();
        for bar in first..last {
            let from = level_at(bar);
            let to = level_at(bar + 1).max(from + 1).min(self.levels.len());
            let Some(peak) = self.levels.get(from..to).and_then(|l| l.iter().max()) else {
                continue;
            };
            // Loudness as it is heard: quiet sound still shows.
            let tall = ((f32::from(*peak) / 255.0).powf(0.6)
                * gain(time_at(bar)).min(1.5) as f32
                * self.height)
                .clamp(1.0, self.height.max(1.0));
            p = p.rect(rect(
                self.left + bar as f32 * BAR,
                self.line - tall * self.above,
                BAR - 0.5,
                tall,
            ));
        }
        p.fill_color(color.to_hsla()).fill()
    }
}

/// How far the wheel turned, in notches, up and left positive.
pub fn notches(e: &WheelEvent) -> (f64, f64) {
    match e.delta {
        WheelDelta::Points(p) => (f64::from(-p.x.0) / 40.0, f64::from(-p.y.0) / 40.0),
        WheelDelta::Lines(p) => (f64::from(-p.x) / 3.0, f64::from(-p.y) / 3.0),
    }
}

/// The buttons and the slider that zoom a timeline. `zoom` gives the pixels a second, `by` changes them by a factor and `fit`
/// shows it all.
pub fn zoom_tools<E: Editor>(
    h: Handle<E>,
    any: fn(&mut E) -> bool,
    range: (f64, f64),
    zoom: fn(&mut E) -> f64,
    by: fn(&mut E, f64),
    fit: fn(&mut E),
) -> Vec<Element> {
    let doublings = h.memo(move |e| zoom(e).log2());
    vec![
        Tool::new(i::MOVE_HORIZONTAL, tr(im::ZoomPickerDropdown_ZoomtoFit)).build(h, any, fit),
        Tool::new(i::MINUS, tr(ph::EditorCommands_ZoomOut))
            .size(28.0, 24.0, 13.0)
            .build(h, any, move |e| by(e, 0.8)),
        // By doublings, as the eye takes it.
        view().w(px(110.0)).child(slider(
            h,
            tr(v::Zoom),
            (range.0.log2(), range.1.log2()),
            0.05,
            move || doublings.get(),
            move |e, value| {
                let factor = value.exp2() / zoom(e);
                by(e, factor);
            },
            |_| (),
        )),
        Tool::new(i::PLUS, tr(ph::EditorCommands_ZoomIn))
            .size(28.0, 24.0, 13.0)
            .build(h, any, move |e| by(e, 1.25)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: f64) -> Time {
        Time::from_seconds(v)
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut v = View {
            zoom: 50.0,
            scroll: 200.0,
            ..View::default()
        };
        let before = v.time(120.0);
        v.zoom_at(2.0, 120.0);
        assert!((v.time(120.0) - before).seconds().abs() < 1e-6);
        v.zoom_at(1e9, 0.0);
        assert_eq!(v.zoom, ZOOMS.1);
        v.fit(s(100.0), 1040.0);
        assert_eq!((v.zoom, v.scroll, v.x(s(100.0))), (10.0, 0.0, 1000.0));
    }

    #[test]
    fn ruler_labels_have_room() {
        let frame = s(1.0 / 30.0);
        for zoom in [0.05, 0.3, 1.0, 7.0, 60.0, 400.0, 2000.0] {
            let (step, parts) = ruler_step(zoom, frame);
            assert!(
                step.seconds() * zoom >= 80.0 || step.seconds() >= 36000.0,
                "{zoom}"
            );
            assert!(parts >= 1);
        }
        assert_eq!(ruler_step(100.0, frame).0, s(1.0));
        assert_eq!(ruler_step(2000.0, frame).0, s(2.0 / 30.0));
    }

    #[test]
    fn the_ruler_counts_frames_when_it_is_fine() {
        assert_eq!(ruler_label(Time::from_seconds(65.0), None), "01:05");
        assert_eq!(ruler_label(Time::from_seconds(1.5), Some(15)), "00:01:15");
    }
}
