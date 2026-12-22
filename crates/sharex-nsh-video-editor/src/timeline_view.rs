//! Interactive multi-clip filmstrip timeline (`EditBar.qml` ported to pure Rust + NSH).

use std::path::Path;
use std::time::Duration;

use nsh_core::{
    Cursor, MouseEvent, PointerEvents, PressEvent,
    canvas::LineCap,
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme};
use sharex_theme::Rgba8;

use crate::edit;
use crate::thumbs::{DEFAULT_THUMB_HEIGHT, ThumbCache};
use crate::timeline::{
    self, FRAME_W, HANDLE_W, REMOVE_GAP, REMOVE_INSET, REMOVE_MIN_WIDTH, REMOVE_SIZE, Timeline,
    TrackPlacement,
};

pub const STRIP_HEIGHT: f32 = 76.0;
const FRAME_RADIUS: f32 = 8.0;
const HOLD_MOVE_MS: u64 = 350;

/// Active pointer interaction mode on the filmstrip track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragMode {
    #[default]
    Idle,
    Trim,
    Scrub,
    Remove,
    Move,
}

/// Reactive state owned by the timeline bar.
#[derive(Clone, Copy)]
pub struct TimelineViewState {
    pub mode: Signal<DragMode>,
    pub clip_index: Signal<Option<usize>>,
    pub left_edge: Signal<bool>,
    pub active_time: Signal<f64>,
    pub clip_hovered: Signal<Option<usize>>,
    pub split_hovered: Signal<Option<usize>>,
    pub on_handle: Signal<bool>,
    pub remove_hovered: Signal<bool>,
    pub pointer_x: Signal<f32>,
    pub press_x: Signal<f32>,
    pub press_seq: Signal<u64>,
    pub grab_offset: Signal<f64>,
    pub drag_start_playhead: Signal<f64>,
    pub frozen: Signal<Vec<TrackPlacement>>,
    pub zoomed: Signal<bool>,
    pub view_start: Signal<f64>,
    pub view_end: Signal<f64>,
    pub width: Signal<f32>,
    pub cursor: Signal<Cursor>,
    pub contains_mouse: Signal<bool>,
}

impl TimelineViewState {
    pub fn new() -> Self {
        Self {
            mode: signal(DragMode::Idle),
            clip_index: signal(None),
            left_edge: signal(true),
            active_time: signal(0.0),
            clip_hovered: signal(None),
            split_hovered: signal(None),
            on_handle: signal(false),
            remove_hovered: signal(false),
            pointer_x: signal(0.0),
            press_x: signal(0.0),
            press_seq: signal(0),
            grab_offset: signal(0.0),
            drag_start_playhead: signal(0.0),
            frozen: signal(Vec::new()),
            zoomed: signal(false),
            view_start: signal(0.0),
            view_end: signal(0.0),
            width: signal(760.0),
            cursor: signal(Cursor::Default),
            contains_mouse: signal(false),
        }
    }

    pub fn interacting(&self) -> bool {
        self.mode.get() != DragMode::Idle
    }

    pub fn trimming(&self) -> bool {
        self.mode.get() == DragMode::Trim
    }

    pub fn edge_frame_time(&self) -> f64 {
        let active = self.active_time.get_untracked();
        if self.left_edge.get_untracked() {
            active
        } else {
            (active - 0.001).max(0.0)
        }
    }

    pub fn settle_view(&self, tl: &Timeline) {
        if !self.zoomed.get_untracked() {
            return;
        }
        let layout = timeline::layout_of(tl.clips(), tl.source_durations());
        let vs = self.view_start.get_untracked();
        let ve = self.view_end.get_untracked();
        if !layout.iter().any(|at| at.end > vs && at.start < ve) {
            self.zoomed.set(false);
        }
    }

    pub fn toggle_zoom(&self, tl: &Timeline, playhead: f64) {
        if tl.duration() <= 0.0 {
            return;
        }
        let layout = timeline::layout_of(tl.clips(), tl.source_durations());
        let Some(idx) = tl.clip_at(playhead) else {
            return;
        };
        let Some(at) = layout.get(idx) else {
            return;
        };
        let footage_end = timeline::footage_end(&layout, tl.source_durations());
        let slack = (at.end - at.start) / 8.0;
        let new_start = (at.start - slack).max(0.0);
        let new_end = (at.end + slack).min(footage_end);
        if self.zoomed.get_untracked()
            && (self.view_start.get_untracked() - new_start).abs() < 1e-6
            && (self.view_end.get_untracked() - new_end).abs() < 1e-6
        {
            self.zoomed.set(false);
        } else {
            self.view_start.set(new_start);
            self.view_end.set(new_end);
            self.zoomed.set(true);
        }
    }

    pub fn reset_zoom(&self) {
        self.zoomed.set(false);
        self.view_start.set(0.0);
        self.view_end.set(0.0);
    }

    pub fn unhover(&self) {
        self.clip_hovered.set(None);
        self.split_hovered.set(None);
        self.remove_hovered.set(false);
        self.on_handle.set(false);
        self.cursor.set(Cursor::Default);
    }
}

/// Computes the visible `[window_start, window_end]` in track seconds.
fn window_range(state: &TimelineViewState, tl: &Timeline) -> (f64, f64) {
    let layout = timeline::layout_of(tl.clips(), tl.source_durations());
    let start = if state.zoomed.get_untracked() {
        state.view_start.get_untracked()
    } else {
        0.0
    };
    let end = if state.zoomed.get_untracked() {
        state.view_end.get_untracked()
    } else if state.mode.get_untracked() == DragMode::Trim {
        let frozen = state.frozen.get_untracked();
        frozen
            .last()
            .map_or_else(|| timeline::footage_end(&layout, tl.source_durations()), |p| {
                p.video_end(tl.source_durations())
            })
    } else {
        timeline::footage_end(&layout, tl.source_durations())
    };
    (start, end.max(start + 0.001))
}

fn compute_positions(
    state: &TimelineViewState,
    tl: &Timeline,
    window_start: f64,
    window_end: f64,
    width: f32,
) -> Vec<Option<TrackPlacement>> {
    let clips = tl.clips();
    let durations = tl.source_durations();
    let mode = state.mode.get_untracked();
    if mode == DragMode::Trim {
        let frozen = state.frozen.get_untracked();
        return frozen
            .iter()
            .enumerate()
            .filter_map(|(i, was)| {
                let c = clips.get(i)?;
                Some(Some(TrackPlacement {
                    source: was.source,
                    origin: was.origin,
                    start: was.origin + c.in_sec,
                    end: was.origin + c.out_sec,
                }))
            })
            .collect();
    }

    let layout = timeline::layout_of(clips, durations);
    if mode == DragMode::Move
        && let Some(moving_idx) = state.clip_index.get_untracked()
        && moving_idx < clips.len()
    {
        let px_per_sec = (width as f64) / (window_end - window_start).max(0.001);
        let pointer_track = window_start + ((state.pointer_x.get_untracked() as f64) / px_per_sec).clamp(0.0, window_end - window_start);
        let grab = state.grab_offset.get_untracked();
        let target = timeline::move_target(clips, &layout, moving_idx, pointer_track, grab);

        let mut order: Vec<edit::Clip> = clips.to_vec();
        let moving = order.remove(moving_idx);
        let clamped_target = target.min(order.len());
        order.insert(clamped_target, moving);
        let landed = timeline::layout_of(&order, durations);

        let mut result = vec![None; clips.len()];
        let mut k = 0;
        for (j, slot) in result.iter_mut().enumerate() {
            if j == moving_idx {
                continue;
            }
            if k == clamped_target {
                k += 1;
            }
            if k < landed.len() {
                *slot = Some(landed[k]);
                k += 1;
            }
        }
        let f_end = timeline::footage_end(&layout, durations);
        let len = moving.length();
        let at = (pointer_track - grab).clamp(0.0, (f_end - len).max(0.0));
        result[moving_idx] = Some(TrackPlacement {
            source: moving.source,
            origin: at - moving.in_sec,
            start: at,
            end: at + len,
        });
        return result;
    }

    layout.into_iter().map(Some).collect()
}

fn cover_dest(img_w: u32, img_h: u32, dest_x: f32, dest_y: f32, dest_w: f32, dest_h: f32) -> Bounds<Points> {
    if img_w == 0 || img_h == 0 || dest_w <= 0.0 || dest_h <= 0.0 {
        return bounds(point(px(dest_x), px(dest_y)), size(px(dest_w), px(dest_h)));
    }
    let ia = (img_w as f32) / (img_h as f32);
    let da = dest_w / dest_h;
    if ia > da {
        let draw_w = dest_h * ia;
        let ox = dest_x + (dest_w - draw_w) * 0.5;
        bounds(point(px(ox), px(dest_y)), size(px(draw_w), px(dest_h)))
    } else {
        let draw_h = dest_w / ia;
        let oy = dest_y + (dest_h - draw_h) * 0.5;
        bounds(point(px(dest_x), px(oy)), size(px(dest_w), px(draw_h)))
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_filmstrip(
    mut p: Painter,
    thumb_cache: &ThumbCache,
    source_keys: &[u64],
    ffmpeg_path: &Path,
    source: usize,
    origin: f64,
    from: f64,
    to: f64,
    window_start: f64,
    window_end: f64,
    px_per_sec: f64,
    step: f64,
    strip_y: f32,
    strip_h: f32,
    headless: bool,
) -> Painter {
    let Some(&source_key) = source_keys.get(source) else {
        return p;
    };
    let vis_from = from.max(window_start - origin).max(0.0);
    let vis_to = to.min(window_end - origin);
    if vis_to <= vis_from {
        return p;
    }
    let first = (vis_from / step).floor() as i64;
    let last = (vis_to / step).ceil() as i64;
    let tile_w = (step * px_per_sec).ceil() as f32 + 1.0;

    for idx in first..last {
        let time_sec = (idx as f64) * step;
        if time_sec < 0.0 {
            continue;
        }
        let time_ms = (time_sec * 1000.0).round() as u64;
        let tx = (((origin + time_sec) - window_start) * px_per_sec).round() as f32;
        if !headless
            && let Some((src, iw, ih)) =
                thumb_cache.request(source_key, time_ms, DEFAULT_THUMB_HEIGHT, ffmpeg_path)
        {
            p = p
                .save()
                .begin_path()
                .rect(bounds(point(px(tx), px(strip_y)), size(px(tile_w), px(strip_h))))
                .clip();
            let dest = cover_dest(iw, ih, tx, strip_y, tile_w, strip_h);
            p = p.draw_image_src(&src, dest).restore();
        }
    }
    p
}

#[allow(clippy::too_many_arguments)]
pub fn timeline_view(
    t: ShareXTheme,
    state: TimelineViewState,
    tl: Signal<Timeline>,
    tl_ver: Signal<u64>,
    source_keys: Signal<Vec<u64>>,
    playhead: Signal<f64>,
    probing: Signal<bool>,
    thumb_cache: ThumbCache,
    thumb_ver: Signal<u64>,
    ffmpeg_path: std::sync::Arc<dyn Fn() -> std::path::PathBuf + Send + Sync>,
    headless: bool,
    on_scrub: impl Fn(f64) + Copy + 'static,
    on_scrub_clip: impl Fn(usize, f64) + Copy + 'static,
    on_mutated: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let tc_paint = thumb_cache;
    let ff_paint = ffmpeg_path;

    let update_hover = move |x: f32, y: f32| {
        let w = state.width.get_untracked().max(1.0);
        tl.with_untracked(|timeline| {
            if timeline.duration() <= 0.0 {
                state.unhover();
                return;
            }
            let (ws, we) = window_range(&state, timeline);
            let pps = (w as f64) / (we - ws).max(0.001);
            let x_for = |track: f64| ((track - ws) * pps) as f32;
            let positions: Vec<TrackPlacement> =
                compute_positions(&state, timeline, ws, we, w)
                    .into_iter()
                    .flatten()
                    .collect();
            let hit = timeline::hit_test(timeline, &positions, x, x_for);
            let rem = hit.clip.is_some_and(|ci| {
                timeline::over_remove_button(timeline.clips().len(), &positions, ci, x, y, x_for)
            });
            state.on_handle.set(hit.handle);
            state.clip_hovered.set(hit.clip);
            state.split_hovered.set(hit.split);
            state.remove_hovered.set(rem);
            state.cursor.set(if rem {
                Cursor::Pointer
            } else if hit.handle {
                Cursor::EwResize
            } else {
                Cursor::Default
            });
        });
    };

    view()
        .relative()
        .flex_1()
        .h(px(STRIP_HEIGHT))
        .cursor(move || state.cursor.get())
        .on_layout(move |b: &Bounds<Points>| {
            if b.size.width.0 > 1.0 {
                state.width.set(b.size.width.0);
            }
        })
        .on_mouse_enter(move |ev: &MouseEvent| {
            state.contains_mouse.set(true);
            state.pointer_x.set(ev.position.x.0);
            if state.mode.get_untracked() == DragMode::Idle && !probing.get_untracked() {
                update_hover(ev.position.x.0, ev.position.y.0);
            }
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            state.contains_mouse.set(false);
            if state.mode.get_untracked() == DragMode::Idle {
                state.unhover();
            }
        })
        .on_press_down(move |ev: &PressEvent| {
            if probing.get_untracked() {
                return;
            }
            let x = ev.position.x.0;
            let y = ev.position.y.0;
            let w = state.width.get_untracked().max(1.0);
            state.pointer_x.set(x);

            let (dur, hit, is_remove, ws, we, pps, layout_snap, start_track_ph) =
                tl.with_untracked(|timeline| {
                    let dur = timeline.duration();
                    let (ws, we) = window_range(&state, timeline);
                    let pps = (w as f64) / (we - ws).max(0.001);
                    let x_for = |track: f64| ((track - ws) * pps) as f32;
                    let layout = timeline::layout_of(timeline.clips(), timeline.source_durations());
                    let hit = timeline::hit_test(timeline, &layout, x, x_for);
                    let is_remove = hit.clip.is_some_and(|ci| {
                        timeline::over_remove_button(
                            timeline.clips().len(),
                            &layout,
                            ci,
                            x,
                            y,
                            x_for,
                        )
                    });
                    let start_ph = timeline::track_time_for_sequence(
                        timeline,
                        &layout,
                        playhead.get_untracked(),
                    );
                    (dur, hit, is_remove, ws, we, pps, layout, start_ph)
                });
            if dur <= 0.0 {
                return;
            }

            // Double-click joins a seam or splits inside a clip.
            if ev.clicks >= 2
                && !is_remove
                && (hit.split.is_some() || (hit.clip.is_some() && !hit.handle))
            {
                let next_seq = state.press_seq.get_untracked().wrapping_add(1);
                state.press_seq.set(next_seq);
                if state.mode.get_untracked() == DragMode::Trim {
                    tl.update(|t| t.end_gesture());
                }
                state.mode.set(DragMode::Idle);
                state.clip_index.set(None);
                let track_t = ws + ((x as f64) / pps).clamp(0.0, we - ws);
                let mut changed = false;
                tl.update(|timeline| {
                    if let Some(boundary) = hit.split {
                        timeline.join_clips(boundary);
                        changed = true;
                    } else {
                        let seq_t = timeline::sequence_time_for_track(timeline, &layout_snap, track_t);
                        timeline.split(seq_t);
                        changed = true;
                    }
                });
                if changed {
                    tl_ver.update(|v| *v = v.wrapping_add(1));
                    on_mutated();
                }
                update_hover(x, y);
                return;
            }

            if is_remove {
                state.mode.set(DragMode::Remove);
                state.clip_index.set(hit.clip);
                return;
            }

            if hit.handle
                && let Some(ci) = hit.clip
            {
                let edge_t = tl.with_untracked(|timeline| {
                    timeline.clips().get(ci).map_or(0.0, |c| {
                        if hit.left { c.in_sec } else { c.out_sec }
                    })
                });
                state.frozen.set(layout_snap);
                state.drag_start_playhead.set(start_track_ph);
                state.clip_index.set(Some(ci));
                state.left_edge.set(hit.left);
                state.active_time.set(edge_t);
                state.mode.set(DragMode::Trim);
                tl.update(|timeline| timeline.begin_gesture());
                on_scrub_clip(ci, state.edge_frame_time());
                return;
            }

            // Scrub (or hold to pick up and reorder clip).
            let seq_id = state.press_seq.get_untracked().wrapping_add(1);
            state.press_seq.set(seq_id);
            state.mode.set(DragMode::Scrub);
            state.press_x.set(x);
            state.clip_index.set(hit.clip);
            let track_t = ws + ((x as f64) / pps).clamp(0.0, we - ws);
            let seq_t = tl.with_untracked(|timeline| {
                timeline::sequence_time_for_track(timeline, &layout_snap, track_t)
            });
            on_scrub(seq_t);

            if let Some(ci) = hit.clip
                && tl.with_untracked(|timeline| timeline.clips().len() > 1)
            {
                let grab = (track_t - layout_snap[ci].start).max(0.0);
                spawn(async move {
                    timer(Duration::from_millis(HOLD_MOVE_MS)).await;
                    if state.press_seq.get_untracked() == seq_id
                        && state.mode.get_untracked() == DragMode::Scrub
                        && state.clip_index.get_untracked() == Some(ci)
                    {
                        state.grab_offset.set(grab);
                        state.mode.set(DragMode::Move);
                        state.cursor.set(Cursor::Grabbing);
                    }
                });
            }
        })
        .on_mouse_move(move |ev: &MouseEvent| {
            let x = ev.position.x.0;
            let y = ev.position.y.0;
            state.pointer_x.set(x);
            let mode = state.mode.get_untracked();
            if probing.get_untracked() && mode == DragMode::Idle {
                return;
            }
            let w = state.width.get_untracked().max(1.0);
            match mode {
                DragMode::Idle => update_hover(x, y),
                DragMode::Scrub => {
                    if (x - state.press_x.get_untracked()).abs() > 4.0 {
                        let next_seq = state.press_seq.get_untracked().wrapping_add(1);
                        state.press_seq.set(next_seq);
                    }
                    let seq_t = tl.with_untracked(|timeline| {
                        let (ws, we) = window_range(&state, timeline);
                        let pps = (w as f64) / (we - ws).max(0.001);
                        let track_t = ws + ((x as f64) / pps).clamp(0.0, we - ws);
                        let layout = timeline::layout_of(timeline.clips(), timeline.source_durations());
                        timeline::sequence_time_for_track(timeline, &layout, track_t)
                    });
                    on_scrub(seq_t);
                }
                DragMode::Trim => {
                    let Some(ci) = state.clip_index.get_untracked() else {
                        return;
                    };
                    let left = state.left_edge.get_untracked();
                    let frozen = state.frozen.get_untracked();
                    let Some(was) = frozen.get(ci) else {
                        return;
                    };
                    let drag_start_ph = state.drag_start_playhead.get_untracked();
                    let mut active = state.active_time.get_untracked();
                    tl.update(|timeline| {
                        let (ws, we) = window_range(&state, timeline);
                        let pps = (w as f64) / (we - ws).max(0.001);
                        let x_for = |track: f64| ((track - ws) * pps) as f32;
                        // Unclamped so outer handles can restore trimmed footage.
                        let free = ws + (x as f64) / pps.max(0.001);
                        let snapped = timeline::snap_track_time(free, ci, &frozen, drag_start_ph, x_for);
                        timeline.move_edge(ci, left, snapped - was.origin);
                        if let Some(clip) = timeline.clips().get(ci) {
                            active = if left { clip.in_sec } else { clip.out_sec };
                        }
                    });
                    state.active_time.set(active);
                    tl_ver.update(|v| *v = v.wrapping_add(1));
                    on_scrub_clip(ci, state.edge_frame_time());
                }
                DragMode::Move | DragMode::Remove => {}
            }
        })
        .on_mouse_up(move |ev: &MouseEvent| {
            let x = ev.position.x.0;
            let y = ev.position.y.0;
            let next_seq = state.press_seq.get_untracked().wrapping_add(1);
            state.press_seq.set(next_seq);
            let mode = state.mode.get_untracked();
            let w = state.width.get_untracked().max(1.0);

            match mode {
                DragMode::Trim => {
                    let ci = state.clip_index.get_untracked();
                    let edge_ft = state.edge_frame_time();
                    tl.update(|timeline| {
                        timeline.end_gesture();
                        state.settle_view(timeline);
                    });
                    if let Some(ci) = ci
                        && let Some(seq_t) = tl.with_untracked(|timeline| timeline.source_to_sequence(ci, edge_ft))
                    {
                        playhead.set(seq_t);
                    }
                    on_mutated();
                }
                DragMode::Remove => {
                    if let Some(ci) = state.clip_hovered.get_untracked() {
                        let should_remove = tl.with_untracked(|timeline| {
                            let (ws, we) = window_range(&state, timeline);
                            let pps = (w as f64) / (we - ws).max(0.001);
                            let x_for = |track: f64| ((track - ws) * pps) as f32;
                            let layout = timeline::layout_of(timeline.clips(), timeline.source_durations());
                            timeline::over_remove_button(
                                timeline.clips().len(),
                                &layout,
                                ci,
                                x,
                                y,
                                x_for,
                            )
                        });
                        if should_remove {
                            tl.update(|timeline| timeline.remove_clip(ci));
                            tl_ver.update(|v| *v = v.wrapping_add(1));
                            on_mutated();
                        }
                    }
                }
                DragMode::Move => {
                    if let Some(from) = state.clip_index.get_untracked() {
                        let (ws, we, target) = tl.with_untracked(|timeline| {
                            let (ws, we) = window_range(&state, timeline);
                            let pps = (w as f64) / (we - ws).max(0.001);
                            let ptr_track = ws + ((x as f64) / pps).clamp(0.0, we - ws);
                            let layout = timeline::layout_of(timeline.clips(), timeline.source_durations());
                            let target = timeline::move_target(
                                timeline.clips(),
                                &layout,
                                from,
                                ptr_track,
                                state.grab_offset.get_untracked(),
                            );
                            (ws, we, target)
                        });
                        let _ = (ws, we);
                        state.mode.set(DragMode::Idle);
                        state.clip_index.set(None);
                        tl.update(|timeline| timeline.move_clip(from, target));
                        tl_ver.update(|v| *v = v.wrapping_add(1));
                        let new_seq = tl.with_untracked(|timeline| timeline.clip_start(target));
                        on_scrub(new_seq);
                        on_mutated();
                    }
                }
                DragMode::Idle | DragMode::Scrub => {}
            }

            state.mode.set(DragMode::Idle);
            state.clip_index.set(None);
            if state.contains_mouse.get_untracked() {
                update_hover(x, y);
            } else {
                state.unhover();
            }
        })
        .child(
            canvas(move || {
                // Track reactive dependencies so canvas repaints on edits, thumbs, drag, playhead.
                let _ = tl_ver.get();
                let _ = thumb_ver.get();
                let ph = playhead.get();
                let mode = state.mode.get();
                let _ = state.pointer_x.get();
                let _ = state.clip_hovered.get();
                let _ = state.remove_hovered.get();
                let _ = state.zoomed.get();
                let _ = state.active_time.get();
                let width = state.width.get().max(1.0);
                let strip_y = FRAME_W;
                let strip_h = STRIP_HEIGHT - 2.0 * FRAME_W;

                let track_bg = Rgba8 { r: 28, g: 28, b: 30, a: 255 }.to_hsla();
                let cut_dim = Rgba8 { r: 28, g: 28, b: 30, a: 178 }.to_hsla();
                let accent = t.accent();
                let accent_fg = t.accent_fg();
                let white = Rgba8 { r: 255, g: 255, b: 255, a: 255 }.to_hsla();
                let remove_bg = Rgba8 { r: 32, g: 32, b: 35, a: 224 }.to_hsla();
                let keys = source_keys.get();
                let ff = ff_paint();

                let mut p = Painter::new();
                // Rounded track background.
                p = p
                    .fill_color(track_bg)
                    .begin_path()
                    .round_rect(
                        bounds(point(px(0.0), px(strip_y)), size(px(width), px(strip_h))),
                        px((FRAME_RADIUS - FRAME_W).max(0.0)),
                    )
                    .fill();

                p = tl.with_untracked(|timeline| {
                    let dur = timeline.duration();
                    if dur <= 0.0 || timeline.clips().is_empty() {
                        return p;
                    }
                    let (ws, we) = window_range(&state, timeline);
                    let pps = (width as f64) / (we - ws).max(0.001);
                    let x_for = |track: f64| ((track - ws) * pps) as f32;
                    let step = timeline::frame_step(STRIP_HEIGHT, pps);
                    let positions = compute_positions(&state, timeline, ws, we, width);

                    // Clip all filmstrip & clip drawing inside the track width.
                    p = p
                        .save()
                        .begin_path()
                        .rect(bounds(point(px(0.0), px(0.0)), size(px(width), px(STRIP_HEIGHT))))
                        .clip();

                    if mode != DragMode::Move {
                        let runs = timeline::runs_of(&positions, timeline.source_durations());
                        for run in &runs {
                            let rx = x_for(run.origin).round();
                            let rw = (x_for(run.end).round() - rx).max(0.0);
                            if rw <= 0.0 {
                                continue;
                            }
                            p = p
                                .save()
                                .begin_path()
                                .rect(bounds(point(px(rx), px(strip_y)), size(px(rw), px(strip_h))))
                                .clip();
                            p = draw_filmstrip(
                                p,
                                &tc_paint,
                                &keys,
                                &ff,
                                run.source,
                                run.origin,
                                0.0,
                                run.end - run.origin,
                                ws,
                                we,
                                pps,
                                step,
                                strip_y,
                                strip_h,
                                headless,
                            );
                            p = p.restore();
                        }

                        // Dim cut-out footage so dragging handles back reveals it.
                        let cuts = timeline::cuts_of(&runs);
                        p = p.fill_color(cut_dim);
                        for cut in cuts {
                            let cx = x_for(cut.start).round();
                            let cw = (x_for(cut.end).round() - cx).max(0.0);
                            if cw > 0.0 {
                                p = p.fill_rect(cx, strip_y, cw, strip_h);
                            }
                        }
                    }

                    let hovered_idx = state.clip_hovered.get_untracked();
                    let active_idx = state.clip_index.get_untracked();
                    let rem_hot = state.remove_hovered.get_untracked();
                    let clips_len = timeline.clips().len();

                    // Draw non-active clips first, then active clip on top.
                    let mut draw_order: Vec<usize> = (0..positions.len()).collect();
                    if let Some(ai) = active_idx {
                        draw_order.sort_by_key(|&i| i == ai);
                    }

                    for i in draw_order {
                        let Some(at) = positions[i] else {
                            continue;
                        };
                        let cx = x_for(at.start).round();
                        let cw = (x_for(at.end).round() - cx).max(4.0);
                        let is_moving = mode == DragMode::Move && active_idx == Some(i);

                        if is_moving {
                            p = p.save().global_alpha(0.85);
                            let inner_x = cx + FRAME_W;
                            let inner_w = (cw - 2.0 * FRAME_W).max(0.0);
                            p = p
                                .save()
                                .begin_path()
                                .rect(bounds(
                                    point(px(inner_x), px(strip_y)),
                                    size(px(inner_w), px(strip_h)),
                                ))
                                .clip();
                            p = draw_filmstrip(
                                p,
                                &tc_paint,
                                &keys,
                                &ff,
                                at.source,
                                at.origin,
                                at.start - at.origin,
                                at.end - at.origin,
                                ws,
                                we,
                                pps,
                                step,
                                strip_y,
                                strip_h,
                                headless,
                            );
                            p = p.restore();
                        }

                        // Accent clip border.
                        let half_fw = FRAME_W * 0.5;
                        p = p
                            .stroke_color(accent)
                            .line_width(FRAME_W)
                            .begin_path()
                            .round_rect(
                                bounds(
                                    point(px(cx + half_fw), px(half_fw)),
                                    size(px((cw - FRAME_W).max(1.0)), px(STRIP_HEIGHT - FRAME_W)),
                                ),
                                px(FRAME_RADIUS),
                            )
                            .stroke();

                        // Left & right trim handles with grip bar.
                        let hw = HANDLE_W.min(cw * 0.5);
                        p = p
                            .fill_color(accent)
                            .begin_path()
                            .round_rect(
                                bounds(point(px(cx), px(0.0)), size(px(hw), px(STRIP_HEIGHT))),
                                px(FRAME_RADIUS.min(hw * 0.5)),
                            )
                            .fill()
                            .fill_rect(cx + hw * 0.5, 0.0, hw * 0.5, STRIP_HEIGHT)
                            .begin_path()
                            .round_rect(
                                bounds(
                                    point(px(cx + cw - hw), px(0.0)),
                                    size(px(hw), px(STRIP_HEIGHT)),
                                ),
                                px(FRAME_RADIUS.min(hw * 0.5)),
                            )
                            .fill()
                            .fill_rect(cx + cw - hw, 0.0, hw * 0.5, STRIP_HEIGHT);

                        // Grip ticks.
                        p = p.fill_color(track_bg);
                        if hw >= 6.0 {
                            p = p
                                .fill_rect(cx + hw * 0.5 - 1.0, (STRIP_HEIGHT - 16.0) * 0.5, 2.0, 16.0)
                                .fill_rect(
                                    cx + cw - hw * 0.5 - 1.0,
                                    (STRIP_HEIGHT - 16.0) * 0.5,
                                    2.0,
                                    16.0,
                                );
                        }

                        // Hover remove (×) button.
                        if mode == DragMode::Idle
                            && hovered_idx == Some(i)
                            && clips_len > 1
                            && cw > REMOVE_MIN_WIDTH
                        {
                            let rx = cx + cw - HANDLE_W - REMOVE_GAP - REMOVE_SIZE;
                            let ry = REMOVE_INSET;
                            let r_half = REMOVE_SIZE * 0.5;
                            p = p
                                .fill_color(if rem_hot { accent } else { remove_bg })
                                .begin_path()
                                .arc(rx + r_half, ry + r_half, r_half, 0.0, std::f32::consts::TAU)
                                .fill()
                                .stroke_color(if rem_hot { accent_fg } else { white })
                                .line_width(2.0)
                                .line_cap(LineCap::Round)
                                .begin_path()
                                .move_to(rx + 6.5, ry + 6.5)
                                .line_to(rx + REMOVE_SIZE - 6.5, ry + REMOVE_SIZE - 6.5)
                                .move_to(rx + REMOVE_SIZE - 6.5, ry + 6.5)
                                .line_to(rx + 6.5, ry + REMOVE_SIZE - 6.5)
                                .stroke();
                        }

                        if is_moving {
                            p = p.restore();
                        }
                    }

                    // Playhead clamped between clip handles.
                    if mode != DragMode::Move {
                        let layout = timeline::layout_of(timeline.clips(), timeline.source_durations());
                        let ph_track = timeline::track_time_for_sequence(timeline, &layout, ph);
                        if mode == DragMode::Trim
                            || (ph_track >= ws - 0.001 && ph_track <= we + 0.001)
                        {
                            let px_pos = if mode == DragMode::Trim
                                && let Some(ci) = active_idx
                                && let Some(Some(at)) = positions.get(ci)
                            {
                                let left = state.left_edge.get_untracked();
                                let edge = x_for(if left { at.start } else { at.end }).round();
                                if left { edge + HANDLE_W } else { edge - HANDLE_W - 2.0 }
                            } else {
                                let mut raw = x_for(ph_track) - 1.0;
                                if let Some(ci) = timeline.clip_at(ph)
                                    && let Some(at) = layout.get(ci)
                                {
                                    let lo = x_for(at.start).round() + HANDLE_W;
                                    let hi = x_for(at.end).round() - HANDLE_W - 2.0;
                                    if hi >= lo {
                                        raw = raw.clamp(lo, hi);
                                    }
                                }
                                raw
                            };
                            let clamped = px_pos.clamp(0.0, (width - 2.0).max(0.0));
                            p = p.fill_color(white).fill_rect(clamped, strip_y, 2.0, strip_h);
                        }
                    }

                    p = p.restore();
                    p
                });

                p
            })
            .w_full()
            .h(px(STRIP_HEIGHT)),
        )
        .child(when(
            move || {
                let dragging = state.mode.get() == DragMode::Trim;
                let idle_hint = state.mode.get() == DragMode::Idle
                    && state.contains_mouse.get()
                    && !state.remove_hovered.get()
                    && (state.split_hovered.get().is_some()
                        || (state.clip_hovered.get().is_some() && !state.on_handle.get()));
                dragging || idle_hint
            },
            move || {
                let hint_text = move || {
                    if state.mode.get() == DragMode::Trim {
                        return edit::format_time(state.active_time.get());
                    }
                    if state.split_hovered.get().is_some() {
                        tr(tl::VideoEditor_DoubleClickToJoin).to_owned()
                    } else if tl.with_untracked(|t| t.clips().len() > 1) {
                        tr(tl::VideoEditor_DoubleClickSplitHoldMove).to_owned()
                    } else {
                        tr(tl::VideoEditor_DoubleClickToSplit).to_owned()
                    }
                };
                let pill_left = move || {
                    let w = state.width.get().max(1.0);
                    let est_w = if state.mode.get() == DragMode::Trim { 96.0 } else { 220.0 };
                    let anchor = if state.mode.get() == DragMode::Trim {
                        tl.with_untracked(|timeline| {
                            let (ws, we) = window_range(&state, timeline);
                            let pps = (w as f64) / (we - ws).max(0.001);
                            let positions = compute_positions(&state, timeline, ws, we, w);
                            if let Some(ci) = state.clip_index.get()
                                && let Some(Some(at)) = positions.get(ci)
                            {
                                let t_edge = if state.left_edge.get() { at.start } else { at.end };
                                return ((t_edge - ws) * pps) as f32;
                            }
                            state.pointer_x.get()
                        })
                    } else {
                        state.pointer_x.get()
                    };
                    (anchor - est_w * 0.5).clamp(0.0, (w - est_w).max(0.0))
                };
                view()
                    .absolute()
                    .top(px(-34.0))
                    .left(move || px(pill_left()))
                    .px_2p5()
                    .py_1()
                    .rounded(px(6.0))
                    .bg(move || Rgba8 { r: 44, g: 44, b: 47, a: 255 }.to_hsla())
                    .border_1()
                    .border_color(move || t.border())
                    .pointer_events(PointerEvents::None)
                    .child(
                        text(hint_text)
                            .text_size(move || px(if state.mode.get() == DragMode::Trim { 14.0 } else { 12.0 }))
                            .text_color(move || Rgba8 { r: 255, g: 255, b: 255, a: 255 }.to_hsla()),
                    )
            },
        ))
}
