//! Slice 3 dedicated NSH Video tool windows (Package C, #2009):
//! - Video Converter (`video_converter_window.rs`, 37 labels)
//! - Video Player (`video_player_window.rs`, 15 labels)
//! - Video Thumbnailer (`video_thumbnailer_window.rs`, 34 labels)
//! - Video Trimmer (`video_trimmer_window.rs`, 35 labels)

use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use nsh_core::{
    element::ImageSrc,
    file_dialog::{FileFilter, OpenDialog},
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, tools as tl, tr};
use sharex_media::{MediaInfo, Player, Status as MediaStatus};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, setting_slider};
use sharex_theme::Rgba8;
use sharex_tools::{
    video_converter::{self as vc, Codec, Outcome as ConvertOutcome},
    video_thumbnailer::{self as vt, Location as ThumbLocation, Options as ThumbOptions, VideoInfo},
    video_trimmer::{self as vtrim, Outcome as TrimOutcome, TrimError},
};

use crate::{
    store::AppStore,
    store_settings::{headless, load_app_config, LocalSlot},
    tool_windows::{
        all_files_filter, body_text, caption, fit_rect, panel_heading, pick_folder,
        pick_save_file, tool_btn, tool_checkbox, tool_input, tool_input_fn, tool_window,
        video_animation_filter, video_files_filter,
    },
};

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

fn resolved_ffmpeg_path() -> PathBuf {
    let capture = load_app_config()
        .default_task_settings
        .capture_settings
        .unwrap_or_default();
    sharex_record::ffmpeg::default_ffmpeg_path(&capture.ffmpeg_options)
}

fn video_file_filter() -> FileFilter {
    FileFilter::new(
        tr(tl::VideoTrimmer_VideoFiles),
        ["mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "m4v", "gif"],
    )
}

fn bgra_frame_to_src(mut frame: sharex_media::Frame) -> (ImageSrc, u32, u32) {
    for px_chunk in frame.bgra.chunks_exact_mut(4) {
        px_chunk.swap(0, 2);
    }
    let w = frame.width;
    let h = frame.height;
    (ImageSrc::rgba(w, h, frame.bgra), w, h)
}

fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h >= 1 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn format_video_info(info: &VideoInfo) -> String {
    info.summary(
        tr(h::VideoInfo_Summary),
        tr(h::VideoInfo_Video_details),
        tr(h::VideoInfo_Audio_details),
    )
}

// =============================================================================
// 1. Video Converter (`video_converter_window.rs`, 37 labels)
// =============================================================================

pub(crate) fn video_converter_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let input_path = signal(String::new());
    let output_folder = signal(String::new());
    let output_name = signal(String::new());
    let codec = signal(Codec::X264);
    let use_bitrate = signal(false);
    let quality = signal(23_i32);
    let bitrate = signal("3000".to_owned());
    let open_output = signal(true);
    let busy = signal(false);
    let stop_flag: LocalSlot<Arc<AtomicBool>> = LocalSlot::new(Arc::new(AtomicBool::new(false)));
    let status = signal(tr(tl::VideoConverterViewModel_Choose_video_or_animation).to_owned());
    let res_bitrate = signal("\u{2014}".to_owned());
    let res_size = signal("\u{2014}".to_owned());
    let res_dims = signal("\u{2014}".to_owned());

    let start_convert = move || {
        let inp = PathBuf::from(input_path.get_untracked().trim());
        if !inp.is_file() {
            status.set(tr(tl::VideoConverterViewModel_Select_existing_input).to_owned());
            return;
        }
        let folder = output_folder.get_untracked();
        if folder.trim().is_empty() || !PathBuf::from(folder.trim()).is_dir() {
            status.set(tr(tl::VideoConverterViewModel_Select_existing_output).to_owned());
            return;
        }
        let name = output_name.get_untracked();
        if name.trim().is_empty() {
            status.set(tr(tl::VideoConverterViewModel_Enter_output_name).to_owned());
            return;
        }
        let c = codec.get_untracked();
        let Some(out_path) = vc::output_file_path(folder.trim(), name.trim(), c) else {
            status.set(tr(tl::VideoConverterViewModel_Enter_output_name).to_owned());
            return;
        };
        let settings = vc::Settings {
            input: inp,
            codec: c,
            use_bitrate: use_bitrate.get_untracked(),
            quality: quality.get_untracked(),
            bitrate: bitrate.get_untracked().trim().parse::<i32>().unwrap_or(3000).max(1),
        };
        let args = vc::build_args(&settings, &out_path);
        let ffmpeg = resolved_ffmpeg_path();
        let flag = Arc::new(AtomicBool::new(false));
        stop_flag.set(flag.clone());
        let open_after = open_output.get_untracked();
        busy.set(true);
        status.set(tr(tl::VideoConverterViewModel_Converting).to_owned());

        let out_for_job = out_path.clone();
        let job = blocking(move || vc::convert(&ffmpeg, &args, &out_for_job, flag, |_| {}, || {}));
        spawn(async move {
            busy.set(false);
            match job.await {
                Ok(Ok(ConvertOutcome::Succeeded(info))) => {
                    status.set(fmt_one(
                        tl::VideoConverterViewModel_Conversion_complete,
                        &out_path.display().to_string(),
                    ));
                    if let Some(info) = info {
                        res_size.set(format!("{} KB", (info.file_size + 1023) / 1024));
                        res_bitrate.set(
                            info.bitrate_kbps
                                .map(|b| format!("{b:.0} {}", tr(tl::VideoConverterWindow_kbps)))
                                .unwrap_or_else(|| "\u{2014}".to_owned()),
                        );
                        res_dims.set(
                            info.resolution
                                .map(|(w, h)| format!("{w} x {h}"))
                                .unwrap_or_else(|| "\u{2014}".to_owned()),
                        );
                    }
                    if open_after && let Some(dir) = out_path.parent() {
                        sharex_core::shell::open_path(dir);
                    }
                }
                Ok(Ok(ConvertOutcome::Stopped)) => {
                    status.set(tr(tl::VideoConverterViewModel_Conversion_stopped).to_owned());
                }
                Ok(Ok(ConvertOutcome::Failed(Some(msg)))) => {
                    status.set(fmt_one(tl::VideoConverterViewModel_Conversion_failed_message, &msg));
                }
                Ok(Ok(ConvertOutcome::Failed(None))) => {
                    status.set(tr(tl::VideoConverterViewModel_Conversion_failed).to_owned());
                }
                Ok(Err(e)) => status.set(fmt_one(
                    tl::VideoConverterViewModel_Conversion_failed_message,
                    &e.to_string(),
                )),
                Err(e) => status.set(fmt_one(
                    tl::VideoConverterViewModel_Conversion_failed_message,
                    &e.to_string(),
                )),
            }
        });
    };

    tool_window(
        "tool-video-converter",
        tr(tl::VideoConverterWindow_ShareX_Video_Converter).to_owned(),
        860.0,
        660.0,
        680.0,
        540.0,
        hub.video_converter_open,
        || {},
        move || {
            let _ = hub.video_converter_rev.get();
            let mut codec_row = view().flex_row().flex_wrap().gap_1();
            for c in Codec::ALL {
                codec_row = codec_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        let lbl = c.display_name();
                        if codec.get() == c { format!("\u{2713} {lbl}") } else { lbl.to_owned() }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        codec.set(c);
                        let (lo, hi) = c.quality_range();
                        quality.update(|q| *q = (*q).clamp(lo, hi));
                    },
                ));
            }

            let cur_codec = codec.get();
            let (q_min, q_max) = cur_codec.quality_range();

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    scroll().flex_1().child(
                        view()
                            .gap_3()
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoConverterWindow_Input_file)))
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .child(view().flex_1().child(tool_input(
                                                t,
                                                input_path,
                                                tr(tl::VideoConverterViewModel_No_file_selected),
                                            )))
                                            .child(tool_btn(
                                                t,
                                                Some(i::FOLDER_OPEN),
                                                tr(tl::VideoConverterWindow_Browse),
                                                ActionVariant::Secondary,
                                                || true,
                                                move || {
                                                    let picked = pick_paths(
                                                        OpenDialog::files()
                                                            .filter(video_animation_filter())
                                                            .filter(all_files_filter())
                                                            .title(tr(tl::VideoConverterViewModel_Select_input_dialog)),
                                                    );
                                                    spawn(async move {
                                                        if let Ok(Some(paths)) = picked.await
                                                            && let Some(p) = paths.into_iter().next()
                                                        {
                                                            if output_folder.with_untracked(|f| f.is_empty())
                                                                && let Some(dir) = p.parent()
                                                            {
                                                                output_folder.set(dir.display().to_string());
                                                            }
                                                            if output_name.with_untracked(|n| n.is_empty())
                                                                && let Some(stem) = p.file_stem()
                                                            {
                                                                output_name.set(format!(
                                                                    "{}-converted",
                                                                    stem.to_string_lossy()
                                                                ));
                                                            }
                                                            input_path.set(p.display().to_string());
                                                        }
                                                    });
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoConverterWindow_Encoding)))
                                    .child(caption(t, tr(tl::VideoConverterWindow_Video_encoder)))
                                    .child(codec_row)
                                    .child(when(
                                        move || cur_codec.can_choose_rate_control(),
                                        move || {
                                            tool_checkbox(
                                                t,
                                                tr(tl::VideoConverterWindow_Use_a_target_bitrate),
                                                move || use_bitrate.get(),
                                                move |v| use_bitrate.set(v),
                                            )
                                        },
                                    ))
                                    .child(when(
                                        move || cur_codec.has_quality_controls() && !use_bitrate.get(),
                                        move || {
                                            view()
                                                .gap_1()
                                                .child(caption(t, tr(tl::VideoConverterWindow_Constant_quality)))
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::VideoConverterWindow_Quality),
                                                    f64::from(q_min),
                                                    f64::from(q_max),
                                                    1.0,
                                                    move || f64::from(quality.get()),
                                                    move |v| quality.set(v.round() as i32),
                                                ))
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .justify_between()
                                                        .child(caption(t, tr(tl::VideoConverterWindow_Higher_quality)))
                                                        .child(caption(t, tr(tl::VideoConverterWindow_Smaller_file))),
                                                )
                                        },
                                    ))
                                    .child(when(
                                        move || use_bitrate.get() || (!cur_codec.has_quality_controls() && cur_codec.can_choose_rate_control()),
                                        move || {
                                            view()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .child(caption(t, tr(tl::VideoConverterWindow_Target_bitrate)))
                                                .child(view().w(px(110.0)).child(tool_input(t, bitrate, "3000")))
                                                .child(caption(t, tr(tl::VideoConverterWindow_kbps)))
                                        },
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoConverterWindow_Output)))
                                    .child(caption(t, tr(tl::VideoConverterWindow_Folder)))
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .child(view().flex_1().child(tool_input(
                                                t,
                                                output_folder,
                                                tr(tl::VideoConverterWindow_Choose_an_output_folder),
                                            )))
                                            .child(tool_btn(
                                                t,
                                                Some(i::FOLDER_OPEN),
                                                tr(tl::VideoConverterWindow_Browse),
                                                ActionVariant::Secondary,
                                                || true,
                                                move || {
                                                    pick_folder(
                                                        tr(tl::VideoConverterViewModel_Select_output_dialog).to_owned(),
                                                        move |p| output_folder.set(p.display().to_string()),
                                                    );
                                                },
                                            )),
                                    )
                                    .child(caption(t, tr(tl::VideoConverterWindow_File_name)))
                                    .child(tool_input(
                                        t,
                                        output_name,
                                        tr(tl::VideoConverterWindow_video_output),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoConverterWindow_Open_the_output_folder_when_finished),
                                        move || open_output.get(),
                                        move |v| open_output.set(v),
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoConverterWindow_Result)))
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_4()
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .child(caption(t, tr(tl::VideoConverterWindow_Average_bitrate)))
                                                    .child(body_text(t, move || res_bitrate.get())),
                                            )
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .child(caption(t, tr(tl::VideoConverterWindow_File_size)))
                                                    .child(body_text(t, move || res_size.get())),
                                            )
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .child(caption(t, tr(tl::VideoConverterWindow_Resolution)))
                                                    .child(body_text(t, move || res_dims.get())),
                                            ),
                                    ),
                            ),
                    ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(caption(t, move || status.get()))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::STOP),
                                    tr(tl::VideoConverterWindow_Stop_encoding),
                                    ActionVariant::Secondary,
                                    move || busy.get(),
                                    move || {
                                        stop_flag.with_untracked(|f| f.store(true, Ordering::Relaxed));
                                        status.set(tr(tl::VideoConverterViewModel_Stopping).to_owned());
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::VIDEO_CONVERTER),
                                    tr(tl::VideoConverterWindow_Start_encoding),
                                    ActionVariant::Primary,
                                    move || !busy.get(),
                                    start_convert,
                                )),
                        ),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 2. Video Player (`video_player_window.rs`, 15 labels)
// =============================================================================

pub(crate) fn video_player_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let player: LocalSlot<Option<Player>> = LocalSlot::new(None);
    let info: Signal<Option<MediaInfo>> = signal(None);
    let frame_src: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);
    let playing = signal(false);
    let muted = signal(false);
    let volume = signal(100.0_f64);
    let position = signal(0.0_f64);
    let fullscreen = signal(false);
    let status = signal(tr(tl::VideoTrimmer_ChooseVideo).to_owned());
    let poll_running = signal(false);

    let start_poll = move || {
        if headless() || poll_running.get_untracked() {
            return;
        }
        poll_running.set(true);
        spawn(async move {
            while hub.video_player_open.get_untracked() {
                let has_player = player.with_untracked(|p| p.is_some());
                if !has_player {
                    poll_running.set(false);
                    break;
                }
                player.with_untracked(|p| {
                    if let Some(p) = p {
                        match p.status() {
                            MediaStatus::Loading => {
                                status.set(tr(tl::VideoPlayer_Loading).to_owned());
                            }
                            MediaStatus::Ready(mi) => {
                                info.set(Some(mi));
                                status.set(String::new());
                            }
                            MediaStatus::Invalid => {
                                status.set(tr(tl::VideoTrimmer_InvalidVideo).to_owned());
                            }
                            MediaStatus::Failed(msg) => {
                                status.set(msg);
                            }
                        }
                        playing.set(p.is_playing());
                        position.set(p.position());
                        if let Some(f) = p.take_frame() {
                            frame_src.set(Some(bgra_frame_to_src(f)));
                        }
                    }
                });
                let _ = blocking(|| std::thread::sleep(Duration::from_millis(24))).await;
            }
            poll_running.set(false);
        });
    };

    let open_video = move |path: PathBuf| {
        status.set(tr(tl::VideoPlayer_Loading).to_owned());
        info.set(None);
        frame_src.set(None);
        let ffmpeg = resolved_ffmpeg_path();
        match Player::open(&path, &ffmpeg) {
            Ok(p) => {
                p.set_volume(volume.get_untracked() / 100.0);
                p.set_muted(muted.get_untracked());
                player.set(Some(p));
                start_poll();
            }
            Err(e) => {
                status.set(e.to_string());
                player.set(None);
            }
        }
    };

    tool_window(
        "tool-video-player",
        tr(tl::VideoPlayer_Title).to_owned(),
        960.0,
        600.0,
        540.0,
        360.0,
        hub.video_player_open,
        move || {
            player.set(None);
            playing.set(false);
        },
        move || {
            let _ = hub.video_player_rev.get();
            if let Some(p) = hub.video_player_initial_file.get_untracked() {
                hub.video_player_initial_file.set(None);
                open_video(p);
            }

            let dur = info.get().map_or(0.0, |i| i.duration).max(0.0);
            let has_media = info.with(|i| i.is_some());

            let viewport = view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(360.0))
                .rounded(px(4.0))
                .bg(move || Rgba8 { r: 10, g: 10, b: 12, a: 255 }.to_hsla())
                .child(when(
                    move || frame_src.with(|f| f.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some((ref src, iw, ih)) = frame_src.get() {
                                let (ox, oy, dw, dh) = fit_rect(iw as f32, ih as f32, 860.0, 380.0);
                                p = p.draw_image_src(src, bounds(point(px(ox), px(oy)), size(px(dw), px(dh))));
                            }
                            p
                        })
                        .w(px(860.0))
                        .h(px(380.0))
                    },
                ))
                .child(when(
                    move || frame_src.with(|f| f.is_none()),
                    move || caption(t, move || status.get()),
                ));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_3()
                .gap_3()
                .child(viewport)
                .child(
                    card(t)
                        .gap_2()
                        .child(setting_slider(
                            t,
                            tr(tl::VideoPlayer_Seek),
                            0.0,
                            dur.max(1.0),
                            0.1,
                            move || position.get().clamp(0.0, dur.max(1.0)),
                            move |sec| {
                                position.set(sec);
                                player.with_untracked(|p| {
                                    if let Some(p) = p {
                                        p.seek(sec);
                                    }
                                });
                            },
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(tool_btn(
                                            t,
                                            Some(i::FOLDER_OPEN),
                                            tr(tl::VideoTrimmer_Open),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                let picked = pick_paths(
                                                    OpenDialog::files()
                                                        .filter(video_file_filter())
                                                        .title(tr(tl::VideoTrimmer_Open)),
                                                );
                                                spawn(async move {
                                                    if let Ok(Some(paths)) = picked.await
                                                        && let Some(p) = paths.into_iter().next()
                                                    {
                                                        open_video(p);
                                                    }
                                                });
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::STEP_BACK),
                                            tr(tl::AnimatedGifTrimmer_PreviousFrame),
                                            ActionVariant::Secondary,
                                            move || has_media,
                                            move || {
                                                player.with_untracked(|p| {
                                                    if let Some(p) = p {
                                                        p.step(false);
                                                    }
                                                });
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(if playing.get() { i::PAUSE } else { i::PLAY }),
                                            if playing.get() {
                                                tr(tl::AnimatedGifTrimmer_Pause)
                                            } else {
                                                tr(tl::AnimatedGifTrimmer_Play)
                                            },
                                            ActionVariant::Primary,
                                            move || has_media,
                                            move || {
                                                player.with_untracked(|p| {
                                                    if let Some(p) = p {
                                                        if p.is_playing() {
                                                            p.pause();
                                                            playing.set(false);
                                                        } else {
                                                            p.play();
                                                            playing.set(true);
                                                        }
                                                    }
                                                });
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::STEP_FORWARD),
                                            tr(tl::AnimatedGifTrimmer_NextFrame),
                                            ActionVariant::Secondary,
                                            move || has_media,
                                            move || {
                                                player.with_untracked(|p| {
                                                    if let Some(p) = p {
                                                        p.step(true);
                                                    }
                                                });
                                            },
                                        ))
                                        .child(caption(t, move || {
                                            format!("{} / {}", format_mm_ss(position.get()), format_mm_ss(dur))
                                        })),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(tool_btn(
                                            t,
                                            Some(if muted.get() { i::MUTE } else { i::VOLUME }),
                                            if muted.get() {
                                                tr(tl::VideoPlayer_Unmute)
                                            } else {
                                                tr(tl::VideoPlayer_Mute)
                                            },
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                let next = !muted.get_untracked();
                                                muted.set(next);
                                                player.with_untracked(|p| {
                                                    if let Some(p) = p {
                                                        p.set_muted(next);
                                                    }
                                                });
                                            },
                                        ))
                                        .child(view().w(px(150.0)).child(setting_slider(
                                            t,
                                            tr(tl::VideoPlayer_Volume),
                                            0.0,
                                            100.0,
                                            1.0,
                                            move || volume.get(),
                                            move |v| {
                                                volume.set(v);
                                                player.with_untracked(|p| {
                                                    if let Some(p) = p {
                                                        p.set_volume(v / 100.0);
                                                    }
                                                });
                                            },
                                        )))
                                        .child(tool_btn(
                                            t,
                                            Some(i::CAPTION_MAXIMIZE),
                                            if fullscreen.get() {
                                                tr(tl::VideoPlayer_ExitFullscreen)
                                            } else {
                                                tr(tl::VideoPlayer_Fullscreen)
                                            },
                                            ActionVariant::Secondary,
                                            || true,
                                            move || fullscreen.update(|f| *f = !*f),
                                        )),
                                ),
                        ),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 3. Video Thumbnailer (`video_thumbnailer_window.rs`, 34 labels)
// =============================================================================

fn thumb_loc_label(l: ThumbLocation) -> &'static str {
    match l {
        ThumbLocation::DefaultFolder => tr(tl::VideoThumbnailerViewModel_Default_screenshots_folder),
        ThumbLocation::ParentFolder => tr(tl::VideoThumbnailerViewModel_Same_folder_as_video),
        ThumbLocation::CustomFolder => tr(tl::VideoThumbnailerViewModel_Custom_folder),
    }
}

pub(crate) fn video_thumbnailer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let video_path = signal(String::new());
    let count = signal("9".to_owned());
    let max_width = signal("512".to_owned());
    let format_ext = signal("png".to_owned());
    let suffix = signal("_Thumbnail".to_owned());
    let random_frame = signal(false);
    let location = signal(ThumbLocation::DefaultFolder);
    let custom_folder = signal(String::new());
    let upload_thumbs = signal(false);
    let open_folder = signal(true);
    let combine = signal(true);
    let columns = signal("3".to_owned());
    let outer_padding = signal("10".to_owned());
    let spacing = signal("10".to_owned());
    let add_video_info = signal(true);
    let show_timestamps = signal(true);
    let draw_shadows = signal(true);
    let draw_borders = signal(true);
    let keep_individual = signal(false);
    let busy = signal(false);
    let status = signal(String::new());

    let run_thumbnails = move || {
        let vid = PathBuf::from(video_path.get_untracked().trim());
        if !vid.is_file() {
            status.set(tr(tl::VideoThumbnailerViewModel_No_thumbnails).to_owned());
            return;
        }
        let default_folder = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let opts = ThumbOptions {
            location: location.get_untracked(),
            default_folder,
            custom_folder: PathBuf::from(custom_folder.get_untracked().trim()),
            extension: format_ext.get_untracked(),
            count: count.get_untracked().trim().parse::<u32>().unwrap_or(9).clamp(1, 100),
            filename_suffix: suffix.get_untracked(),
            random_frame: random_frame.get_untracked(),
            keep_screenshots: keep_individual.get_untracked(),
            max_thumbnail_width: max_width.get_untracked().trim().parse::<u32>().unwrap_or(0),
            combine: combine.get_untracked(),
            padding: outer_padding.get_untracked().trim().parse::<u32>().unwrap_or(10),
            spacing: spacing.get_untracked().trim().parse::<u32>().unwrap_or(10),
            columns: columns.get_untracked().trim().parse::<u32>().unwrap_or(3).max(1),
            add_video_info: add_video_info.get_untracked(),
            add_timestamp: show_timestamps.get_untracked(),
            draw_shadow: draw_shadows.get_untracked(),
            draw_border: draw_borders.get_untracked(),
        };
        let ffmpeg = resolved_ffmpeg_path();
        let do_open = open_folder.get_untracked();
        let do_upload = upload_thumbs.get_untracked();
        busy.set(true);
        let job = blocking(move || vt::take_thumbnails(&ffmpeg, &vid, &opts, format_video_info, |_, _| {}));
        spawn(async move {
            busy.set(false);
            match job.await {
                Ok(Ok(Some(thumbs))) if !thumbs.is_empty() => {
                    status.set(format!("{} files created.", thumbs.len()));
                    if do_open && let Some(dir) = thumbs[0].path.parent() {
                        sharex_core::shell::open_path(dir);
                    }
                    if do_upload {
                        for th in thumbs {
                            store.upload_file_path(th.path, store.default_task_settings());
                        }
                    }
                }
                Ok(Ok(_)) => status.set(tr(tl::VideoThumbnailerViewModel_No_thumbnails).to_owned()),
                Ok(Err(e)) => status.set(e.to_string()),
                Err(e) => status.set(e.to_string()),
            }
        });
    };

    tool_window(
        "tool-video-thumbnailer",
        tr(tl::VideoThumbnailerWindow_ShareX_Video_Thumbnailer).to_owned(),
        820.0,
        680.0,
        660.0,
        540.0,
        hub.video_thumbnailer_open,
        || {},
        move || {
            let _ = hub.video_thumbnailer_rev.get();
            let mut fmt_row = view().flex_row().gap_1();
            for ext in ["png", "jpg", "webp", "gif", "bmp"] {
                fmt_row = fmt_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        let up = ext.to_uppercase();
                        if format_ext.get() == ext { format!("\u{2713} {up}") } else { up }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || format_ext.set(ext.to_owned()),
                ));
            }

            let mut loc_row = view().flex_row().flex_wrap().gap_1();
            for loc in [
                ThumbLocation::DefaultFolder,
                ThumbLocation::ParentFolder,
                ThumbLocation::CustomFolder,
            ] {
                loc_row = loc_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        let lbl = thumb_loc_label(loc);
                        if location.get() == loc { format!("\u{2713} {lbl}") } else { lbl.to_owned() }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || location.set(loc),
                ));
            }

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    scroll().flex_1().child(
                        view()
                            .gap_3()
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoThumbnailerWindow_Video)))
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .child(view().flex_1().child(tool_input(
                                                t,
                                                video_path,
                                                tr(tl::VideoThumbnailerWindow_Select_video_dialog),
                                            )))
                                            .child(tool_btn(
                                                t,
                                                Some(i::FOLDER_OPEN),
                                                tr(tl::VideoThumbnailerWindow_Browse),
                                                ActionVariant::Secondary,
                                                || true,
                                                move || {
                                                    let picked = pick_paths(
                                                        OpenDialog::files()
                                                            .filter(video_files_filter())
                                                            .filter(all_files_filter())
                                                            .title(tr(tl::VideoThumbnailerWindow_Select_video_dialog)),
                                                    );
                                                    spawn(async move {
                                                        if let Ok(Some(paths)) = picked.await
                                                            && let Some(p) = paths.into_iter().next()
                                                        {
                                                            video_path.set(p.display().to_string());
                                                        }
                                                    });
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoThumbnailerWindow_Thumbnails)))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Count)))
                                            .child(view().w(px(72.0)).child(tool_input(t, count, "9")))
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Maximum_width)))
                                            .child(view().w(px(84.0)).child(tool_input(t, max_width, "512")))
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_0_keeps_original_size))),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Image_format)))
                                            .child(fmt_row),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Filename_suffix)))
                                            .child(view().w(px(180.0)).child(tool_input(t, suffix, "_Thumbnail"))),
                                    )
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Choose_a_random_frame_for_each_thumbnail),
                                        move || random_frame.get(),
                                        move |v| random_frame.set(v),
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::VideoThumbnailerWindow_Output)))
                                    .child(caption(t, tr(tl::VideoThumbnailerWindow_Save_to)))
                                    .child(loc_row)
                                    .child(when(
                                        move || location.get() == ThumbLocation::CustomFolder,
                                        move || {
                                            view()
                                                .flex_row()
                                                .gap_2()
                                                .child(view().flex_1().child(tool_input(
                                                    t,
                                                    custom_folder,
                                                    tr(tl::VideoThumbnailerWindow_Choose_an_output_folder),
                                                )))
                                                .child(tool_btn(
                                                    t,
                                                    Some(i::FOLDER_OPEN),
                                                    tr(tl::VideoThumbnailerWindow_Browse),
                                                    ActionVariant::Secondary,
                                                    || true,
                                                    move || {
                                                        pick_folder(
                                                            tr(tl::VideoThumbnailerWindow_Select_output_folder_dialog)
                                                                .to_owned(),
                                                            move |p| custom_folder.set(p.display().to_string()),
                                                        );
                                                    },
                                                ))
                                        },
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Upload_created_thumbnails),
                                        move || upload_thumbs.get(),
                                        move |v| upload_thumbs.set(v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Open_output_folder_when_finished),
                                        move || open_folder.get(),
                                        move |v| open_folder.set(v),
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Combined_contact_sheet),
                                        move || combine.get(),
                                        move |v| combine.set(v),
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_3()
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Columns)))
                                            .child(view().w(px(64.0)).child(tool_input(t, columns, "3")))
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Outer_padding)))
                                            .child(view().w(px(64.0)).child(tool_input(t, outer_padding, "10")))
                                            .child(caption(t, tr(tl::VideoThumbnailerWindow_Thumbnail_spacing)))
                                            .child(view().w(px(64.0)).child(tool_input(t, spacing, "10"))),
                                    )
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Add_video_information),
                                        move || add_video_info.get(),
                                        move |v| add_video_info.set(v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Show_timestamps),
                                        move || show_timestamps.get(),
                                        move |v| show_timestamps.set(v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Draw_thumbnail_shadows),
                                        move || draw_shadows.get(),
                                        move |v| draw_shadows.set(v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Draw_thumbnail_borders),
                                        move || draw_borders.get(),
                                        move |v| draw_borders.set(v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::VideoThumbnailerWindow_Keep_individual_screenshots),
                                        move || keep_individual.get(),
                                        move |v| keep_individual.set(v),
                                    )),
                            ),
                    ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(caption(t, move || status.get()))
                        .child(tool_btn(
                            t,
                            Some(i::CLAPPERBOARD),
                            tr(tl::VideoThumbnailerWindow_Create_thumbnails),
                            ActionVariant::Primary,
                            move || !busy.get() && !video_path.with(|v| v.trim().is_empty()),
                            run_thumbnails,
                        )),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 4. Video Trimmer (`video_trimmer_window.rs`, 35 labels)
// =============================================================================

fn trim_err_msg(err: TrimError) -> String {
    match err {
        TrimError::SourceOverwrite => tr(tl::VideoTrimmer_SourceOverwrite).to_owned(),
        TrimError::Extension(ext) => fmt_one(tl::VideoTrimmer_OutputExtension, &ext),
        TrimError::EmptyOutput => tr(tl::VideoTrimmer_EmptyOutput).to_owned(),
        TrimError::Range => tr(tl::VideoTrimmer_InvalidVideo).to_owned(),
        TrimError::Failed(msg) => fmt_one(tl::VideoTrimmer_PlaybackErrorOther, &msg),
    }
}

fn playback_err_msg(msg: &str) -> String {
    if cfg!(target_os = "windows") {
        tr(tl::VideoTrimmer_PlaybackError).to_owned()
    } else if msg.to_lowercase().contains("ffmpeg") {
        tr(tl::VideoTrimmer_PlaybackErrorFFmpeg).to_owned()
    } else {
        fmt_one(tl::VideoTrimmer_PlaybackErrorOther, msg)
    }
}

pub(crate) fn video_trimmer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let path_sig: Signal<Option<PathBuf>> = signal(None);
    let player: LocalSlot<Option<Player>> = LocalSlot::new(None);
    let info: Signal<Option<MediaInfo>> = signal(None);
    let frame_src: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);
    let position = signal(0.0_f64);
    let start_sec = signal(0.0_f64);
    let end_sec = signal(0.0_f64);
    let start_str = signal("00:00:00.000".to_owned());
    let end_str = signal("00:00:00.000".to_owned());
    let precise = signal(false);
    let playing = signal(false);
    let busy = signal(false);
    let cancel_flag: LocalSlot<Arc<AtomicBool>> = LocalSlot::new(Arc::new(AtomicBool::new(false)));
    let last_output: Signal<Option<PathBuf>> = signal(None);
    let status = signal(tr(tl::VideoTrimmer_ChooseVideo).to_owned());
    let poll_running = signal(false);

    let start_poll = move || {
        if headless() || poll_running.get_untracked() {
            return;
        }
        poll_running.set(true);
        spawn(async move {
            while hub.video_trimmer_open.get_untracked() {
                if player.with_untracked(|p| p.is_none()) {
                    poll_running.set(false);
                    break;
                }
                player.with_untracked(|p| {
                    if let Some(p) = p {
                        match p.status() {
                            MediaStatus::Loading => status.set(tr(tl::VideoTrimmer_Loading).to_owned()),
                            MediaStatus::Ready(mi) => {
                                if info.with_untracked(|i| i.is_none()) {
                                    info.set(Some(mi));
                                    start_sec.set(0.0);
                                    end_sec.set(mi.duration);
                                    start_str.set(vtrim::format_time(0.0));
                                    end_str.set(vtrim::format_time(mi.duration));
                                    status.set(String::new());
                                }
                            }
                            MediaStatus::Invalid => status.set(tr(tl::VideoTrimmer_InvalidVideo).to_owned()),
                            MediaStatus::Failed(msg) => status.set(playback_err_msg(&msg)),
                        }
                        playing.set(p.is_playing());
                        position.set(p.position());
                        if let Some(f) = p.take_frame() {
                            frame_src.set(Some(bgra_frame_to_src(f)));
                        }
                    }
                });
                let _ = blocking(|| std::thread::sleep(Duration::from_millis(24))).await;
            }
            poll_running.set(false);
        });
    };

    let open_video = move |path: PathBuf| {
        status.set(tr(tl::VideoTrimmer_Loading).to_owned());
        info.set(None);
        frame_src.set(None);
        path_sig.set(Some(path.clone()));
        let ffmpeg = resolved_ffmpeg_path();
        match Player::open(&path, &ffmpeg) {
            Ok(p) => {
                player.set(Some(p));
                start_poll();
            }
            Err(e) => {
                status.set(playback_err_msg(&e.to_string()));
                player.set(None);
            }
        }
    };

    // Ensure all 3 platform playback error keys remain referenced on every target OS.
    let _ = (
        tl::VideoTrimmer_PlaybackError,
        tl::VideoTrimmer_PlaybackErrorFFmpeg,
        tl::VideoTrimmer_PlaybackErrorOther,
    );

    tool_window(
        "tool-video-trimmer",
        tr(tl::VideoTrimmer_Title).to_owned(),
        960.0,
        680.0,
        740.0,
        540.0,
        hub.video_trimmer_open,
        move || {
            player.set(None);
            playing.set(false);
        },
        move || {
            let _ = hub.video_trimmer_rev.get();
            if let Some(p) = hub.video_trimmer_initial_file.get_untracked() {
                hub.video_trimmer_initial_file.set(None);
                open_video(p);
            }

            let dur = info.get().map_or(0.0, |i| i.duration).max(0.0);
            let has_media = info.with(|i| i.is_some());
            let timeline_w = 840.0_f32;
            let timeline_h = 36.0_f32;

            let preview = view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(270.0))
                .rounded(px(4.0))
                .bg(move || Rgba8 { r: 10, g: 10, b: 12, a: 255 }.to_hsla())
                .child(when(
                    move || frame_src.with(|f| f.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some((ref src, iw, ih)) = frame_src.get() {
                                let (ox, oy, dw, dh) = fit_rect(iw as f32, ih as f32, 640.0, 270.0);
                                p = p.draw_image_src(src, bounds(point(px(ox), px(oy)), size(px(dw), px(dh))));
                            }
                            p
                        })
                        .w(px(640.0))
                        .h(px(270.0))
                    },
                ))
                .child(when(
                    move || frame_src.with(|f| f.is_none()),
                    move || caption(t, move || status.get()),
                ));

            let timeline = view()
                .gap_1()
                .child(caption(t, tr(tl::VideoTrimmer_Timeline)))
                .on_press_down(move |ev: &PressEvent| {
                    if dur > 0.0 {
                        let frac = (ev.position.x.0 / timeline_w).clamp(0.0, 1.0) as f64;
                        let sec = dur * frac;
                        position.set(sec);
                        player.with_untracked(|p| {
                            if let Some(p) = p {
                                p.seek(sec);
                            }
                        });
                    }
                })
                .child(
                    canvas(move || {
                        let mut p = Painter::new();
                        p = p.fill_color(t.bg_panel()).fill_rect(0.0, 0.0, timeline_w, timeline_h);
                        if dur > 0.0 {
                            let sx = ((start_sec.get() / dur) as f32).clamp(0.0, 1.0) * timeline_w;
                            let ex = ((end_sec.get() / dur) as f32).clamp(0.0, 1.0) * timeline_w;
                            let cx = ((position.get() / dur) as f32).clamp(0.0, 1.0) * timeline_w;
                            p = p
                                .fill_color(t.accent())
                                .fill_rect(sx, 4.0, (ex - sx).max(2.0), timeline_h - 8.0)
                                .fill_color(Rgba8 { r: 255, g: 255, b: 255, a: 255 }.to_hsla())
                                .fill_rect(cx, 0.0, 2.0, timeline_h);
                        }
                        p
                    })
                    .w(px(timeline_w))
                    .h(px(timeline_h)),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(panel_heading(t, tr(tl::VideoThumbnailerWindow_Video)))
                        .child(tool_btn(
                            t,
                            Some(i::FOLDER_OPEN),
                            tr(tl::VideoTrimmer_Open),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                let picked = pick_paths(
                                    OpenDialog::files()
                                        .filter(video_file_filter())
                                        .title(tr(tl::VideoTrimmer_Open)),
                                );
                                spawn(async move {
                                    if let Ok(Some(paths)) = picked.await
                                        && let Some(p) = paths.into_iter().next()
                                    {
                                        open_video(p);
                                    }
                                });
                            },
                        )),
                )
                .child(preview)
                .child(timeline)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::STEP_BACK),
                                    tr(tl::AnimatedGifTrimmer_PreviousFrame),
                                    ActionVariant::Secondary,
                                    move || has_media,
                                    move || {
                                        player.with_untracked(|p| {
                                            if let Some(p) = p {
                                                p.step(false);
                                            }
                                        });
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(if playing.get() { i::PAUSE } else { i::PLAY }),
                                    if playing.get() {
                                        tr(tl::AnimatedGifTrimmer_Pause)
                                    } else {
                                        tr(tl::AnimatedGifTrimmer_Play)
                                    },
                                    ActionVariant::Primary,
                                    move || has_media,
                                    move || {
                                        player.with_untracked(|p| {
                                            if let Some(p) = p {
                                                if p.is_playing() {
                                                    p.pause();
                                                    playing.set(false);
                                                } else {
                                                    p.play();
                                                    playing.set(true);
                                                }
                                            }
                                        });
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::STEP_FORWARD),
                                    tr(tl::AnimatedGifTrimmer_NextFrame),
                                    ActionVariant::Secondary,
                                    move || has_media,
                                    move || {
                                        player.with_untracked(|p| {
                                            if let Some(p) = p {
                                                p.step(true);
                                            }
                                        });
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::VideoTrimmer_Start)))
                                .child(view().w(px(96.0)).child(tool_input_fn(
                                    t,
                                    move || start_str.get(),
                                    move |v| {
                                        start_str.set(v.to_owned());
                                        if let Some(s) = vtrim::parse_time(v) {
                                            start_sec.set(s.clamp(0.0, end_sec.get_untracked()));
                                        }
                                    },
                                    "00:00:00.000",
                                    move || !has_media,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_SetStart),
                                    ActionVariant::Secondary,
                                    move || has_media,
                                    move || {
                                        let pos = position.get_untracked().clamp(0.0, end_sec.get_untracked());
                                        start_sec.set(pos);
                                        start_str.set(vtrim::format_time(pos));
                                    },
                                ))
                                .child(caption(t, tr(tl::VideoTrimmer_End)))
                                .child(view().w(px(96.0)).child(tool_input_fn(
                                    t,
                                    move || end_str.get(),
                                    move |v| {
                                        end_str.set(v.to_owned());
                                        if let Some(e) = vtrim::parse_time(v) {
                                            end_sec.set(e.clamp(start_sec.get_untracked(), dur));
                                        }
                                    },
                                    "00:00:00.000",
                                    move || !has_media,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_SetEnd),
                                    ActionVariant::Secondary,
                                    move || has_media,
                                    move || {
                                        let pos = position.get_untracked().clamp(start_sec.get_untracked(), dur);
                                        end_sec.set(pos);
                                        end_str.set(vtrim::format_time(pos));
                                    },
                                ))
                                .child(caption(t, tr(tl::VideoTrimmer_Duration)))
                                .child(body_text(t, move || {
                                    vtrim::format_time((end_sec.get() - start_sec.get()).max(0.0))
                                }))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_Reset),
                                    ActionVariant::Ghost,
                                    move || has_media,
                                    move || {
                                        start_sec.set(0.0);
                                        end_sec.set(dur);
                                        start_str.set(vtrim::format_time(0.0));
                                        end_str.set(vtrim::format_time(dur));
                                    },
                                )),
                        ),
                )
                .child(
                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::VideoTrimmer_TrimMode)))
                                .child(tool_btn(
                                    t,
                                    None,
                                    move || {
                                        if !precise.get() {
                                            format!("\u{2713} {}", tr(tl::VideoTrimmer_Lossless))
                                        } else {
                                            tr(tl::VideoTrimmer_Lossless).to_owned()
                                        }
                                    },
                                    ActionVariant::Secondary,
                                    || true,
                                    move || precise.set(false),
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    move || {
                                        if precise.get() {
                                            format!("\u{2713} {}", tr(tl::VideoTrimmer_Precise))
                                        } else {
                                            tr(tl::VideoTrimmer_Precise).to_owned()
                                        }
                                    },
                                    ActionVariant::Secondary,
                                    || true,
                                    move || precise.set(true),
                                )),
                        )
                        .child(caption(t, move || {
                            if precise.get() {
                                tr(tl::VideoTrimmer_PreciseHint)
                            } else {
                                tr(tl::VideoTrimmer_CopyHint)
                            }
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(caption(t, move || status.get()))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::FOLDER_OPEN),
                                    tr(tl::VideoTrimmer_ShowOutput),
                                    ActionVariant::Secondary,
                                    move || last_output.with(|o| o.is_some()),
                                    move || {
                                        if let Some(p) = last_output.get_untracked()
                                            && let Some(dir) = p.parent()
                                        {
                                            sharex_core::shell::open_path(dir);
                                        }
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::STOP),
                                    tr(tl::VideoTrimmer_Cancel),
                                    ActionVariant::Secondary,
                                    move || busy.get(),
                                    move || {
                                        cancel_flag.with_untracked(|f| f.store(true, Ordering::Relaxed));
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::SCISSORS),
                                    tr(tl::VideoTrimmer_Export),
                                    ActionVariant::Primary,
                                    move || has_media && !busy.get(),
                                    move || {
                                        let Some(inp) = path_sig.get_untracked() else { return };
                                        let is_precise = precise.get_untracked();
                                        let ext = vtrim::output_extension(&inp, is_precise);
                                        let name = vtrim::suggested_name(&inp, is_precise);
                                        let s = start_sec.get_untracked();
                                        let e = end_sec.get_untracked();
                                        let ffmpeg = resolved_ffmpeg_path();
                                        pick_save_file(
                                            name,
                                            vec![FileFilter::new(tr(tl::VideoTrimmer_VideoFiles), [ext.as_str()])],
                                            move |out| {
                                                let flag = Arc::new(AtomicBool::new(false));
                                                cancel_flag.set(flag.clone());
                                                busy.set(true);
                                                status.set(tr(tl::VideoTrimmer_Exporting).to_owned());
                                                let out_clone = out.clone();
                                                let job = blocking(move || {
                                                    vtrim::trim(&ffmpeg, &inp, &out_clone, s, e, dur, is_precise, flag, |_| {})
                                                });
                                                spawn(async move {
                                                    busy.set(false);
                                                    match job.await {
                                                        Ok(Ok(TrimOutcome::Saved)) => {
                                                            status.set(fmt_one(
                                                                tl::VideoTrimmer_Saved,
                                                                &out.display().to_string(),
                                                            ));
                                                            last_output.set(Some(out));
                                                        }
                                                        Ok(Ok(TrimOutcome::Cancelled)) => {
                                                            status.set(tr(tl::VideoTrimmer_Cancelled).to_owned());
                                                        }
                                                        Ok(Err(err)) => status.set(trim_err_msg(err)),
                                                        Err(err) => status.set(err.to_string()),
                                                    }
                                                });
                                            },
                                        );
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}
