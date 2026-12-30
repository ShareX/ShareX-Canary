//! Builds a scrubbed diagnostics report from ShareX-Canary's log files and system info,
//! formats a human-readable preview, and gzip-compresses the JSON payload for upload.

use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeZone};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::analyzer::{
    REDACTION_VERSION, SCHEMA_VERSION, analyze, format_timestamp, parse_timestamp, scrub,
};
use super::model::{
    AppInfo, CaptureInfo, DiagnosticsReportPayload, DiagnosticsState, DiagnosticsWindow,
    DisplayInfo, EventInfo, FfmpegInfo, HardwareInfo, OsInfo, SessionInfo, WindowInfo,
};
use super::system_info::{collect_hardware, collect_os};

/// A scrubbed report ready to review and send.
#[derive(Clone, Debug)]
pub struct PreparedDiagnosticsReport {
    pub payload: DiagnosticsReportPayload,
    pub window: DiagnosticsWindow,
    pub source_files: Vec<String>,
    pub first_entry: Option<NaiveDateTime>,
    pub last_entry: Option<NaiveDateTime>,
    /// Entries up to this local time were already sent from this install.
    pub already_sent_until: Option<NaiveDateTime>,
    pub line_count: usize,
    pub log_bytes: usize,
}

impl PreparedDiagnosticsReport {
    pub fn has_new_entries(&self) -> bool {
        !self.payload.logs.is_empty()
    }

    pub fn abnormal_exit_count(&self) -> usize {
        self.payload
            .sessions
            .iter()
            .filter(|s| s.exit_kind == "abnormal")
            .count()
    }
}

/// Optional overrides for [`build_report`].
#[derive(Clone, Debug, Default)]
pub struct BuildReportInput {
    pub app_version: String,
    pub logs_folder: Option<PathBuf>,
    pub in_memory_log: Option<String>,
    pub logs_override: Option<Vec<(String, String)>>,
    pub now_local: Option<DateTime<Local>>,
    pub os: Option<OsInfo>,
    pub hardware: Option<HardwareInfo>,
    pub displays: Vec<DisplayInfo>,
    pub ffmpeg: Option<FfmpegInfo>,
    pub comment: Option<String>,
}

/// Finds `ShareX-Log-yyyy-MM.txt` files in `logs_folder` that overlap `[window_start, now]`.
pub fn find_log_files(
    logs_folder: &Path,
    window_start: DateTime<Local>,
    now: DateTime<Local>,
) -> Vec<PathBuf> {
    if !logs_folder.is_dir() {
        return Vec::new();
    }
    let mut files = Vec::new();
    let mut year = window_start.year();
    let mut month = window_start.month();
    let end_ym = (now.year(), now.month());
    while (year, month) <= end_ym {
        let name = format!("ShareX-Log-{year:04}-{month:02}.txt");
        let path = logs_folder.join(name);
        if path.is_file() {
            files.push(path);
        }
        if month == 12 {
            year += 1;
            month = 1;
        } else {
            month += 1;
        }
    }
    files.sort();
    files
}

/// Names that identify this user or machine and must never leave it.
pub fn local_identifiers() -> Vec<String> {
    let mut out = Vec::new();
    for var in ["USER", "USERNAME", "LOGNAME", "HOSTNAME", "COMPUTERNAME", "USERDOMAIN"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && !out.iter().any(|s: &String| s.eq_ignore_ascii_case(trimmed))
            {
                out.push(trimmed.to_owned());
            }
        }
    }
    if let Ok(host) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = host.trim();
        if !trimmed.is_empty() && !out.iter().any(|s| s.eq_ignore_ascii_case(trimmed)) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

/// The user's optional note, scrubbed like the logs and capped at 2000 characters.
pub fn scrub_comment(comment: Option<&str>) -> Option<String> {
    let trimmed = comment?.trim();
    if trimmed.is_empty() {
        return None;
    }
    let scrubbed = scrub(trimmed, &local_identifiers());
    Some(scrubbed.chars().take(2000).collect())
}

fn local_naive_to_rfc3339(naive: NaiveDateTime, fallback: DateTime<Local>) -> String {
    let dt = Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap_or(fallback);
    dt.to_rfc3339()
}

/// Same install, window, and log content produce the same UUID v5, so resending an identical
/// report is recognized even after the app restarts.
pub fn content_id(
    install_id: Uuid,
    window: DiagnosticsWindow,
    start: Option<&str>,
    end: Option<&str>,
    logs: &str,
) -> Uuid {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        install_id,
        window.wire_kind(),
        start.unwrap_or(""),
        end.unwrap_or(""),
        logs
    ));
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50; // version 5 layout
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    Uuid::from_bytes(bytes)
}

pub fn build_report(
    window: DiagnosticsWindow,
    state: &DiagnosticsState,
    input: BuildReportInput,
) -> PreparedDiagnosticsReport {
    let now = input.now_local.unwrap_or_else(Local::now);
    let window_start = now - window.duration();
    let already_sent_until = state
        .last_log_at_utc()
        .map(|dt| dt.with_timezone(&Local).naive_local());

    let mut source_files = Vec::new();
    let files: Vec<(String, String)> = if let Some(override_logs) = input.logs_override {
        source_files = override_logs.iter().map(|(n, _)| n.clone()).collect();
        override_logs
    } else {
        let mut read = Vec::new();
        if let Some(folder) = input.logs_folder.as_deref() {
            for path in find_log_files(folder, window_start, now) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "ShareX-Log.txt".to_owned());
                match std::fs::read_to_string(&path) {
                    Ok(content) => {
                        source_files.push(name.clone());
                        read.push((name, content));
                    }
                    Err(e) => {
                        log::warn!("[Diagnostics] Skipped unreadable log {name}: {e}");
                    }
                }
            }
        }
        // Sandbox mode or first run without a log file on disk: fall back to the in-memory log.
        if read.is_empty()
            && let Some(mem) = input.in_memory_log.filter(|s| !s.trim().is_empty())
        {
            let name = crate::debug_log::file_name(now);
            source_files.push(name.clone());
            read.push((name, mem));
        }
        read
    };

    let since_str = format_timestamp(window_start.naive_local());
    let after_str = already_sent_until.map(format_timestamp);
    let analyzed = analyze(
        &files,
        Some(&since_str),
        after_str.as_deref(),
        true,
        &local_identifiers(),
    );

    let first_entry = analyzed
        .window_start
        .as_deref()
        .and_then(parse_timestamp);
    let last_entry = analyzed
        .window_end
        .as_deref()
        .and_then(parse_timestamp);

    let logs_text = analyzed
        .logs
        .iter()
        .map(|l| l.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let line_count = analyzed
        .logs
        .iter()
        .map(|l| l.content.lines().count())
        .sum();
    let log_bytes = logs_text.len();

    let version = if input.app_version.is_empty() {
        env!("CARGO_PKG_VERSION").to_owned()
    } else {
        input.app_version
    };
    let build_flavor = if cfg!(debug_assertions) {
        "Debug".to_owned()
    } else {
        "Release".to_owned()
    };

    let mut extra: BTreeMap<String, Value> = BTreeMap::new();
    extra.insert(
        "utcOffsetMinutes".to_owned(),
        json!(now.offset().local_minus_utc() / 60),
    );
    extra.insert("source".to_owned(), json!("app"));
    extra.insert("product".to_owned(), json!("ShareX-Canary"));
    extra.insert("ui".to_owned(), json!("NSH"));

    let win_start_rfc = first_entry
        .map(|n| local_naive_to_rfc3339(n, window_start))
        .unwrap_or_else(|| window_start.to_rfc3339());
    let win_end_rfc = last_entry
        .map(|n| local_naive_to_rfc3339(n, now))
        .unwrap_or_else(|| now.to_rfc3339());

    let sessions = analyzed
        .sessions
        .iter()
        .map(|s| SessionInfo {
            started_at: parse_timestamp(&s.started_at)
                .map(|n| local_naive_to_rfc3339(n, now))
                .unwrap_or_else(|| now.to_rfc3339()),
            ended_at: s
                .ended_at
                .as_deref()
                .and_then(parse_timestamp)
                .map(|n| local_naive_to_rfc3339(n, now)),
            app_version: s.app_version.clone(),
            exit_kind: s.exit_kind.clone(),
            last_component: s.last_component.clone(),
            last_message_template: s.last_message_template.clone(),
        })
        .collect();

    let events = analyzed
        .events
        .iter()
        .map(|e| EventInfo {
            kind: e.kind.clone(),
            component: e.component.clone(),
            exception_type: e.exception_type.clone(),
            message_template: e.message_template.clone(),
            sample_message: e.sample_message.clone(),
            top_frames: e.top_frames.clone(),
            first_at: e
                .first_at
                .as_deref()
                .and_then(parse_timestamp)
                .map(|n| local_naive_to_rfc3339(n, now)),
            last_at: e
                .last_at
                .as_deref()
                .and_then(parse_timestamp)
                .map(|n| local_naive_to_rfc3339(n, now)),
            occurrences: e.occurrences,
        })
        .collect();

    let payload = DiagnosticsReportPayload {
        schema_version: SCHEMA_VERSION,
        redaction_version: REDACTION_VERSION,
        trigger: "manual".to_owned(),
        install_id: state.install_id,
        client_report_id: content_id(
            state.install_id,
            window,
            analyzed.window_start.as_deref(),
            analyzed.window_end.as_deref(),
            &logs_text,
        ),
        comment: scrub_comment(input.comment.as_deref()),
        app: AppInfo {
            version,
            build_flavor,
            dotnet_version: None,
        },
        os: input.os.unwrap_or_else(collect_os),
        capture: CaptureInfo {
            capture_backend: analyzed.capture_backend,
            recording_backend: analyzed.recording_backend,
            ffmpeg: input.ffmpeg.unwrap_or_default(),
        },
        hardware: input.hardware.unwrap_or_else(collect_hardware),
        displays: input.displays,
        window: WindowInfo {
            kind: window.wire_kind().to_owned(),
            start: win_start_rfc,
            end: win_end_rfc,
        },
        sessions,
        events,
        logs: analyzed.logs,
        extra,
    };

    PreparedDiagnosticsReport {
        payload,
        window,
        source_files,
        first_entry,
        last_entry,
        already_sent_until,
        line_count,
        log_bytes,
    }
}

/// Human-readable view of exactly what will be sent: every field, with each log shown up to
/// `max_log_lines` lines.
pub fn build_preview(report: &PreparedDiagnosticsReport, max_log_lines: usize) -> String {
    let mut metadata = report.payload.clone();
    metadata.logs.clear();
    let mut text = String::from("=== Report data ===\n");
    if let Ok(pretty) = serde_json::to_string_pretty(&metadata) {
        text.push_str(&pretty);
        text.push('\n');
    }
    for log in &report.payload.logs {
        let lines: Vec<&str> = log.content.split('\n').collect();
        text.push_str(&format!(
            "\n=== {} ({} lines, scrubbed) ===\n",
            log.file_name,
            lines.len()
        ));
        if lines.len() <= max_log_lines {
            text.push_str(&log.content);
            text.push('\n');
        } else {
            let half = max_log_lines / 2;
            text.push_str(&lines[..half].join("\n"));
            text.push_str(&format!(
                "\n... {} more lines (use Save a copy to see everything) ...\n",
                lines.len() - max_log_lines
            ));
            text.push_str(&lines[lines.len() - half..].join("\n"));
            text.push('\n');
        }
    }
    text
}

/// Gzip-compresses the JSON payload for `POST /v1/reports`.
pub fn compress_payload(payload: &DiagnosticsReportPayload) -> anyhow::Result<Vec<u8>> {
    let json = serde_json::to_vec(payload)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&json)?;
    Ok(encoder.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn build_report_compress_and_preview_round_trip() {
        let state = DiagnosticsState::default();
        let now = Local::now();
        let ts = format_timestamp(now.naive_local());
        let log = format!("{ts} - ShareX starting.\n{ts} - Version: 0.7.0\n{ts} - ERROR: Failed to connect to 192.0.2.5\n");
        let report = build_report(
            DiagnosticsWindow::Past24Hours,
            &state,
            BuildReportInput {
                app_version: "0.7.0".to_owned(),
                logs_override: Some(vec![("ShareX-Log-2026-12.txt".to_owned(), log)]),
                now_local: Some(now),
                comment: Some("Crashed for alice@example.com".to_owned()),
                ..Default::default()
            },
        );
        assert!(report.has_new_entries());
        assert_eq!(report.line_count, 3);
        assert_eq!(
            report.payload.comment.as_deref(),
            Some("Crashed for <email>")
        );
        assert!(report.payload.logs[0].content.contains("<ip>"));

        let preview = build_preview(&report, 400);
        assert!(preview.contains("=== Report data ==="));
        assert!(preview.contains("=== ShareX-Log-2026-12.txt"));

        let gz = compress_payload(&report.payload).unwrap();
        let mut dec = GzDecoder::new(&gz[..]);
        let mut json = String::new();
        dec.read_to_string(&mut json).unwrap();
        let parsed: DiagnosticsReportPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.client_report_id, report.payload.client_report_id);
        assert_eq!(parsed.install_id, state.install_id);
    }

    #[test]
    fn share_logs_omits_legacy_upload_payloads_from_logs_and_events() {
        let now = Local::now();
        let ts = format_timestamp(now.naive_local());
        let log = format!(
            "{ts} - ShareX starting.\r\n\
             {ts} - WARN: File upload failed: Fehlermeldung:\r\n\
             Upload refused.\r\n\r\n\
             Anfrage-URL:\r\nhttps://example.test/fixture-private-path\r\n\r\n\
             Header:\r\nX-Test: fixture-private-header\r\n\r\n\
             Antworttext:\r\n\
             {{\"account\":\"fixture-private-account\",\"access_token\":\"fixture-private-body\"}}\r\n\
             {ts} - fixture-private-timestamped-body\r\n\r\n\
             Stapelüberwachung:\r\nUpload refused.\r\n\
             Caused by: fixture-private-trace\r\n\
             {ts} - WARN: URL shortened failed: fixture-private-first-line\r\n\
             account data: fixture-private-continuation\r\n\
             {ts} - WARN: Text upload failed: Timeout\r\n\
             {ts} - ERROR: Upstream {{\"password\":\"fake secret\\\"still private\",\"state\":\"unavailable\"}} Authorization: Bearer X\r\n\
             {ts} - Finished checking status.\r\n"
        );
        let report = build_report(
            DiagnosticsWindow::Past24Hours,
            &DiagnosticsState::default(),
            BuildReportInput {
                logs_override: Some(vec![("ShareX-Log.txt".to_owned(), log)]),
                now_local: Some(now),
                ..Default::default()
            },
        );
        let payload = serde_json::to_string(&report.payload).unwrap();
        assert!(!payload.contains("fixture-private"), "{payload}");
        assert!(!payload.contains("still private"), "{payload}");
        assert!(!payload.contains("Bearer X"), "{payload}");
        let clean_log = &report.payload.logs[0].content;
        assert!(clean_log.contains("File upload failed: <redacted>"));
        assert!(clean_log.contains("URL shortened failed: <redacted>"));
        assert!(clean_log.contains("Text upload failed: Timeout"));
        assert!(clean_log.contains("Finished checking status."));
        assert!(report.payload.events.iter().any(|event| {
            event.sample_message.as_deref().is_some_and(|sample| {
                sample.contains(r#""password":"<redacted>","state":"unavailable""#)
                    && sample.contains("Authorization: <redacted>")
            })
        }));
        assert!(report.payload.events.iter().any(|event| {
            event.sample_message.as_deref() == Some("File upload failed: <redacted>")
        }));
    }

    #[test]
    fn content_id_is_deterministic_v5_uuid() {
        let id = Uuid::new_v4();
        let a = content_id(id, DiagnosticsWindow::Past24Hours, Some("a"), Some("b"), "log");
        let b = content_id(id, DiagnosticsWindow::Past24Hours, Some("a"), Some("b"), "log");
        let c = content_id(id, DiagnosticsWindow::PastWeek, Some("a"), Some("b"), "log");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.get_version_num(), 5);
    }
}
