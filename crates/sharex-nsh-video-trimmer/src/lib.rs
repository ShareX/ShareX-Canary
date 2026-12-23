//! Multi-clip non-destructive Video Editor ported from `omacom/omacut` (MIT) to pure Rust + NSH.

pub mod edit;
pub mod ffmpeg;
mod overlays;
pub mod thumbs;
pub mod timeline;
mod timeline_view;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

use nsh_base::button;
use nsh_core::{
    PointerEvents,
    desktop::{WindowAttributes, WindowPosition},
    element::{
        ImageSrc, SignalEquals, desktop::window as app_window, pick_paths, pick_save_path,
        reveal_path, signal_with,
    },
    file_dialog::{FileFilter, OpenDialog, SaveDialog},
    geometry::{Bounds, Percentage, Points, bounds, point, px, size},
    keyboard::KeyEvent,
    prelude::*,
};
use sharex_icons::app as ic;
use sharex_l10n::{image_editor as ie, tools as tl, tr};
use sharex_media::{Player, Status as MediaStatus};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, icon, styled_tooltip};
use sharex_theme::Rgba8;

use crate::ffmpeg::{Segment, VideoInfo};
use crate::thumbs::ThumbCache;
use crate::timeline::Timeline;
use crate::timeline_view::{TimelineViewState, timeline_view};

/// Inputs required to mount the detached NSH Video Editor window.
#[derive(Clone)]
pub struct VideoEditorProps {
    pub theme: ShareXTheme,
    pub open: Signal<bool>,
    pub rev: Signal<u64>,
    pub initial_file: Signal<Option<PathBuf>>,
    pub ffmpeg_path: std::sync::Arc<dyn Fn() -> PathBuf + Send + Sync>,
    pub headless: bool,
}

#[derive(Clone, Debug)]
struct VideoEntry {
    info: VideoInfo,
    thumb_key: u64,
    frame_times: Vec<f64>,
}

#[derive(Clone, Debug)]
struct PendingProbe {
    path: PathBuf,
    add_at: f64,
    adding: bool,
    chain: bool,
    export_reload: bool,
    batch: u64,
}

fn fmt_one(key: sharex_l10n::Key, arg: &str) -> String {
    tr(key).replace("{0}", arg)
}

fn video_file_filter() -> FileFilter {
    FileFilter::new(
        tr(tl::VideoEditor_VideoFiles),
        ["mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "m4v"],
    )
}

fn mp4_file_filter() -> FileFilter {
    FileFilter::new(tr(tl::VideoEditor_Mp4Video), ["mp4"])
}

fn all_files_filter() -> FileFilter {
    FileFilter::new(tr(tl::VideoEditor_AllFiles), ["*"])
}

fn fit_rect(img_w: f32, img_h: f32, box_w: f32, box_h: f32) -> (f32, f32, f32, f32) {
    if img_w <= 0.0 || img_h <= 0.0 || box_w <= 0.0 || box_h <= 0.0 {
        return (0.0, 0.0, box_w.max(0.0), box_h.max(0.0));
    }
    let scale = (box_w / img_w).min(box_h / img_h);
    let dw = img_w * scale;
    let dh = img_h * scale;
    ((box_w - dw) * 0.5, (box_h - dh) * 0.5, dw, dh)
}

fn bgra_to_rgba_src(mut frame: sharex_media::Frame) -> (ImageSrc, u32, u32) {
    for px_chunk in frame.bgra.as_chunks_mut::<4>().0 {
        px_chunk.swap(0, 2);
    }
    let w = frame.width;
    let h = frame.height;
    (ImageSrc::rgba(w, h, frame.bgra), w, h)
}

fn file_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_owned()
}

fn circle_static_icon_btn(
    t: ShareXTheme,
    icon_key: &'static str,
    tip: impl IntoReactive<SharedString> + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .w(px(44.0))
        .h(px(44.0))
        .rounded(px(22.0))
        .bg(move || Rgba8 { r: 44, g: 44, b: 47, a: 255 }.to_hsla())
        .border_1()
        .border_color(move || t.border())
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .tooltip(styled_tooltip(t, tip))
        .child(
            view()
                .text_color(move || Rgba8 { r: 255, g: 255, b: 255, a: 255 }.to_hsla())
                .child(icon(icon_key, 20.0)),
        )
}

fn circle_icon_btn_reactive(
    t: ShareXTheme,
    icon_key: impl Fn() -> &'static str + Copy + 'static,
    tip: impl IntoReactive<SharedString> + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .w(px(44.0))
        .h(px(44.0))
        .rounded(px(22.0))
        .bg(move || Rgba8 { r: 44, g: 44, b: 47, a: 255 }.to_hsla())
        .border_1()
        .border_color(move || t.border())
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .tooltip(styled_tooltip(t, tip))
        .child(
            view()
                .text_color(move || Rgba8 { r: 255, g: 255, b: 255, a: 255 }.to_hsla())
                .child(when(
                    move || icon_key() == ic::PAUSE,
                    move || icon(ic::PAUSE, 20.0),
                ))
                .child(when(
                    move || icon_key() != ic::PAUSE,
                    move || icon(ic::PLAY, 20.0),
                )),
        )
}

fn compact_tool_btn(
    t: ShareXTheme,
    icon_key: &'static str,
    tip: impl IntoReactive<SharedString> + 'static,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .w(px(30.0))
        .h(px(30.0))
        .rounded(px(6.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.42))
        .tooltip(styled_tooltip(t, tip))
        .child(
            view()
                .text_color(move || t.text())
                .child(icon(icon_key, 15.0)),
        )
}

/// Detached NSH Video Editor window ported from `omacom/omacut`.
pub fn video_editor_window(props: VideoEditorProps) -> impl IntoElement {
    let t = props.theme;
    let headless = props.headless;
    let ffmpeg_fn = props.ffmpeg_path.clone();

    let tl = signal_with(Timeline::new(), SignalEquals::Never);
    let tl_ver = signal(0_u64);
    let videos: Signal<Vec<VideoEntry>> = signal_with(Vec::new(), SignalEquals::Never);
    let source_keys: Signal<Vec<u64>> = signal(Vec::new());
    let next_thumb_key = signal(0_u64);

    let playhead = signal(0.0_f64);
    let active_clip = signal(0_usize);
    let active_source: Signal<Option<usize>> = signal(None);
    let want_playing = signal(false);
    let pending_seek: Signal<Option<(usize, f64, bool)>> = signal(None);
    let paused_source_time: Signal<Option<f64>> = signal(None);
    let player: Signal<Option<Player>> = signal_with(None, SignalEquals::Never);
    let frame_src: Signal<Option<(ImageSrc, u32, u32)>> = signal_with(None, SignalEquals::Never);
    let preview_size = signal((880.0_f32, 460.0_f32));
    let poll_running = signal(false);

    let probing = signal(false);
    let probe_queue: Signal<VecDeque<PendingProbe>> =
        signal_with(VecDeque::new(), SignalEquals::Never);
    let next_batch = signal(0_u64);
    let batch_added = signal(0_usize);
    let batch_skipped = signal(0_usize);

    let exporting = signal(false);
    let export_pct = signal(0_u8);
    let export_cancel: Signal<Arc<AtomicBool>> =
        signal_with(Arc::new(AtomicBool::new(false)), SignalEquals::Never);
    let export_dialog_open = signal(false);
    let export_heights: Signal<Vec<u32>> = signal(Vec::new());
    let export_selected_h = signal(0_u32);
    let export_clips_snapshot: Signal<Vec<edit::Clip>> =
        signal_with(Vec::new(), SignalEquals::Never);
    let last_saved_path: Signal<Option<PathBuf>> = signal(None);

    let saving_frame = signal(false);
    let stepping_frame = signal(false);
    let last_alt_step: Signal<(Option<Instant>, i32)> = signal((None, 0));

    let notice_text = signal(String::new());
    let notice_seq = signal(0_u64);
    let drag_active = signal(false);

    let help_open = signal(false);
    let open_confirm_open = signal(false);
    let quit_confirm_open = signal(false);

    let tv_state = TimelineViewState::new();
    let thumb_cache_sig: Signal<ThumbCache> =
        signal_with(ThumbCache::new(), SignalEquals::Never);
    cleanup(move || thumb_cache_sig.with_untracked(ThumbCache::shutdown));
    let ff_sig: Signal<Arc<dyn Fn() -> PathBuf + Send + Sync>> =
        signal_with(ffmpeg_fn.clone(), SignalEquals::Never);
    let thumb_ver = signal(0_u64);

    let show_notice = move |msg: String| {
        let seq = notice_seq.get_untracked().wrapping_add(1);
        notice_seq.set(seq);
        notice_text.set(msg);
        spawn(async move {
            timer(Duration::from_secs(5)).await;
            if notice_seq.get_untracked() == seq {
                notice_text.set(String::new());
            }
        });
    };

    let has_video = move || !videos.with(|v| v.is_empty());
    let is_busy = move || exporting.get() || probing.get();
    let is_unexported = move || has_video() && tl.with(|timeline| timeline.unexported());
    let overlay_open = move || {
        quit_confirm_open.get()
            || open_confirm_open.get()
            || help_open.get()
            || export_dialog_open.get()
    };
    let can_edit = move || {
        has_video()
            && tl.with(|timeline| timeline.duration() > 0.0)
            && !overlay_open()
            && !probing.get()
            && !tv_state.interacting()
    };

    // Opens a source video in `sharex_media::Player` if needed, seeking to `source_time`.
    let player_show = move |clip_idx: usize, source_time: f64, and_play: bool| {
        let (src_idx, path) = match (
            tl.with_untracked(|t| t.clips().get(clip_idx).map(|c| c.source)),
            videos.get_untracked(),
        ) {
            (Some(s), list) => match list.get(s) {
                Some(v) => (s, v.info.path.clone()),
                None => return,
            },
            _ => return,
        };

        paused_source_time.set(if and_play { None } else { Some(source_time) });
        active_clip.set(clip_idx);
        want_playing.set(and_play);

        if headless {
            active_source.set(Some(src_idx));
            return;
        }

        let same_src = active_source.get_untracked() == Some(src_idx)
            && player.with_untracked(|p| p.is_some());
        if !same_src {
            active_source.set(Some(src_idx));
            pending_seek.set(Some((clip_idx, source_time, and_play)));
            let ff = ffmpeg::resolve_ffmpeg(&ff_sig.with_untracked(|f| f()));
            match Player::open(&path, &ff) {
                Ok(p) => {
                    player.set(Some(p));
                }
                Err(e) => {
                    player.set(None);
                    want_playing.set(false);
                    pending_seek.set(None);
                    show_notice(fmt_one(tl::VideoEditor_CannotOpenVideo, &e.to_string()));
                }
            }
            return;
        }

        pending_seek.set(None);
        player.with_untracked(|p| {
            if let Some(p) = p {
                p.seek(source_time);
                if and_play {
                    p.play();
                } else {
                    p.pause();
                }
            }
        });
    };

    let pause_player = move || {
        want_playing.set(false);
        player.with_untracked(|p| {
            if let Some(p) = p {
                p.pause();
            }
        });
    };

    let seek_to = move |seconds: f64| {
        if !has_video() {
            return;
        }
        let target = tl.with_untracked(|timeline| {
            let dur = timeline.duration();
            if dur <= 0.0 {
                return None;
            }
            let clamped = seconds.clamp(0.0, dur);
            let (ci, _src, st) = timeline.sequence_to_source(clamped)?;
            Some((clamped, ci, st))
        });
        if let Some((clamped, ci, st)) = target {
            playhead.set(clamped);
            player_show(ci, st, want_playing.get_untracked());
        }
    };

    let toggle_play = move || {
        if !has_video() || tl.with_untracked(|t| t.duration() <= 0.0) {
            return;
        }
        if want_playing.get_untracked() {
            pause_player();
            return;
        }
        let target = tl.with_untracked(|timeline| {
            let dur = timeline.duration();
            let cur = playhead.get_untracked();
            let start_t = if cur >= dur - 0.03 { 0.0 } else { cur };
            let (ci, _src, st) = timeline.sequence_to_source(start_t)?;
            Some((start_t, ci, st))
        });
        if let Some((start_t, ci, st)) = target {
            playhead.set(start_t);
            player_show(ci, st, true);
        }
    };

    let resync_after_edit = move || {
        if !has_video() || tv_state.interacting() {
            return;
        }
        let target = tl.with_untracked(|timeline| {
            let dur = timeline.duration();
            if dur <= 0.0 {
                return None;
            }
            let t = playhead.get_untracked().clamp(0.0, dur);
            let (ci, _src, st) = timeline.sequence_to_source(t)?;
            Some((t, ci, st))
        });
        let Some((t, ci, st)) = target else {
            return;
        };
        playhead.set(t);
        if let Some((_, _, pend_play)) = pending_seek.get_untracked() {
            pending_seek.set(Some((ci, st, pend_play)));
            active_clip.set(ci);
            return;
        }
        let playing_now = want_playing.get_untracked();
        if playing_now {
            let cur_pos = player.with_untracked(|p| p.as_ref().map(Player::position));
            let same_src = tl.with_untracked(|t| {
                t.clips().get(ci).map(|c| c.source) == active_source.get_untracked()
            });
            if same_src && cur_pos.is_some_and(|p| (p - st).abs() < 0.1) {
                active_clip.set(ci);
                return;
            }
        }
        player_show(ci, st, playing_now);
    };

    let start_poll = move || {
        if poll_running.get_untracked() {
            return;
        }
        poll_running.set(true);
        spawn(async move {
            while props.open.get_untracked() {
                // Keep thumbnail cache version synced for canvas repaints.
                let cv = thumb_cache_sig.with_untracked(ThumbCache::version);
                if cv != thumb_ver.get_untracked() {
                    thumb_ver.set(cv);
                }

                // Poll active media player.
                let mut advance_to: Option<(usize, f64, bool)> = None;
                let mut finish_eof = false;
                let mut next_frame: Option<(ImageSrc, u32, u32)> = None;
                let mut next_ph: Option<f64> = None;
                let mut ready_seek: Option<(usize, f64, bool)> = None;

                player.with_untracked(|opt_p| {
                    let Some(p) = opt_p.as_ref() else {
                        return;
                    };
                    if let MediaStatus::Ready(_) = p.status()
                        && let Some(pend) = pending_seek.get_untracked()
                    {
                        ready_seek = Some(pend);
                    }
                    if let Some(f) = p.take_frame() {
                        next_frame = Some(bgra_to_rgba_src(f));
                    }
                    if pending_seek.get_untracked().is_none()
                        && want_playing.get_untracked()
                        && !tv_state.interacting()
                    {
                        let pos = p.position();
                        let mut ci = active_clip.get_untracked();
                        let action = tl.with_untracked(|timeline| {
                            let clips = timeline.clips();
                            while ci < clips.len() && pos >= clips[ci].out_sec - 0.03 {
                                if ci + 1 >= clips.len() {
                                    return Err(timeline.duration());
                                }
                                if !timeline.continues(ci) {
                                    return Ok((Some((ci + 1, clips[ci + 1].in_sec, true)), ci, None));
                                }
                                ci += 1;
                            }
                            let seq = timeline.source_to_sequence(ci, pos);
                            Ok((None, ci, seq))
                        });
                        match action {
                            Err(end_dur) => {
                                finish_eof = true;
                                next_ph = Some(end_dur);
                            }
                            Ok((Some(jump), _, _)) => advance_to = Some(jump),
                            Ok((None, new_ci, seq)) => {
                                active_clip.set(new_ci);
                                next_ph = seq;
                            }
                        }
                    }
                });

                if let Some((ci, st, and_play)) = ready_seek {
                    pending_seek.set(None);
                    player.with_untracked(|opt_p| {
                        if let Some(p) = opt_p.as_ref() {
                            p.seek(st);
                            if and_play {
                                p.play();
                            } else {
                                p.pause();
                            }
                        }
                    });
                    active_clip.set(ci);
                }
                if let Some(frame) = next_frame {
                    frame_src.set(Some(frame));
                }
                if let Some(ph) = next_ph {
                    playhead.set(ph);
                }
                if finish_eof {
                    pause_player();
                } else if let Some((ni, nst, nplay)) = advance_to {
                    player_show(ni, nst, nplay);
                }

                timer(Duration::from_millis(24)).await;
            }
            poll_running.set(false);
        });
    };

    // Background probe queue (runs strictly one at a time off the UI thread).
    let start_next_probe = move || {
        #[allow(clippy::too_many_arguments)]
        fn pump(
            probing: Signal<bool>,
            probe_queue: Signal<VecDeque<PendingProbe>>,
            videos: Signal<Vec<VideoEntry>>,
            source_keys: Signal<Vec<u64>>,
            next_thumb_key: Signal<u64>,
            tl: Signal<Timeline>,
            tl_ver: Signal<u64>,
            batch_added: Signal<usize>,
            batch_skipped: Signal<usize>,
            notice_text: Signal<String>,
            notice_seq: Signal<u64>,
            playhead: Signal<f64>,
            tv_state: TimelineViewState,
            tc_sig: Signal<ThumbCache>,
            ff_sig: Signal<Arc<dyn Fn() -> PathBuf + Send + Sync>>,
            on_first_loaded: impl Fn() + Copy + 'static,
            on_show_notice: impl Fn(String) + Copy + 'static,
            on_start_poll: impl Fn() + Copy + 'static,
            headless: bool,
        ) {
            if probing.get_untracked() {
                return;
            }
            let Some(pending) = probe_queue.with_untracked(|q| q.front().cloned()) else {
                return;
            };
            probe_queue.update(|q| {
                q.pop_front();
            });
            probing.set(true);

            let ff = ffmpeg::resolve_ffmpeg(&ff_sig.with_untracked(|f| f()));
            let probe_bin = ffmpeg::ffprobe_for(&ff);
            let target_path = pending.path.clone();

            spawn(async move {
                let info = if headless {
                    VideoInfo {
                        path: target_path.clone(),
                        duration: 10.0,
                        width: 1920,
                        height: 1080,
                        audio: true,
                        ok: true,
                        ..Default::default()
                    }
                } else {
                    blocking(move || ffmpeg::probe(&probe_bin, &target_path))
                        .await
                        .unwrap_or_default()
                };

                if !info.ok {
                    if pending.export_reload {
                        on_show_notice(tr(tl::VideoEditor_SavedCouldNotReopen).to_owned());
                    } else {
                        on_show_notice(fmt_one(tl::VideoEditor_CannotOpenVideo, &info.error));
                    }
                    if pending.batch != 0 {
                        batch_skipped.update(|c| *c += 1);
                    }
                } else {
                    let key = next_thumb_key.get_untracked().wrapping_add(1);
                    next_thumb_key.set(key);
                    tc_sig.with_untracked(|tc| tc.set_video(key, info.path.clone()));
                    let entry = VideoEntry {
                        info: info.clone(),
                        thumb_key: key,
                        frame_times: Vec::new(),
                    };
                    if pending.batch != 0 {
                        batch_added.update(|c| *c += 1);
                    }
                    if !pending.adding || videos.with_untracked(|v| v.is_empty()) {
                        tc_sig.with_untracked(ThumbCache::cancel_pending);
                        videos.set(vec![entry]);
                        source_keys.set(vec![key]);
                        tl.update(|timeline| timeline.reset(info.duration));
                        tl_ver.update(|v| *v = v.wrapping_add(1));
                        tv_state.reset_zoom();
                        playhead.set(0.0);
                        notice_text.set(String::new());
                        notice_seq.update(|s| *s = s.wrapping_add(1));
                        on_first_loaded();
                        on_start_poll();
                    } else {
                        let inserted_idx = tl.with_untracked(|t| t.clip_at(pending.add_at).map_or(0, |i| i + 1));
                        videos.update(|v| v.push(entry));
                        source_keys.update(|k| k.push(key));
                        tl.update(|timeline| {
                            timeline.add_source(info.duration, pending.add_at);
                        });
                        tl_ver.update(|v| *v = v.wrapping_add(1));
                        if pending.chain {
                            let start = tl.with_untracked(|t| t.clip_start(inserted_idx));
                            probe_queue.update(|q| {
                                for item in q.iter_mut() {
                                    if item.batch == pending.batch {
                                        item.add_at = start;
                                    }
                                }
                            });
                        }
                    }
                    if pending.export_reload {
                        let pstr = pending.path.to_string_lossy().into_owned();
                        on_show_notice(fmt_one(tl::VideoEditor_Saved, &pstr));
                    }
                }

                probing.set(false);
                let has_more = probe_queue.with_untracked(|q| !q.is_empty());
                if has_more {
                    pump(
                        probing,
                        probe_queue,
                        videos,
                        source_keys,
                        next_thumb_key,
                        tl,
                        tl_ver,
                        batch_added,
                        batch_skipped,
                        notice_text,
                        notice_seq,
                        playhead,
                        tv_state,
                        tc_sig,
                        ff_sig,
                        on_first_loaded,
                        on_show_notice,
                        on_start_poll,
                        headless,
                    );
                } else {
                    let added = batch_added.get_untracked();
                    let skipped = batch_skipped.get_untracked();
                    if added > 0 && skipped > 0 {
                        let msg = if skipped == 1 {
                            tr(tl::VideoEditor_SkippedOneFile).to_owned()
                        } else {
                            fmt_one(tl::VideoEditor_SkippedManyFiles, &skipped.to_string())
                        };
                        on_show_notice(msg);
                    }
                    batch_added.set(0);
                    batch_skipped.set(0);
                }
            });
        }

        let on_first_loaded = move || {
            pending_seek.set(None);
            frame_src.set(None);
            active_source.set(None);
            want_playing.set(false);
            player_show(0, 0.0, false);
        };

        pump(
            probing,
            probe_queue,
            videos,
            source_keys,
            next_thumb_key,
            tl,
            tl_ver,
            batch_added,
            batch_skipped,
            notice_text,
            notice_seq,
            playhead,
            tv_state,
            thumb_cache_sig,
            ff_sig,
            on_first_loaded,
            show_notice,
            start_poll,
            headless,
        );
    };

    let enqueue_load = move |path: PathBuf, adding: bool, add_at: f64, export_reload: bool| {
        if !export_reload && is_busy() {
            return;
        }
        if !ffmpeg::is_local_absolute_path(&path) {
            show_notice(fmt_one(
                tl::VideoEditor_CannotOpenVideo,
                tr(tl::VideoEditor_OnlyLocalFiles),
            ));
            return;
        }
        probe_queue.update(|q| {
            q.push_back(PendingProbe {
                path,
                add_at,
                adding,
                chain: false,
                export_reload,
                batch: 0,
            });
        });
        start_next_probe();
    };

    let enqueue_drop_batch = move |paths: Vec<PathBuf>, add_at: f64| {
        if is_busy() || paths.is_empty() {
            return;
        }
        let batch = next_batch.get_untracked().wrapping_add(1);
        next_batch.set(batch);
        let mut queued = 0usize;
        for path in paths {
            if !ffmpeg::is_local_absolute_path(&path) {
                batch_skipped.update(|c| *c += 1);
                continue;
            }
            probe_queue.update(|q| {
                q.push_back(PendingProbe {
                    path,
                    add_at,
                    adding: true,
                    chain: true,
                    export_reload: false,
                    batch,
                });
            });
            queued += 1;
        }
        if queued == 0 {
            batch_added.set(0);
            batch_skipped.set(0);
            show_notice(fmt_one(
                tl::VideoEditor_CannotOpenVideo,
                tr(tl::VideoEditor_OnlyLocalFiles),
            ));
            return;
        }
        start_next_probe();
    };

    let launch_open_dialog = move || {
        let picked = pick_paths(
            OpenDialog::files()
                .filter(video_file_filter())
                .filter(all_files_filter())
                .title(tr(tl::VideoEditor_OpenVideoFile)),
        );
        spawn(async move {
            if let Ok(Some(paths)) = picked.await
                && let Some(p) = paths.into_iter().next()
            {
                enqueue_load(p, false, 0.0, false);
            }
        });
    };

    let open_video_action = move || {
        if is_busy() {
            return;
        }
        if is_unexported() {
            pause_player();
            open_confirm_open.set(true);
            return;
        }
        launch_open_dialog();
    };

    let add_video_action = move || {
        if is_busy() {
            return;
        }
        pause_player();
        let at = playhead.get_untracked();
        let picked = pick_paths(
            OpenDialog::files()
                .filter(video_file_filter())
                .filter(all_files_filter())
                .title(tr(tl::VideoEditor_OpenVideoFile)),
        );
        spawn(async move {
            if let Ok(Some(paths)) = picked.await
                && let Some(p) = paths.into_iter().next()
            {
                enqueue_load(p, true, at, false);
            }
        });
    };

    // Export workflow: open quality picker modal -> native save dialog -> atomic background encode.
    let open_export_dialog = move || {
        if !has_video() || tl.with_untracked(|t| t.duration() <= 0.0) || is_busy() {
            return;
        }
        pause_player();
        let clips = tl.with_untracked(|t| t.clips().to_vec());
        let heights = videos.with_untracked(|vs| {
            let src = clips.first().map_or(0, |c| c.source);
            vs.get(src)
                .map_or_else(Vec::new, |v| ffmpeg::export_heights(v.info.width, v.info.height))
        });
        export_clips_snapshot.set(clips);
        export_heights.set(heights);
        export_selected_h.set(0);
        export_dialog_open.set(true);
    };

    let start_export_with_height = move |scale_height: u32| {
        export_dialog_open.set(false);
        let first_path = videos.with_untracked(|vs| vs.first().map(|v| v.info.path.clone()));
        let Some(first_path) = first_path else {
            return;
        };
        let suggested = ffmpeg::suggested_export_path(&first_path);
        let suggested_name = suggested
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("output_trimmed.mp4")
            .to_owned();
        let mut dlg = SaveDialog::new()
            .file_name(suggested_name)
            .filter(mp4_file_filter())
            .title(tr(tl::VideoEditor_SaveVideoFile));
        if let Some(dir) = suggested.parent() {
            dlg = dlg.directory(dir);
        }
        let picked = pick_save_path(dlg);
        spawn(async move {
            let Ok(Some(dst)) = picked.await else {
                return;
            };
            if !ffmpeg::is_local_absolute_path(&dst) {
                show_notice(fmt_one(
                    tl::VideoEditor_ExportFailed,
                    tr(tl::VideoEditor_OnlyLocalFiles),
                ));
                return;
            }
            let clips = export_clips_snapshot.get_untracked();
            let (segments, frame_w, frame_h) = videos.with_untracked(|vs| {
                let mut segs = Vec::new();
                let mut fw = 0u32;
                let mut fh = 0u32;
                for clip in edit::merged(&clips) {
                    if let Some(v) = vs.get(clip.source)
                        && clip.out_sec > clip.in_sec
                    {
                        if fw == 0 {
                            fw = v.info.width;
                            fh = v.info.height;
                        }
                        segs.push(Segment {
                            path: v.info.path.clone(),
                            start: clip.in_sec,
                            end: clip.out_sec,
                            audio: v.info.audio,
                        });
                    }
                }
                (segs, fw, fh)
            });

            if segments.is_empty() {
                show_notice(fmt_one(
                    tl::VideoEditor_ExportFailed,
                    tr(tl::VideoEditor_EmptyClip),
                ));
                return;
            }

            let cancel = Arc::new(AtomicBool::new(false));
            let pct_atomic = Arc::new(AtomicU8::new(0));
            export_cancel.set(Arc::clone(&cancel));
            export_pct.set(0);
            exporting.set(true);
            last_saved_path.set(None);

            // Live percentage poller.
            let pct_poll = Arc::clone(&pct_atomic);
            spawn(async move {
                while exporting.get_untracked() {
                    export_pct.set(pct_poll.load(Ordering::Relaxed));
                    timer(Duration::from_millis(80)).await;
                }
            });

            let ff_bin = ffmpeg::resolve_ffmpeg(&ff_sig.with_untracked(|f| f()));
            let dst_bg = dst.clone();
            let cancel_bg = Arc::clone(&cancel);
            let pct_bg = Arc::clone(&pct_atomic);
            let result = blocking(move || {
                ffmpeg::run_export(
                    &ff_bin,
                    &segments,
                    &dst_bg,
                    frame_w,
                    frame_h,
                    scale_height,
                    &cancel_bg,
                    move |p| {
                        pct_bg.store(p, Ordering::Relaxed);
                    },
                )
            })
            .await;

            exporting.set(false);
            export_pct.set(0);
            match result {
                Ok(Ok(saved_path)) => {
                    last_saved_path.set(Some(saved_path.clone()));
                    let overwrote_source = videos.with_untracked(|vs| {
                        let target = std::fs::canonicalize(&saved_path).ok();
                        target.is_some_and(|t| {
                            vs.iter().any(|v| std::fs::canonicalize(&v.info.path).ok().as_ref() == Some(&t))
                        })
                    });
                    if overwrote_source {
                        enqueue_load(saved_path, false, 0.0, true);
                    } else {
                        tl.update(|timeline| timeline.mark_exported(&clips));
                        tl_ver.update(|v| *v = v.wrapping_add(1));
                        let pstr = saved_path.to_string_lossy().into_owned();
                        show_notice(fmt_one(tl::VideoEditor_Saved, &pstr));
                    }
                }
                Ok(Err(err)) if err == "cancelled" => {
                    show_notice(tr(tl::VideoEditor_Cancel).to_owned());
                }
                Ok(Err(err)) => {
                    show_notice(fmt_one(tl::VideoEditor_ExportFailed, &err));
                }
                Err(e) => {
                    show_notice(fmt_one(tl::VideoEditor_ExportFailed, &e.to_string()));
                }
            }
        });
    };

    // Frame step (Alt+Left / Alt+Right).
    let step_frame = move |direction: i32| {
        if stepping_frame.get_untracked() || is_busy() || direction == 0 {
            return;
        }
        let dur = tl.with_untracked(|t| t.duration());
        if dur <= 0.0 {
            return;
        }
        let t_now = playhead.get_untracked().clamp(0.0, dur);
        let (ci, clip, clip_start, at_end, cached_times, src_path, src_start, src_key) =
            tl.with_untracked(|timeline| {
                let mut idx = timeline.clip_at(t_now).unwrap_or(0);
                if direction < 0 && idx > 0 && t_now - timeline.clip_start(idx) <= 0.0005 {
                    idx -= 1;
                }
                let clip = timeline.clips()[idx];
                let cs = timeline.clip_start(idx);
                let at_end = t_now >= timeline.clip_start(idx + 1);
                let (times, path, start, key) = videos.with_untracked(|vs| {
                    let v = &vs[clip.source];
                    (v.frame_times.clone(), v.info.path.clone(), v.info.start, v.thumb_key)
                });
                (idx, clip, cs, at_end, times, path, start, key)
            });

        if !cached_times.is_empty() {
            let source_t = if at_end { clip.out_sec } else { clip.in_sec + (t_now - clip_start) };
            let target = ffmpeg::resolve_step_target(&cached_times, &clip, source_t, at_end, direction);
            let _ = ci;
            seek_to(clip_start + target - clip.in_sec);
            return;
        }

        if headless {
            return;
        }

        stepping_frame.set(true);
        let ff = ffmpeg::resolve_ffmpeg(&ff_sig.with_untracked(|f| f()));
        let probe_bin = ffmpeg::ffprobe_for(&ff);
        spawn(async move {
            let times = blocking(move || ffmpeg::frame_times(&probe_bin, &src_path, src_start))
                .await
                .unwrap_or_default();
            stepping_frame.set(false);
            if times.is_empty() {
                show_notice(fmt_one(
                    tl::VideoEditor_CouldNotStepFrame,
                    tr(tl::VideoEditor_CouldNotReadFrameTimes),
                ));
                return;
            }
            videos.update(|vs| {
                if let Some(v) = vs.get_mut(clip.source)
                    && v.thumb_key == src_key
                {
                    v.frame_times = times.clone();
                }
            });
            let source_t = if at_end { clip.out_sec } else { clip.in_sec + (t_now - clip_start) };
            let target = ffmpeg::resolve_step_target(&times, &clip, source_t, at_end, direction);
            seek_to(clip_start + target - clip.in_sec);
        });
    };

    let alt_step = move |direction: i32| {
        let now = Instant::now();
        let (last_at, last_dir) = last_alt_step.get_untracked();
        let held = last_dir == direction
            && last_at.is_some_and(|at| now.duration_since(at) < Duration::from_millis(100));
        last_alt_step.set((Some(now), direction));
        if held {
            seek_to(playhead.get_untracked() + 0.2 * (direction as f64));
        } else {
            pause_player();
            pending_seek.set(None);
            step_frame(direction);
        }
    };

    // Save current playhead frame as PNG beside source video.
    let save_frame_action = move || {
        if saving_frame.get_untracked() || !has_video() || headless {
            return;
        }
        let target = tl.with_untracked(|timeline| {
            let (ci, src, st) = timeline.sequence_to_source(playhead.get_untracked())?;
            let _ = ci;
            videos.with_untracked(|vs| {
                let v = vs.get(src)?;
                Some((v.info.path.clone(), v.info.start, st))
            })
        });
        let Some((src_path, src_start, source_time)) = target else {
            return;
        };
        saving_frame.set(true);
        let ff = ffmpeg::resolve_ffmpeg(&ff_sig.with_untracked(|f| f()));
        let fp = ffmpeg::ffprobe_for(&ff);
        spawn(async move {
            let res = blocking(move || ffmpeg::save_frame_png(&fp, &ff, &src_path, src_start, source_time)).await;
            saving_frame.set(false);
            match res {
                Ok(Ok(png_path)) => {
                    show_notice(fmt_one(tl::VideoEditor_Saved, &png_path.to_string_lossy()));
                }
                Ok(Err(err)) => {
                    show_notice(fmt_one(tl::VideoEditor_CouldNotSaveFrame, &err));
                }
                Err(e) => {
                    show_notice(fmt_one(tl::VideoEditor_CouldNotSaveFrame, &e.to_string()));
                }
            }
        });
    };

    // Editing actions shared between toolbar buttons and keyboard shortcuts.
    let split_action = move || {
        tl.update(|timeline| timeline.split(playhead.get_untracked()));
        tl_ver.update(|v| *v = v.wrapping_add(1));
        resync_after_edit();
    };
    let remove_action = move || {
        tl.update(|timeline| timeline.remove_at(playhead.get_untracked()));
        tl_ver.update(|v| *v = v.wrapping_add(1));
        resync_after_edit();
    };
    let trim_start_action = move || {
        let t_now = playhead.get_untracked();
        let mut new_ph = None;
        tl.update(|timeline| {
            let Some(i) = timeline.clip_at(t_now) else {
                return;
            };
            let was = timeline.clips()[i].in_sec;
            timeline.trim_to(t_now, true);
            if timeline.clips()[i].in_sec != was {
                new_ph = Some(timeline.clip_start(i));
            }
        });
        if let Some(ph) = new_ph {
            playhead.set(ph);
        }
        tl_ver.update(|v| *v = v.wrapping_add(1));
        resync_after_edit();
    };
    let trim_end_action = move || {
        let t_now = playhead.get_untracked();
        let mut new_ph = None;
        tl.update(|timeline| {
            let Some(i) = timeline.clip_at(t_now) else {
                return;
            };
            let was = timeline.clips()[i].out_sec;
            if timeline.clip_start(i) + was - timeline.clips()[i].in_sec - t_now < 0.002 {
                return;
            }
            timeline.trim_to(t_now, false);
            let clip = timeline.clips()[i];
            if clip.out_sec != was {
                new_ph = Some((timeline.clip_start(i) + clip.length() - 0.001).max(0.0));
            }
        });
        if let Some(ph) = new_ph {
            playhead.set(ph);
        }
        tl_ver.update(|v| *v = v.wrapping_add(1));
        resync_after_edit();
    };
    let move_clip_by = move |dir: i32| {
        let t_now = playhead.get_untracked();
        let mut new_ph = None;
        tl.update(|timeline| {
            let Some(i) = timeline.clip_at(t_now) else {
                return;
            };
            let target = (i as i32) + dir;
            if target < 0 || (target as usize) >= timeline.clips().len() {
                return;
            }
            let into = t_now - timeline.clip_start(i);
            let tu = target as usize;
            timeline.move_clip(i, tu);
            new_ph = Some(timeline.clip_start(tu) + into);
        });
        tl_ver.update(|v| *v = v.wrapping_add(1));
        if let Some(ph) = new_ph {
            seek_to(ph);
        }
    };
    let undo_action = move || {
        let mut did = false;
        tl.update(|timeline| did = timeline.undo());
        if did {
            tl_ver.update(|v| *v = v.wrapping_add(1));
            resync_after_edit();
        }
    };
    let redo_action = move || {
        let mut did = false;
        tl.update(|timeline| did = timeline.redo());
        if did {
            tl_ver.update(|v| *v = v.wrapping_add(1));
            resync_after_edit();
        }
    };
    let zoom_action = move || {
        tl.with_untracked(|timeline| tv_state.toggle_zoom(timeline, playhead.get_untracked()));
    };

    // Clean teardown & close confirmation.
    let force_close = move || {
        export_cancel.get_untracked().store(true, Ordering::Relaxed);
        thumb_cache_sig.with_untracked(ThumbCache::cancel_pending);
        pause_player();
        player.set(None);
        pending_seek.set(None);
        quit_confirm_open.set(false);
        open_confirm_open.set(false);
        export_dialog_open.set(false);
        help_open.set(false);
        props.open.set(false);
    };

    let request_close = move || {
        if open_confirm_open.get_untracked() {
            open_confirm_open.set(false);
            return;
        }
        if is_unexported() || exporting.get_untracked() {
            pause_player();
            quit_confirm_open.set(true);
            return;
        }
        force_close();
    };

    // Keyboard shortcut handler covering all omacut bindings.
    let on_key = move |ev: &KeyEvent| {
        let key = ev.key.as_str();
        let ctrl = ev.modifiers.ctrl || ev.modifiers.cmd;
        let shift = ev.modifiers.shift;
        let alt = ev.modifiers.alt;

        if key == "Escape" {
            if quit_confirm_open.get_untracked() {
                quit_confirm_open.set(false);
            } else if open_confirm_open.get_untracked() {
                open_confirm_open.set(false);
            } else if export_dialog_open.get_untracked() {
                export_dialog_open.set(false);
            } else if help_open.get_untracked() {
                help_open.set(false);
            }
            return;
        }
        if key == "?" && !quit_confirm_open.get_untracked() && !open_confirm_open.get_untracked() {
            help_open.update(|o| *o = !*o);
            return;
        }
        if ctrl && (key.eq_ignore_ascii_case("o")) && shift {
            if can_edit() && !is_busy() {
                add_video_action();
            }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("o") && !shift {
            if !overlay_open() && !is_busy() {
                open_video_action();
            }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("s") {
            if has_video() && !is_busy() && !help_open.get_untracked() && !open_confirm_open.get_untracked() {
                quit_confirm_open.set(false);
                open_export_dialog();
            }
            return;
        }
        if (key == "q" || key == "Q") && !ctrl && !overlay_open() {
            request_close();
            return;
        }
        if key == " " && !ctrl && !alt && !shift && has_video() && !overlay_open() {
            toggle_play();
            return;
        }
        if !can_edit() {
            return;
        }
        if ctrl && key == " " {
            if shift {
                trim_end_action();
            } else {
                trim_start_action();
            }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("z") {
            if shift { redo_action() } else { undo_action() }
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("y") {
            redo_action();
            return;
        }
        if alt && key == "ArrowLeft" {
            alt_step(-1);
            return;
        }
        if alt && key == "ArrowRight" {
            alt_step(1);
            return;
        }
        if alt && key == "[" {
            move_clip_by(-1);
            return;
        }
        if alt && key == "]" {
            move_clip_by(1);
            return;
        }
        match key {
            "ArrowLeft" => seek_to(playhead.get_untracked() - if shift { 5.0 } else { 1.0 }),
            "ArrowRight" => seek_to(playhead.get_untracked() + if shift { 5.0 } else { 1.0 }),
            "[" => {
                pause_player();
                let target = tl.with_untracked(|t| t.edge_from(playhead.get_untracked(), -1));
                seek_to(target);
            }
            "]" => {
                pause_player();
                let target = tl.with_untracked(|t| t.edge_from(playhead.get_untracked(), 1));
                seek_to(target);
            }
            "s" | "S" if !ctrl && !alt => split_action(),
            "x" | "X" | "Delete" | "Backspace" if !ctrl && !alt => remove_action(),
            "z" | "Z" if !ctrl && !alt => zoom_action(),
            "f" | "F" if !ctrl && !alt && !is_busy() => save_frame_action(),
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() && !ctrl && !alt => {
                if let Ok(digit) = s.parse::<u32>() {
                    let dur = tl.with_untracked(|t| t.duration());
                    seek_to(dur * (digit as f64) / 10.0);
                }
            }
            _ => {}
        }
    };

    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(760.0), px(540.0))));
    attrs.close_on_press = Some(false);

    let title_reactive = move || {
        let _ = t.language.get();
        let base = tr(tl::VideoEditor_Title);
        videos.with(|vs| match vs.first() {
            Some(v) => format!("{base} - {}", file_display_name(&v.info.path)),
            None => base.to_owned(),
        })
    };

    app_window()
        .id("tool-video-editor")
        .title(title_reactive)
        .default_size(size(px(1060.0), px(720.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || props.open.get())
        .on_close_press(move |_| request_close())
        .content(move || {
            let _ = props.rev.get();
            if let Some(p) = props.initial_file.get_untracked() {
                props.initial_file.set(None);
                enqueue_load(p, false, 0.0, false);
            } else if has_video() {
                start_poll();
            }

            let tc_tv = thumb_cache_sig.with_untracked(Clone::clone);
            let ff_tv = ff_sig.with_untracked(Clone::clone);

            // Video preview area.
            let preview_area = view()
                .relative()
                .flex_1()
                .items_center()
                .justify_center()
                .rounded(move || px(if has_video() { 8.0 } else { 0.0 }))
                .bg(move || Rgba8 { r: 0, g: 0, b: 0, a: 255 }.to_hsla())
                .overflow_hidden()
                .on_layout(move |b: &Bounds<Points>| {
                    if b.size.width.0 > 1.0 && b.size.height.0 > 1.0 {
                        preview_size.set((b.size.width.0, b.size.height.0));
                    }
                })
                .on_press_down(move || {
                    if !has_video() {
                        open_video_action();
                    }
                })
                .child(when(
                    move || has_video() && frame_src.with(|f| f.is_some()),
                    move || {
                        canvas(move || {
                            let (bw, bh) = preview_size.get();
                            let mut p = Painter::new();
                            if let Some((ref src, iw, ih)) = frame_src.get() {
                                let (ox, oy, dw, dh) = fit_rect(iw as f32, ih as f32, bw, bh);
                                p = p.draw_image_src(
                                    src,
                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                );
                            }
                            p
                        })
                        .w_full()
                        .h_full()
                    },
                ))
                .child(when(
                    move || !has_video(),
                    move || {
                        view()
                            .items_center()
                            .gap_4()
                            .child(action_button(
                                t,
                                tr(tl::VideoEditor_OpenAVideo),
                                ActionVariant::Primary,
                                open_video_action,
                            ))
                            .child(when(
                                move || !notice_text.with(|s| s.is_empty()),
                                move || {
                                    text(move || notice_text.get())
                                        .text_size(px(13.0))
                                        .text_color(move || t.accent())
                                },
                            ))
                    },
                ));

            // Compact edit toolbar above the timeline.
            let edit_toolbar = when(has_video, move || {
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .child(compact_tool_btn(
                                t,
                                ic::FOLDER_OPEN,
                                tr(tl::VideoEditor_Open),
                                move || !is_busy(),
                                open_video_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::STEP_BACK,
                                tr(tl::VideoEditor_StepOneFrame),
                                can_edit,
                                move || alt_step(-1),
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::STEP_FORWARD,
                                tr(tl::VideoEditor_StepOneFrame),
                                can_edit,
                                move || alt_step(1),
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::SCISSORS,
                                tr(tl::VideoEditor_SplitAtPlayhead),
                                can_edit,
                                split_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::ARROW_LEFT_TO_LINE,
                                tr(tl::VideoEditor_ClipStartToPlayhead),
                                can_edit,
                                trim_start_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::ARROW_RIGHT_TO_LINE,
                                tr(tl::VideoEditor_ClipEndToPlayhead),
                                can_edit,
                                trim_end_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::TRASH,
                                tr(tl::VideoEditor_RemoveClip),
                                move || can_edit() && tl.with(|t| t.clips().len() > 1),
                                remove_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::UNDO,
                                tr(ie::EditorView_Undo),
                                move || can_edit() && tl.with(|t| t.can_undo()),
                                undo_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::REDO,
                                tr(ie::EditorView_Redo),
                                move || can_edit() && tl.with(|t| t.can_redo()),
                                redo_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::ZOOM_IN,
                                tr(tl::VideoEditor_ZoomToClip),
                                can_edit,
                                zoom_action,
                            ))
                            .child(compact_tool_btn(
                                t,
                                ic::CAMERA,
                                tr(tl::VideoEditor_SaveFramePng),
                                move || can_edit() && !is_busy(),
                                save_frame_action,
                            )),
                    )
                    .child(
                        compact_tool_btn(
                            t,
                            ic::HELP,
                            tr(tl::VideoEditor_KeyboardShortcuts),
                            || true,
                            move || help_open.update(|o| *o = !*o),
                        ),
                    )
            });

            // Main timeline row: [Play] [Filmstrip] [+] [Export]
            let timeline_row = when(has_video, move || {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2p5()
                    .child(circle_icon_btn_reactive(
                        t,
                        move || if want_playing.get() { ic::PAUSE } else { ic::PLAY },
                        move || {
                            if want_playing.get() {
                                tr(tl::VideoEditor_Pause).to_owned()
                            } else {
                                tr(tl::VideoEditor_Play).to_owned()
                            }
                        },
                        move || tl.with(|timeline| timeline.duration() > 0.0),
                        toggle_play,
                    ))
                    .child(timeline_view(
                        t,
                        tv_state,
                        tl,
                        tl_ver,
                        source_keys,
                        playhead,
                        probing,
                        tc_tv.clone(),
                        thumb_ver,
                        ff_tv.clone(),
                        headless,
                        move |sec| {
                            pause_player();
                            seek_to(sec);
                        },
                        move |ci, src_t| {
                            pause_player();
                            player_show(ci, src_t, false);
                        },
                        resync_after_edit,
                    ))
                    .child(circle_static_icon_btn(
                        t,
                        ic::PLUS,
                        tr(tl::VideoEditor_AddVideo),
                        move || tl.with(|timeline| timeline.duration() > 0.0) && !is_busy(),
                        add_video_action,
                    ))
                    .child(circle_static_icon_btn(
                        t,
                        ic::DOWNLOAD,
                        tr(tl::VideoEditor_Export),
                        move || tl.with(|timeline| timeline.duration() > 0.0) && !is_busy(),
                        open_export_dialog,
                    ))
            });

            // Export progress bar (shown while encoding).
            let export_bar = when(
                move || exporting.get(),
                move || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .bg(move || t.bg_panel())
                        .border_1()
                        .border_color(move || t.border())
                        .child(
                            text(move || {
                                fmt_one(tl::VideoEditor_ExportingPercent, &export_pct.get().to_string())
                            })
                            .text_size(px(12.0))
                            .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .flex_1()
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(move || t.control_bg())
                                .overflow_hidden()
                                .child(
                                    view()
                                        .h_full()
                                        .rounded(px(3.0))
                                        .bg(move || t.accent())
                                        .w(move || Percentage((export_pct.get() as f32) / 100.0)),
                                ),
                        )
                        .child(action_button(
                            t,
                            tr(tl::VideoEditor_Cancel),
                            ActionVariant::Secondary,
                            move || {
                                export_cancel.get_untracked().store(true, Ordering::Relaxed);
                            },
                        ))
                },
            );

            // Status / timecode line.
            let status_line = when(has_video, move || {
                view()
                    .h(px(26.0))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(when(
                        move || !notice_text.with(|s| s.is_empty()),
                        move || {
                            text(move || notice_text.get())
                                .text_size(px(13.0))
                                .text_color(move || t.accent())
                        },
                    ))
                    .child(when(
                        move || {
                            notice_text.with(|s| s.is_empty())
                                && !exporting.get()
                                && !tv_state.trimming()
                        },
                        move || {
                            let _ = tl_ver.get();
                            let ph = playhead.get();
                            let dur = tl.with(|timeline| timeline.duration());
                            let zoomed_suffix = if tv_state.zoomed.get() {
                                format!(" · {}", tr(tl::VideoEditor_Zoomed))
                            } else {
                                String::new()
                            };
                            text(format!(
                                "{} ({}){}",
                                edit::format_time(ph),
                                edit::format_time(dur),
                                zoomed_suffix
                            ))
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary())
                        },
                    ))
                    .child(when(
                        move || last_saved_path.with(|p| p.is_some()) && !exporting.get(),
                        move || {
                            action_button(
                                t,
                                tr(tl::VideoTrimmer_ShowOutput),
                                ActionVariant::Ghost,
                                move || {
                                    if let Some(p) = last_saved_path.get_untracked() {
                                        let fut = reveal_path(p);
                                        spawn(async move {
                                            let _ = fut.await;
                                        });
                                    }
                                },
                            )
                        },
                    ))
            });

            view()
                .relative()
                .flex_1()
                .bg(move || t.bg_main())
                .p(move || px(if has_video() { 16.0 } else { 0.0 }))
                .gap_3()
                .focusable(true)
                .on_key_down(on_key)
                .on_file_drag_enter(move || {
                    if !overlay_open() && !is_busy() {
                        drag_active.set(true);
                    }
                })
                .on_file_drag_leave(move || {
                    drag_active.set(false);
                })
                .on_file_drop(move |ev: &nsh_core::element::FileDropEvent| {
                    drag_active.set(false);
                    if overlay_open() || is_busy() {
                        return;
                    }
                    pause_player();
                    pending_seek.set(None);
                    let paths: Vec<PathBuf> = ev
                        .uris
                        .iter()
                        .filter_map(|u| ffmpeg::parse_file_uri(u))
                        .collect();
                    if paths.is_empty() {
                        show_notice(fmt_one(
                            tl::VideoEditor_CannotOpenVideo,
                            tr(tl::VideoEditor_OnlyLocalFiles),
                        ));
                        return;
                    }
                    enqueue_drop_batch(paths, playhead.get_untracked());
                })
                .child(preview_area)
                .child(edit_toolbar)
                .child(timeline_row)
                .child(export_bar)
                .child(status_line)
                .child(when(
                    move || drag_active.get(),
                    move || {
                        view()
                            .absolute()
                            .top(px(8.0))
                            .left(px(8.0))
                            .right(px(8.0))
                            .bottom(px(8.0))
                            .rounded(px(8.0))
                            .border_2()
                            .border_color(move || t.accent())
                            .bg(move || Rgba8 { r: 14, g: 14, b: 16, a: 204 }.to_hsla())
                            .items_center()
                            .justify_center()
                            .pointer_events(PointerEvents::None)
                            .child(
                                text(move || {
                                    if has_video() {
                                        tr(tl::VideoEditor_DropToAdd).to_owned()
                                    } else {
                                        tr(tl::VideoEditor_DropToOpen).to_owned()
                                    }
                                })
                                .text_size(px(20.0))
                                .text_color(move || t.accent()),
                            )
                    },
                ))
                .child(overlays::export_dialog_overlay(
                    t,
                    export_dialog_open,
                    export_heights,
                    export_selected_h,
                    move || export_dialog_open.set(false),
                    start_export_with_height,
                ))
                .child(overlays::open_confirm_overlay(
                    t,
                    open_confirm_open,
                    move || open_confirm_open.set(false),
                    move || {
                        open_confirm_open.set(false);
                        launch_open_dialog();
                    },
                ))
                .child(overlays::quit_confirm_overlay(
                    t,
                    quit_confirm_open,
                    exporting,
                    move || quit_confirm_open.set(false),
                    force_close,
                    move || {
                        quit_confirm_open.set(false);
                        open_export_dialog();
                    },
                ))
                .child(overlays::shortcuts_overlay(
                    t,
                    help_open,
                    move || help_open.set(false),
                ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::geometry::{Points, Size};
    use nsh_engine::{EngineConfig, Root};
    use nsh_testing::Headless;

    /// An absolute local path on this system; a Windows path needs a drive.
    fn sample_file() -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:/tmp/sample.mp4" } else { "/tmp/sample.mp4" })
    }

    #[component]
    fn TestHost() -> impl IntoElement {
        let props = VideoEditorProps {
            theme: ShareXTheme::new(true),
            open: signal(true),
            rev: signal(0),
            initial_file: signal(Some(sample_file())),
            ffmpeg_path: Arc::new(|| PathBuf::from("ffmpeg")),
            headless: true,
        };
        view().child(video_editor_window(props))
    }

    #[component]
    fn EmptyHost() -> impl IntoElement {
        let props = VideoEditorProps {
            theme: ShareXTheme::new(true),
            open: signal(true),
            rev: signal(0),
            initial_file: signal(None),
            ffmpeg_path: Arc::new(|| PathBuf::from("ffmpeg")),
            headless: true,
        };
        view().child(video_editor_window(props))
    }

    #[component]
    fn ToggleHost() -> impl IntoElement {
        let open = signal(true);
        let props = VideoEditorProps {
            theme: ShareXTheme::new(true),
            open,
            rev: signal(0),
            initial_file: signal(Some(sample_file())),
            ffmpeg_path: Arc::new(|| PathBuf::from("ffmpeg")),
            headless: true,
        };
        view()
            .child(
                button()
                    .on_press(move || open.update(|o| *o = !*o))
                    .child(text("toggle")),
            )
            .child(video_editor_window(props))
    }

    #[test]
    fn mounts_empty_window_in_headless_mode() {
        let mut config = EngineConfig::new(Root::of::<EmptyHost>());
        config.viewport = Size::new(Points(1060.0), Points(720.0));
        let mut app = Headless::start(config).expect("headless start");
        app.wait_for(tr(tl::VideoEditor_OpenAVideo)).expect("empty open button");
    }

    #[test]
    fn mounts_with_initial_file_and_toggles_open_cleanly() {
        let mut config = EngineConfig::new(Root::of::<ToggleHost>());
        config.viewport = Size::new(Points(1060.0), Points(720.0));
        let mut app = Headless::start(config).expect("headless start");
        app.wait_for("toggle").expect("toggle visible");
        app.press("text:toggle").expect("close toggle");
        app.press("text:toggle").expect("reopen toggle");
    }

    #[test]
    fn mounts_with_initial_file_in_headless_mode() {
        let mut config = EngineConfig::new(Root::of::<TestHost>());
        config.viewport = Size::new(Points(1060.0), Points(720.0));
        let mut app = Headless::start(config).expect("headless start");
        app.wait_for("00:00.00 (00:10.00)").expect("initial duration visible");
    }
}
