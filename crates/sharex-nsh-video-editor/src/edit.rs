//! Core non-destructive edit model ported from `omacom/omacut` (`src/edit.{h,cpp}` and `src/Format.js`).
//!
//! What gets exported is an ordered list of [`Clip`]s, each a stretch of one of the loaded source
//! videos played back to back. Source videos are never modified; `in_sec` and `out_sec` are
//! seconds inside `source`.

/// Minimum allowed clip length in seconds.
pub const MINIMUM_CLIP: f64 = 0.1;

/// Tolerance in seconds when deciding whether two adjacent clips continue seamlessly
/// (covers floating-point noise from splits).
pub const CONTINUE_TOLERANCE: f64 = 0.001;

/// A single stretch `[in_sec, out_sec]` from source video index `source`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clip {
    pub source: usize,
    pub in_sec: f64,
    pub out_sec: f64,
}

impl Clip {
    pub const fn new(source: usize, in_sec: f64, out_sec: f64) -> Self {
        Self { source, in_sec, out_sec }
    }

    pub fn length(&self) -> f64 {
        self.out_sec - self.in_sec
    }
}

/// Total duration in seconds across all clips.
pub fn duration(clips: &[Clip]) -> f64 {
    clips.iter().map(Clip::length).sum()
}

/// True when `next` picks up where `clip` left off in the same source.
///
/// A millisecond covers floating-point noise from a split; any larger gap is a real cut.
pub fn continues(clip: &Clip, next: &Clip) -> bool {
    clip.source == next.source && (clip.out_sec - next.in_sec).abs() <= CONTINUE_TOLERANCE
}

/// Merges neighbouring clips that carry on where the previous left off in the same source.
/// This is what export encodes.
pub fn merged(clips: &[Clip]) -> Vec<Clip> {
    let mut result: Vec<Clip> = Vec::with_capacity(clips.len());
    for clip in clips {
        if let Some(last) = result.last_mut()
            && continues(last, clip)
        {
            last.out_sec = clip.out_sec;
        } else {
            result.push(*clip);
        }
    }
    result
}

/// True when nothing was cut, added, or reordered: all of source 0 as it is.
pub fn untouched(clips: &[Clip], first_source_duration: f64) -> bool {
    merged(clips) == [Clip::new(0, 0.0, first_source_duration)]
}

/// Formats seconds as `[hh:]mm:ss.cc`, rounding to centiseconds first so boundary
/// values render cleanly (e.g. `59.999` -> `"01:00.00"`, not `"00:60.00"`).
pub fn format_time(sec: f64) -> String {
    let sec = if sec.is_finite() && sec > 0.0 { sec } else { 0.0 };
    let cs = (sec * 100.0).round() as u64;
    let total_minutes = cs / 6000;
    let h = total_minutes / 60;
    let m = total_minutes % 60;
    let rem_cs = cs - total_minutes * 6000;
    let s = rem_cs / 100;
    let c = rem_cs % 100;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m:02}:{s:02}.{c:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_sums_clip_lengths() {
        let clips = [Clip::new(0, 1.0, 3.5), Clip::new(1, 0.0, 2.25)];
        assert!((duration(&clips) - 4.75).abs() < 1e-9);
    }

    #[test]
    fn continues_allows_one_ms_noise_only() {
        let a = Clip::new(0, 0.0, 5.0);
        assert!(continues(&a, &Clip::new(0, 5.0, 8.0)));
        assert!(continues(&a, &Clip::new(0, 5.0009, 8.0)));
        assert!(!continues(&a, &Clip::new(0, 5.002, 8.0)));
        assert!(!continues(&a, &Clip::new(1, 5.0, 8.0)));
    }

    #[test]
    fn merged_collapses_contiguous_same_source_only() {
        let clips = [
            Clip::new(0, 0.0, 2.5),
            Clip::new(0, 2.5, 5.0),
            Clip::new(0, 6.0, 8.0),
            Clip::new(1, 0.0, 3.0),
            Clip::new(1, 3.0, 4.0),
        ];
        assert_eq!(
            merged(&clips),
            vec![
                Clip::new(0, 0.0, 5.0),
                Clip::new(0, 6.0, 8.0),
                Clip::new(1, 0.0, 4.0),
            ]
        );
    }

    #[test]
    fn untouched_recognizes_split_but_untrimmed_source() {
        let split = [Clip::new(0, 0.0, 4.0), Clip::new(0, 4.0, 10.0)];
        assert!(untouched(&split, 10.0));
        let trimmed = [Clip::new(0, 0.5, 10.0)];
        assert!(!untouched(&trimmed, 10.0));
        let reordered = [Clip::new(0, 4.0, 10.0), Clip::new(0, 0.0, 4.0)];
        assert!(!untouched(&reordered, 10.0));
    }

    #[test]
    fn format_time_rounds_centisecond_boundaries() {
        assert_eq!(format_time(-1.0), "00:00.00");
        assert_eq!(format_time(f64::NAN), "00:00.00");
        assert_eq!(format_time(0.0), "00:00.00");
        assert_eq!(format_time(59.999), "01:00.00");
        assert_eq!(format_time(3661.234), "01:01:01.23");
    }
}
