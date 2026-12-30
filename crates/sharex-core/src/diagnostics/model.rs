//! Wire-contract models for `POST /v1/reports` and persistent local state (`Diagnostics.json`).

use chrono::{DateTime, FixedOffset, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticsWindow {
    Past24Hours,
    PastWeek,
}

impl DiagnosticsWindow {
    pub fn wire_kind(self) -> &'static str {
        match self {
            Self::Past24Hours => "24h",
            Self::PastWeek => "7d",
        }
    }

    pub fn duration(self) -> chrono::Duration {
        match self {
            Self::Past24Hours => chrono::Duration::hours(24),
            Self::PastWeek => chrono::Duration::days(7),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsReportPayload {
    pub schema_version: u32,
    pub redaction_version: u32,
    pub trigger: String,
    pub install_id: Uuid,
    pub client_report_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub app: AppInfo,
    pub os: OsInfo,
    pub capture: CaptureInfo,
    pub hardware: HardwareInfo,
    pub displays: Vec<DisplayInfo>,
    pub window: WindowInfo,
    pub sessions: Vec<SessionInfo>,
    pub events: Vec<EventInfo>,
    pub logs: Vec<LogFile>,
    #[serde(default)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub build_flavor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dotnet_version: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    pub family: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_architecture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_environment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_language: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_backend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_backend: Option<String>,
    pub ffmpeg: FfmpegInfo,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub hw_encoders: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logical_cores: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ram_gb_bucket: Option<u32>,
    #[serde(default)]
    pub gpus: Vec<GpuInfo>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_mb_bucket: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_software_renderer: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub ordinal: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_primary: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    pub width: i32,
    pub height: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_hz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bits_per_pixel: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_hdr: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub kind: String,
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub started_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    pub exit_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_component: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message_template: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EventInfo {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception_type: Option<String>,
    pub message_template: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_message: Option<String>,
    #[serde(default)]
    pub top_frames: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_at: Option<String>,
    pub occurrences: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub file_name: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsSubmitResult {
    pub report_id: Uuid,
    #[serde(default)]
    pub received_at: Option<String>,
    #[serde(default)]
    pub duplicate: bool,
    /// `None`, `"same_report"`, or `"no_new_entries"`.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub primary_signature_id: Option<i64>,
    #[serde(default)]
    pub deduplicated_before: Option<String>,
    #[serde(default)]
    pub last_log_at: Option<String>,
    #[serde(default)]
    pub delete_token: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsInstallStatus {
    #[serde(default)]
    pub last_log_at: Option<String>,
    #[serde(default)]
    pub last_report_id: Option<Uuid>,
    #[serde(default)]
    pub last_received_at: Option<String>,
    #[serde(default)]
    pub report_count: u32,
}

/// A report this install sent, with the token that deletes it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SentDiagnosticsReport {
    pub report_id: Uuid,
    pub delete_token: String,
    pub sent_at: String,
    pub logs_until: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsState {
    /// Random UUID used only to group this machine's reports. Not derived from hardware or accounts.
    pub install_id: Uuid,
    /// Newest log timestamp the server has from this install (RFC 3339).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_log_at: Option<String>,
    #[serde(default)]
    pub sent_reports: Vec<SentDiagnosticsReport>,
}

impl Default for DiagnosticsState {
    fn default() -> Self {
        Self {
            install_id: Uuid::new_v4(),
            last_log_at: None,
            sent_reports: Vec::new(),
        }
    }
}

impl DiagnosticsState {
    pub fn last_log_at_utc(&self) -> Option<DateTime<Utc>> {
        self.last_log_at
            .as_deref()
            .and_then(|s| DateTime::<FixedOffset>::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc))
    }
}

/// Persists [`DiagnosticsState`] as `Diagnostics.json` in the personal folder.
#[derive(Clone, Debug)]
pub struct DiagnosticsStateStore {
    path: PathBuf,
    sandbox: bool,
}

impl DiagnosticsStateStore {
    pub fn new(path: PathBuf, sandbox: bool) -> Self {
        Self { path, sandbox }
    }

    pub fn for_personal_folder(personal_folder: &Path, sandbox: bool) -> Self {
        Self::new(personal_folder.join("Diagnostics.json"), sandbox)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> DiagnosticsState {
        if let Ok(raw) = std::fs::read_to_string(&self.path)
            && let Ok(state) = serde_json::from_str::<DiagnosticsState>(&raw)
            && !state.install_id.is_nil()
        {
            return state;
        }
        let fresh = DiagnosticsState::default();
        self.save(&fresh);
        fresh
    }

    pub fn save(&self, state: &DiagnosticsState) {
        if self.sandbox {
            return;
        }
        let Some(parent) = self.path.parent() else {
            return;
        };
        if let Err(e) = std::fs::create_dir_all(parent) {
            log::warn!("[Diagnostics] Could not create {}: {e}", parent.display());
            return;
        }
        let Ok(json) = serde_json::to_string_pretty(state) else {
            return;
        };
        let mut tmp = self.path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp_path = PathBuf::from(tmp);
        if let Err(e) = std::fs::write(&tmp_path, json) {
            log::warn!("[Diagnostics] Could not write {}: {e}", tmp_path.display());
            return;
        }
        if let Err(e) = std::fs::rename(&tmp_path, &self.path) {
            log::warn!(
                "[Diagnostics] Could not replace {}: {e}",
                self.path.display()
            );
            let _ = std::fs::remove_file(&tmp_path);
        }
    }
}
