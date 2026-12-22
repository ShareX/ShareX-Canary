//! Multi-clip timeline state, undo/redo gesture grouping, and filmstrip track layout
//! ported from `omacom/omacut` (`src/timeline.{h,cpp}` and `src/EditBar.qml`).
//!
//! Sequence times (`t`) are seconds along the edited playback order.
//! Clip `in_sec` and `out_sec` are seconds within their source video.
//! Track times are seconds along the laid-out filmstrip map where cut-out
//! footage stays visible (dimmed) under its own stretch so dragging handles
//! back restores cut footage.

use crate::edit::{self, Clip, CONTINUE_TOLERANCE, MINIMUM_CLIP};

/// A clip with its sequence-time range attached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedClip {
    pub source: usize,
    pub in_sec: f64,
    pub out_sec: f64,
    pub start: f64,
    pub end: f64,
}

/// Ordered clips with single-step gesture undo/redo and export tracking.
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    source_durations: Vec<f64>,
    clips: Vec<Clip>,
    exported: Vec<Clip>,
    undo: Vec<Vec<Clip>>,
    redo: Vec<Vec<Clip>>,
    gesture: bool,
    gesture_recorded: bool,
}

impl Timeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    pub fn clip_list(&self) -> Vec<PositionedClip> {
        let mut result = Vec::with_capacity(self.clips.len());
        let mut start = 0.0;
        for clip in &self.clips {
            let end = start + clip.length();
            result.push(PositionedClip {
                source: clip.source,
                in_sec: clip.in_sec,
                out_sec: clip.out_sec,
                start,
                end,
            });
            start = end;
        }
        result
    }

    pub fn source_durations(&self) -> &[f64] {
        &self.source_durations
    }

    pub fn source_duration(&self, source: usize) -> f64 {
        self.source_durations.get(source).copied().unwrap_or(0.0)
    }

    pub fn duration(&self) -> f64 {
        edit::duration(&self.clips)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// True when the edit has been cut, added to, or reordered, and not exported as it stands.
    pub fn unexported(&self) -> bool {
        let first_dur = self.source_duration(0);
        !self.clips.is_empty()
            && !edit::untouched(&self.clips, first_dur)
            && edit::merged(&self.clips) != self.exported
    }

    /// Freshly loaded video: one clip spanning all of it, no history.
    pub fn reset(&mut self, duration: f64) {
        let duration = duration.max(0.0);
        self.source_durations = vec![duration];
        self.clips = if duration > 0.0 {
            vec![Clip::new(0, 0.0, duration)]
        } else {
            Vec::new()
        };
        self.exported.clear();
        self.undo.clear();
        self.redo.clear();
        self.gesture = false;
        self.gesture_recorded = false;
    }

    /// Restores an edit as if just opened, with no history.
    pub fn restore(&mut self, source_durations: Vec<f64>, clips: Vec<Clip>) {
        self.source_durations = source_durations;
        self.clips = clips;
        self.exported.clear();
        self.undo.clear();
        self.redo.clear();
        self.gesture = false;
        self.gesture_recorded = false;
    }

    /// Adds a video of `duration` seconds as a clip after the clip under `t`
    /// (at index 0 when empty) as an undoable edit. Returns its source index.
    pub fn add_source(&mut self, duration: f64, t: f64) -> usize {
        let dur = duration.max(0.0);
        self.source_durations.push(dur);
        let source = self.source_durations.len() - 1;
        let insert_at = match self.clip_at(t) {
            Some(i) => i + 1,
            None => 0,
        };
        let mut next = self.clips.clone();
        next.insert(insert_at, Clip::new(source, 0.0, dur));
        self.apply(next);
        source
    }

    /// Marks the given clips as exported (normalized via [`edit::merged`]).
    pub fn mark_exported(&mut self, clips: &[Clip]) {
        self.exported = edit::merged(clips);
    }

    fn apply(&mut self, next: Vec<Clip>) {
        if next == self.clips || next.is_empty() {
            return;
        }
        if !self.gesture || !self.gesture_recorded {
            self.undo.push(self.clips.clone());
            self.redo.clear();
            self.gesture_recorded = self.gesture;
        }
        self.clips = next;
    }

    /// The clip index under sequence time `t`; the end of the sequence belongs to the last clip.
    pub fn clip_at(&self, t: f64) -> Option<usize> {
        if self.clips.is_empty() {
            return None;
        }
        let mut end = 0.0;
        for (i, clip) in self.clips.iter().enumerate() {
            end += clip.length();
            if t < end {
                return Some(i);
            }
        }
        Some(self.clips.len() - 1)
    }

    /// Sequence start time of clip `index` (or total duration if `index >= clips.len()`).
    pub fn clip_start(&self, index: usize) -> f64 {
        self.clips
            .iter()
            .take(index)
            .map(Clip::length)
            .sum()
    }

    /// Maps sequence time `t` to `(clip_index, source_index, source_time)`.
    pub fn sequence_to_source(&self, t: f64) -> Option<(usize, usize, f64)> {
        let dur = self.duration();
        let t = t.clamp(0.0, dur);
        let idx = self.clip_at(t)?;
        let clip = self.clips[idx];
        let start = self.clip_start(idx);
        let source_time = (clip.in_sec + (t - start)).clamp(clip.in_sec, clip.out_sec);
        Some((idx, clip.source, source_time))
    }

    /// Maps `(clip_index, source_time)` back to sequence time.
    pub fn source_to_sequence(&self, clip_index: usize, source_time: f64) -> Option<f64> {
        let clip = self.clips.get(clip_index)?;
        let start = self.clip_start(clip_index);
        let offset = (source_time - clip.in_sec).clamp(0.0, clip.length());
        Some(start + offset)
    }

    /// Nearest clip edge before (`direction < 0`) or after (`direction > 0`) sequence time `t`.
    pub fn edge_from(&self, t: f64, direction: i32) -> f64 {
        let mut target = if direction > 0 { self.duration() } else { 0.0 };
        let mut edge = 0.0;
        for i in 0..=self.clips.len() {
            if direction > 0 && edge > t + 0.01 {
                return edge;
            }
            if direction < 0 && edge < t - 0.01 {
                target = edge;
            }
            if let Some(clip) = self.clips.get(i) {
                edge += clip.length();
            }
        }
        target
    }

    /// Whether clip `index` and `index + 1` can be joined back together.
    pub fn can_join(&self, index: usize) -> bool {
        self.continues(index)
    }

    /// Whether playback can run seamlessly from `index` into `index + 1` without seeking.
    pub fn continues(&self, index: usize) -> bool {
        match (self.clips.get(index), self.clips.get(index + 1)) {
            (Some(a), Some(b)) => edit::continues(a, b),
            _ => false,
        }
    }

    pub fn split(&mut self, t: f64) {
        let Some(i) = self.clip_at(t) else {
            return;
        };
        let clip = self.clips[i];
        let at = clip.in_sec + (t - self.clip_start(i));
        if at - clip.in_sec < MINIMUM_CLIP || clip.out_sec - at < MINIMUM_CLIP {
            return;
        }
        let mut next = self.clips.clone();
        next[i].out_sec = at;
        next.insert(i + 1, Clip::new(clip.source, at, clip.out_sec));
        self.apply(next);
    }

    /// Clamps `[in_sec, out_sec]` to the clip's source, keeping at least [`MINIMUM_CLIP`].
    pub fn set_clip(&mut self, index: usize, in_sec: f64, out_sec: f64) {
        let Some(clip) = self.clips.get(index).copied() else {
            return;
        };
        let source_end = self.source_duration(clip.source);
        let in_sec = in_sec.clamp(0.0, source_end);
        let out_sec = out_sec.clamp(0.0, source_end);
        if out_sec - in_sec < MINIMUM_CLIP {
            return;
        }
        let mut next = self.clips.clone();
        next[index].in_sec = in_sec;
        next[index].out_sec = out_sec;
        self.apply(next);
    }

    /// Moves one edge of clip `index` to `source_time`, stopping [`MINIMUM_CLIP`] short of the
    /// other edge and at any neighbor that shares its stretch of the same source video.
    pub fn move_edge(&mut self, index: usize, start: bool, mut source_time: f64) {
        let Some(clip) = self.clips.get(index).copied() else {
            return;
        };
        let carries_on = |a: &Clip, b: &Clip| {
            a.source == b.source && b.in_sec > a.out_sec - CONTINUE_TOLERANCE
        };
        if start {
            if index > 0 && carries_on(&self.clips[index - 1], &clip) {
                source_time = source_time.max(self.clips[index - 1].out_sec);
            }
            self.set_clip(index, source_time.min(clip.out_sec - MINIMUM_CLIP), clip.out_sec);
        } else {
            if index + 1 < self.clips.len() && carries_on(&clip, &self.clips[index + 1]) {
                source_time = source_time.min(self.clips[index + 1].in_sec);
            }
            self.set_clip(index, clip.in_sec, source_time.max(clip.in_sec + MINIMUM_CLIP));
        }
    }

    /// Moves the start or end of the clip under sequence time `t` to `t`.
    pub fn trim_to(&mut self, t: f64, start: bool) {
        let Some(i) = self.clip_at(t) else {
            return;
        };
        let clip = self.clips[i];
        let at = clip.in_sec + (t - self.clip_start(i));
        if start {
            self.set_clip(i, at, clip.out_sec);
        } else {
            self.set_clip(i, clip.in_sec, at);
        }
    }

    pub fn remove_clip(&mut self, index: usize) {
        if index >= self.clips.len() || self.clips.len() < 2 {
            return;
        }
        let mut next = self.clips.clone();
        next.remove(index);
        self.apply(next);
    }

    pub fn remove_at(&mut self, t: f64) {
        if let Some(i) = self.clip_at(t) {
            self.remove_clip(i);
        }
    }

    /// Moves clip `from` to index `to`, shifting the clips in between.
    pub fn move_clip(&mut self, from: usize, to: usize) {
        if from >= self.clips.len() || to >= self.clips.len() || from == to {
            return;
        }
        let mut next = self.clips.clone();
        let item = next.remove(from);
        next.insert(to, item);
        self.apply(next);
    }

    pub fn join_clips(&mut self, index: usize) {
        if !self.can_join(index) {
            return;
        }
        let mut next = self.clips.clone();
        next[index].out_sec = next[index + 1].out_sec;
        next.remove(index + 1);
        self.apply(next);
    }

    pub fn begin_gesture(&mut self) {
        if self.clips.is_empty() {
            return;
        }
        self.gesture = true;
        self.gesture_recorded = false;
    }

    pub fn end_gesture(&mut self) {
        self.gesture = false;
    }

    pub fn is_in_gesture(&self) -> bool {
        self.gesture
    }

    pub fn undo(&mut self) -> bool {
        if self.gesture {
            return false;
        }
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.clips, prev));
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if self.gesture {
            return false;
        }
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.clips, next));
            true
        } else {
            false
        }
    }
}

// =============================================================================
// Track layout geometry ported from `EditBar.qml`
// =============================================================================

pub const HANDLE_W: f32 = 14.0;
pub const FRAME_W: f32 = 3.0;
pub const REMOVE_SIZE: f32 = 20.0;
pub const REMOVE_INSET: f32 = 7.0;
pub const REMOVE_GAP: f32 = 4.0;
pub const REMOVE_MIN_WIDTH: f32 = 60.0;
pub const SNAP_DISTANCE_PX: f32 = 8.0;

/// Placement of a clip along the footage track (in track seconds, not sequence seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackPlacement {
    pub source: usize,
    pub origin: f64,
    pub start: f64,
    pub end: f64,
}

impl TrackPlacement {
    pub fn video_end(&self, source_durations: &[f64]) -> f64 {
        self.origin + source_durations.get(self.source).copied().unwrap_or(0.0)
    }
}

/// A contiguous run of one source video laid out on the track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRun {
    pub source: usize,
    pub origin: f64,
    pub end: f64,
    pub clips: Vec<TrackPlacement>,
}

/// A dimmed cut-out range of track seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackCut {
    pub start: f64,
    pub end: f64,
}

/// Result of pointer hit-testing on the track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackHit {
    pub handle: bool,
    pub clip: Option<usize>,
    pub left: bool,
    /// When hovering a joinable seam between `split` and `split + 1`.
    pub split: Option<usize>,
}

impl TrackHit {
    pub const NONE: Self = Self {
        handle: false,
        clip: None,
        left: false,
        split: None,
    };
}

/// Maps clips onto track seconds: each clip that picks up later in the previous clip's
/// source shares that video's stretch on the track; any other starts its video fresh after it.
pub fn layout_of(clips: &[Clip], source_durations: &[f64]) -> Vec<TrackPlacement> {
    let mut result: Vec<TrackPlacement> = Vec::with_capacity(clips.len());
    let mut origin = 0.0;
    for (i, clip) in clips.iter().enumerate() {
        if i > 0 {
            let before = clips[i - 1];
            if !(before.source == clip.source && clip.in_sec > before.out_sec - CONTINUE_TOLERANCE) {
                origin = result[i - 1].video_end(source_durations);
            }
        }
        result.push(TrackPlacement {
            source: clip.source,
            origin,
            start: origin + clip.in_sec,
            end: origin + clip.out_sec,
        });
    }
    result
}

/// End of the zoomed-out footage track.
pub fn footage_end(layout: &[TrackPlacement], source_durations: &[f64]) -> f64 {
    layout.last().map_or(0.0, |p| p.video_end(source_durations))
}

/// Groups placements sharing the same source and track origin into filmstrip runs.
pub fn runs_of(positions: &[Option<TrackPlacement>], source_durations: &[f64]) -> Vec<TrackRun> {
    let mut result: Vec<TrackRun> = Vec::new();
    for p in positions.iter().flatten().copied() {
        let same = result
            .last()
            .is_some_and(|r| r.source == p.source && (r.origin - p.origin).abs() < 1e-9);
        if same {
            let run = result.last_mut().expect("checked");
            run.end = p.video_end(source_durations);
            run.clips.push(p);
        } else {
            result.push(TrackRun {
                source: p.source,
                origin: p.origin,
                end: p.video_end(source_durations),
                clips: vec![p],
            });
        }
    }
    result
}

/// Computes the dimmed cut-out gaps inside each run.
pub fn cuts_of(runs: &[TrackRun]) -> Vec<TrackCut> {
    let mut result = Vec::new();
    for run in runs {
        let mut from = run.origin;
        for c in &run.clips {
            if c.start > from {
                result.push(TrackCut { start: from, end: c.start });
            }
            from = from.max(c.end);
        }
        if run.end > from {
            result.push(TrackCut { start: from, end: run.end });
        }
    }
    result
}

/// Converts a sequence time `t` to its corresponding track second.
pub fn track_time_for_sequence(timeline: &Timeline, layout: &[TrackPlacement], t: f64) -> f64 {
    let Some(i) = timeline.clip_at(t) else {
        return 0.0;
    };
    let Some(at) = layout.get(i) else {
        return 0.0;
    };
    let clip = timeline.clips()[i];
    let start = timeline.clip_start(i);
    at.start + (t - start).clamp(0.0, clip.length())
}

/// Converts a track second back to a sequence time (skipping dimmed cuts to the next clip's start).
pub fn sequence_time_for_track(timeline: &Timeline, layout: &[TrackPlacement], track: f64) -> f64 {
    for (i, at) in layout.iter().enumerate() {
        let clip_start = timeline.clip_start(i);
        if track < at.start {
            return clip_start;
        }
        if track <= at.end {
            return clip_start + (track - at.start);
        }
    }
    timeline.duration()
}

/// Filmstrip frame step in seconds chosen from a fixed ladder so frames remain cached across edits.
pub fn frame_step(strip_height: f32, px_per_sec: f64) -> f64 {
    let wanted = ((strip_height - 2.0 * FRAME_W).max(8.0) as f64) * 16.0 / 9.0 / px_per_sec.max(0.001);
    const STEPS: [f64; 14] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0];
    for step in STEPS {
        if step >= wanted {
            return step;
        }
    }
    3600.0
}

/// Hit-tests `x` against positioned clips (`x_for_time` converts track sec to pixels).
pub fn hit_test(
    timeline: &Timeline,
    positions: &[TrackPlacement],
    x: f32,
    x_for_time: impl Fn(f64) -> f32,
) -> TrackHit {
    let mut i = 0;
    while i < positions.len() {
        let a = x_for_time(positions[i].start);
        let b = x_for_time(positions[i].end);
        let w = HANDLE_W.min((b - a) * 0.5) + 2.0;
        let mut left = x >= a - 3.0 && x <= a + w;
        let mut right = !left && x >= b - w && x <= b + 3.0;
        if right
            && i + 1 < positions.len()
            && x > b
            && x_for_time(positions[i + 1].start) - b < 1.0
        {
            i += 1;
            left = true;
            right = false;
        }
        if left || right {
            let split = if left {
                if i > 0 && timeline.can_join(i - 1) {
                    Some(i - 1)
                } else {
                    None
                }
            } else if timeline.can_join(i) {
                Some(i)
            } else {
                None
            };
            return TrackHit {
                handle: true,
                clip: Some(i),
                left,
                split,
            };
        }
        if x > a && x < b {
            return TrackHit {
                handle: false,
                clip: Some(i),
                left: false,
                split: None,
            };
        }
        i += 1;
    }
    TrackHit::NONE
}

/// True when `(x, y)` lies inside clip `clip_idx`'s hover remove (`×`) button.
pub fn over_remove_button(
    clips_len: usize,
    positions: &[TrackPlacement],
    clip_idx: usize,
    x: f32,
    y: f32,
    x_for_time: impl Fn(f64) -> f32,
) -> bool {
    if clips_len < 2 {
        return false;
    }
    let Some(at) = positions.get(clip_idx) else {
        return false;
    };
    let start_x = x_for_time(at.start);
    let end_x = x_for_time(at.end);
    let width = end_x - start_x;
    let right = end_x - HANDLE_W - REMOVE_GAP;
    width > REMOVE_MIN_WIDTH
        && x >= right - REMOVE_SIZE
        && x <= right
        && (REMOVE_INSET..=REMOVE_INSET + REMOVE_SIZE).contains(&y)
}

/// Snaps a dragged handle time to neighbouring clip edges and the drag-start playhead.
pub fn snap_track_time(
    t: f64,
    clip_index: usize,
    frozen: &[TrackPlacement],
    drag_start_playhead: f64,
    x_for_time: impl Fn(f64) -> f32,
) -> f64 {
    let mut best = t;
    let mut best_dist = SNAP_DISTANCE_PX;
    let mut consider = |candidate: f64| {
        let d = (x_for_time(candidate) - x_for_time(t)).abs();
        if d < best_dist {
            best = candidate;
            best_dist = d;
        }
    };
    for (j, p) in frozen.iter().enumerate() {
        if j != clip_index {
            consider(p.start);
            consider(p.end);
        }
    }
    consider(drag_start_playhead);
    best
}

/// Computes the target drop index when reordering clip `clip_index`.
pub fn move_target(
    clips: &[Clip],
    layout: &[TrackPlacement],
    clip_index: usize,
    track_time_at_pointer: f64,
    grab_offset: f64,
) -> usize {
    let Some(moving) = clips.get(clip_index) else {
        return clip_index;
    };
    let middle = track_time_at_pointer - grab_offset + moving.length() * 0.5;
    let mut target = 0;
    for (i, at) in layout.iter().enumerate() {
        if i != clip_index && (at.start + at.end) * 0.5 < middle {
            target += 1;
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_trim_and_neighbor_clamp() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.split(4.0);
        assert_eq!(tl.clips().len(), 2);
        assert!(tl.can_join(0));
        assert!(tl.continues(0));
        assert!(!tl.unexported());

        // Move clip 0 end past clip 1 start -> clamped at clip 1 start (4.0).
        tl.move_edge(0, false, 7.0);
        assert!((tl.clips()[0].out_sec - 4.0).abs() < 1e-9);

        // Trim clip 0 end back to 2.0 -> now there's a cut, no longer joinable.
        tl.move_edge(0, false, 2.0);
        assert!((tl.clips()[0].out_sec - 2.0).abs() < 1e-9);
        assert!(!tl.can_join(0));
        assert!(tl.unexported());

        // Move clip 1 start back toward 0 -> clamped at clip 0 out (2.0).
        tl.move_edge(1, true, 0.5);
        assert!((tl.clips()[1].in_sec - 2.0).abs() < 1e-9);
        assert!(tl.can_join(0));

        // Join merges back into one untouched clip.
        tl.join_clips(0);
        assert_eq!(tl.clips().len(), 1);
        assert!((tl.duration() - 10.0).abs() < 1e-9);
        assert!(!tl.unexported());
    }

    #[test]
    fn gesture_groups_drag_into_single_undo_step() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.begin_gesture();
        tl.move_edge(0, false, 8.0);
        tl.move_edge(0, false, 6.0);
        tl.move_edge(0, false, 5.0);
        tl.end_gesture();

        assert!((tl.duration() - 5.0).abs() < 1e-9);
        assert!(tl.undo());
        assert!((tl.duration() - 10.0).abs() < 1e-9);
        assert!(!tl.can_undo());
        assert!(tl.redo());
        assert!((tl.duration() - 5.0).abs() < 1e-9);
    }

    #[test]
    fn add_source_reorder_remove_and_export_tracking() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        let s1 = tl.add_source(6.0, 2.0);
        assert_eq!(s1, 1);
        assert_eq!(tl.clips().len(), 2);
        assert!(tl.unexported());

        let snapshot = tl.clips().to_vec();
        tl.mark_exported(&snapshot);
        assert!(!tl.unexported());

        tl.move_clip(0, 1);
        assert_eq!(tl.clips()[0].source, 1);
        assert!(tl.unexported());

        tl.remove_clip(0);
        assert_eq!(tl.clips().len(), 1);
        // Refuses removing the last remaining clip.
        tl.remove_clip(0);
        assert_eq!(tl.clips().len(), 1);
    }

    #[test]
    fn track_layout_keeps_cut_footage_and_maps_times() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.split(5.0);
        tl.move_edge(0, false, 3.0);

        let layout = layout_of(tl.clips(), tl.source_durations());
        assert_eq!(layout.len(), 2);
        assert!((layout[0].start - 0.0).abs() < 1e-9);
        assert!((layout[0].end - 3.0).abs() < 1e-9);
        assert!((layout[1].origin - 0.0).abs() < 1e-9);
        assert!((layout[1].start - 5.0).abs() < 1e-9);
        assert!((layout[1].end - 10.0).abs() < 1e-9);

        let pos_opts: Vec<Option<TrackPlacement>> = layout.iter().copied().map(Some).collect();
        let runs = runs_of(&pos_opts, tl.source_durations());
        assert_eq!(runs.len(), 1);
        let cuts = cuts_of(&runs);
        assert_eq!(cuts.len(), 1);
        assert!((cuts[0].start - 3.0).abs() < 1e-9);
        assert!((cuts[0].end - 5.0).abs() < 1e-9);

        // Track second inside the cut jumps to next clip's sequence start (3.0).
        assert!((sequence_time_for_track(&tl, &layout, 4.0) - 3.0).abs() < 1e-9);
        assert!((track_time_for_sequence(&tl, &layout, 4.0) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn edge_from_jumps_between_clip_boundaries() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.split(4.0);
        tl.split(7.0);
        assert!((tl.edge_from(0.0, 1) - 4.0).abs() < 1e-9);
        assert!((tl.edge_from(4.0, 1) - 7.0).abs() < 1e-9);
        assert!((tl.edge_from(7.0, 1) - 10.0).abs() < 1e-9);
        assert!((tl.edge_from(10.0, -1) - 7.0).abs() < 1e-9);
        assert!((tl.edge_from(4.0, -1) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn sequence_and_source_round_trip() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.split(5.0);
        tl.move_edge(0, false, 2.0);
        let (idx, src, st) = tl.sequence_to_source(3.5).unwrap();
        assert_eq!((idx, src), (1, 0));
        assert!((st - 6.5).abs() < 1e-9);
        let seq = tl.source_to_sequence(1, 6.5).unwrap();
        assert!((seq - 3.5).abs() < 1e-9);
    }

    #[test]
    fn trim_to_and_remove_at_operate_on_playhead_clip() {
        let mut tl = Timeline::new();
        tl.reset(10.0);
        tl.trim_to(2.0, true);
        assert!((tl.clips()[0].in_sec - 2.0).abs() < 1e-9);
        tl.trim_to(5.0, false);
        assert!((tl.clips()[0].out_sec - 7.0).abs() < 1e-9);
        tl.split(2.5);
        tl.remove_at(3.0);
        assert_eq!(tl.clips().len(), 1);
        assert!((tl.duration() - 2.5).abs() < 1e-9);
    }
}
