//! Slice 3 dedicated NSH Animated GIF tool windows (Package C, #2009):
//! - Animated GIF Maker (`animated_gif_maker_window.rs`, 20 labels)
//! - Animated GIF Trimmer (`animated_gif_trimmer_window.rs`, 31 labels)

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use image::RgbaImage;
use nsh_core::{
    element::ImageSrc,
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, setting_slider};
use sharex_theme::Rgba8;
use sharex_tools::{
    animated_gif_maker as gm,
    animated_gif_trimmer::{
        self as gt, GifExportOutcome, GifTrimmerDocument, GifTrimmerError, GifTrimmerState,
    },
};

use crate::{
    store::AppStore,
    store_settings::{LocalSlot, headless},
    tool_windows::{
        body_text, caption, fit_rect, image_filter, panel_heading, pick_save_file, rgba_to_src,
        tool_btn, tool_checkbox, tool_icon_btn, tool_input_fn, tool_window,
    },
};

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

fn fmt_two(key: sharex_l10n::Key, a: &str, b: &str) -> String {
    tr(key).replace("{0}", a).replace("{1}", b)
}

// =============================================================================
// 1. Animated GIF Maker (`animated_gif_maker_window.rs`, 20 labels)
// =============================================================================

pub(crate) fn animated_gif_maker_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let files: Signal<Vec<PathBuf>> = signal(Vec::new());
    let delay_ms = signal(100_u32);
    let loop_anim = signal(true);
    let repeat_count = signal("0".to_owned());
    let preview_frames: Signal<Vec<Arc<RgbaImage>>> = signal(Vec::new());
    let frame_idx = signal(0usize);
    let anim_running = signal(false);
    let busy = signal(false);
    let status = signal(String::new());

    let start_preview_loop = move || {
        if headless() || anim_running.get_untracked() {
            return;
        }
        anim_running.set(true);
        spawn(async move {
            loop {
                if !hub.gif_maker_open.get_untracked() {
                    anim_running.set(false);
                    break;
                }
                let count = preview_frames.with_untracked(|v| v.len());
                if count < 2 {
                    anim_running.set(false);
                    break;
                }
                let ms = delay_ms.get_untracked().clamp(gm::MIN_DELAY, 5000) as u64;
                let _ = blocking(move || std::thread::sleep(Duration::from_millis(ms))).await;
                frame_idx.update(|i| *i = (*i + 1) % count);
            }
        });
    };

    let rebuild_preview = move || {
        let list = files.get_untracked();
        if list.len() < 2 {
            preview_frames.set(Vec::new());
            frame_idx.set(0);
            return;
        }
        let job = blocking(move || gm::create_preview_frames(&list));
        spawn(async move {
            match job.await {
                Ok(Ok(imgs)) => {
                    preview_frames.set(imgs.into_iter().map(Arc::new).collect());
                    frame_idx.set(0);
                    status.set(String::new());
                    start_preview_loop();
                }
                Ok(Err(e)) => {
                    preview_frames.set(Vec::new());
                    status.set(fmt_one(
                        tl::AnimatedGifMakerViewModel_Preview_failed,
                        &e.to_string(),
                    ));
                }
                Err(e) => status.set(fmt_one(
                    tl::AnimatedGifMakerViewModel_Preview_failed,
                    &e.to_string(),
                )),
            }
        });
    };

    tool_window(
        "tool-animated-gif-maker",
        tr(tl::AnimatedGifMakerWindow_Animated_GIF_maker).to_owned(),
        900.0,
        620.0,
        700.0,
        500.0,
        hub.gif_maker_open,
        || {},
        move || {
            let _ = hub.gif_maker_rev.get();
            let list = files.get();
            let mut file_rows = view().gap_1();
            if list.is_empty() {
                file_rows = file_rows.child(caption(
                    t,
                    tr(tl::ImageThumbnailerWindow_Drop_images_here_or_use_the_Add_button),
                ));
            } else {
                for (idx, p) in list.iter().enumerate() {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.display().to_string());
                    file_rows = file_rows.child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(body_text(t, format!("{}. {name}", idx + 1)))
                            .child(tool_icon_btn(
                                t,
                                i::STOP,
                                "Remove",
                                || true,
                                move || {
                                    files.update(|v| {
                                        if idx < v.len() {
                                            v.remove(idx);
                                        }
                                    });
                                    rebuild_preview();
                                },
                            )),
                    );
                }
            }

            let preview_info = computed(move || {
                let n = files.with(|f| f.len());
                let d = delay_ms.get();
                fmt_two(
                    tl::AnimatedGifMakerViewModel_Preview_info,
                    &n.to_string(),
                    &d.to_string(),
                )
            });

            let preview_canvas = view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(300.0))
                .rounded(px(4.0))
                .bg(move || t.bg_panel())
                .child(when(
                    move || preview_frames.with(|v| v.len() >= 2),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            let imgs = preview_frames.get();
                            if !imgs.is_empty() {
                                let img = &imgs[frame_idx.get() % imgs.len()];
                                let src = rgba_to_src(img);
                                let (ox, oy, dw, dh) =
                                    fit_rect(img.width() as f32, img.height() as f32, 420.0, 300.0);
                                p = p.draw_image_src(
                                    &src,
                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                );
                            }
                            p
                        })
                        .w(px(420.0))
                        .h(px(300.0))
                    },
                ))
                .child(when(
                    move || preview_frames.with(|v| v.len() < 2),
                    move || caption(t, tr(tl::AnimatedGifMakerWindow_Add_two_images_to_preview)),
                ));

            let left_col = view()
                .w(px(360.0))
                .gap_3()
                .child(
                    card(t)
                        .flex_1()
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(panel_heading(
                                    t,
                                    tr(tl::AnimatedGifMakerWindow_Animated_GIF_maker),
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::PLUS),
                                    tr(tl::ImageThumbnailerWindow_Add),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        let picked = pick_paths(
                                            OpenDialog::files()
                                                .multiple(true)
                                                .filter(image_filter())
                                                .title(tr(
                                                    tl::AnimatedGifMakerWindow_Add_images_dialog,
                                                )),
                                        );
                                        spawn(async move {
                                            if let Ok(Some(paths)) = picked.await {
                                                files.update(|v| v.extend(paths));
                                                rebuild_preview();
                                            }
                                        });
                                    },
                                )),
                        )
                        .child(scroll().flex_1().child(file_rows)),
                )
                .child(
                    card(t)
                        .gap_2()
                        .child(panel_heading(t, tr(tl::AnimatedGifMakerWindow_Animation)))
                        .child(setting_slider(
                            t,
                            tr(tl::AnimatedGifMakerWindow_Frame_delay),
                            f64::from(gm::MIN_DELAY),
                            2000.0,
                            10.0,
                            move || f64::from(delay_ms.get()),
                            move |v| {
                                delay_ms.set((v.round() as u32).clamp(gm::MIN_DELAY, gm::MAX_DELAY))
                            },
                        ))
                        .child(caption(t, move || {
                            tr(tl::NetworkMonitorViewModel_Milliseconds)
                                .replace("{0:0}", &delay_ms.get().to_string())
                        }))
                        .child(tool_checkbox(
                            t,
                            tr(tl::AnimatedGifMakerWindow_Loop_animation),
                            move || loop_anim.get(),
                            move |v| loop_anim.set(v),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::AnimatedGifMakerWindow_Repeat_count)))
                                .child(view().w(px(80.0)).child(tool_input_fn(
                                    t,
                                    move || repeat_count.get(),
                                    move |v| repeat_count.set(v.to_owned()),
                                    "0",
                                    move || !loop_anim.get(),
                                )))
                                .child(caption(
                                    t,
                                    tr(tl::AnimatedGifMakerWindow_Zero_repeats_forever),
                                )),
                        ),
                );

            let right_col = card(t)
                .flex_1()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(panel_heading(t, tr(tl::AnimatedGifMakerWindow_Preview)))
                        .child(caption(t, move || preview_info.get())),
                )
                .child(preview_canvas)
                .child(panel_heading(t, tr(tl::AnimatedGifMakerWindow_Output)))
                .child(caption(t, move || status.get()))
                .child(view().flex_row().justify_end().child(tool_btn(
                    t,
                    Some(i::ANIMATED_GIF_MAKER),
                    tr(tl::AnimatedGifMakerWindow_Create_GIF),
                    ActionVariant::Primary,
                    move || !busy.get() && files.with(|f| f.len() >= 2),
                    move || {
                        let list = files.get_untracked();
                        let d = delay_ms.get_untracked();
                        let looping = loop_anim.get_untracked();
                        let rep = repeat_count
                            .get_untracked()
                            .trim()
                            .parse::<u32>()
                            .unwrap_or(0)
                            .min(gm::MAX_REPEAT_COUNT);
                        pick_save_file(
                            "Animation.gif".to_owned(),
                            vec![FileFilter::new(
                                tr(tl::AnimatedGifMakerWindow_GIF_images),
                                ["gif"],
                            )],
                            move |out| {
                                busy.set(true);
                                status.set(tr(tl::AnimatedGifMakerViewModel_Creating).to_owned());
                                let job =
                                    blocking(move || gm::create(&out, &list, d, looping, rep));
                                spawn(async move {
                                    busy.set(false);
                                    match job.await {
                                        Ok(Ok(())) => {
                                            status.set(
                                                tr(tl::AnimatedGifMakerViewModel_Created)
                                                    .to_owned(),
                                            );
                                        }
                                        Ok(Err(e)) => status.set(fmt_one(
                                            tl::AnimatedGifMakerViewModel_Create_failed,
                                            &e.to_string(),
                                        )),
                                        Err(e) => status.set(fmt_one(
                                            tl::AnimatedGifMakerViewModel_Create_failed,
                                            &e.to_string(),
                                        )),
                                    }
                                });
                            },
                        );
                    },
                )));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .flex_row()
                .gap_3()
                .child(left_col)
                .child(right_col)
                .into_element()
        },
    )
}

// =============================================================================
// 2. Animated GIF Trimmer (`animated_gif_trimmer_window.rs`, 31 labels)
// =============================================================================

fn gif_trimmer_err_msg(err: &anyhow::Error) -> String {
    if let Some(ge) = err.downcast_ref::<GifTrimmerError>() {
        match ge {
            GifTrimmerError::InvalidGif => tr(tl::AnimatedGifTrimmer_InvalidGif).to_owned(),
            GifTrimmerError::UnsupportedGif => tr(tl::AnimatedGifTrimmer_UnsupportedGif).to_owned(),
            GifTrimmerError::SourceOverwrite => {
                tr(tl::AnimatedGifTrimmer_SourceOverwrite).to_owned()
            }
            GifTrimmerError::OutputExtension => {
                tr(tl::AnimatedGifTrimmer_OutputExtension).to_owned()
            }
            GifTrimmerError::UseReencode => tr(tl::AnimatedGifTrimmer_UseReencode).to_owned(),
        }
    } else {
        err.to_string()
    }
}

pub(crate) fn animated_gif_trimmer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let doc: LocalSlot<Option<Arc<GifTrimmerDocument>>> = LocalSlot::new(None);
    let state: LocalSlot<Option<GifTrimmerState>> = LocalSlot::new(None);
    let frame_src: Signal<Option<(ImageSrc, u32, u32)>> = signal(None);
    let start_str = signal("00:00:00.000".to_owned());
    let end_str = signal("00:00:00.000".to_owned());
    let width_str = signal(String::new());
    let height_str = signal(String::new());
    let playing = signal(false);
    let busy = signal(false);
    let cancel_flag: LocalSlot<Arc<AtomicBool>> = LocalSlot::new(Arc::new(AtomicBool::new(false)));
    let last_output: Signal<Option<PathBuf>> = signal(None);
    let status = signal(String::new());
    let rev = signal(0u64);
    let drag_start: Signal<Option<(f32, f32)>> = signal(None);

    let sync_fields = move || {
        doc.with_untracked(|d| {
            state.with_untracked(|st| {
                if let (Some(d), Some(st)) = (d, st) {
                    start_str.set(gt::format_time(d.frame_start(st.start())));
                    let end_sec = if st.end() > 0 {
                        d.frame_end(st.end() - 1)
                    } else {
                        0.0
                    };
                    end_str.set(gt::format_time(end_sec));
                    let (ow, oh) = st.output_size();
                    width_str.set(ow.to_string());
                    height_str.set(oh.to_string());
                    if let Ok(Some(img)) = d.render_frame(st.position(), 640, &|| false) {
                        frame_src.set(Some((rgba_to_src(&img), img.width(), img.height())));
                    }
                }
            });
        });
        rev.update(|n| *n += 1);
    };

    let open_gif = move |path: PathBuf| {
        playing.set(false);
        let job = blocking(move || GifTrimmerDocument::open(&path));
        spawn(async move {
            match job.await {
                Ok(Ok(d)) => {
                    let st = GifTrimmerState::new(&d);
                    doc.set(Some(Arc::new(d)));
                    state.set(Some(st));
                    status.set(String::new());
                    sync_fields();
                }
                Ok(Err(e)) => status.set(gif_trimmer_err_msg(&e)),
                Err(e) => status.set(e.to_string()),
            }
        });
    };

    let start_playback = move || {
        if playing.get_untracked() || headless() {
            return;
        }
        let ok = state.update(|st| st.as_mut().is_some_and(|s| s.start_playback()));
        if !ok {
            return;
        }
        playing.set(true);
        sync_fields();
        spawn(async move {
            while playing.get_untracked() && hub.gif_trimmer_open.get_untracked() {
                let cs = doc.with_untracked(|d| {
                    state.with_untracked(|st| match (d, st) {
                        (Some(d), Some(s)) => s.playback_delay_centiseconds(d).max(2),
                        _ => 10,
                    })
                });
                let _ = blocking(move || std::thread::sleep(Duration::from_millis(cs * 10))).await;
                let advanced = state.update(|st| st.as_mut().is_some_and(|s| s.advance_playback()));
                if !advanced {
                    playing.set(false);
                    break;
                }
                sync_fields();
            }
        });
    };

    tool_window(
        "tool-animated-gif-trimmer",
        tr(tl::AnimatedGifTrimmer_Title).to_owned(),
        960.0,
        680.0,
        740.0,
        540.0,
        hub.gif_trimmer_open,
        move || playing.set(false),
        move || {
            let _ = hub.gif_trimmer_rev.get();
            let _ = rev.get();
            if let Some(p) = hub.gif_trimmer_initial_file.get_untracked() {
                hub.gif_trimmer_initial_file.set(None);
                open_gif(p);
            }

            let has_doc = doc.with_untracked(|d| d.is_some());
            let (
                cur_frame,
                total_frames,
                start_f,
                end_f,
                reencode,
                can_lossless,
                duration_txt,
                crop_rect,
                doc_dims,
            ) = doc.with_untracked(|d| {
                state.with_untracked(|st| match (d, st) {
                    (Some(d), Some(s)) => {
                        let s_sec = d.frame_start(s.start());
                        let e_sec = if s.end() > 0 {
                            d.frame_end(s.end() - 1)
                        } else {
                            0.0
                        };
                        (
                            s.position() + 1,
                            d.frame_count(),
                            s.start(),
                            s.end(),
                            s.reencode(),
                            s.can_use_lossless(),
                            gt::format_time((e_sec - s_sec).max(0.0)),
                            s.crop(),
                            (d.width().max(1), d.height().max(1)),
                        )
                    }
                    _ => (
                        0,
                        0,
                        0,
                        0,
                        false,
                        true,
                        "00:00:00.000".to_owned(),
                        gt::CropRect::new(0, 0, 1, 1),
                        (1, 1),
                    ),
                })
            });

            let preview =
                view()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .min_h(px(280.0))
                    .rounded(px(4.0))
                    .bg(move || t.bg_panel())
                    .on_press_down(move |ev: &PressEvent| {
                        drag_start.set(Some((ev.position.x.0, ev.position.y.0)));
                    })
                    .on_mouse_up(move |ev: &MouseEvent| {
                        if let Some((sx, sy)) = drag_start.get_untracked() {
                            drag_start.set(None);
                            let dx = (ev.position.x.0 - sx).abs();
                            let dy = (ev.position.y.0 - sy).abs();
                            if dx > 8.0 && dy > 8.0 {
                                let (dw, dh) = doc_dims;
                                let x0 = ((sx.min(ev.position.x.0) / 520.0).clamp(0.0, 1.0)
                                    * dw as f32) as i64;
                                let y0 = ((sy.min(ev.position.y.0) / 280.0).clamp(0.0, 1.0)
                                    * dh as f32) as i64;
                                let x1 = ((sx.max(ev.position.x.0) / 520.0).clamp(0.0, 1.0)
                                    * dw as f32) as i64;
                                let y1 = ((sy.max(ev.position.y.0) / 280.0).clamp(0.0, 1.0)
                                    * dh as f32) as i64;
                                state.update(|st| {
                                    if let Some(s) = st {
                                        s.set_crop(x0, y0, x1, y1);
                                    }
                                });
                                sync_fields();
                            }
                        }
                    })
                    .child(when(
                        move || frame_src.with(|f| f.is_some()),
                        move || {
                            canvas(move || {
                                let mut p = Painter::new();
                                if let Some((ref src, iw, ih)) = frame_src.get() {
                                    let (ox, oy, dw, dh) =
                                        fit_rect(iw as f32, ih as f32, 520.0, 280.0);
                                    p = p.draw_image_src(
                                        src,
                                        bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                    );
                                    let sx = ox + (crop_rect.x as f32 / doc_dims.0 as f32) * dw;
                                    let sy = oy + (crop_rect.y as f32 / doc_dims.1 as f32) * dh;
                                    let sw = (crop_rect.width as f32 / doc_dims.0 as f32) * dw;
                                    let sh = (crop_rect.height as f32 / doc_dims.1 as f32) * dh;
                                    p = p.stroke_color(t.accent()).line_width(2.0).stroke_rect(
                                        bounds(point(px(sx), px(sy)), size(px(sw), px(sh))),
                                    );
                                }
                                p
                            })
                            .w(px(520.0))
                            .h(px(280.0))
                        },
                    ))
                    .child(when(
                        move || frame_src.with(|f| f.is_none()),
                        move || caption(t, tr(tl::AnimatedGifTrimmer_ChooseGif)),
                    ));

            let timeline_w = 840.0_f32;
            let timeline_h = 36.0_f32;
            let timeline = view()
                .gap_1()
                .child(caption(t, tr(tl::AnimatedGifTrimmer_Timeline)))
                .on_press_down(move |ev: &PressEvent| {
                    let frac = (ev.position.x.0 / timeline_w).clamp(0.0, 1.0) as f64;
                    doc.with_untracked(|d| {
                        if let Some(d) = d {
                            let sec = d.duration() * frac;
                            state.update(|st| {
                                if let Some(s) = st {
                                    s.seek(d, sec);
                                }
                            });
                            sync_fields();
                        }
                    });
                })
                .child(
                    canvas(move || {
                        let mut p = Painter::new();
                        p = p
                            .fill_color(t.bg_panel())
                            .fill_rect(0.0, 0.0, timeline_w, timeline_h);
                        if total_frames > 0 {
                            let s_x = (start_f as f32 / total_frames as f32) * timeline_w;
                            let e_x = (end_f as f32 / total_frames as f32) * timeline_w;
                            let cur_x = ((cur_frame.saturating_sub(1)) as f32
                                / total_frames as f32)
                                * timeline_w;
                            p = p
                                .fill_color(t.accent())
                                .fill_rect(s_x, 4.0, (e_x - s_x).max(2.0), timeline_h - 8.0)
                                .fill_color(
                                    Rgba8 {
                                        r: 255,
                                        g: 255,
                                        b: 255,
                                        a: 255,
                                    }
                                    .to_hsla(),
                                )
                                .fill_rect(cur_x, 0.0, 2.0, timeline_h);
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
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(panel_heading(t, tr(tl::AnimatedGifTrimmer_Gif)))
                                .child(caption(t, move || {
                                    if total_frames > 0 {
                                        fmt_two(
                                            tl::AnimatedGifTrimmer_Frame,
                                            &cur_frame.to_string(),
                                            &total_frames.to_string(),
                                        )
                                    } else {
                                        String::new()
                                    }
                                })),
                        )
                        .child(tool_btn(
                            t,
                            Some(i::FOLDER_OPEN),
                            tr(tl::AnimatedGifTrimmer_Open),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                let picked = pick_paths(
                                    OpenDialog::files()
                                        .filter(FileFilter::new(tr(tl::AnimatedGifTrimmer_GifFiles), ["gif"]))
                                        .title(tr(tl::AnimatedGifTrimmer_Open)),
                                );
                                spawn(async move {
                                    if let Ok(Some(paths)) = picked.await
                                        && let Some(p) = paths.into_iter().next()
                                    {
                                        open_gif(p);
                                    }
                                });
                            },
                        )),
                )
                .child(preview)
                .child(caption(t, tr(tl::AnimatedGifTrimmer_CropHint)))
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
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.step(-1);
                                            }
                                        });
                                        sync_fields();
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
                                    move || has_doc,
                                    move || {
                                        if playing.get_untracked() {
                                            playing.set(false);
                                            rev.update(|n| *n += 1);
                                        } else {
                                            start_playback();
                                        }
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::STEP_FORWARD),
                                    tr(tl::AnimatedGifTrimmer_NextFrame),
                                    ActionVariant::Secondary,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.step(1);
                                            }
                                        });
                                        sync_fields();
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
                                        doc.with_untracked(|d| {
                                            if let Some(d) = d {
                                                state.update(|st| {
                                                    if let Some(s) = st {
                                                        s.set_start_time(d, v);
                                                    }
                                                });
                                            }
                                        });
                                        rev.update(|n| *n += 1);
                                    },
                                    "00:00:00.000",
                                    move || !has_doc,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_SetStart),
                                    ActionVariant::Secondary,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.set_start_here();
                                            }
                                        });
                                        sync_fields();
                                    },
                                ))
                                .child(caption(t, tr(tl::VideoTrimmer_End)))
                                .child(view().w(px(96.0)).child(tool_input_fn(
                                    t,
                                    move || end_str.get(),
                                    move |v| {
                                        end_str.set(v.to_owned());
                                        doc.with_untracked(|d| {
                                            if let Some(d) = d {
                                                state.update(|st| {
                                                    if let Some(s) = st {
                                                        s.set_end_time(d, v);
                                                    }
                                                });
                                            }
                                        });
                                        rev.update(|n| *n += 1);
                                    },
                                    "00:00:00.000",
                                    move || !has_doc,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_SetEnd),
                                    ActionVariant::Secondary,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.set_end_here();
                                            }
                                        });
                                        sync_fields();
                                    },
                                ))
                                .child(caption(t, tr(tl::VideoTrimmer_Duration)))
                                .child(body_text(t, duration_txt))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::VideoTrimmer_Reset),
                                    ActionVariant::Ghost,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.reset_selection();
                                            }
                                        });
                                        sync_fields();
                                    },
                                )),
                        ),
                )
                .child(
                    card(t)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::AnimatedGifTrimmer_Size)))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || width_str.get(),
                                    move |v| {
                                        width_str.set(v.to_owned());
                                        if let Ok(w) = v.trim().parse::<u32>() {
                                            state.update(|st| {
                                                if let Some(s) = st {
                                                    s.set_output_width(w);
                                                }
                                            });
                                        }
                                    },
                                    "W",
                                    move || !has_doc,
                                )))
                                .child(caption(t, "x"))
                                .child(view().w(px(72.0)).child(tool_input_fn(
                                    t,
                                    move || height_str.get(),
                                    move |v| {
                                        height_str.set(v.to_owned());
                                        if let Ok(h) = v.trim().parse::<u32>() {
                                            state.update(|st| {
                                                if let Some(s) = st {
                                                    s.set_output_height(h);
                                                }
                                            });
                                        }
                                    },
                                    "H",
                                    move || !has_doc,
                                )))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::AnimatedGifTrimmer_ResetCrop),
                                    ActionVariant::Secondary,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.reset_crop();
                                            }
                                        });
                                        sync_fields();
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::VideoTrimmer_TrimMode)))
                                .child(tool_btn(
                                    t,
                                    None,
                                    if !reencode {
                                        format!("\u{2713} {}", tr(tl::AnimatedGifTrimmer_Lossless))
                                    } else {
                                        tr(tl::AnimatedGifTrimmer_Lossless).to_owned()
                                    },
                                    ActionVariant::Secondary,
                                    move || has_doc && can_lossless,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.set_lossless();
                                            }
                                        });
                                        rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    if reencode {
                                        format!("\u{2713} {}", tr(tl::AnimatedGifTrimmer_Reencode))
                                    } else {
                                        tr(tl::AnimatedGifTrimmer_Reencode).to_owned()
                                    },
                                    ActionVariant::Secondary,
                                    move || has_doc,
                                    move || {
                                        state.update(|st| {
                                            if let Some(s) = st {
                                                s.set_reencode();
                                            }
                                        });
                                        rev.update(|n| *n += 1);
                                    },
                                )),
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
                                    Some(i::SAVE),
                                    tr(tl::AnimatedGifTrimmer_Export),
                                    ActionVariant::Primary,
                                    move || has_doc && !busy.get(),
                                    move || {
                                        let Some(d) = doc.with_untracked(|x| x.clone()) else { return };
                                        let req_res = state.with_untracked(|s| s.as_ref().and_then(|st| st.export_request(&d)));
                                        let req = match req_res {
                                            Some(Ok(r)) => r,
                                            Some(Err(e)) => {
                                                status.set(gif_trimmer_err_msg(&anyhow::Error::new(e)));
                                                return;
                                            }
                                            None => return,
                                        };
                                        let name = gt::default_output_file_name(d.file_path());
                                        pick_save_file(
                                            name,
                                            vec![FileFilter::new(tr(tl::AnimatedGifTrimmer_GifFiles), ["gif"])],
                                            move |out| {
                                                let flag = Arc::new(AtomicBool::new(false));
                                                cancel_flag.set(flag.clone());
                                                busy.set(true);
                                                let out_clone = out.clone();
                                                let job = blocking(move || {
                                                    d.export(&out_clone, &req, &mut |_| {}, &|| flag.load(Ordering::Relaxed))
                                                });
                                                spawn(async move {
                                                    busy.set(false);
                                                    match job.await {
                                                        Ok(Ok(GifExportOutcome::Saved)) => {
                                                            status.set(fmt_one(
                                                                tl::VideoTrimmer_Saved,
                                                                &out.display().to_string(),
                                                            ));
                                                            last_output.set(Some(out));
                                                        }
                                                        Ok(Ok(GifExportOutcome::NeedsReencode)) => {
                                                            status.set(tr(tl::AnimatedGifTrimmer_UseReencode).to_owned());
                                                        }
                                                        Ok(Ok(GifExportOutcome::Cancelled)) => {
                                                            status.set(tr(tl::VideoTrimmer_Cancelled).to_owned());
                                                        }
                                                        Ok(Err(e)) => status.set(gif_trimmer_err_msg(&e)),
                                                        Err(e) => status.set(e.to_string()),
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
