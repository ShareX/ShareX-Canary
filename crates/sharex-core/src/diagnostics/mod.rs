//! Diagnostics log scrubbing, analysis, system info collection, and report building
//! for the Share logs feature (wire-compatible with `services/diagnostics/function/schema.ts`).

pub mod analyzer;
pub mod model;
pub mod report;
pub mod system_info;

pub use analyzer::{
    AnalyzedLogs, CLEAN_EXIT_MESSAGE, EventSummary, LogEntry, REDACTION_VERSION, SCHEMA_VERSION,
    START_MESSAGE, SessionSummary, analyze, collect_identifiers, format_timestamp,
    normalize_template, parse_log, parse_timestamp, scrub,
};
pub use model::{
    AppInfo, CaptureInfo, DiagnosticsInstallStatus, DiagnosticsReportPayload, DiagnosticsState,
    DiagnosticsStateStore, DiagnosticsSubmitResult, DiagnosticsWindow, DisplayInfo, EventInfo,
    FfmpegInfo, GpuInfo, HardwareInfo, LogFile, OsInfo, SentDiagnosticsReport, SessionInfo,
    WindowInfo,
};
pub use report::{
    BuildReportInput, PreparedDiagnosticsReport, build_preview, build_report, compress_payload,
    content_id, find_log_files, local_identifiers, scrub_comment,
};
pub use system_info::{
    collect_ffmpeg, collect_hardware, collect_os, ram_gb_bucket, vram_mb_bucket,
};

/// Neon Function `diagnostics` on the ShareX-Canary production branch.
pub const DEFAULT_ENDPOINT: &str =
    "https://br-frosty-smoke-bn0x15g9-diagnostics.compute.c-10.us-east-2.aws.neon.tech/";

/// Environment variable that overrides [`DEFAULT_ENDPOINT`] when set to an `https://` URL.
pub const ENDPOINT_OVERRIDE_ENV: &str = "SHAREX_DIAGNOSTICS_URL";

/// Resolves the diagnostics ingest endpoint URL, honoring [`ENDPOINT_OVERRIDE_ENV`] if it is a
/// valid `https://` URL (or `http://127.0.0.1` / `http://localhost` for local tests).
pub fn resolve_endpoint() -> String {
    resolve_endpoint_from(std::env::var(ENDPOINT_OVERRIDE_ENV).ok().as_deref())
}

pub fn resolve_endpoint_from(override_value: Option<&str>) -> String {
    if let Some(raw) = override_value.map(str::trim).filter(|s| !s.is_empty())
        && (raw.starts_with("https://")
            || raw.starts_with("http://127.0.0.1")
            || raw.starts_with("http://localhost"))
    {
        return format!("{}/", raw.trim_end_matches('/'));
    }
    DEFAULT_ENDPOINT.to_owned()
}
