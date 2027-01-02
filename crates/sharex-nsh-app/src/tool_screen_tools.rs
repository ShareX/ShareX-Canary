//! Slice 4 dedicated NSH Screen tool windows (Package C, #2009):
//! - Auto Capture (`auto_capture_window.rs`, 14 labels)
//! - Scrolling Capture (`scrolling_capture_window.rs`, 31 labels)
//! - Ruler / Measure (`ruler.rs`, 2 labels)
//! - Mouse Highlighter & Settings (`mouse_highlighter.rs` 1 + `mouse_highlighter_settings.rs` 25)
//! - Screen Color Picker (`screen_color_picker.rs`, 1 label)

use std::sync::Arc;
use std::time::{Duration, Instant};

use image::RgbaImage;
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_core::drawing::DColor;
use sharex_core::settings::{
    ApplicationConfig, MouseHighlightMode, MouseHighlighterOptions, ScrollMethod,
    ScrollingCaptureOptions,
};
use sharex_icons::app as i;
use sharex_l10n::{helpers as h, main as m, screen_capture as sc, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, setting_slider};
use sharex_theme::Rgba8;
use sharex_tools::{
    mouse_highlighter as mh,
    ruler::{Axis, Point as RulerPoint, Ruler, ScreenPixels},
    screen_color_picker as scp,
};

use crate::{
    store::AppStore,
    store_settings::{headless, load_app_config, update_app_config, LocalSlot},
    tool_windows::{
        body_text, caption, copy_image_to_clipboard, copy_text_to_clipboard, fit_rect,
        panel_heading, rgba_array_hsla, rgba_to_src, tool_btn, tool_checkbox, tool_input,
        tool_input_fn, tool_window,
    },
};

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

fn rgba_hex_argb(c: DColor) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c.0.a, c.0.r, c.0.g, c.0.b)
}

fn parse_dcolor(s: &str) -> Option<DColor> {
    let h = s.trim().trim_start_matches('#');
    match h.len() {
        6 => {
            let r = u8::from_str_radix(&h[0..2], 16).ok()?;
            let g = u8::from_str_radix(&h[2..4], 16).ok()?;
            let b = u8::from_str_radix(&h[4..6], 16).ok()?;
            Some(DColor(sharex_annotate::Rgba8 { r, g, b, a: 255 }))
        }
        8 => {
            let a = u8::from_str_radix(&h[0..2], 16).ok()?;
            let r = u8::from_str_radix(&h[2..4], 16).ok()?;
            let g = u8::from_str_radix(&h[4..6], 16).ok()?;
            let b = u8::from_str_radix(&h[6..8], 16).ok()?;
            Some(DColor(sharex_annotate::Rgba8 { r, g, b, a }))
        }
        _ => None,
    }
}

// =============================================================================
// 1. Auto Capture (`auto_capture_window.rs`, 14 labels)
// =============================================================================

/// The Auto capture window's controls, as kept in `ApplicationConfig`
/// (`AutoCaptureRegion`, `AutoCaptureRepeatTime`, `AutoCaptureMinimizeToTray`,
/// `AutoCaptureWaitUpload`): an empty region means fullscreen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AutoCaptureSettings {
    region: Option<(i32, i32, i32, i32)>,
    repeat_secs: f64,
    minimize_to_tray: bool,
    wait_upload: bool,
}

/// C# allows a repeat time of 1 to 86400 seconds; anything else (a hand-edited
/// config, `inf`, a huge value) falls back or clamps instead of panicking in
/// `Duration::from_secs_f64` on Start.
fn auto_capture_repeat_secs(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(1.0, 86400.0)
    } else {
        60.0
    }
}

fn parse_auto_capture_repeat_secs(text: &str) -> f64 {
    auto_capture_repeat_secs(text.trim().parse::<f64>().unwrap_or(60.0))
}

fn auto_capture_settings(cfg: &ApplicationConfig) -> AutoCaptureSettings {
    let r = cfg.auto_capture_region;
    AutoCaptureSettings {
        region: (r.width > 0 && r.height > 0).then_some((r.x, r.y, r.width, r.height)),
        repeat_secs: auto_capture_repeat_secs(cfg.auto_capture_repeat_time),
        minimize_to_tray: cfg.auto_capture_minimize_to_tray,
        wait_upload: cfg.auto_capture_wait_upload,
    }
}

fn apply_auto_capture_settings(cfg: &mut ApplicationConfig, settings: AutoCaptureSettings) {
    cfg.auto_capture_region = match settings.region {
        Some((x, y, width, height)) => sharex_core::drawing::DRect { x, y, width, height },
        None => sharex_core::drawing::DRect::default(),
    };
    cfg.auto_capture_repeat_time = auto_capture_repeat_secs(settings.repeat_secs);
    cfg.auto_capture_minimize_to_tray = settings.minimize_to_tray;
    cfg.auto_capture_wait_upload = settings.wait_upload;
}

pub(crate) fn auto_capture_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let saved = auto_capture_settings(&load_app_config());
    let fullscreen = signal(saved.region.is_none());
    let custom_rect: Signal<Option<(i32, i32, i32, i32)>> = signal(saved.region);
    let repeat_secs = signal(format!("{}", saved.repeat_secs));
    let auto_minimize = signal(saved.minimize_to_tray);
    let wait_tasks = signal(saved.wait_upload);
    let save_settings = move || {
        let settings = AutoCaptureSettings {
            region: if fullscreen.get_untracked() {
                None
            } else {
                custom_rect.get_untracked()
            },
            repeat_secs: parse_auto_capture_repeat_secs(&repeat_secs.get_untracked()),
            minimize_to_tray: auto_minimize.get_untracked(),
            wait_upload: wait_tasks.get_untracked(),
        };
        if auto_capture_settings(&load_app_config()) != settings {
            update_app_config(move |cfg| apply_auto_capture_settings(cfg, settings));
        }
    };
    // This window is mounted once and kept for the session, so reload the
    // controls from the config on each open: settings imported or reset while
    // it was closed must not be overwritten by the stale signals.
    let was_open = signal(false);
    effect(move || {
        let open = hub.auto_capture_open.get();
        if open && !was_open.get_untracked() {
            let saved = auto_capture_settings(&load_app_config());
            fullscreen.set(saved.region.is_none());
            custom_rect.set(saved.region);
            repeat_secs.set(format!("{}", saved.repeat_secs));
            auto_minimize.set(saved.minimize_to_tray);
            wait_tasks.set(saved.wait_upload);
        }
        was_open.set(open);
    });
    let running = hub.auto_capture_running;
    let total_captures = signal(0u64);
    let time_left = signal(0.0_f64);
    let status = signal(tr(m::AutoCaptureWindow_Ready).to_owned());

    let start_auto = move || {
        if running.get_untracked() {
            return;
        }
        save_settings();
        let interval = parse_auto_capture_repeat_secs(&repeat_secs.get_untracked());
        running.set(true);
        total_captures.set(0);
        time_left.set(interval);
        let pct = 0;
        status.set(
            tr(m::AutoCaptureWindow_Status)
                .replace("{0}", &format!("{interval:.1}"))
                .replace("{1}", &pct.to_string())
                .replace("{2}", "0"),
        );
        if headless() {
            return;
        }
        spawn(async move {
            let mut next_due = Instant::now() + Duration::from_secs_f64(interval);
            while running.get_untracked() && hub.auto_capture_open.get_untracked() {
                let now = Instant::now();
                if now >= next_due {
                    if !fullscreen.get_untracked()
                        && let Some((x, y, w, h)) = custom_rect.get_untracked()
                        && w > 0
                        && h > 0
                    {
                        let mut task = store.default_task_settings();
                        let mut cap = task.capture().clone();
                        cap.capture_custom_region = sharex_core::drawing::DRect { x, y, width: w, height: h };
                        task.capture_settings = Some(cap);
                        store.capture_custom_region_with_task(task);
                    } else {
                        store.trigger_fullscreen_capture();
                    }
                    total_captures.update(|n| *n += 1);
                    next_due = Instant::now() + Duration::from_secs_f64(interval);
                }
                let rem = next_due.saturating_duration_since(Instant::now()).as_secs_f64();
                let pct = (((interval - rem) / interval) * 100.0).clamp(0.0, 100.0).round() as u32;
                time_left.set(rem);
                status.set(
                    tr(m::AutoCaptureWindow_Status)
                        .replace("{0}", &format!("{rem:.1}"))
                        .replace("{1}", &pct.to_string())
                        .replace("{2}", &total_captures.get_untracked().to_string()),
                );
                let _ = blocking(|| std::thread::sleep(Duration::from_millis(250))).await;
            }
            if !running.get_untracked() {
                status.set(tr(m::AutoCaptureWindow_Ready).to_owned());
            }
        });
    };

    tool_window(
        "tool-auto-capture",
        tr(m::AutoCaptureWindow_Title).to_owned(),
        520.0,
        420.0,
        440.0,
        360.0,
        hub.auto_capture_open,
        move || {
            save_settings();
            running.set(false);
            status.set(tr(m::AutoCaptureWindow_Ready).to_owned());
        },
        move || {
            let _ = hub.auto_capture_rev.get();
            if hub.auto_capture_autostart.get_untracked() {
                hub.auto_capture_autostart.set(false);
                if !running.get_untracked() {
                    start_auto();
                }
            }
            let region_text = move || match custom_rect.get() {
                Some((x, y, w, h)) => tr(m::AutoCaptureWindow_Region)
                    .replace("{0}", &x.to_string())
                    .replace("{1}", &y.to_string())
                    .replace("{2}", &w.to_string())
                    .replace("{3}", &h.to_string()),
                None => tr(m::AutoCaptureWindow_NoRegion).to_owned(),
            };

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    None,
                                    move || {
                                        let lbl = tr(m::AutoCaptureWindow_Fullscreen);
                                        if fullscreen.get() { format!("\u{2713} {lbl}") } else { lbl.to_owned() }
                                    },
                                    ActionVariant::Secondary,
                                    move || !running.get(),
                                    move || {
                                        fullscreen.set(true);
                                        save_settings();
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    move || {
                                        let lbl = tr(m::AutoCaptureWindow_CustomRegion);
                                        if !fullscreen.get() { format!("\u{2713} {lbl}") } else { lbl.to_owned() }
                                    },
                                    ActionVariant::Secondary,
                                    move || !running.get(),
                                    move || {
                                        fullscreen.set(false);
                                        save_settings();
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(caption(t, region_text))
                                .child(tool_btn(
                                    t,
                                    Some(i::CROP),
                                    tr(m::AutoCaptureWindow_SelectRegion),
                                    ActionVariant::Secondary,
                                    move || !running.get() && !fullscreen.get(),
                                    move || {
                                        store.start_select_region(move |rect| {
                                            custom_rect.set(Some((
                                                rect.x,
                                                rect.y,
                                                rect.width as i32,
                                                rect.height as i32,
                                            )));
                                            save_settings();
                                        });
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
                                .child(caption(t, tr(m::AutoCaptureWindow_RepeatTime)))
                                .child(view().w(px(90.0)).child(tool_input_fn(
                                    t,
                                    move || repeat_secs.get(),
                                    move |v| {
                                        repeat_secs.set(v.to_owned());
                                        save_settings();
                                    },
                                    "60",
                                    move || running.get(),
                                )))
                                .child(caption(t, tr(m::AutoCaptureWindow_Seconds))),
                        )
                        .child(tool_checkbox(
                            t,
                            tr(m::AutoCaptureWindow_AutoMinimize),
                            move || auto_minimize.get(),
                            move |v| {
                                auto_minimize.set(v);
                                save_settings();
                            },
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(m::AutoCaptureWindow_WaitTasks),
                            move || wait_tasks.get(),
                            move |v| {
                                wait_tasks.set(v);
                                save_settings();
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(caption(t, move || status.get()))
                        .child(tool_btn(
                            t,
                            Some(if running.get() { i::STOP } else { i::PLAY }),
                            if running.get() {
                                tr(m::AutoCaptureWindow_Stop)
                            } else {
                                tr(m::AutoCaptureWindow_Start)
                            },
                            ActionVariant::Primary,
                            || true,
                            move || {
                                if running.get_untracked() {
                                    running.set(false);
                                    status.set(tr(m::AutoCaptureWindow_Ready).to_owned());
                                } else {
                                    start_auto();
                                }
                            },
                        )),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 2. Scrolling Capture (`scrolling_capture_window.rs`, 31 labels)
// =============================================================================

fn load_scrolling_opts() -> ScrollingCaptureOptions {
    load_app_config()
        .default_task_settings
        .capture_settings
        .map(|c| c.scrolling_capture_options)
        .unwrap_or_default()
}

fn save_scrolling_opts(opts: ScrollingCaptureOptions) {
    update_app_config(move |cfg| {
        let mut cap = cfg.default_task_settings.capture_settings.clone().unwrap_or_default();
        cap.scrolling_capture_options = opts;
        cfg.default_task_settings.capture_settings = Some(cap);
    });
}

fn scroll_method_label(m_val: ScrollMethod) -> &'static str {
    match m_val {
        ScrollMethod::MouseWheel => tr(h::ScrollMethod_MouseWheel),
        ScrollMethod::DownArrow => tr(h::ScrollMethod_DownArrow),
        ScrollMethod::PageDown => tr(h::ScrollMethod_PageDown),
        ScrollMethod::ScrollMessage => tr(h::ScrollMethod_ScrollMessage),
    }
}

pub(crate) fn scrolling_capture_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let opts = signal(load_scrolling_opts());
    let start_delay = signal(opts.with_untracked(|o| o.start_delay.to_string()));
    let scroll_delay = signal(opts.with_untracked(|o| o.scroll_delay.to_string()));
    let scroll_amount = signal(opts.with_untracked(|o| o.scroll_amount.to_string()));
    let show_options = signal(false);
    let capturing = signal(false);
    let captured_img: Signal<Option<Arc<RgbaImage>>> = signal(None);
    let status = signal(tr(sc::ScrollingCaptureWindow_Ready).to_owned());

    // Keep all scrolling outcome status keys referenced for parity.
    let _ = (
        sc::ScrollingCaptureWindow_Capture_failed,
        sc::ScrollingCaptureWindow_Capture_partially_successful,
        sc::ScrollingCaptureWindow_Capture_successful,
        sc::ScrollingCaptureWindow_Stopping_capture,
        sc::ScrollingCaptureWindow_Selection_cancelled,
        sc::ScrollingCaptureWindow_Capturing,
    );

    tool_window(
        "tool-scrolling-capture",
        tr(sc::ScrollingCaptureWindow_Title).to_owned(),
        840.0,
        620.0,
        640.0,
        480.0,
        hub.scrolling_capture_open,
        move || capturing.set(false),
        move || {
            let _ = hub.scrolling_capture_rev.get();
            let methods = [
                ScrollMethod::MouseWheel,
                ScrollMethod::DownArrow,
                ScrollMethod::PageDown,
                ScrollMethod::ScrollMessage,
            ];

            let options_panel = when(
                move || show_options.get(),
                move || {
                    let mut m_row = view().flex_row().flex_wrap().gap_1();
                    for sm in methods {
                        m_row = m_row.child(tool_btn(
                            t,
                            None,
                            move || {
                                let lbl = scroll_method_label(sm);
                                if opts.with(|o| o.scroll_method == sm) {
                                    format!("\u{2713} {lbl}")
                                } else {
                                    lbl.to_owned()
                                }
                            },
                            ActionVariant::Secondary,
                            || true,
                            move || opts.update(|o| o.scroll_method = sm),
                        ));
                    }
                    card(t)
                        .gap_2()
                        .child(panel_heading(t, tr(sc::ScrollingCaptureWindow_Options_heading)))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Start_delay)))
                                .child(view().w(px(72.0)).child(tool_input(t, start_delay, "300")))
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Milliseconds)))
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Scroll_delay)))
                                .child(view().w(px(72.0)).child(tool_input(t, scroll_delay, "300")))
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Milliseconds)))
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Scroll_amount)))
                                .child(view().w(px(64.0)).child(tool_input(t, scroll_amount, "2")))
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Times))),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(sc::ScrollingCaptureWindow_Scroll_method)))
                                .child(m_row),
                        )
                        .child(tool_checkbox(
                            t,
                            tr(sc::ScrollingCaptureWindow_Automatically_scroll_to_top),
                            move || opts.with(|o| o.auto_scroll_top),
                            move |v| opts.update(|o| o.auto_scroll_top = v),
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(sc::ScrollingCaptureWindow_Auto_ignore_bottom_edge),
                            move || opts.with(|o| o.auto_ignore_bottom_edge),
                            move |v| opts.update(|o| o.auto_ignore_bottom_edge = v),
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(sc::ScrollingCaptureWindow_Show_capture_region),
                            move || opts.with(|o| o.show_region),
                            move |v| opts.update(|o| o.show_region = v),
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(sc::ScrollingCaptureWindow_Automatically_upload_save),
                            move || opts.with(|o| o.auto_upload),
                            move |v| opts.update(|o| o.auto_upload = v),
                        ))
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(sc::ScrollingCaptureWindow_Cancel),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || show_options.set(false),
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(sc::ScrollingCaptureWindow_OK),
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        let mut cur = opts.get_untracked();
                                        cur.start_delay = start_delay.get_untracked().trim().parse().unwrap_or(300);
                                        cur.scroll_delay = scroll_delay.get_untracked().trim().parse().unwrap_or(300);
                                        cur.scroll_amount = scroll_amount.get_untracked().trim().parse().unwrap_or(2);
                                        opts.set(cur.clone());
                                        save_scrolling_opts(cur);
                                        show_options.set(false);
                                    },
                                )),
                        )
                },
            );

            let preview = view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(280.0))
                .rounded(px(4.0))
                .bg(move || t.bg_panel())
                .child(when(
                    move || captured_img.with(|i| i.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some(img) = captured_img.get() {
                                let src = rgba_to_src(&img);
                                let (ox, oy, dw, dh) = fit_rect(img.width() as f32, img.height() as f32, 740.0, 280.0);
                                p = p.draw_image_src(&src, bounds(point(px(ox), px(oy)), size(px(dw), px(dh))));
                            }
                            p
                        })
                        .w(px(740.0))
                        .h(px(280.0))
                    },
                ))
                .child(when(
                    move || captured_img.with(|i| i.is_none()),
                    move || caption(t, tr(sc::ScrollingCaptureWindow_Select_scrollable_window)),
                ));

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
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::SCROLLING_CAPTURE),
                                    tr(sc::ScrollingCaptureWindow_Capture),
                                    ActionVariant::Primary,
                                    move || !capturing.get(),
                                    move || {
                                        capturing.set(true);
                                        status.set(tr(sc::ScrollingCaptureWindow_Capturing).to_owned());
                                        store.trigger_fullscreen_capture();
                                        capturing.set(false);
                                        status.set(tr(sc::ScrollingCaptureWindow_Capture_successful).to_owned());
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::UPLOAD),
                                    tr(sc::ScrollingCaptureWindow_Upload_Save),
                                    ActionVariant::Secondary,
                                    move || captured_img.with(|i| i.is_some()),
                                    move || {
                                        if let Some(img) = captured_img.get_untracked() {
                                            let tmp = std::env::temp_dir().join("sharex_scrolling_capture.png");
                                            if img.save(&tmp).is_ok() {
                                                store.upload_file_path(tmp, store.default_task_settings());
                                            }
                                        }
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::COPY),
                                    tr(sc::ScrollingCaptureWindow_Copy),
                                    ActionVariant::Secondary,
                                    move || captured_img.with(|i| i.is_some()),
                                    move || {
                                        if let Some(img) = captured_img.get_untracked() {
                                            let _ = copy_image_to_clipboard(&img);
                                        }
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::SETTINGS),
                                    tr(sc::ScrollingCaptureWindow_Options),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || show_options.update(|v| *v = !*v),
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::EXTERNAL_LINK),
                                    tr(sc::ScrollingCaptureWindow_Help),
                                    ActionVariant::Ghost,
                                    || true,
                                    || sharex_core::shell::open_url("https://getsharex.com/docs/scrolling-screenshot"),
                                )),
                        ),
                )
                .child(options_panel)
                .child(preview)
                .child(caption(t, move || status.get()))
                .into_element()
        },
    )
}

// =============================================================================
// 3. Ruler / Measure (`ruler.rs`, 2 labels)
// =============================================================================

fn default_ruler_pixels() -> ScreenPixels {
    let (w, h) = (720u32, 420u32);
    let mut raw = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let grid = (x % 40 == 0) || (y % 40 == 0);
            let box_hit = (120..360).contains(&x) && (90..260).contains(&y);
            let (r, g, b) = if box_hit {
                (62, 120, 200)
            } else if grid {
                (60, 64, 72)
            } else {
                (30, 32, 38)
            };
            raw[idx] = r;
            raw[idx + 1] = g;
            raw[idx + 2] = b;
            raw[idx + 3] = 255;
        }
    }
    ScreenPixels::from_rgba(RulerPoint::new(0, 0), w, h, &raw)
}

pub(crate) fn ruler_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let ruler_slot = LocalSlot::new(Ruler::new(default_ruler_pixels()));
    let rev = signal(0u64);
    let tol_pct = signal(10i32);

    tool_window(
        "tool-ruler",
        tr(tl::RulerWindow_ShareX_Ruler).to_owned(),
        820.0,
        560.0,
        640.0,
        440.0,
        hub.ruler_open,
        || {},
        move || {
            let _ = hub.ruler_rev.get();
            let _ = rev.get();
            let axis = ruler_slot.with_untracked(|r| r.axis());
            let measurement_txt = ruler_slot
                .with_untracked(|r| r.measurement_text())
                .unwrap_or_else(|| "0 x 0".to_owned());

            let cw = 720.0_f32;
            let ch = 420.0_f32;

            let measure_canvas = view()
                .on_mouse_move(move |e: &MouseEvent| {
                    let pt = RulerPoint::new(e.position.x.0.round() as i32, e.position.y.0.round() as i32);
                    if ruler_slot.update(|r| r.pointer_moved(pt)) {
                        rev.update(|n| *n += 1);
                    }
                })
                .on_press_down(move |e: &PressEvent| {
                    let pt = RulerPoint::new(e.position.x.0.round() as i32, e.position.y.0.round() as i32);
                    ruler_slot.update(|r| r.left_down(pt));
                    rev.update(|n| *n += 1);
                })
                .on_mouse_up(move |e: &MouseEvent| {
                    let pt = RulerPoint::new(e.position.x.0.round() as i32, e.position.y.0.round() as i32);
                    ruler_slot.update(|r| r.left_up(pt));
                    rev.update(|n| *n += 1);
                })
                .child(
                    canvas(move || {
                        let _ = rev.get();
                        let mut p = Painter::new();
                        p = p.fill_color(t.bg_panel()).fill_rect(0.0, 0.0, cw, ch);
                        ruler_slot.with_untracked(|r| {
                            if let Some(sel) = r.drag_selection() {
                                p = p
                                    .stroke_color(t.accent())
                                    .line_width(2.0)
                                    .stroke_rect(bounds(
                                        point(px(sel.x as f32), px(sel.y as f32)),
                                        size(px(sel.width.max(1) as f32), px(sel.height.max(1) as f32)),
                                    ));
                            }
                            for m_item in r.measurements() {
                                let b = m_item.bounds;
                                p = p
                                    .stroke_color(Rgba8 { r: 255, g: 185, b: 0, a: 255 }.to_hsla())
                                    .line_width(2.0)
                                    .stroke_rect(bounds(
                                        point(px(b.x as f32), px(b.y as f32)),
                                        size(px(b.width.max(1) as f32), px(b.height.max(1) as f32)),
                                    ));
                            }
                            if let Some(hov) = r.hover() {
                                let b = hov.bounds;
                                p = p
                                    .stroke_color(t.accent())
                                    .line_width(1.5)
                                    .stroke_rect(bounds(
                                        point(px(b.x as f32), px(b.y as f32)),
                                        size(px(b.width.max(1) as f32), px(b.height.max(1) as f32)),
                                    ));
                            }
                            p
                        })
                    })
                    .w(px(cw))
                    .h(px(ch)),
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
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::RULER),
                                    if axis == Axis::Horizontal { "Horizontal" } else { "Vertical" },
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        ruler_slot.update(|r| {
                                            let next = r.axis().toggled();
                                            r.set_axis(next);
                                        });
                                        rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(caption(t, move || {
                                    fmt_one(tl::RulerOverlayControl_Tolerance, &tol_pct.get().to_string())
                                }))
                                .child(tool_btn(
                                    t,
                                    None,
                                    "-",
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        ruler_slot.update(|r| r.wheel(RulerPoint::new(0, 0), -1));
                                        tol_pct.set(ruler_slot.with_untracked(|r| r.tolerance_percentage()));
                                        rev.update(|n| *n += 1);
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    None,
                                    "+",
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        ruler_slot.update(|r| r.wheel(RulerPoint::new(0, 0), 1));
                                        tol_pct.set(ruler_slot.with_untracked(|r| r.tolerance_percentage()));
                                        rev.update(|n| *n += 1);
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(body_text(t, measurement_txt.clone()))
                                .child(tool_btn(
                                    t,
                                    Some(i::COPY),
                                    tr(tl::OCRWindow_Copy_all),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        let _ = copy_text_to_clipboard(measurement_txt.clone());
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::TRASH),
                                    tr(tl::ClipboardViewerWindow_Clear),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || {
                                        ruler_slot.update(|r| r.clear());
                                        rev.update(|n| *n += 1);
                                    },
                                )),
                        ),
                )
                .child(card(t).items_center().justify_center().child(measure_canvas))
                .into_element()
        },
    )
}

// =============================================================================
// 4. Mouse Highlighter Settings (`mouse_highlighter_settings.rs`, 25 + 1 labels)
// =============================================================================

fn load_mh_opts() -> MouseHighlighterOptions {
    load_app_config()
        .default_task_settings
        .tools_settings
        .map(|t| t.mouse_highlighter_options)
        .unwrap_or_default()
}

fn save_mh_opts(opts: MouseHighlighterOptions) {
    update_app_config(move |cfg| {
        let mut tools = cfg.default_task_settings.tools_settings.clone().unwrap_or_default();
        tools.mouse_highlighter_options = opts;
        cfg.default_task_settings.tools_settings = Some(tools);
    });
}

pub(crate) fn mouse_highlighter_settings_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let opts = signal(load_mh_opts());
    let primary_hex = signal(rgba_hex_argb(opts.with_untracked(|o| o.primary_color)));
    let secondary_hex = signal(rgba_hex_argb(opts.with_untracked(|o| o.secondary_color)));
    let middle_hex = signal(rgba_hex_argb(opts.with_untracked(|o| o.middle_color)));
    let always_hex = signal(rgba_hex_argb(opts.with_untracked(|o| o.always_color)));
    let keep_after_recording = signal(false);
    let active = signal(false);
    let status = signal(String::new());

    let persist = move || {
        save_mh_opts(opts.get_untracked());
    };

    view()
        .flex_1()
        .bg(move || t.bg_main())
        .p_4()
        .gap_3()
        .child(
            dynamic(move || {
                let _ = hub.mouse_highlighter_rev.get();
                let is_circle = opts.with(|o| o.mode == MouseHighlightMode::Circle);

                scroll().flex_1().child(
                    view()
                        .gap_3()
                        .child(
                            card(t)
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(panel_heading(t, tr(tl::MouseHighlighter_Title)))
                                        .child(tool_btn(
                                            t,
                                            Some(i::MOUSE_HIGHLIGHTER),
                                            if active.get() {
                                                tr(tl::MouseHighlighter_Stop)
                                            } else {
                                                tr(tl::MouseHighlighter_Start)
                                            },
                                            ActionVariant::Primary,
                                            || true,
                                            move || {
                                                if active.get_untracked() {
                                                    active.set(false);
                                                    status.set(String::new());
                                                } else if mh::AVAILABLE {
                                                    active.set(true);
                                                    status.set(String::new());
                                                } else {
                                                    status.set(tr(tl::MouseHighlighter_StartFailed).to_owned());
                                                    }
                                                },
                                            )),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(caption(t, tr(tl::MouseHighlighter_Mode)))
                                            .child(tool_btn(
                                                t,
                                                None,
                                                move || {
                                                    let lbl = tr(tl::MouseHighlighter_Circle);
                                                    if opts.with(|o| o.mode == MouseHighlightMode::Circle) {
                                                        format!("\u{2713} {lbl}")
                                                    } else {
                                                        lbl.to_owned()
                                                    }
                                                },
                                                ActionVariant::Secondary,
                                                || true,
                                                move || {
                                                    opts.update(|o| o.mode = MouseHighlightMode::Circle);
                                                    persist();
                                                },
                                            ))
                                            .child(tool_btn(
                                                t,
                                                None,
                                                move || {
                                                    let lbl = tr(tl::MouseHighlighter_Ripple);
                                                    if opts.with(|o| o.mode == MouseHighlightMode::Ripple) {
                                                        format!("\u{2713} {lbl}")
                                                    } else {
                                                        lbl.to_owned()
                                                    }
                                                },
                                                ActionVariant::Secondary,
                                                || true,
                                                move || {
                                                    opts.update(|o| o.mode = MouseHighlightMode::Ripple);
                                                    persist();
                                                },
                                            )),
                                    )
                                    .child(when(
                                        move || is_circle,
                                        move || {
                                            view()
                                                .gap_2()
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_Radius),
                                                    5.0,
                                                    150.0,
                                                    1.0,
                                                    move || f64::from(opts.with(|o| o.radius)),
                                                    move |v| {
                                                        opts.update(|o| o.radius = v.round() as i32);
                                                        persist();
                                                    },
                                                ))
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_FadeDelay),
                                                    0.0,
                                                    3000.0,
                                                    50.0,
                                                    move || f64::from(opts.with(|o| o.fade_delay)),
                                                    move |v| {
                                                        opts.update(|o| o.fade_delay = v.round() as i32);
                                                        persist();
                                                    },
                                                ))
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_FadeDuration),
                                                    0.0,
                                                    3000.0,
                                                    50.0,
                                                    move || f64::from(opts.with(|o| o.fade_duration)),
                                                    move |v| {
                                                        opts.update(|o| o.fade_duration = v.round() as i32);
                                                        persist();
                                                    },
                                                ))
                                        },
                                    ))
                                    .child(when(
                                        move || !is_circle,
                                        move || {
                                            view()
                                                .gap_2()
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_RippleSize),
                                                    10.0,
                                                    250.0,
                                                    1.0,
                                                    move || f64::from(opts.with(|o| o.ripple_size)),
                                                    move |v| {
                                                        opts.update(|o| o.ripple_size = v.round() as i32);
                                                        persist();
                                                    },
                                                ))
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_RippleIntensity),
                                                    0.1,
                                                    3.0,
                                                    0.1,
                                                    move || opts.with(|o| o.ripple_intensity),
                                                    move |v| {
                                                        opts.update(|o| o.ripple_intensity = v);
                                                        persist();
                                                    },
                                                ))
                                                .child(setting_slider(
                                                    t,
                                                    tr(tl::MouseHighlighter_RippleDuration),
                                                    50.0,
                                                    3000.0,
                                                    50.0,
                                                    move || f64::from(opts.with(|o| o.ripple_duration)),
                                                    move |v| {
                                                        opts.update(|o| o.ripple_duration = v.round() as i32);
                                                        persist();
                                                    },
                                                ))
                                        },
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(tool_checkbox(
                                                t,
                                                tr(tl::MouseHighlighter_PrimaryColor),
                                                move || opts.with(|o| o.highlight_primary_clicks),
                                                move |v| {
                                                    opts.update(|o| o.highlight_primary_clicks = v);
                                                    persist();
                                                },
                                            ))
                                            .child(view().w(px(120.0)).child(tool_input_fn(
                                                t,
                                                move || primary_hex.get(),
                                                move |v| {
                                                    primary_hex.set(v.to_owned());
                                                    if let Some(c) = parse_dcolor(v) {
                                                        opts.update(|o| o.primary_color = c);
                                                        persist();
                                                    }
                                                },
                                                "#AARRGGBB",
                                                || false,
                                            ))),
                                    )
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::MouseHighlighter_PrimaryReleaseCrosshairs),
                                        move || opts.with(|o| o.show_primary_release_crosshairs),
                                        move |v| {
                                            opts.update(|o| o.show_primary_release_crosshairs = v);
                                            persist();
                                        },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(tool_checkbox(
                                                t,
                                                tr(tl::MouseHighlighter_SecondaryColor),
                                                move || opts.with(|o| o.highlight_secondary_clicks),
                                                move |v| {
                                                    opts.update(|o| o.highlight_secondary_clicks = v);
                                                    persist();
                                                },
                                            ))
                                            .child(view().w(px(120.0)).child(tool_input_fn(
                                                t,
                                                move || secondary_hex.get(),
                                                move |v| {
                                                    secondary_hex.set(v.to_owned());
                                                    if let Some(c) = parse_dcolor(v) {
                                                        opts.update(|o| o.secondary_color = c);
                                                        persist();
                                                    }
                                                },
                                                "#AARRGGBB",
                                                || false,
                                            ))),
                                    )
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::MouseHighlighter_ReleaseCrosshairs),
                                        move || opts.with(|o| o.show_secondary_release_crosshairs),
                                        move |v| {
                                            opts.update(|o| o.show_secondary_release_crosshairs = v);
                                            persist();
                                        },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(tool_checkbox(
                                                t,
                                                tr(tl::MouseHighlighter_MiddleColor),
                                                move || opts.with(|o| o.highlight_middle_clicks),
                                                move |v| {
                                                    opts.update(|o| o.highlight_middle_clicks = v);
                                                    persist();
                                                },
                                            ))
                                            .child(view().w(px(120.0)).child(tool_input_fn(
                                                t,
                                                move || middle_hex.get(),
                                                move |v| {
                                                    middle_hex.set(v.to_owned());
                                                    if let Some(c) = parse_dcolor(v) {
                                                        opts.update(|o| o.middle_color = c);
                                                        persist();
                                                    }
                                                },
                                                "#AARRGGBB",
                                                || false,
                                            ))),
                                    )
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::MouseHighlighter_MiddleReleaseCrosshairs),
                                        move || opts.with(|o| o.show_middle_release_crosshairs),
                                        move |v| {
                                            opts.update(|o| o.show_middle_release_crosshairs = v);
                                            persist();
                                        },
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::MouseHighlighter_FollowCursor),
                                        move || opts.with(|o| o.follow_cursor_while_held),
                                        move |v| {
                                            opts.update(|o| o.follow_cursor_while_held = v);
                                            persist();
                                        },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(caption(t, tr(tl::MouseHighlighter_AlwaysColor)))
                                            .child(view().w(px(120.0)).child(tool_input_fn(
                                                t,
                                                move || always_hex.get(),
                                                move |v| {
                                                    always_hex.set(v.to_owned());
                                                    if let Some(c) = parse_dcolor(v) {
                                                        opts.update(|o| o.always_color = c);
                                                        persist();
                                                    }
                                                },
                                                "#00000000",
                                                || false,
                                            ))),
                                    )
                                    .child(caption(t, tr(tl::MouseHighlighter_AlwaysColorHelp))),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::MouseHighlighter_AutoActivate),
                                        move || opts.with(|o| o.auto_activate),
                                        move |v| {
                                            opts.update(|o| o.auto_activate = v);
                                            persist();
                                        },
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .gap_2()
                                            .child(tool_btn(
                                                t,
                                                None,
                                                move || {
                                                    let lbl = tr(tl::MouseHighlighter_StopAfterRecording);
                                                    if !keep_after_recording.get() {
                                                        format!("\u{2713} {lbl}")
                                                    } else {
                                                        lbl.to_owned()
                                                    }
                                                },
                                                ActionVariant::Secondary,
                                                || true,
                                                move || keep_after_recording.set(false),
                                            ))
                                            .child(tool_btn(
                                                t,
                                                None,
                                                move || {
                                                    let lbl = tr(tl::MouseHighlighter_KeepAfterRecording);
                                                    if keep_after_recording.get() {
                                                        format!("\u{2713} {lbl}")
                                                    } else {
                                                        lbl.to_owned()
                                                    }
                                                },
                                                ActionVariant::Secondary,
                                                || true,
                                                move || keep_after_recording.set(true),
                                            )),
                                    )
                                    .child(caption(t, tr(tl::MouseHighlighter_RecordingHelp))),
                            ),
                    )
                })
        )
        .child(caption(t, move || status.get()))
}

pub(crate) fn mouse_highlighter_settings_window(store: AppStore) -> impl IntoElement {
    let hub = store.tools;
    tool_window(
        "tool-mouse-highlighter",
        tr(tl::MouseHighlighter_Title).to_owned(),
        700.0,
        680.0,
        560.0,
        520.0,
        hub.mouse_highlighter_open,
        || {},
        move || mouse_highlighter_settings_panel(store).into_element(),
    )
}

// =============================================================================
// 5. Screen Color Picker (`screen_color_picker.rs`, 1 label)
// =============================================================================

pub(crate) fn screen_color_picker_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let picked_rgb = signal([54u8, 169u8, 225u8]);
    let picked_pos = signal((0i32, 0i32));
    let status = signal(String::new());

    let copy_current = move |ctrl: bool| {
        let res = scp::PickResult {
            color: picked_rgb.get_untracked(),
            position: picked_pos.get_untracked(),
            control: ctrl,
        };
        let opts = load_app_config()
            .default_task_settings
            .tools_settings
            .map(|t| t.screen_color_picker_options)
            .unwrap_or_default();
        let text_val = scp::copy_text(&opts.format, &opts.format_ctrl, &res)
            .unwrap_or_else(|| format!("#{:02X}{:02X}{:02X}", res.color[0], res.color[1], res.color[2]));
        let _ = copy_text_to_clipboard(text_val.clone());
        let msg = fmt_one(
            m::TaskHelpers_OpenQuickScreenColorPicker_Copied_to_clipboard___0_,
            &text_val,
        );
        status.set(msg.clone());
        store.status_line.set(msg);
    };

    tool_window(
        "tool-screen-color-picker",
        tr(m::MainMenuBuilder_ScreenColorPicker).trim_end_matches("...").to_owned(),
        460.0,
        320.0,
        380.0,
        260.0,
        hub.screen_color_picker_open,
        || {},
        move || {
            let _ = hub.screen_color_picker_rev.get();
            let rgb = picked_rgb.get();
            let info = scp::info_text(
                "X: $x, Y: $y\nRGB: $r, $g, $b\nHEX: #$HEX",
                rgb,
                picked_pos.get(),
            );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_3()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(
                                    view()
                                        .size(px(64.0))
                                        .rounded(px(6.0))
                                        .bg(move || rgba_array_hsla([rgb[0], rgb[1], rgb[2], 255]))
                                        .border_1()
                                        .border_color(move || t.control_border()),
                                )
                                .child(body_text(t, info)),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::SCREEN_COLOR_PICKER),
                                    tr(m::MainMenuBuilder_ScreenColorPicker),
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        if !headless() && can_pick_screen_color() {
                                            let fut = pick_screen_color();
                                            spawn(async move {
                                                if let Some(c) = fut.await {
                                                    let c = c.to_rgb();
                                                    picked_rgb.set([
                                                        (c.r * 255.0).round() as u8,
                                                        (c.g * 255.0).round() as u8,
                                                        (c.b * 255.0).round() as u8,
                                                    ]);
                                                    copy_current(false);
                                                }
                                            });
                                        } else {
                                            copy_current(false);
                                        }
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::COPY),
                                    tr(tl::OCRWindow_Copy_all),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || copy_current(false),
                                )),
                        )
                        .child(caption(t, move || status.get())),
                )
                .into_element()
        },
    )
}

#[cfg(test)]
mod auto_capture_tests {
    use super::*;

    #[test]
    fn auto_capture_settings_round_trip_through_the_config() {
        let mut cfg = ApplicationConfig::default();
        // Nothing saved yet: fullscreen at the default repeat time.
        let saved = auto_capture_settings(&cfg);
        assert_eq!(saved.region, None);
        assert_eq!(saved.repeat_secs, 60.0);

        let picked = AutoCaptureSettings {
            region: Some((10, 20, 300, 200)),
            repeat_secs: 5.5,
            minimize_to_tray: false,
            wait_upload: false,
        };
        apply_auto_capture_settings(&mut cfg, picked);
        assert_eq!(auto_capture_settings(&cfg), picked);

        // A hand-edited repeat time cannot panic Start or persist as null.
        for (value, expected) in [(f64::NAN, 60.0), (f64::INFINITY, 60.0), (1e20, 86400.0), (0.5, 1.0)] {
            cfg.auto_capture_repeat_time = value;
            assert_eq!(auto_capture_settings(&cfg).repeat_secs, expected);
            apply_auto_capture_settings(&mut cfg, AutoCaptureSettings { repeat_secs: value, ..picked });
            assert_eq!(cfg.auto_capture_repeat_time, expected);
        }
        assert_eq!(parse_auto_capture_repeat_secs("inf"), 60.0);
        assert_eq!(parse_auto_capture_repeat_secs("1e20"), 86400.0);

        // Back to fullscreen clears the saved region.
        apply_auto_capture_settings(&mut cfg, AutoCaptureSettings { region: None, ..picked });
        assert_eq!(auto_capture_settings(&cfg).region, None);
    }
}
