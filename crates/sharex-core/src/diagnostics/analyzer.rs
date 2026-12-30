//! Scrubs and analyzes ShareX-Canary log files for shared diagnostics reports.
//! Mirrors `services/diagnostics/function/analysis.ts`.

use chrono::NaiveDateTime;
use regex::{Captures, Regex};
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use super::model::LogFile;

pub const REDACTION_VERSION: u32 = 2;
pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_EVENTS: usize = 500;
pub const MAX_SAMPLE_LENGTH: usize = 500;
pub const MAX_FRAMES: usize = 30;

pub const CLEAN_EXIT_MESSAGE: &str = "ShareX exiting.";
pub const START_MESSAGE: &str = "ShareX starting.";
pub const TIMESTAMP_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.3f";

const EXIT_MARKER_VERSION: (u32, u32, u32) = (0, 7, 0);

const PUBLIC_URL_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "raw.githubusercontent.com",
    "getsharex.com",
];

static WINDOWS_USER_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([A-Za-z]:\\Users\\)[^\\/\r\n"'<>|]+"#).unwrap());
static UNIX_USER_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"/(home|Users|var/home)/[^/\s"'<>]+"#).unwrap());
static ONEDRIVE_ORG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"OneDrive - [^\\/\r\n"]+"#).unwrap());
static EMAIL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}").unwrap());
static URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\b(https?)://([^\s/"'<>?#]+)([^\s"'<>]*)"#).unwrap());
static SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?im)\b((?:(?:authorization|api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|secret|password|passwd|token|cookie|sig|signature)["']?[ \t]*[:=][ \t]*|(?:account(?:[_-]?(?:id|name))?|user[_-]?name)["']?[ \t]*[:=][ \t]*|(?:bearer|authorization|api[_-]?key|access[_-]?token|refresh[_-]?token|client[_-]?secret|secret|password|passwd|token|cookie|sig|signature)[ \t]+))"#,
        r#"(?:(?:bearer|basic)[ \t]+)?((?:\r?\n[ \t]*)?(?:"(?:[^"\\\r\n]|\\[^\r\n])*(?:"|\\?\r?$)|'(?:[^'\\\r\n]|\\[^\r\n])*(?:'|\\?\r?$))|[^\s"',;&{}\[\]<>]+)"#,
    )).unwrap()
});
static IPV4_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:25[0-5]|2[0-4]\d|1?\d?\d)(?:\.(?:25[0-5]|2[0-4]\d|1?\d?\d)){3}").unwrap()
});

static ID_WINDOWS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[A-Za-z]:\\Users\\([^\\/\r\n"'<>|]+)"#).unwrap());
static ID_UNIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"/(?:home|Users|var/home)/([^/\s"'<>]+)"#).unwrap());
static ID_CONFIG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[A-Za-z]+Config-([A-Za-z0-9_.-]+?)\.json\b").unwrap());
static ID_ONEDRIVE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"OneDrive - ([^\\/\r\n"]+)"#).unwrap());
static NOT_IDENTIFYING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(public|default|shared|user|users|home|root|admin|<user>|<machine>|fedora|ubuntu|debian|arch|archlinux|manjaro|endeavouros|nixos|pop-os|mint|linuxmint|opensuse|suse|centos|rocky|alma|gentoo|kali|zorin|elementary|garuda|cachyos|bazzite|steamdeck|localhost|runner|vsts|appveyor|builder|desktop|laptop|computer|windows|linux|macbook|imac|omarchy)$").unwrap()
});

static ENTRY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d{3}) - (.*)$").unwrap());
static UPLOAD_FAILURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:WARN: )?(?:(?:Capture|File|Text|Clipboard text|Clipboard image) upload|URL shared|URL shortened) failed:").unwrap()
});
static TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[([^\]]{1,64})\]\s*(.*)$").unwrap());
static PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][A-Za-z0-9_.]{2,63}):\s+(.*)$").unwrap());

static DISPLAY_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\\\\.\\DISPLAY\d+").unwrap());
static WINDOWS_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[A-Za-z]:\\[^\s"'|,;)\]]+"#).unwrap());
static UNIX_PATH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"/(?:home|Users|usr|tmp|opt|var|run|etc|mnt|media|srv|proc|dev|nix)/[^\s"',;)\]]*"#)
        .unwrap()
});
static GUID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
        .unwrap()
});
static COMPACT_GUID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[0-9a-f]{32}\b").unwrap());
static HEX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b0x[0-9a-fA-F]+\b").unwrap());
static NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d+(?:\.\d+)*\b").unwrap());
static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

static PANIC_HEADER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^thread '([^']+)' panicked(?: at ([^:]+:\d+:\d+))?:(.*)$").unwrap());
static RUST_FRAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\d+:\s+(.+?)\s*$").unwrap());
static ERROR_WORDS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(fail(?:ed|ure|s)?|error|exception|panic(?:ked)?|crash(?:ed)?|unable to|could not|cannot|access violation|timed out)\b").unwrap()
});
static NOT_AN_ERROR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(0 failed|no errors?|without errors?|0 errors?|errors?=0|failed=0)\b")
        .unwrap()
});
static VERSION_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Version:\s*v?(\S+)").unwrap());
static PARSE_VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)\.(\d+)(?:\.(\d+))?").unwrap());
static RECORDING_BACKEND_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Recording backend:\s*(.+)$").unwrap());
static WGC_CAPTURE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)Windows\.Graphics\.Capture|WGC capture succeeded").unwrap());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: String,
    pub message: String,
    pub details: Vec<String>,
    pub file_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    pub started_at: String,
    pub ended_at: Option<String>,
    pub app_version: Option<String>,
    pub exit_kind: String,
    pub last_component: Option<String>,
    pub last_message_template: Option<String>,
    entries: Vec<LogEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventSummary {
    pub kind: String,
    pub component: Option<String>,
    pub exception_type: Option<String>,
    pub message_template: String,
    pub sample_message: Option<String>,
    pub top_frames: Vec<String>,
    pub first_at: Option<String>,
    pub last_at: Option<String>,
    pub occurrences: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalyzedLogs {
    pub entries: Vec<LogEntry>,
    pub sessions: Vec<SessionSummary>,
    pub events: Vec<EventSummary>,
    pub logs: Vec<LogFile>,
    pub window_start: Option<String>,
    pub window_end: Option<String>,
    pub capture_backend: Option<String>,
    pub recording_backend: Option<String>,
}

/// User, machine, and organization names found in log text.
pub fn collect_identifiers(text: &str) -> Vec<String> {
    let mut names = HashSet::new();
    let mut add = |value: &str| {
        let name = value.trim();
        if name.len() < 3 || NOT_IDENTIFYING_RE.is_match(name) {
            return;
        }
        names.insert(name.to_owned());
    };
    for cap in ID_WINDOWS_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            add(m.as_str());
        }
    }
    for cap in ID_UNIX_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            add(m.as_str());
        }
    }
    for cap in ID_CONFIG_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            add(m.as_str());
        }
    }
    for cap in ID_ONEDRIVE_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            add(m.as_str());
        }
    }
    let mut list: Vec<String> = names.into_iter().collect();
    list.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    list
}

/// Removes personal data from log text.
pub fn scrub(text: &str, identifiers: &[String]) -> String {
    let result = SECRET_RE.replace_all(text, |caps: &Captures<'_>| {
        let value = &caps[2];
        let trimmed = value.trim_start();
        let spacing = &value[..value.len() - trimmed.len()];
        let quote = match trimmed.as_bytes().first() {
            Some(b'"') => "\"",
            Some(b'\'') => "'",
            _ => "",
        };
        format!("{}{spacing}{quote}<redacted>{quote}", &caps[1])
    });
    let result = WINDOWS_USER_PATH_RE.replace_all(&result, "${1}<user>");
    let result = UNIX_USER_PATH_RE.replace_all(&result, "/${1}/<user>");
    let result = ONEDRIVE_ORG_RE.replace_all(&result, "OneDrive - <org>");
    let result = EMAIL_RE.replace_all(&result, "<email>");
    let result = URL_RE.replace_all(&result, |caps: &Captures<'_>| {
        let scheme = &caps[1];
        let raw_host = &caps[2];
        let host = raw_host
            .rsplit_once('@')
            .map_or(raw_host, |(_, h)| h)
            .to_ascii_lowercase();
        let rest = &caps[3];
        let bare_host = host.split(':').next().unwrap_or("");
        if PUBLIC_URL_HOSTS
            .iter()
            .any(|h| h.eq_ignore_ascii_case(bare_host))
        {
            let clean_rest = rest.split(['?', '#']).next().unwrap_or("");
            format!("{scheme}://{host}{clean_rest}")
        } else if !rest.is_empty() {
            format!("{scheme}://{host}/<path>")
        } else {
            format!("{scheme}://{host}")
        }
    });
    let mut out = scrub_ipv4(&result);

    for name in identifiers {
        let trimmed = name.trim();
        if trimmed.len() < 3 || NOT_IDENTIFYING_RE.is_match(trimmed) {
            continue;
        }
        out = replace_identifier_ci(&out, trimmed, "<id>");
    }
    out
}

// Older NSH builds logged the entire upload error under these fixed labels.
// Drop the whole multi-line payload before parsing or extracting samples.
// The section headings inside the report were localized.
fn strip_legacy_upload_reports(content: &str) -> String {
    fn line_text(line: &str) -> &str {
        line.trim_start_matches('\u{feff}')
            .trim_end_matches(['\r', '\n'])
    }
    let mut lines = content.split_inclusive('\n').peekable();
    let mut clean = String::new();
    while let Some(line) = lines.next() {
        let Some(record) = ENTRY_RE.captures(line_text(line)) else {
            clean.push_str(line);
            continue;
        };
        let message = entry_message(&record);
        let Some(prefix) = UPLOAD_FAILURE_RE.find(message) else {
            clean.push_str(line);
            continue;
        };
        let Some(first_detail) = lines.next_if(|next| !ENTRY_RE.is_match(line_text(next))) else {
            clean.push_str(line);
            continue;
        };
        clean.push_str(&record[1]);
        clean.push_str(" - ");
        clean.push_str(prefix.as_str());
        clean.push_str(" <redacted>\n");

        // Structured reports start with a heading ending in a colon and repeat
        // their first error line in the trace section. Skip through that repeat
        // so timestamp-looking lines in a response body stay inside the report.
        // If the trace is missing, leave out the rest of this file.
        if message[prefix.end()..].trim().ends_with([':', '：'])
            && !line_text(first_detail).is_empty()
        {
            while let Some(detail) = lines.next() {
                if line_text(detail).trim_end().ends_with([':', '：'])
                    && lines
                        .next_if(|next| line_text(next) == line_text(first_detail))
                        .is_some()
                {
                    break;
                }
            }
        }
        while lines
            .next_if(|next| !ENTRY_RE.is_match(line_text(next)))
            .is_some()
        {}
    }
    clean
}

fn scrub_ipv4(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in IPV4_RE.find_iter(text) {
        let start = m.start();
        let end = m.end();
        let val = m.as_str();
        let prev_is_num_or_dot = start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.');
        let next_is_num_or_dot = end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.');
        let preceded_by_v = start > 0
            && bytes[start - 1].eq_ignore_ascii_case(&b'v')
            && (start == 1 || !bytes[start - 2].is_ascii_alphanumeric());
        let preceded_by_version = is_preceded_by_version_label(&text[..start]);
        let keep = prev_is_num_or_dot
            || next_is_num_or_dot
            || preceded_by_v
            || preceded_by_version
            || val == "127.0.0.1"
            || val == "0.0.0.0"
            || val.starts_with("0.");
        if !keep {
            out.push_str(&text[last..start]);
            out.push_str("<ip>");
            last = end;
        }
    }
    out.push_str(&text[last..]);
    out
}

fn is_preceded_by_version_label(prefix: &str) -> bool {
    let trimmed = prefix.trim_end_matches(' ');
    if prefix.len() - trimmed.len() > 3 {
        return false;
    }
    let trimmed = trimmed.trim_end_matches([':', '=']);
    let lower = trimmed.to_ascii_lowercase();
    lower.ends_with("version") || lower.ends_with("ver")
}

fn replace_identifier_ci(text: &str, needle: &str, replacement: &str) -> String {
    let Ok(re) = Regex::new(&format!("(?i){}", regex::escape(needle))) else {
        return text.to_owned();
    };
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in re.find_iter(text) {
        let start = m.start();
        let end = m.end();
        let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            out.push_str(&text[last..start]);
            out.push_str(replacement);
            last = end;
        }
    }
    out.push_str(&text[last..]);
    out
}

fn entry_message<'a>(record: &Captures<'a>) -> &'a str {
    let message = record.get(2).unwrap().as_str();
    if let Some(repeated) = ENTRY_RE.captures(message)
        && repeated[1] == record[1]
    {
        return repeated.get(2).unwrap().as_str();
    }
    message
}

pub fn parse_log(content: &str, file_name: &str) -> Vec<LogEntry> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut entries: Vec<LogEntry> = Vec::new();
    for line in content.split('\n') {
        let trimmed = line.trim_end_matches('\r');
        if let Some(caps) = ENTRY_RE.captures(trimmed) {
            entries.push(LogEntry {
                timestamp: caps[1].to_owned(),
                message: entry_message(&caps).to_owned(),
                details: Vec::new(),
                file_name: file_name.to_owned(),
            });
        } else if !trimmed.is_empty()
            && let Some(last) = entries.last_mut()
        {
            last.details.push(trimmed.to_owned());
        }
    }
    entries
}

pub fn split_component(message: &str) -> (Option<String>, String) {
    if let Some(caps) = TAG_RE.captures(message) {
        return (Some(caps[1].to_owned()), caps[2].to_owned());
    }
    if let Some(caps) = PREFIX_RE.captures(message) {
        return (Some(caps[1].to_owned()), caps[2].to_owned());
    }
    (None, message.to_owned())
}

/// Collapses volatile tokens so one failure groups across machines and runs.
pub fn normalize_template(text: &str) -> String {
    let r = DISPLAY_NAME_RE.replace_all(text, "<display>");
    let r = WINDOWS_PATH_RE.replace_all(&r, "<path>");
    let r = UNIX_PATH_RE.replace_all(&r, "<path>");
    let r = GUID_RE.replace_all(&r, "<guid>");
    let r = COMPACT_GUID_RE.replace_all(&r, "<guid>");
    let r = HEX_RE.replace_all(&r, |caps: &Captures<'_>| {
        let hex = &caps[0];
        // Keep 8-digit HRESULT failure codes like 0x80070005.
        let rest = &hex[2..];
        if rest.len() == 8
            && matches!(
                rest.as_bytes()[0],
                b'8' | b'9' | b'a'..=b'f' | b'A'..=b'F'
            )
        {
            hex.to_owned()
        } else {
            "<hex>".to_owned()
        }
    });
    let r = NUMBER_RE.replace_all(&r, "#");
    let r = WHITESPACE_RE.replace_all(&r, " ");
    let trimmed = r.trim();
    trimmed.chars().take(2000).collect()
}

fn find_panic_or_exception(entry: &LogEntry) -> Option<(String, String, Vec<String>)> {
    let is_unhandled = entry.message.contains("Unhandled exception");
    let mut panic_line: Option<(&str, Option<&str>, &str)> = None;
    for candidate in std::iter::once(entry.message.as_str())
        .chain(entry.details.iter().map(String::as_str))
    {
        if let Some(caps) = PANIC_HEADER_RE.captures(candidate.trim()) {
            let thread = caps.get(1).map_or("", |m| m.as_str());
            let loc = caps.get(2).map(|m| m.as_str());
            let msg = caps.get(3).map_or("", |m| m.as_str()).trim();
            panic_line = Some((thread, loc, msg));
            break;
        }
    }
    if is_unhandled || panic_line.is_some() {
        let mut frames = Vec::new();
        let mut payload_msg = String::new();
        for line in &entry.details {
            let trimmed = line.trim();
            if let Some(caps) = RUST_FRAME_RE.captures(trimmed) {
                if frames.len() < MAX_FRAMES {
                    frames.push(WHITESPACE_RE.replace_all(&caps[1], " ").into_owned());
                }
            } else if payload_msg.is_empty()
                && !trimmed.starts_with("thread '")
                && !trimmed.starts_with("at ")
                && !trimmed.is_empty()
            {
                payload_msg = trimmed.to_owned();
            }
        }
        let message = if !payload_msg.is_empty() {
            payload_msg
        } else if let Some((thread, loc, msg)) = panic_line {
            if !msg.is_empty() {
                msg.to_owned()
            } else if let Some(loc) = loc {
                format!("thread '{thread}' panicked at {loc}")
            } else {
                format!("thread '{thread}' panicked")
            }
        } else {
            entry.message.clone()
        };
        return Some(("RustPanic".to_owned(), message, frames));
    }
    None
}

pub fn is_error_line(message: &str) -> bool {
    ERROR_WORDS_RE.is_match(message) && !NOT_AN_ERROR_RE.is_match(message)
}

fn parse_version(value: Option<&str>) -> Option<(u32, u32, u32)> {
    let caps = PARSE_VERSION_RE.captures(value?.trim())?;
    let maj = caps[1].parse().ok()?;
    let min = caps[2].parse().ok()?;
    let pat = caps.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
    Some((maj, min, pat))
}

fn to_sessions(entries: &[LogEntry], last_session_is_current_process: bool) -> Vec<SessionSummary> {
    let mut sessions: Vec<SessionSummary> = Vec::new();
    for entry in entries {
        if entry.message == START_MESSAGE || sessions.is_empty() {
            sessions.push(SessionSummary {
                started_at: entry.timestamp.clone(),
                ended_at: None,
                app_version: None,
                exit_kind: "unknown".to_owned(),
                last_component: None,
                last_message_template: None,
                entries: Vec::new(),
            });
        }
        let cur = sessions.last_mut().unwrap();
        if cur.app_version.is_none()
            && let Some(caps) = VERSION_LINE_RE.captures(&entry.message)
        {
            cur.app_version = Some(caps[1].to_owned());
        }
        cur.entries.push(entry.clone());
    }

    let count = sessions.len();
    for i in 0..count {
        let is_last = i + 1 == count;
        let session = &mut sessions[i];
        let last = session.entries.last().cloned();
        session.ended_at = Some(
            last.as_ref()
                .map_or_else(|| session.started_at.clone(), |e| e.timestamp.clone()),
        );
        let tail = session
            .entries
            .iter()
            .rev()
            .find(|e| e.message != CLEAN_EXIT_MESSAGE)
            .or(last.as_ref());
        if let Some(t) = tail {
            let (comp, txt) = split_component(&t.message);
            session.last_component = comp;
            session.last_message_template = Some(normalize_template(&txt));
        }

        let has_clean_exit = session
            .entries
            .iter()
            .any(|e| e.message == CLEAN_EXIT_MESSAGE || e.message == "Tray: Exit");
        let has_panic = session
            .entries
            .iter()
            .any(|e| e.message.contains("Unhandled exception"));
        let version = parse_version(session.app_version.as_deref());

        session.exit_kind = if has_clean_exit {
            "clean"
        } else if has_panic {
            "abnormal"
        } else if is_last {
            if last_session_is_current_process {
                "running"
            } else {
                "unknown"
            }
        } else if version.is_some_and(|v| v >= EXIT_MARKER_VERSION) {
            "abnormal"
        } else {
            "unknown"
        }
        .to_owned();
    }

    sessions
}

fn truncate_sample(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    Some(value.chars().take(MAX_SAMPLE_LENGTH).collect())
}

fn extract_events(sessions: &[SessionSummary]) -> Vec<EventSummary> {
    let mut by_key: BTreeMap<String, EventSummary> = BTreeMap::new();
    let mut add = |mut candidate: EventSummary, at: &str| {
        let top5 = candidate
            .top_frames
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("|");
        let key = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            candidate.kind,
            candidate.exception_type.as_deref().unwrap_or(""),
            candidate.component.as_deref().unwrap_or(""),
            candidate.message_template,
            top5
        );
        if let Some(existing) = by_key.get_mut(&key) {
            existing.occurrences = existing.occurrences.saturating_add(1);
            if existing
                .first_at
                .as_deref()
                .is_none_or(|f| at < f)
            {
                existing.first_at = Some(at.to_owned());
            }
            if existing
                .last_at
                .as_deref()
                .is_none_or(|l| at > l)
            {
                existing.last_at = Some(at.to_owned());
            }
        } else {
            candidate.first_at = Some(at.to_owned());
            candidate.last_at = Some(at.to_owned());
            candidate.occurrences = 1;
            by_key.insert(key, candidate);
        }
    };

    for session in sessions {
        for entry in &session.entries {
            let (component, text) = split_component(&entry.message);
            if let Some((ex_type, ex_msg, frames)) = find_panic_or_exception(entry) {
                let msg = if ex_msg.is_empty() { &text } else { &ex_msg };
                add(
                    EventSummary {
                        kind: "exception".to_owned(),
                        component,
                        exception_type: Some(ex_type),
                        message_template: normalize_template(msg),
                        sample_message: truncate_sample(msg),
                        top_frames: frames,
                        first_at: None,
                        last_at: None,
                        occurrences: 1,
                    },
                    &entry.timestamp,
                );
            } else if is_error_line(&entry.message) {
                let mut combined = text.clone();
                for d in &entry.details {
                    combined.push(' ');
                    combined.push_str(d);
                }
                add(
                    EventSummary {
                        kind: "error_line".to_owned(),
                        component,
                        exception_type: None,
                        message_template: normalize_template(&text),
                        sample_message: truncate_sample(&combined),
                        top_frames: Vec::new(),
                        first_at: None,
                        last_at: None,
                        occurrences: 1,
                    },
                    &entry.timestamp,
                );
            }
        }

        if session.exit_kind == "abnormal" {
            let sample = session
                .entries
                .last()
                .and_then(|e| truncate_sample(&e.message));
            let at = session.ended_at.as_deref().unwrap_or(&session.started_at);
            add(
                EventSummary {
                    kind: "abnormal_exit".to_owned(),
                    component: session.last_component.clone(),
                    exception_type: None,
                    message_template: session.last_message_template.clone().unwrap_or_default(),
                    sample_message: sample,
                    top_frames: Vec::new(),
                    first_at: None,
                    last_at: None,
                    occurrences: 1,
                },
                at,
            );
        }
    }

    let mut events: Vec<EventSummary> = by_key.into_values().collect();
    let rank = |e: &EventSummary| match e.kind.as_str() {
        "abnormal_exit" => 0u8,
        "exception" => 1,
        _ => 2,
    };
    events.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| b.occurrences.cmp(&a.occurrences))
    });
    events.truncate(MAX_EVENTS);
    events
}

fn extract_backends(entries: &[LogEntry]) -> (Option<String>, Option<String>) {
    let mut capture = None;
    let mut recording = None;
    for entry in entries {
        let m = &entry.message;
        if m.contains("DXGI Output Duplication succeeded") {
            capture = Some("dxgi".to_owned());
        } else if capture.is_none() && WGC_CAPTURE_RE.is_match(m) {
            capture = Some("wgc".to_owned());
        } else if let Some(caps) = RECORDING_BACKEND_RE.captures(m) {
            recording = Some(caps[1].trim().to_owned());
        }
    }
    (capture, recording)
}

/// Scrubs and analyzes log files. Keeps entries at or after `since_inclusive` (window start)
/// and strictly after `after_exclusive` (what this install already sent).
pub fn analyze(
    files: &[(String, String)],
    since_inclusive: Option<&str>,
    after_exclusive: Option<&str>,
    last_session_is_current_process: bool,
    extra_identifiers: &[String],
) -> AnalyzedLogs {
    let mut sorted_files: Vec<_> = files
        .iter()
        .map(|(name, content)| (name, strip_legacy_upload_reports(content)))
        .collect();
    sorted_files.sort_by(|a, b| a.0.cmp(b.0));

    let mut id_set = HashSet::new();
    for raw in extra_identifiers {
        let trimmed = raw.trim();
        if trimmed.len() >= 3 && !NOT_IDENTIFYING_RE.is_match(trimmed) {
            id_set.insert(trimmed.to_owned());
        }
    }
    for (_, content) in &sorted_files {
        for id in collect_identifiers(content) {
            id_set.insert(id);
        }
    }
    let mut identifiers: Vec<String> = id_set.into_iter().collect();
    identifiers.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));

    let mut entries = Vec::new();
    let mut logs = Vec::new();
    for (raw_name, content) in &sorted_files {
        let mut file_name = scrub(raw_name, &identifiers)
            .replace(['\\', '/'], "_");
        if file_name.len() > 128 {
            file_name = file_name.chars().take(128).collect();
        }
        let scrubbed_content = scrub(content, &identifiers);
        let parsed: Vec<LogEntry> = parse_log(&scrubbed_content, &file_name)
            .into_iter()
            .filter(|e| {
                since_inclusive.is_none_or(|s| e.timestamp.as_str() >= s)
                    && after_exclusive.is_none_or(|a| e.timestamp.as_str() > a)
            })
            .collect();
        if parsed.is_empty() {
            continue;
        }
        let mut text = String::new();
        for e in &parsed {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&e.timestamp);
            text.push_str(" - ");
            text.push_str(&e.message);
            for detail in &e.details {
                text.push('\n');
                text.push_str(detail);
            }
        }
        entries.extend(parsed);
        logs.push(LogFile {
            file_name,
            content: text,
        });
    }

    entries.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    let sessions = to_sessions(&entries, last_session_is_current_process);
    let events = extract_events(&sessions);
    let (capture_backend, recording_backend) = extract_backends(&entries);
    let window_start = entries.first().map(|e| e.timestamp.clone());
    let window_end = entries.last().map(|e| e.timestamp.clone());

    AnalyzedLogs {
        entries,
        sessions,
        events,
        logs,
        window_start,
        window_end,
        capture_backend,
        recording_backend,
    }
}

pub fn format_timestamp(local: NaiveDateTime) -> String {
    local.format(TIMESTAMP_FORMAT).to_string()
}

pub fn parse_timestamp(ts: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(ts, TIMESTAMP_FORMAT).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_removes_pii_secrets_urls_and_ips_while_keeping_versions_and_public_hosts() {
        let input = concat!(
            "User C:\\Users\\Alice\\Documents\\ShareX and /home/alice/pics\n",
            "Email alice@example.org token=ghp_1234567890abcdef\n",
            "GET https://api.github.com/repos/ShareX/ShareX-Canary/releases?page=1\n",
            "POST https://private.example.net/upload/secret.png?k=1\n",
            "Version: 0.7.0.1 at 127.0.0.1 from 203.0.113.9 on v1.2.3.4\n",
            "Machine DREAM-PC logged in"
        );
        let ids = vec!["DREAM-PC".to_owned(), "alice".to_owned()];
        let out = scrub(input, &ids);
        assert!(out.contains(r"C:\Users\<user>\Documents\ShareX"), "{out}");
        assert!(out.contains("/home/<user>/pics"), "{out}");
        assert!(out.contains("Email <email>"), "{out}");
        assert!(out.contains("token=<redacted>"), "{out}");
        assert!(out.contains("https://api.github.com/repos/ShareX/ShareX-Canary/releases"), "{out}");
        assert!(!out.contains("page=1"), "{out}");
        assert!(out.contains("https://private.example.net/<path>"), "{out}");
        assert!(out.contains("Version: 0.7.0.1"), "{out}");
        assert!(out.contains("127.0.0.1"), "{out}");
        assert!(out.contains("from <ip>"), "{out}");
        assert!(out.contains("v1.2.3.4"), "{out}");
        assert!(out.contains("Machine <id>"), "{out}");
    }

    #[test]
    fn scrub_handles_pretty_printed_and_truncated_json_credentials() {
        assert_eq!(
            scrub("{\"account\":\n  \"fake user\", \"state\":\"retrying\"}", &[]),
            "{\"account\":\n  \"<redacted>\", \"state\":\"retrying\"}",
        );
        assert_eq!(
            scrub(r#"Response clipped {"access_token":"fake token"#, &[]),
            r#"Response clipped {"access_token":"<redacted>""#,
        );
    }

    #[test]
    fn analyze_tracks_sessions_and_extracts_rust_panics() {
        let log = concat!(
            "2026-12-30 10:00:00.000 - ShareX starting.\n",
            "2026-12-30 10:00:00.050 - Version: 0.7.0\n",
            "2026-12-30 10:01:00.000 - ERROR: Unhandled exception:\n",
            "thread 'main' panicked at crates/sharex/src/main.rs:42:9:\n",
            "index out of bounds\n",
            "   0: sharex::main\n",
            "2026-12-30 10:02:00.000 - ShareX starting.\n",
            "2026-12-30 10:02:00.050 - Version: 0.7.0\n",
            "2026-12-30 10:02:30.000 - ShareX exiting.\n",
        );
        let res = analyze(
            &[("ShareX-Log-2026-12.txt".to_owned(), log.to_owned())],
            None,
            None,
            true,
            &[],
        );
        assert_eq!(res.sessions.len(), 2);
        assert_eq!(res.sessions[0].exit_kind, "abnormal");
        assert_eq!(res.sessions[1].exit_kind, "clean");
        assert!(res.events.iter().any(|e| e.kind == "exception" && e.exception_type.as_deref() == Some("RustPanic")));
        assert!(res.events.iter().any(|e| e.kind == "abnormal_exit"));
    }
}
