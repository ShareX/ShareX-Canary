//! Slice 2 dedicated NSH Network & AI tool windows (Package C, #2009):
//! - Network Monitor (`network_monitor_window.rs`, 31 labels)
//! - Analyze Image (`analyze_image_window.rs`, 22 labels)
//! - Analyze Image Options (`analyze_image_options.rs`, 38 labels)

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Local;
use image::RgbaImage;
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_core::settings::{AIOptions, AIProvider};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card};
use sharex_theme::Rgba8;
use sharex_tools::{
    analyze_image as ai,
    network_monitor::{self as nm, EventLog, Monitor, Status as NetStatus, TimeRange},
};

use crate::{
    store::AppStore,
    store_settings::{
        LocalSlot, config_dir, headless, job_proxy, load_app_config, update_app_config,
    },
    tool_windows::{
        body_text, caption, copy_text_to_clipboard, fit_rect, panel_heading, pick_image_file,
        rgba_to_src, tool_btn, tool_checkbox, tool_input, tool_input_fn, tool_window,
    },
};

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

// =============================================================================
// 1. Network Monitor (`network_monitor_window.rs`, 31 labels)
// =============================================================================

fn target_label(idx: usize) -> String {
    nm::TARGETS
        .get(idx)
        .and_then(|t| t.name)
        .map(str::to_owned)
        .unwrap_or_else(|| tr(tl::NetworkMonitorViewModel_Automatic_recommended).to_owned())
}

fn range_label(r: TimeRange) -> &'static str {
    match r {
        TimeRange::Last5Minutes => tr(tl::NetworkMonitorViewModel_Last_5_minutes),
        TimeRange::Last15Minutes => tr(tl::NetworkMonitorViewModel_Last_15_minutes),
        TimeRange::LastHour => tr(tl::NetworkMonitorViewModel_Last_hour),
        TimeRange::Last6Hours => tr(tl::NetworkMonitorViewModel_Last_6_hours),
        TimeRange::Session => tr(tl::NetworkMonitorViewModel_Session),
    }
}

fn status_label(s: NetStatus) -> &'static str {
    match s {
        NetStatus::Checking => tr(tl::NetworkMonitorViewModel_Checking),
        NetStatus::Paused => tr(tl::NetworkMonitorViewModel_Paused),
        NetStatus::Connected => tr(tl::NetworkMonitorViewModel_Connected),
        NetStatus::Disconnected => tr(tl::NetworkMonitorViewModel_Disconnected),
    }
}

fn fmt_ms(ms: Option<f64>) -> String {
    match ms {
        Some(v) => tr(tl::NetworkMonitorViewModel_Milliseconds)
            .replace("{0:0}", &format!("{}", v.round() as i64)),
        None => "\u{2014}".to_owned(),
    }
}

fn fmt_pct(pct: Option<f64>) -> String {
    match pct {
        Some(v) => {
            tr(tl::NetworkMonitorViewModel_Percentage).replace("{0:0.0}", &format!("{v:.1}"))
        }
        None => "\u{2014}".to_owned(),
    }
}

pub(crate) fn network_monitor_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let target_idx = signal(0usize);
    let interval_idx = signal(nm::DEFAULT_INTERVAL);
    let range = signal(TimeRange::Last5Minutes);
    let running = signal(false);
    let monitor = LocalSlot::new(Monitor::default());
    let log_path = config_dir().map(|d| d.join("Logs").join("NetworkMonitor.log"));
    let event_log = LocalSlot::new(EventLog::new(log_path));
    let rev = signal(0u64);

    let start_loop = move || {
        if running.get_untracked() {
            return;
        }
        running.set(true);
        rev.update(|n| *n += 1);
        if headless() {
            return;
        }
        spawn(async move {
            while running.get_untracked() && hub.network_monitor_open.get_untracked() {
                let target = nm::TARGETS[target_idx.get_untracked().min(nm::TARGETS.len() - 1)];
                let job = blocking(move || nm::probe(&target, nm::PROBE_TIMEOUT));
                if let Ok(result) = job.await {
                    let confirm = monitor.with_untracked(|m| m.needs_confirmation(&result));
                    let final_res = if confirm {
                        let _ = blocking(|| std::thread::sleep(nm::DISCONNECT_CONFIRMATION_DELAY))
                            .await;
                        blocking(move || nm::probe(&target, nm::PROBE_TIMEOUT))
                            .await
                            .unwrap_or(result)
                    } else {
                        result
                    };
                    if let Some(ev) = monitor.update(|m| m.apply(&final_res)) {
                        event_log.with_untracked(|log| {
                            let _ = log.append(&ev);
                        });
                    }
                    rev.update(|n| *n += 1);
                }
                let wait =
                    nm::INTERVALS[interval_idx.get_untracked().min(nm::INTERVALS.len() - 1)].1;
                let _ = blocking(move || std::thread::sleep(wait)).await;
            }
        });
    };

    tool_window(
        "tool-network-monitor",
        tr(tl::NetworkMonitorWindow_ShareX_Network_Monitor).to_owned(),
        920.0,
        660.0,
        720.0,
        520.0,
        hub.network_monitor_open,
        move || {
            running.set(false);
            monitor.update(|m| m.pause());
        },
        move || {
            let _ = hub.network_monitor_rev.get();
            let _ = rev.get();
            let cur_status = monitor.with_untracked(|m| m.status());
            let cur_lat = monitor.with_untracked(|m| m.current_latency());
            let sum = monitor.with_untracked(|m| m.summary(range.get(), Local::now()));
            let disconnects = monitor.with_untracked(|m| m.disconnects());
            let chart_data = monitor.with_untracked(|m| m.chart(range.get(), Local::now()));
            let events: Vec<(String, &'static str, bool)> = monitor.with_untracked(|m| {
                m.events()
                    .iter()
                    .rev()
                    .take(100)
                    .map(|e| {
                        (
                            e.timestamp.format("%Y-%m-%d %H:%M:%S").to_string(),
                            if e.connected {
                                tr(tl::NetworkMonitorViewModel_Connected)
                            } else {
                                tr(tl::NetworkMonitorViewModel_Disconnected)
                            },
                            e.connected,
                        )
                    })
                    .collect()
            });

            let mut target_row = view().flex_row().flex_wrap().gap_1();
            for idx in 0..nm::TARGETS.len() {
                let lbl = target_label(idx);
                target_row = target_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        if target_idx.get() == idx {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.clone()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || target_idx.set(idx),
                ));
            }

            let mut interval_row = view().flex_row().gap_1();
            for (idx, (lbl, _)) in nm::INTERVALS.iter().enumerate() {
                let lbl = *lbl;
                interval_row = interval_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        if interval_idx.get() == idx {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.to_owned()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || interval_idx.set(idx),
                ));
            }

            let mut range_row = view().flex_row().flex_wrap().gap_1();
            for r in TimeRange::ALL {
                range_row = range_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        let lbl = range_label(r);
                        if range.get() == r {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.to_owned()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || range.set(r),
                ));
            }

            let stat_card = |label: &'static str, value: String| {
                card(t)
                    .flex_1()
                    .gap_1()
                    .child(caption(t, label))
                    .child(panel_heading(t, value))
            };

            let chart_box = if let Some(ch) = chart_data {
                let pts = ch.points.clone();
                canvas(move || {
                    let mut p = Painter::new();
                    let w = 820.0_f32;
                    let h = 150.0_f32;
                    p = p.fill_color(t.bg_panel()).fill_rect(0.0, 0.0, w, h);
                    let bar_w = (w / (pts.len().max(1) as f32)).clamp(2.0, 8.0);
                    for pt in &pts {
                        let x = (pt.x as f32 * (w - bar_w)).clamp(0.0, w - bar_w);
                        let y = ((1.0 - pt.y as f32) * (h - 12.0)).clamp(4.0, h - 8.0);
                        let color = if pt.success {
                            t.accent()
                        } else {
                            Rgba8 {
                                r: 231,
                                g: 72,
                                b: 86,
                                a: 255,
                            }
                            .to_hsla()
                        };
                        p = p.fill_color(color).fill_rect(x, y, bar_w, h - y);
                    }
                    p
                })
                .w(px(820.0))
                .h(px(150.0))
                .into_element()
            } else {
                view()
                    .h(px(150.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .bg(move || t.bg_panel())
                    .child(caption(t, tr(tl::NetworkMonitorWindow_No_samples)))
                    .into_element()
            };

            let mut ev_rows = view().gap_1();
            if events.is_empty() {
                ev_rows = ev_rows.child(caption(t, tr(tl::NetworkMonitorWindow_No_events)));
            } else {
                for (date, st, ok) in events {
                    ev_rows = ev_rows.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_4()
                            .child(view().w(px(180.0)).child(caption(t, date)))
                            .child(text(st).text_size(px(13.0)).text_color(move || {
                                if ok {
                                    t.status_success()
                                } else {
                                    Rgba8 {
                                        r: 231,
                                        g: 72,
                                        b: 86,
                                        a: 255,
                                    }
                                    .to_hsla()
                                }
                            })),
                    );
                }
            }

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
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(caption(t, tr(tl::NetworkMonitorWindow_Target)))
                                        .child(target_row),
                                )
                                .child(tool_btn(
                                    t,
                                    Some(if running.get() { i::PAUSE } else { i::PLAY }),
                                    if running.get() {
                                        tr(tl::NetworkMonitorWindow_Pause)
                                    } else {
                                        tr(tl::NetworkMonitorWindow_Start)
                                    },
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        if running.get_untracked() {
                                            running.set(false);
                                            monitor.update(|m| m.pause());
                                            rev.update(|n| *n += 1);
                                        } else {
                                            start_loop();
                                        }
                                    },
                                )),
                        )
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
                                        .child(caption(t, tr(tl::NetworkMonitorWindow_Check_every)))
                                        .child(interval_row),
                                )
                                .child(body_text(t, status_label(cur_status))),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(stat_card(
                            tr(tl::NetworkMonitorWindow_Current_latency),
                            fmt_ms(cur_lat),
                        ))
                        .child(stat_card(
                            tr(tl::NetworkMonitorWindow_Average_latency),
                            fmt_ms(sum.average_latency_ms),
                        ))
                        .child(stat_card(
                            tr(tl::NetworkMonitorWindow_Availability),
                            fmt_pct(sum.availability),
                        ))
                        .child(stat_card(
                            tr(tl::NetworkMonitorWindow_Disconnects),
                            disconnects.to_string(),
                        )),
                )
                .child(
                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(panel_heading(
                                    t,
                                    tr(tl::NetworkMonitorWindow_Latency_history),
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(caption(t, tr(tl::NetworkMonitorWindow_Range)))
                                        .child(range_row),
                                ),
                        )
                        .child(chart_box),
                )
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
                                    tr(tl::NetworkMonitorWindow_Connection_events),
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(tool_btn(
                                            t,
                                            Some(i::COPY),
                                            tr(tl::NetworkMonitorWindow_Copy_all),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                let txt = monitor.with_untracked(|m| m.copy_text());
                                                let _ = copy_text_to_clipboard(txt);
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::TRASH),
                                            tr(tl::NetworkMonitorWindow_Clear_log),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                monitor.update(|m| m.clear_events());
                                                event_log.with_untracked(|l| {
                                                    let _ = l.clear();
                                                });
                                                rev.update(|n| *n += 1);
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            Some(i::FILE_TEXT),
                                            tr(tl::NetworkMonitorWindow_Open_log),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || {
                                                event_log.with_untracked(|l| {
                                                    let _ = l.ensure_exists();
                                                    if let Some(p) = l.path() {
                                                        sharex_core::shell::open_path(p);
                                                    }
                                                });
                                            },
                                        )),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_4()
                                .child(
                                    view()
                                        .w(px(180.0))
                                        .child(caption(t, tr(tl::NetworkMonitorWindow_Date))),
                                )
                                .child(caption(t, tr(tl::NetworkMonitorWindow_Status))),
                        )
                        .child(scroll().flex_1().child(ev_rows)),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 2. Analyze Image (`analyze_image_window.rs`, 22 labels)
//    & Analyze Image Options (`analyze_image_options.rs`, 38 labels)
// =============================================================================

fn load_ai_options() -> AIOptions {
    load_app_config()
        .default_task_settings
        .tools_settings
        .map(|t| t.ai_options)
        .unwrap_or_default()
}

fn save_ai_options(opts: AIOptions) {
    update_app_config(move |cfg| {
        let mut tools = cfg
            .default_task_settings
            .tools_settings
            .clone()
            .unwrap_or_default();
        tools.ai_options = opts;
        cfg.default_task_settings.tools_settings = Some(tools);
    });
}

fn to_ai_provider(p: AIProvider) -> ai::Provider {
    match p {
        AIProvider::OpenAI => ai::Provider::OpenAI,
        AIProvider::Gemini => ai::Provider::Gemini,
        AIProvider::OpenRouter => ai::Provider::OpenRouter,
        AIProvider::OpenAILegacy => ai::Provider::OpenAILegacy,
    }
}

fn to_ai_settings(o: &AIOptions) -> ai::Settings {
    ai::Settings {
        provider: Some(to_ai_provider(o.provider)),
        openai_api_key: o.openai_api_key.clone(),
        openai_model: o.openai_model.clone(),
        openai_custom_url: o.openai_custom_url.clone(),
        openai_reasoning_effort: o.openai_reasoning_effort.clone(),
        openai_verbosity: o.openai_verbosity.clone(),
        gemini_api_key: o.gemini_api_key.clone(),
        gemini_model: o.gemini_model.clone(),
        openrouter_api_key: o.openrouter_api_key.clone(),
        openrouter_model: o.openrouter_model.clone(),
    }
}

fn send_ai_request(request: &ai::Request) -> anyhow::Result<sharex_uploaders::http::ResponseInfo> {
    use sharex_uploaders::http::{Body, Method};
    let job = sharex_uploaders::Job {
        proxy: job_proxy(),
        ..Default::default()
    };
    let timeout = Some(Duration::from_secs(100));
    match &request.body {
        Some(json) => {
            let body = Body::Bytes(
                json.clone().into_bytes(),
                Some("application/json; charset=utf-8".into()),
            );
            sharex_uploaders::http::send_with_timeout(
                &job,
                Method::Post,
                &request.url,
                &request.headers,
                body,
                timeout,
            )
        }
        None => sharex_uploaders::http::send_with_timeout(
            &job,
            Method::Get,
            &request.url,
            &request.headers,
            Body::None,
            timeout,
        ),
    }
}

fn provider_label(p: AIProvider) -> &'static str {
    match p {
        AIProvider::OpenAI => tr(tl::LocalizedDisplayConverter_OpenAI),
        AIProvider::Gemini => tr(tl::LocalizedDisplayConverter_Gemini),
        AIProvider::OpenRouter => tr(tl::LocalizedDisplayConverter_OpenRouter),
        AIProvider::OpenAILegacy => tr(tl::LocalizedDisplayConverter_OpenAI_legacy),
    }
}

fn level_label(level: &str) -> &'static str {
    match level {
        "minimal" => tr(tl::LocalizedDisplayConverter_Minimal),
        "low" => tr(tl::LocalizedDisplayConverter_Low),
        "medium" => tr(tl::LocalizedDisplayConverter_Medium),
        "high" => tr(tl::LocalizedDisplayConverter_High),
        _ => "",
    }
}

fn missing_key_msg(mk: ai::MissingKey) -> &'static str {
    match mk {
        ai::MissingKey::OpenAI => tr(tl::AnalyzeImageService_Missing_OpenAI_API_key),
        ai::MissingKey::Gemini => tr(tl::AnalyzeImageService_Missing_Gemini_API_key),
        ai::MissingKey::OpenRouter => tr(tl::AnalyzeImageService_Missing_OpenRouter_API_key),
        ai::MissingKey::Provider => tr(tl::AnalyzeImageService_Select_provider_first),
    }
}

pub(crate) fn analyze_image_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let prompt = signal(load_ai_options().input);
    let image_path: Signal<Option<PathBuf>> = signal(None);
    let image_data: Signal<Option<Arc<RgbaImage>>> = signal(None);
    let result_text = signal(String::new());
    let status = signal(String::new());
    let busy = signal(false);

    let presets = [
        tl::AnalyzeImageViewModel_What_is_in_this_image,
        tl::AnalyzeImageViewModel_Thoroughly_describe_this_image,
        tl::AnalyzeImageViewModel_Transcribe_image_text,
        tl::AnalyzeImageViewModel_Translate_text_into_English,
    ];

    let load_file = move |path: PathBuf| match image::open(&path) {
        Ok(img) => {
            image_path.set(Some(path));
            image_data.set(Some(Arc::new(img.to_rgba8())));
            status.set(String::new());
        }
        Err(e) => status.set(e.to_string()),
    };

    let run_analyze = move || {
        let Some(img) = image_data.get_untracked() else {
            return;
        };
        let opts = load_ai_options();
        let req_settings = to_ai_settings(&opts);
        if !req_settings.has_api_key() {
            status.set(tr(tl::AnalyzeImageViewModel_Configure_API_key).to_owned());
            return;
        }
        let prov = to_ai_provider(opts.provider);
        let prompt_val = prompt.get_untracked();
        let default_prompt = tr(tl::AnalyzeImageViewModel_What_is_in_this_image).to_owned();
        let path_opt = image_path.get_untracked();
        let auto_copy = opts.auto_copy_result;
        busy.set(true);
        status.set(tr(tl::AnalyzeImageViewModel_Thinking).to_owned());
        let started = Instant::now();
        let job = blocking(move || -> Result<(String, u128), String> {
            let src = if let Some(ref p) = path_opt {
                ai::Source::File(p)
            } else {
                ai::Source::Image(&img)
            };
            let encoded = ai::encoded_image(prov, &src).map_err(|e| e.to_string())?;
            let req =
                ai::analyze_request(prov, &req_settings, &prompt_val, &default_prompt, &encoded);
            let resp = send_ai_request(&req).map_err(|e| e.to_string())?;
            let answer = ai::parse_answer(prov, resp.status, &resp.status_text, &resp.text)
                .map_err(|e| match e {
                    ai::AnswerError::Api(ai::Provider::Gemini, body) => {
                        fmt_one(tl::GeminiProvider_API_error, &body)
                    }
                    ai::AnswerError::Api(ai::Provider::OpenRouter, body) => {
                        fmt_one(tl::OpenRouterProvider_API_error, &body)
                    }
                    other => other.to_string(),
                })?;
            Ok((ai::crlf(&answer), started.elapsed().as_millis()))
        });
        spawn(async move {
            busy.set(false);
            match job.await {
                Ok(Ok((ans, ms))) => {
                    result_text.set(ans.clone());
                    let ms_str = sharex_core::locale::number(ms.min(i64::MAX as u128) as i64);
                    status.set(tr(tl::AnalyzeImageViewModel_Time_ms).replace("{0:N0}", &ms_str));
                    if auto_copy {
                        let _ = copy_text_to_clipboard(ans);
                    }
                }
                Ok(Err(e)) => status.set(e),
                Err(e) => status.set(e.to_string()),
            }
        });
    };

    tool_window(
        "tool-analyze-image",
        tr(tl::AnalyzeImageWindow_ShareX_Analyze_image).to_owned(),
        1000.0,
        650.0,
        820.0,
        560.0,
        hub.analyze_image_open,
        || {},
        move || {
            let _ = hub.analyze_image_rev.get();
            if let Some(p) = hub.analyze_image_initial_file.get_untracked() {
                hub.analyze_image_initial_file.set(None);
                load_file(p);
            }
            if let Some(img) = hub.analyze_image_initial_image.get_untracked() {
                hub.analyze_image_initial_image.set(None);
                image_path.set(None);
                image_data.set(Some(img));
            }

            let mut preset_row = view().flex_row().flex_wrap().gap_1();
            for key in presets {
                preset_row = preset_row.child(tool_btn(
                    t,
                    None,
                    tr(key),
                    ActionVariant::Secondary,
                    || true,
                    move || prompt.set(tr(key).to_owned()),
                ));
            }

            let preview = view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(260.0))
                .rounded(px(4.0))
                .bg(move || t.bg_panel())
                .child(when(
                    move || image_data.with(|i| i.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some(img) = image_data.get() {
                                let src = rgba_to_src(&img);
                                let (ox, oy, dw, dh) =
                                    fit_rect(img.width() as f32, img.height() as f32, 420.0, 260.0);
                                p = p.draw_image_src(
                                    &src,
                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                );
                            }
                            p
                        })
                        .w(px(420.0))
                        .h(px(260.0))
                    },
                ))
                .child(when(
                    move || image_data.with(|i| i.is_none()),
                    move || caption(t, tr(tl::AnalyzeImageWindow_Select_or_drop_an_image)),
                ));

            let img_caption = move || match (image_path.get(), image_data.with(|i| i.is_some())) {
                (Some(p), _) => p.display().to_string(),
                (None, true) => tr(tl::AnalyzeImageViewModel_Captured_region).to_owned(),
                (None, false) => tr(tl::AnalyzeImageWindow_Select_or_drop_an_image).to_owned(),
            };

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_1()
                        .flex_row()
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
                                        .child(panel_heading(t, tr(tl::AnalyzeImageWindow_Image)))
                                        .child(
                                            view()
                                                .flex_row()
                                                .gap_2()
                                                .child(tool_btn(
                                                    t,
                                                    Some(i::CROP),
                                                    tr(tl::AnalyzeImageWindow_Select_region),
                                                    ActionVariant::Secondary,
                                                    || true,
                                                    move || store.open_region_capture(),
                                                ))
                                                .child(tool_btn(
                                                    t,
                                                    Some(i::FOLDER_OPEN),
                                                    tr(tl::AnalyzeImageWindow_Select_image),
                                                    ActionVariant::Secondary,
                                                    || true,
                                                    move || {
                                                        pick_image_file(
                                                            tr(tl::AnalyzeImageWindow_Select_image_dialog).to_owned(),
                                                            load_file,
                                                        );
                                                    },
                                                )),
                                        ),
                                )
                                .child(preview)
                                .child(caption(t, img_caption)),
                        )
                        .child(
                            view()
                                .flex_1()
                                .gap_3()
                                .child(
                                    card(t)
                                        .gap_2()
                                        .child(panel_heading(t, tr(tl::AnalyzeImageWindow_Prompt)))
                                        .child(caption(t, tr(tl::AnalyzeImageWindow_Choose_a_preset_prompt)))
                                        .child(preset_row)
                                        .child(tool_input(
                                            t,
                                            prompt,
                                            tr(tl::AnalyzeImageViewModel_What_is_in_this_image),
                                        )),
                                )
                                .child(
                                    card(t)
                                        .flex_1()
                                        .gap_2()
                                        .child(panel_heading(t, tr(tl::AnalyzeImageWindow_Result)))
                                        .child(
                                            scroll()
                                                .flex_1()
                                                .p_2()
                                                .rounded(px(4.0))
                                                .bg(move || t.bg_panel())
                                                .child(body_text(t, move || result_text.get())),
                                        )
                                        .child(caption(t, move || status.get())),
                                ),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::SETTINGS),
                            tr(tl::AnalyzeImageWindow_Options),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                hub.analyze_image_options_rev.update(|n| *n += 1);
                                hub.analyze_image_options_open.set(true);
                            },
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::COPY),
                                    tr(tl::AnalyzeImageWindow_Copy_all),
                                    ActionVariant::Secondary,
                                    move || !result_text.with(|r| r.is_empty()),
                                    move || {
                                        let _ = copy_text_to_clipboard(result_text.get_untracked());
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::ROBOT),
                                    tr(tl::AnalyzeImageWindow_Analyze_image),
                                    ActionVariant::Primary,
                                    move || !busy.get() && image_data.with(|i| i.is_some()),
                                    run_analyze,
                                )),
                        ),
                )
                .into_element()
        },
    )
}

pub(crate) fn analyze_image_options_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let opts = signal(load_ai_options());
    let models: Signal<Vec<String>> = signal(Vec::new());
    let status = signal(String::new());
    let busy = signal(false);

    let test_connection = move || {
        let req_settings = to_ai_settings(&opts.get_untracked());
        match ai::models_request(&req_settings) {
            Err(mk) => status.set(missing_key_msg(mk).to_owned()),
            Ok(req) => {
                busy.set(true);
                status.set(tr(tl::AnalyzeImageOptionsViewModel_Testing).to_owned());
                let job = blocking(move || send_ai_request(&req));
                spawn(async move {
                    busy.set(false);
                    match job.await {
                        Ok(Ok(resp)) if (200..300).contains(&resp.status) => {
                            status.set(tr(tl::AnalyzeImageService_Connection_OK).to_owned());
                        }
                        Ok(Ok(resp)) => {
                            status.set(ai::connection_failure(
                                resp.status,
                                &resp.status_text,
                                &resp.text,
                            ));
                        }
                        Ok(Err(e)) => status.set(e.to_string()),
                        Err(e) => status.set(e.to_string()),
                    }
                });
            }
        }
    };

    let load_models = move || {
        let req_settings = to_ai_settings(&opts.get_untracked());
        match ai::models_request(&req_settings) {
            Err(mk) => status.set(missing_key_msg(mk).to_owned()),
            Ok(req) => {
                busy.set(true);
                status.set(tr(tl::AnalyzeImageOptionsViewModel_Loading_models).to_owned());
                let job = blocking(move || -> Result<Vec<String>, String> {
                    let resp = send_ai_request(&req).map_err(|e| e.to_string())?;
                    if !(200..300).contains(&resp.status) {
                        return Err(ai::connection_failure(
                            resp.status,
                            &resp.status_text,
                            &resp.text,
                        ));
                    }
                    ai::parse_models(&resp.text).map_err(|e| e.to_string())
                });
                spawn(async move {
                    busy.set(false);
                    match job.await {
                        Ok(Ok(list)) if list.is_empty() => {
                            models.set(Vec::new());
                            status.set(
                                tr(tl::AnalyzeImageOptionsViewModel_No_models_found).to_owned(),
                            );
                        }
                        Ok(Ok(list)) => {
                            let count = list.len();
                            models.set(list);
                            status.set(fmt_one(
                                tl::AnalyzeImageOptionsViewModel_Models_loaded,
                                &count.to_string(),
                            ));
                        }
                        Ok(Err(e)) => status.set(e),
                        Err(e) => status.set(e.to_string()),
                    }
                });
            }
        }
    };

    tool_window(
        "tool-analyze-image-options",
        tr(tl::AnalyzeImageOptionsWindow_ShareX_Analyze_image_options).to_owned(),
        650.0,
        590.0,
        580.0,
        540.0,
        hub.analyze_image_options_open,
        || {},
        move || {
            let _ = hub.analyze_image_options_rev.get();
            let all_providers = [
                AIProvider::OpenAI,
                AIProvider::Gemini,
                AIProvider::OpenRouter,
                AIProvider::OpenAILegacy,
            ];
            let mut prov_row = view().flex_row().flex_wrap().gap_2();
            for p in all_providers {
                prov_row = prov_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        let lbl = provider_label(p);
                        if opts.with(|o| o.provider == p) {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.to_owned()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || opts.update(|o| o.provider = p),
                ));
            }

            let cur_provider = opts.with(|o| o.provider);
            let prov_heading = match cur_provider {
                AIProvider::OpenAI | AIProvider::OpenAILegacy => {
                    tr(tl::AnalyzeImageOptionsWindow_OpenAI)
                }
                AIProvider::Gemini => tr(tl::AnalyzeImageOptionsWindow_Google_Gemini),
                AIProvider::OpenRouter => tr(tl::AnalyzeImageOptionsWindow_OpenRouter),
            };
            let current_model_str = match cur_provider {
                AIProvider::OpenAI | AIProvider::OpenAILegacy => {
                    opts.with(|o| o.openai_model.clone())
                }
                AIProvider::Gemini => opts.with(|o| o.gemini_model.clone()),
                AIProvider::OpenRouter => opts.with(|o| o.openrouter_model.clone()),
            };
            let mut model_choices = models.get();
            if model_choices.is_empty() {
                model_choices =
                    ai::suggested_models(to_ai_provider(cur_provider), &current_model_str);
            }
            let mut model_chips = view().flex_row().flex_wrap().gap_1();
            for m_name in model_choices.into_iter().take(12) {
                let name_set = m_name.clone();
                let name_lbl = m_name.clone();
                model_chips = model_chips.child(tool_btn(
                    t,
                    None,
                    name_lbl,
                    ActionVariant::Ghost,
                    || true,
                    move || {
                        let n = name_set.clone();
                        opts.update(|o| match o.provider {
                            AIProvider::OpenAI | AIProvider::OpenAILegacy => o.openai_model = n,
                            AIProvider::Gemini => o.gemini_model = n,
                            AIProvider::OpenRouter => o.openrouter_model = n,
                        });
                    },
                ));
            }

            // Ensure all three provider headings are statically referenced for l10n coverage.
            let _ = (
                tl::AnalyzeImageOptionsWindow_OpenAI,
                tl::AnalyzeImageOptionsWindow_Google_Gemini,
                tl::AnalyzeImageOptionsWindow_OpenRouter,
            );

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
                                    .child(panel_heading(t, tr(tl::AnalyzeImageOptionsWindow_Provider)))
                                    .child(prov_row),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(panel_heading(t, prov_heading))
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .gap_2()
                                                    .child(tool_btn(
                                                        t,
                                                        Some(i::EXTERNAL_LINK),
                                                        tr(tl::AnalyzeImageOptionsWindow_Get_API_key),
                                                        ActionVariant::Ghost,
                                                        || true,
                                                        move || {
                                                            let url = ai::api_key_page(to_ai_provider(opts.with_untracked(|o| o.provider)));
                                                            sharex_core::shell::open_url(url);
                                                        },
                                                    ))
                                                    .child(tool_btn(
                                                        t,
                                                        None,
                                                        tr(tl::AnalyzeImageOptionsWindow_API_key_page),
                                                        ActionVariant::Secondary,
                                                        || true,
                                                        move || {
                                                            let url = ai::api_key_page(to_ai_provider(opts.with_untracked(|o| o.provider)));
                                                            sharex_core::shell::open_url(url);
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(caption(t, tr(tl::AnalyzeImageOptionsWindow_API_key)))
                                    .child(tool_input_fn(
                                        t,
                                        move || opts.with(|o| match o.provider {
                                            AIProvider::OpenAI | AIProvider::OpenAILegacy => o.openai_api_key.clone(),
                                            AIProvider::Gemini => o.gemini_api_key.clone(),
                                            AIProvider::OpenRouter => o.openrouter_api_key.clone(),
                                        }),
                                        move |v| {
                                            let s = v.to_owned();
                                            opts.update(|o| match o.provider {
                                                AIProvider::OpenAI | AIProvider::OpenAILegacy => o.openai_api_key = s,
                                                AIProvider::Gemini => o.gemini_api_key = s,
                                                AIProvider::OpenRouter => o.openrouter_api_key = s,
                                            });
                                        },
                                        tr(tl::AnalyzeImageOptionsWindow_API_key),
                                        || false,
                                    ))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(caption(t, tr(tl::AnalyzeImageOptionsWindow_Model)))
                                            .child(tool_btn(
                                                t,
                                                Some(i::REFRESH),
                                                tr(tl::AnalyzeImageOptionsWindow_Load_models),
                                                ActionVariant::Secondary,
                                                move || !busy.get(),
                                                load_models,
                                            )),
                                    )
                                    .child(tool_input_fn(
                                        t,
                                        move || opts.with(|o| match o.provider {
                                            AIProvider::OpenAI | AIProvider::OpenAILegacy => o.openai_model.clone(),
                                            AIProvider::Gemini => o.gemini_model.clone(),
                                            AIProvider::OpenRouter => o.openrouter_model.clone(),
                                        }),
                                        move |v| {
                                            let s = v.to_owned();
                                            opts.update(|o| match o.provider {
                                                AIProvider::OpenAI | AIProvider::OpenAILegacy => o.openai_model = s,
                                                AIProvider::Gemini => o.gemini_model = s,
                                                AIProvider::OpenRouter => o.openrouter_model = s,
                                            });
                                        },
                                        tr(tl::AnalyzeImageOptionsWindow_Model),
                                        || false,
                                    ))
                                    .child(model_chips)
                                    .child(when(
                                        move || matches!(opts.with(|o| o.provider), AIProvider::OpenAI | AIProvider::OpenAILegacy),
                                        move || {
                                            let mut reasoning_row = view().flex_row().gap_1();
                                            for lvl in ai::REASONING_EFFORTS {
                                                reasoning_row = reasoning_row.child(tool_btn(
                                                    t,
                                                    None,
                                                    move || {
                                                        let lbl = level_label(lvl);
                                                        if opts.with(|o| o.openai_reasoning_effort.eq_ignore_ascii_case(lvl)) {
                                                            format!("\u{2713} {lbl}")
                                                        } else {
                                                            lbl.to_owned()
                                                        }
                                                    },
                                                    ActionVariant::Secondary,
                                                    || true,
                                                    move || opts.update(|o| o.openai_reasoning_effort = lvl.to_owned()),
                                                ));
                                            }
                                            let mut verbosity_row = view().flex_row().gap_1();
                                            for lvl in ai::VERBOSITY_LEVELS {
                                                verbosity_row = verbosity_row.child(tool_btn(
                                                    t,
                                                    None,
                                                    move || {
                                                        let lbl = level_label(lvl);
                                                        if opts.with(|o| o.openai_verbosity.eq_ignore_ascii_case(lvl)) {
                                                            format!("\u{2713} {lbl}")
                                                        } else {
                                                            lbl.to_owned()
                                                        }
                                                    },
                                                    ActionVariant::Secondary,
                                                    || true,
                                                    move || opts.update(|o| o.openai_verbosity = lvl.to_owned()),
                                                ));
                                            }
                                            view()
                                                .gap_2()
                                                .child(caption(t, tr(tl::AnalyzeImageOptionsWindow_Custom_base_URL)))
                                                .child(tool_input_fn(
                                                    t,
                                                    move || opts.with(|o| o.openai_custom_url.clone()),
                                                    move |v| opts.update(|o| o.openai_custom_url = v.to_owned()),
                                                    tr(tl::AnalyzeImageOptionsWindow_https_api_openai_com),
                                                    || false,
                                                ))
                                                .child(caption(t, tr(tl::AnalyzeImageOptionsWindow_Reasoning)))
                                                .child(reasoning_row)
                                                .child(caption(t, tr(tl::AnalyzeImageOptionsWindow_Verbosity)))
                                                .child(verbosity_row)
                                        },
                                    )),
                            )
                            .child(
                                card(t)
                                    .gap_2()
                                    .child(panel_heading(t, tr(tl::AnalyzeImageOptionsWindow_Behavior)))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::AnalyzeImageOptionsWindow_Capture_a_region_when_opened_without_an_image),
                                        move || opts.with(|o| o.auto_start_region),
                                        move |v| opts.update(|o| o.auto_start_region = v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::AnalyzeImageOptionsWindow_Analyze_automatically_when_opened),
                                        move || opts.with(|o| o.auto_start_analyze),
                                        move |v| opts.update(|o| o.auto_start_analyze = v),
                                    ))
                                    .child(tool_checkbox(
                                        t,
                                        tr(tl::AnalyzeImageOptionsWindow_Copy_result_automatically),
                                        move || opts.with(|o| o.auto_copy_result),
                                        move |v| opts.update(|o| o.auto_copy_result = v),
                                    )),
                            ),
                    ),
                )
                .child(caption(t, move || status.get()))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::ACTIVITY),
                            tr(tl::AnalyzeImageOptionsWindow_Test_connection),
                            ActionVariant::Secondary,
                            move || !busy.get(),
                            test_connection,
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::AnalyzeImageOptionsWindow_Cancel),
                                    ActionVariant::Secondary,
                                    || true,
                                    move || hub.analyze_image_options_open.set(false),
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::SAVE),
                                    tr(tl::AnalyzeImageOptionsWindow_Save),
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        save_ai_options(opts.get_untracked());
                                        hub.analyze_image_options_open.set(false);
                                    },
                                )),
                        ),
                )
                .into_element()
        },
    )
}
