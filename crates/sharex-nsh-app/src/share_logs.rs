//! "Share logs" diagnostics submission window and HTTP client for ShareX-Canary.
//!
//! Mirrors XerahS's ShareLogsDialog + DiagnosticsClient: scrubs logs locally,
//! lets the user choose a 24h / 7d window, add an optional note, inspect or save
//! the exact JSON payload, send gzip-compressed JSON to the ShareX-Canary Neon
//! diagnostics ingest function, copy the report ID, or delete the last report.

use std::path::PathBuf;
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use nsh_base::{button, input};
use nsh_core::{
    desktop::{WindowAttributes, WindowPosition},
    element::{AnyElement, desktop::window as app_window},
    file_dialog::FileFilter,
    geometry::{px, size},
    prelude::*,
};
use sharex_core::diagnostics::{
    BuildReportInput, DiagnosticsInstallStatus, DiagnosticsReportPayload, DiagnosticsState,
    DiagnosticsStateStore, DiagnosticsSubmitResult, DiagnosticsWindow, DisplayInfo,
    PreparedDiagnosticsReport, SentDiagnosticsReport, build_preview, build_report, collect_ffmpeg,
    compress_payload, resolve_endpoint, scrub_comment,
};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, card, choice_chip};
use sharex_uploaders::http::{Body, Method, ResponseInfo, send_with_timeout};
use uuid::Uuid;

use crate::{
    file_dialog_compat::{SaveDialog, pick_save_path},
    flow_capture_upload::{danger_color, flow_action_button},
    store::AppStore,
    store_settings::{config_dir, headless, network_job},
};

// =============================================================================
// HTTP client
// =============================================================================

#[derive(Clone, Debug)]
pub struct DiagnosticsClient {
    endpoint: String,
}

impl DiagnosticsClient {
    pub fn new(endpoint: Option<String>) -> Self {
        Self {
            endpoint: endpoint
                .map(|e| format!("{}/", e.trim_end_matches('/')))
                .unwrap_or_else(resolve_endpoint),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Sends a request through the proxy from the settings, as every other request the app sends.
    fn send(method: Method, url: &str, headers: &[(&str, &str)], body: Body, seconds: u64) -> Result<ResponseInfo, String> {
        let headers: Vec<(String, String)> = headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        send_with_timeout(&network_job(), method, url, &headers, body, Some(Duration::from_secs(seconds)))
            .map_err(|e| format!("Could not reach the diagnostics server: {e}"))
    }

    pub fn get_status(&self, install_id: Uuid) -> Result<DiagnosticsInstallStatus, String> {
        let url = format!("{}v1/installs/{install_id}/status", self.endpoint);
        let response = Self::send(Method::Get, &url, &[], Body::None, 15)?;
        if !response.is_success() {
            return Err(extract_error_message(response.status, &response.text));
        }
        serde_json::from_str(&response.text)
            .map_err(|e| format!("Invalid status response from server: {e}"))
    }

    pub fn submit(&self, gzip_json: &[u8]) -> Result<DiagnosticsSubmitResult, String> {
        let url = format!("{}v1/reports", self.endpoint);
        let body = Body::Bytes(gzip_json.to_vec(), Some("application/json".to_owned()));
        let response = Self::send(Method::Post, &url, &[("Content-Encoding", "gzip")], body, 120)?;
        if !response.is_success() {
            return Err(extract_error_message(response.status, &response.text));
        }
        serde_json::from_str(&response.text)
            .map_err(|e| format!("Invalid submit response from server: {e}"))
    }

    pub fn delete(&self, report_id: Uuid, delete_token: &str) -> Result<bool, String> {
        let url = format!("{}v1/reports/{report_id}", self.endpoint);
        let response = Self::send(Method::Delete, &url, &[("X-Delete-Token", delete_token)], Body::None, 30)?;
        if response.status == 404 {
            return Ok(false);
        }
        if !response.is_success() {
            return Err(extract_error_message(response.status, &response.text));
        }
        Ok(true)
    }
}

fn extract_error_message(status: u16, body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        && !msg.trim().is_empty()
    {
        return msg.to_owned();
    }
    format!("The diagnostics server returned HTTP {status}.")
}

// =============================================================================
// Formatting & local state helpers
// =============================================================================

fn fmt1(template: &str, a: &str) -> String {
    template.replace("{0}", a)
}

fn format_local_time(dt: NaiveDateTime) -> String {
    dt.format("%-d %b %H:%M").to_string()
}

fn format_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        let kb = ((bytes as f64) / 1024.0).round().max(1.0) as usize;
        format!("{kb} KB")
    }
}

fn describe_report(report: &PreparedDiagnosticsReport) -> String {
    if !report.has_new_entries() {
        return tr(m::ShareLogsWindow_NoEntries).to_owned();
    }
    let range = match (report.first_entry, report.last_entry) {
        (Some(first), Some(last)) => {
            format!("{} - {}", format_local_time(first), format_local_time(last))
        }
        _ => String::new(),
    };
    let files = report.payload.logs.len().to_string();
    let lines = report.line_count.to_string();
    let size = format_size(report.log_bytes);
    let crashes = report.abnormal_exit_count();
    if crashes > 0 {
        tr(m::ShareLogsWindow_SummaryWithCrashes)
            .replace("{0}", &files)
            .replace("{1}", &lines)
            .replace("{2}", &size)
            .replace("{3}", &range)
            .replace("{4}", &crashes.to_string())
    } else {
        tr(m::ShareLogsWindow_Summary)
            .replace("{0}", &files)
            .replace("{1}", &lines)
            .replace("{2}", &size)
            .replace("{3}", &range)
    }
}

fn describe_already_sent(report: &PreparedDiagnosticsReport) -> String {
    let Some(until) = report.already_sent_until else {
        return String::new();
    };
    let formatted = format_local_time(until);
    if report.has_new_entries() {
        fmt1(tr(m::ShareLogsWindow_AlreadySentNew), &formatted)
    } else {
        fmt1(tr(m::ShareLogsWindow_AlreadySentNone), &formatted)
    }
}

fn state_store() -> DiagnosticsStateStore {
    let dir = config_dir().unwrap_or_else(sharex_core::paths::default_personal_folder);
    DiagnosticsStateStore::for_personal_folder(&dir, headless())
}

fn logs_folder() -> Option<PathBuf> {
    config_dir()
        .map(|d| d.join("Logs"))
        .or_else(|| Some(sharex_core::paths::default_personal_folder().join("Logs")))
}

fn collect_displays_for_report() -> Vec<DisplayInfo> {
    if headless() {
        return Vec::new();
    }
    let diag = crate::debug_menu::collect_display_diagnostics(false);
    diag.monitors
        .into_iter()
        .enumerate()
        .take(32)
        .map(|(idx, mon)| DisplayInfo {
            ordinal: idx as u32,
            device_name: (!mon.name.is_empty() && mon.name.len() <= 64).then_some(mon.name),
            is_primary: Some(mon.primary),
            x: Some(mon.bounds.x),
            y: Some(mon.bounds.y),
            width: mon.bounds.width.max(1),
            height: mon.bounds.height.max(1),
            scale: Some((f64::from(mon.scale_percent) / 100.0).clamp(0.1, 10.0)),
            rotation: None,
            refresh_hz: None,
            bits_per_pixel: None,
            is_hdr: None,
        })
        .collect()
}

fn collect_ffmpeg_for_report() -> sharex_core::diagnostics::FfmpegInfo {
    if headless() {
        return sharex_core::diagnostics::FfmpegInfo::default();
    }
    let path = crate::tool_video_tools::resolved_ffmpeg_path();
    let app_dir = sharex_core::paths::application_folder();
    let bundled = path.starts_with(&app_dir);
    let existing = path.is_file().then_some(path.as_path());
    collect_ffmpeg(existing, bundled)
}

// =============================================================================
// Window entry point & NSH UI
// =============================================================================

fn reactive_action_button(
    t: sharex_nsh_ui::ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    variant: ActionVariant,
    enabled: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    button()
        .disabled(move || !enabled())
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || match variant {
            ActionVariant::Primary => t.accent(),
            ActionVariant::Secondary => t.control_bg(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .border_1()
        .border_color(move || match variant {
            ActionVariant::Primary => t.accent_border(),
            ActionVariant::Secondary => t.control_border(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(match variant {
                    ActionVariant::Primary => FontWeight::SEMIBOLD,
                    _ => FontWeight::MEDIUM,
                })
                .text_color(move || match variant {
                    ActionVariant::Primary => Hsla::white(),
                    _ => t.text(),
                }),
        )
        .into_element()
}

pub fn open_share_logs_window(store: AppStore) {
    store.active_flyout.set(None);
    let q = store.quick;
    let rev = q.share_logs_rev.get_untracked().wrapping_add(1);
    q.share_logs_rev.set(rev);
    q.share_logs_open.set(true);
}

pub fn share_logs_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let q = store.quick;
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(640.0), px(520.0))));

    app_window()
        .id("share-logs")
        .title(move || {
            let _ = store.theme.language.get();
            tr(m::ShareLogsWindow_Title)
        })
        .default_size(size(px(720.0), px(700.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || q.share_logs_open.get())
        .on_close_press(move |_| {
            q.share_logs_open.set(false);
        })
        .content(move || {
            let _ = q.share_logs_rev.get();
            let _ = store.theme.language.get();

            let window_choice = signal(DiagnosticsWindow::Past24Hours);
            let is_preparing = signal(true);
            let is_busy = signal(false);
            let show_preview = signal(false);
            let summary_text = signal(tr(m::ShareLogsWindow_Collecting).to_owned());
            let already_sent_text = signal(String::new());
            let preview_text = signal(String::new());
            let comment = signal(String::new());
            let status_text = signal(String::new());
            let status_is_error = signal(false);
            let has_new_entries = signal(false);
            let prepare_version = signal(0u64);

            let initial_state = state_store().load();
            let initial_sent_id = initial_state
                .sent_reports
                .last()
                .map(|r| r.report_id.to_string());
            let diag_state = stored(std::cell::RefCell::new(initial_state));
            let prepared_slot =
                stored(std::cell::RefCell::new(None::<PreparedDiagnosticsReport>));
            let sent_report_id = signal(initial_sent_id);

            let trigger_prepare = move |win: DiagnosticsWindow, state_snapshot: DiagnosticsState| {
                let ver = prepare_version.get_untracked().wrapping_add(1);
                prepare_version.set(ver);
                is_preparing.set(true);
                summary_text.set(tr(m::ShareLogsWindow_Collecting).to_owned());

                let displays = collect_displays_for_report();
                let logs_dir = logs_folder();
                let mem_log = sharex_core::debug_log::get().text().to_owned();
                let (tx, rx) = async_channel::bounded::<(PreparedDiagnosticsReport, String)>(1);
                std::thread::spawn(move || {
                    let ffmpeg = collect_ffmpeg_for_report();
                    let report = build_report(
                        win,
                        &state_snapshot,
                        BuildReportInput {
                            app_version: env!("CARGO_PKG_VERSION").to_owned(),
                            logs_folder: logs_dir,
                            in_memory_log: Some(mem_log),
                            displays,
                            ffmpeg: Some(ffmpeg),
                            ..Default::default()
                        },
                    );
                    let preview = build_preview(&report, 400);
                    let _ = tx.send_blocking((report, preview));
                });

                spawn(async move {
                    if let Ok((report, preview)) = rx.recv().await {
                        if prepare_version.get_untracked() != ver {
                            return;
                        }
                        has_new_entries.set(report.has_new_entries());
                        summary_text.set(describe_report(&report));
                        already_sent_text.set(describe_already_sent(&report));
                        preview_text.set(preview);
                        prepared_slot.with(|c| *c.borrow_mut() = Some(report));
                        is_preparing.set(false);
                    }
                });
            };

            // Initial load: check server install status (when not headless), then prepare report.
            {
                let state_now = diag_state.with(|c| c.borrow().clone());
                let win = window_choice.get_untracked();
                if headless() {
                    trigger_prepare(win, state_now);
                } else {
                    let install_id = state_now.install_id;
                    let (tx, rx) =
                        async_channel::bounded::<Result<DiagnosticsInstallStatus, String>>(1);
                    std::thread::spawn(move || {
                        let client = DiagnosticsClient::new(None);
                        let _ = tx.send_blocking(client.get_status(install_id));
                    });
                    spawn(async move {
                        let mut st = diag_state.with(|c| c.borrow().clone());
                        if let Ok(Ok(remote)) = rx.recv().await
                            && remote.last_log_at != st.last_log_at
                        {
                            st.last_log_at = remote.last_log_at;
                            state_store().save(&st);
                            diag_state.with(|c| *c.borrow_mut() = st.clone());
                        }
                        trigger_prepare(window_choice.get_untracked(), st);
                    });
                }
            }

            nsh_core::element::on_key("escape", move |_| {
                q.share_logs_open.set(false);
            });

            let header = view()
                .gap(px(4.0))
                .child(
                    text(tr(m::ShareLogsWindow_Heading))
                        .text_size(px(20.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text()),
                )
                .child(
                    text(tr(m::ShareLogsWindow_Subtitle))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                );

            let bullet = |key: sharex_l10n::Key| {
                text(format!("• {}", tr(key)))
                    .text_size(px(12.0))
                    .text_color(move || t.text())
            };

            let disclosure_card = card(t)
                .gap(px(6.0))
                .child(
                    text(tr(m::ShareLogsWindow_WhatWillBeShared))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text()),
                )
                .child(bullet(m::ShareLogsWindow_SharedLogs))
                .child(bullet(m::ShareLogsWindow_SharedApp))
                .child(bullet(m::ShareLogsWindow_SharedSystem))
                .child(bullet(m::ShareLogsWindow_SharedHardware))
                .child(bullet(m::ShareLogsWindow_SharedMonitors))
                .child(bullet(m::ShareLogsWindow_SharedRecording))
                .child(bullet(m::ShareLogsWindow_SharedInstallId))
                .child(
                    text(tr(m::ShareLogsWindow_NeverShared))
                        .pt(px(6.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text()),
                )
                .child(
                    text(tr(m::ShareLogsWindow_NeverSharedBody))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                );

            let range_card = card(t)
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text(tr(m::ShareLogsWindow_HistoryRange))
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(6.0))
                                .child(choice_chip(
                                    t,
                                    tr(m::ShareLogsWindow_Past24Hours),
                                    move || window_choice.get() == DiagnosticsWindow::Past24Hours,
                                    move || {
                                        if window_choice.get_untracked()
                                            != DiagnosticsWindow::Past24Hours
                                        {
                                            window_choice.set(DiagnosticsWindow::Past24Hours);
                                            let st = diag_state.with(|c| c.borrow().clone());
                                            trigger_prepare(DiagnosticsWindow::Past24Hours, st);
                                        }
                                    },
                                ))
                                .child(choice_chip(
                                    t,
                                    tr(m::ShareLogsWindow_PastWeek),
                                    move || window_choice.get() == DiagnosticsWindow::PastWeek,
                                    move || {
                                        if window_choice.get_untracked()
                                            != DiagnosticsWindow::PastWeek
                                        {
                                            window_choice.set(DiagnosticsWindow::PastWeek);
                                            let st = diag_state.with(|c| c.borrow().clone());
                                            trigger_prepare(DiagnosticsWindow::PastWeek, st);
                                        }
                                    },
                                )),
                        ),
                )
                .child(
                    text(move || summary_text.get())
                        .text_size(px(12.0))
                        .text_color(move || t.text()),
                )
                .child(when(
                    move || !already_sent_text.with(String::is_empty),
                    move || {
                        text(move || already_sent_text.get())
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary())
                    },
                ));

            let comment_section = view()
                .gap(px(6.0))
                .child(
                    text(tr(m::ShareLogsWindow_CommentLabel))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text()),
                )
                .child(
                    input()
                        .test_id("share-logs-comment")
                        .multiline(true)
                        .placeholder(tr(m::ShareLogsWindow_CommentPlaceholder))
                        .value(move || comment.get())
                        .on_change(move |val: &str| {
                            let capped: String = val.chars().take(2000).collect();
                            comment.set(capped);
                        })
                        .h(px(76.0))
                        .p_2()
                        .rounded(px(6.0))
                        .bg(move || t.control_bg())
                        .border_1()
                        .border_color(move || t.control_border())
                        .text_color(move || t.text()),
                );

            let preview_section = card(t)
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(flow_action_button(
                            t,
                            move || {
                                SharedString::from(if show_preview.get() {
                                    tr(m::ShareLogsWindow_HidePayload)
                                } else {
                                    tr(m::ShareLogsWindow_ReviewPayload)
                                })
                            },
                            ActionVariant::Secondary,
                            true,
                            move || show_preview.update(|v| *v = !*v),
                        ))
                        .child(when(
                            move || has_new_entries.get(),
                            move || {
                                flow_action_button(
                                    t,
                                    tr(m::ShareLogsWindow_SaveCopy),
                                    ActionVariant::Secondary,
                                    true,
                                    move || {
                                        let Some(prepared) =
                                            prepared_slot.with(|c| c.borrow().clone())
                                        else {
                                            return;
                                        };
                                        let note = comment.get_untracked();
                                        let suggested = format!(
                                            "ShareX-Canary-diagnostics-{}.json",
                                            Local::now().format("%Y%m%d-%H%M")
                                        );
                                        let dialog = SaveDialog::new()
                                            .title(tr(m::ShareLogsWindow_SaveCopyTitle))
                                            .file_name(suggested)
                                            .filter(FileFilter::new("JSON", ["json"]));
                                        spawn(async move {
                                            if let Ok(Some(path)) = pick_save_path(dialog).await {
                                                let mut payload = prepared.payload;
                                                payload.comment = scrub_comment(Some(&note));
                                                match serde_json::to_string_pretty(&payload)
                                                    .map_err(|e| e.to_string())
                                                    .and_then(|json| {
                                                        std::fs::write(&path, json)
                                                            .map_err(|e| e.to_string())
                                                    }) {
                                                    Ok(()) => {
                                                        let name = path
                                                            .file_name()
                                                            .map(|n| n.to_string_lossy().into_owned())
                                                            .unwrap_or_default();
                                                        status_is_error.set(false);
                                                        status_text.set(fmt1(
                                                            tr(m::ShareLogsWindow_SavedCopy),
                                                            &name,
                                                        ));
                                                    }
                                                    Err(err) => {
                                                        status_is_error.set(true);
                                                        status_text.set(fmt1(
                                                            tr(m::ShareLogsWindow_SaveCopyFailed),
                                                            &err,
                                                        ));
                                                    }
                                                }
                                            }
                                        });
                                    },
                                )
                            },
                        )),
                )
                .child(when(
                    move || show_preview.get(),
                    move || {
                        scroll().h(px(220.0)).child(
                            input()
                                .test_id("share-logs-preview")
                                .multiline(true)
                                .readonly(true)
                                .value(move || preview_text.get())
                                .flex_1()
                                .p_2()
                                .rounded(px(4.0))
                                .bg(move || t.control_bg())
                                .border_1()
                                .border_color(move || t.control_border())
                                .text_color(move || t.text()),
                        )
                    },
                ));

            let on_send = move || {
                if is_busy.get_untracked() || is_preparing.get_untracked() {
                    return;
                }
                let Some(prepared) = prepared_slot.with(|c| c.borrow().clone()) else {
                    return;
                };
                if !prepared.has_new_entries() {
                    return;
                }
                is_busy.set(true);
                status_is_error.set(false);
                status_text.set(tr(m::ShareLogsWindow_Sending).to_owned());

                let mut payload: DiagnosticsReportPayload = prepared.payload;
                let note = comment.get_untracked();
                payload.comment = scrub_comment(Some(&note));
                let window_end = payload.window.end.clone();

                let (tx, rx) =
                    async_channel::bounded::<Result<DiagnosticsSubmitResult, String>>(1);
                std::thread::spawn(move || {
                    let res = compress_payload(&payload)
                        .map_err(|e| e.to_string())
                        .and_then(|gz| DiagnosticsClient::new(None).submit(&gz));
                    let _ = tx.send_blocking(res);
                });

                spawn(async move {
                    match rx.recv().await {
                        Ok(Ok(result)) => {
                            let mut st = diag_state.with(|c| c.borrow().clone());
                            if !result.duplicate
                                && let Some(token) = result.delete_token.clone()
                            {
                                st.sent_reports.push(SentDiagnosticsReport {
                                    report_id: result.report_id,
                                    delete_token: token,
                                    sent_at: Local::now().to_rfc3339(),
                                    logs_until: window_end.clone(),
                                });
                            }
                            st.last_log_at = result.last_log_at.clone().or(Some(window_end));
                            state_store().save(&st);
                            diag_state.with(|c| *c.borrow_mut() = st.clone());

                            let id_str = result.report_id.to_string();
                            sent_report_id.set(Some(id_str.clone()));
                            status_is_error.set(false);
                            let msg = match result.reason.as_deref() {
                                Some("no_new_entries") => {
                                    fmt1(tr(m::ShareLogsWindow_SentNoNew), &id_str)
                                }
                                Some("same_report") => {
                                    fmt1(tr(m::ShareLogsWindow_SentSameReport), &id_str)
                                }
                                _ if result.deduplicated_before.is_some() => {
                                    fmt1(tr(m::ShareLogsWindow_SentDeduplicated), &id_str)
                                }
                                _ => fmt1(tr(m::ShareLogsWindow_SentSuccess), &id_str),
                            };
                            status_text.set(msg);
                            log::info!(
                                "[Diagnostics] Report {} sent (duplicate={}, reason={})",
                                result.report_id,
                                result.duplicate,
                                result.reason.as_deref().unwrap_or("none")
                            );
                            is_busy.set(false);
                            trigger_prepare(window_choice.get_untracked(), st);
                        }
                        Ok(Err(err)) => {
                            status_is_error.set(true);
                            status_text.set(fmt1(tr(m::ShareLogsWindow_SendFailed), &err));
                            is_busy.set(false);
                        }
                        Err(_) => {
                            is_busy.set(false);
                        }
                    }
                });
            };

            let on_delete_last = move || {
                if is_busy.get_untracked() {
                    return;
                }
                let last = diag_state.with(|c| c.borrow().sent_reports.last().cloned());
                let Some(last) = last else {
                    return;
                };
                is_busy.set(true);
                status_is_error.set(false);
                status_text.set(fmt1(
                    tr(m::ShareLogsWindow_DeletingReport),
                    &last.report_id.to_string(),
                ));

                let install_id = diag_state.with(|c| c.borrow().install_id);
                let (tx, rx) =
                    async_channel::bounded::<Result<(bool, Option<String>), String>>(1);
                std::thread::spawn(move || {
                    let client = DiagnosticsClient::new(None);
                    let res = client.delete(last.report_id, &last.delete_token).map(|deleted| {
                        let remote_last = client
                            .get_status(install_id)
                            .ok()
                            .and_then(|s| s.last_log_at);
                        (deleted, remote_last)
                    });
                    let _ = tx.send_blocking(res);
                });

                spawn(async move {
                    match rx.recv().await {
                        Ok(Ok((deleted, remote_last))) => {
                            let mut st = diag_state.with(|c| c.borrow().clone());
                            st.sent_reports.retain(|r| r.report_id != last.report_id);
                            st.last_log_at = remote_last;
                            state_store().save(&st);
                            diag_state.with(|c| *c.borrow_mut() = st.clone());
                            sent_report_id
                                .set(st.sent_reports.last().map(|r| r.report_id.to_string()));
                            status_is_error.set(false);
                            let id_str = last.report_id.to_string();
                            status_text.set(if deleted {
                                fmt1(tr(m::ShareLogsWindow_DeletedReport), &id_str)
                            } else {
                                fmt1(tr(m::ShareLogsWindow_ReportNotFound), &id_str)
                            });
                            is_busy.set(false);
                            trigger_prepare(window_choice.get_untracked(), st);
                        }
                        Ok(Err(err)) => {
                            status_is_error.set(true);
                            status_text.set(err);
                            is_busy.set(false);
                        }
                        Err(_) => {
                            is_busy.set(false);
                        }
                    }
                });
            };

            let footer = view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(when(
                    move || sent_report_id.with(Option::is_some),
                    move || {
                        flow_action_button(
                            t,
                            tr(m::ShareLogsWindow_CopyReportId),
                            ActionVariant::Secondary,
                            true,
                            move || {
                                if let Some(id) = sent_report_id.get_untracked() {
                                    match crate::tool_windows::copy_text_to_clipboard(id.clone()) {
                                        Ok(()) => {
                                            status_is_error.set(false);
                                            status_text.set(fmt1(
                                                tr(m::ShareLogsWindow_CopiedReportId),
                                                &id,
                                            ));
                                        }
                                        Err(err) => {
                                            status_is_error.set(true);
                                            status_text.set(err);
                                        }
                                    }
                                }
                            },
                        )
                    },
                ))
                .child(when(
                    move || sent_report_id.with(Option::is_some),
                    move || {
                        reactive_action_button(
                            t,
                            tr(m::ShareLogsWindow_DeleteLastReport),
                            ActionVariant::Secondary,
                            move || !is_busy.get(),
                            on_delete_last,
                        )
                    },
                ))
                .child(view().flex_1())
                .child(flow_action_button(
                    t,
                    tr(m::ShareLogsWindow_Close),
                    ActionVariant::Secondary,
                    true,
                    move || q.share_logs_open.set(false),
                ))
                .child(reactive_action_button(
                    t,
                    tr(m::ShareLogsWindow_Send),
                    ActionVariant::Primary,
                    move || !is_busy.get() && !is_preparing.get() && has_new_entries.get(),
                    on_send,
                ));

            view()
                .flex_1()
                .p(px(16.0))
                .gap(px(12.0))
                .bg(move || t.bg_main())
                .text_color(move || t.text())
                .child(header)
                .child(
                    scroll()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(
                            view()
                                .gap(px(12.0))
                                .child(disclosure_card)
                                .child(range_card)
                                .child(comment_section)
                                .child(preview_section),
                        ),
                )
                .child(when(
                    move || !status_text.with(String::is_empty),
                    move || {
                        text(move || status_text.get())
                            .text_size(px(12.0))
                            .text_color(move || {
                                if status_is_error.get() {
                                    danger_color(t)
                                } else {
                                    t.text_secondary()
                                }
                            })
                    },
                ))
                .child(footer)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    /// A fake proxy on loopback: answers each request with the next reply and reports what it received.
    fn fake_proxy(replies: Vec<(&'static str, String)>) -> (u16, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(&stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                let _ = reader.read_exact(&mut sent);
                let _ = tx.send(head.to_ascii_lowercase());
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (port, rx)
    }

    #[test]
    fn share_logs_requests_go_through_the_proxy() {
        let error = r#"{"error":{"message":"made-up failure"}}"#.to_owned();
        let (port, received) = fake_proxy(vec![
            ("500 Internal Server Error", error.clone()),
            ("500 Internal Server Error", error),
            ("404 Not Found", String::new()),
        ]);
        let proxy = sharex_uploaders::http::ProxySettings {
            method: "Manual".into(),
            host: "127.0.0.1".into(),
            port: port.into(),
            ..Default::default()
        };
        crate::store_settings::TEST_PROXY.set(Some(proxy));
        // A documentation address: only the fake proxy can answer for it, and nothing reaches the real server.
        let client = DiagnosticsClient::new(Some("http://192.0.2.1:9".into()));
        let status = client.get_status(Uuid::nil()).map(|_| ());
        let submit = client.submit(b"made-up").map(|_| ());
        let delete = client.delete(Uuid::nil(), "made-up-token");
        crate::store_settings::TEST_PROXY.set(None);

        assert_eq!(status, Err("made-up failure".to_owned()));
        assert_eq!(submit, Err("made-up failure".to_owned()));
        assert_eq!(delete, Ok(false));
        let requests: Vec<String> = received.try_iter().collect();
        assert!(requests[0].starts_with("get http://192.0.2.1:9/v1/installs/"), "{requests:?}");
        assert!(requests[1].starts_with("post http://192.0.2.1:9/v1/reports "), "{requests:?}");
        assert!(requests[1].contains("content-encoding: gzip"), "{requests:?}");
        assert!(requests[2].starts_with("delete http://192.0.2.1:9/v1/reports/"), "{requests:?}");
        assert!(requests[2].contains("x-delete-token: made-up-token"), "{requests:?}");
    }
}
