//! The frames per second counter behind `RegionCaptureOptions.ShowFPS` (ShareX's `FPSManager`, without its limit).

use std::time::{Duration, Instant};

/// Counts frames and gives the rate once a second.
#[derive(Debug, Default)]
pub(crate) struct FpsCounter {
    start: Option<Instant>,
    frames: u32,
    fps: Option<u32>,
}

impl FpsCounter {
    /// Records a frame drawn at `now`. The first frame starts the count; once a second has passed the rate is the
    /// frames since then divided by the time, rounded, and the count starts again.
    pub(crate) fn tick(&mut self, now: Instant) {
        let Some(start) = self.start else {
            self.start = Some(now);
            return;
        };
        self.frames += 1;
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= Duration::from_secs(1) {
            self.fps = Some((self.frames as f64 / elapsed.as_secs_f64()).round() as u32);
            self.frames = 0;
            self.start = Some(now);
        }
    }

    /// The last measured rate, or `None` before a whole second has been counted.
    pub(crate) fn fps(&self) -> Option<u32> {
        self.fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(counter: &mut FpsCounter, start: Instant, frames: u32, interval: Duration) -> Instant {
        let mut t = start;
        for _ in 0..frames {
            t += interval;
            counter.tick(t);
        }
        t
    }

    #[test]
    fn the_rate_is_known_only_after_a_whole_second() {
        let mut c = FpsCounter::default();
        let t0 = Instant::now();
        c.tick(t0);
        run(&mut c, t0, 59, Duration::from_micros(16_667));
        assert_eq!(c.fps(), None);
        run(&mut c, t0 + Duration::from_micros(16_667 * 59), 1, Duration::from_micros(16_667));
        assert_eq!(c.fps(), Some(60));
    }

    #[test]
    fn each_second_is_counted_on_its_own() {
        let mut c = FpsCounter::default();
        let t0 = Instant::now();
        c.tick(t0);
        let t1 = run(&mut c, t0, 125, Duration::from_millis(8));
        assert_eq!(c.fps(), Some(125));
        run(&mut c, t1, 25, Duration::from_millis(40));
        assert_eq!(c.fps(), Some(25));
    }

    #[test]
    fn a_long_gap_gives_a_low_rate() {
        let mut c = FpsCounter::default();
        let t0 = Instant::now();
        c.tick(t0);
        c.tick(t0 + Duration::from_secs(4));
        assert_eq!(c.fps(), Some(0));
    }
}
