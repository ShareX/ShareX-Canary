//! Self-updater (`sharex-updater`) integration for ShareX-Canary (NSH).
//!
//! Checks GitHub Releases (`ShareX/ShareX-Canary`) through `sharex-uploaders`'s HTTP
//! layer (honouring proxy settings and `UpdateChannel::Release | PreRelease`, filtering
//! out C# tags above `MAX_RUST_MAJOR`). When self-update is permitted, reads and validates
//! `sharex-release.json`, downloads and SHA-256 checks the platform artifact, and stages
//! it into the inactive A/B slot (Windows & Linux), Linux AppImage, macOS `.app` bundle,
//! or Windows installer fallback. System package manager installs (`.deb`, `.rpm`,
//! Flatpak, Snap) remain notify-only.

use chrono::{DateTime, Utc};
use sharex_core::UpdateChannel;
use sharex_core::settings::ApplicationConfig;
use sharex_l10n::{helpers as h, main as m, tr};
use sharex_updater::extract::{self, ArchiveFormat, Budget};
use sharex_updater::manifest::{self, Artifact, ArtifactKind, Channel, Digest, ParsedManifest};
use sharex_updater::mode::{InstallMode, detect_install_mode};
use sharex_updater::slots::{Slot, SlotStore};
use sharex_updater::swap;
pub use sharex_updater::version::Version;
use sharex_uploaders::http::{self, Body, Job, Method, ProxySettings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const API_URL: &str = "https://api.github.com";
const REPOSITORY: &str = "ShareX/ShareX-Canary";
pub const RELEASE_BASE: &str = "https://github.com/ShareX/ShareX-Canary";
pub const MANIFEST_FILE: &str = "sharex-release.json";
const TIMEOUT: Duration = Duration::from_secs(15);
/// GitHub's anonymous API allowance refills hourly, so a wait is never longer than this, even
/// with a wrong local clock or an odd header.
const MAX_RATE_LIMIT_WAIT: chrono::TimeDelta = chrono::TimeDelta::hours(1);
/// Wait when GitHub reports a rate limit without saying when it ends.
const DEFAULT_RATE_LIMIT_WAIT: chrono::TimeDelta = chrono::TimeDelta::minutes(1);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
/// Delay after startup before the first silent background update check so cold window and
/// hotkey initialization are never slowed down (Chrome-style background updater).
pub const AUTO_CHECK_STARTUP_DELAY: Duration = Duration::from_secs(15);
/// Periodic background update check interval while ShareX stays running (5 hours, matching
/// Google Chrome's background updater cadence).
pub const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(5 * 60 * 60);
const MAX_ARTIFACT_BYTES: usize = 1024 * 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
/// Only Rust-line releases (0.x..7.x) are ever offered; C# tags (8.x..22.x) are skipped.
pub const MAX_RUST_MAJOR: u64 = 7;
pub const MAX_NOTES_CHARS: usize = 20_000;
pub const MAX_STAGING_ERROR_CHARS: usize = 300;

/// Builds the release page URL from the tag alone (never trusts `html_url` from JSON).
pub fn release_page_url(tag: &str) -> String {
    format!(
        "https://github.com/{REPOSITORY}/releases/tag/{}",
        encode_segment(tag)
    )
}

pub fn encode_segment(text: &str) -> String {
    let mut encoded = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    encoded
}

pub fn release_file_url(base: &str, tag: &str, file: &str) -> String {
    format!(
        "{}/releases/download/{}/{}",
        base.trim_end_matches('/'),
        encode_segment(tag),
        encode_segment(file)
    )
}

pub fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| match c {
            '\n' | '\t' => true,
            '\r' => false,
            c if c.is_control() => false,
            '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}' => false,
            _ => true,
        })
        .collect()
}

pub fn display_notes(body: &str) -> (String, bool) {
    let clean = sanitize(body);
    let clean = clean.trim();
    match clean.char_indices().nth(MAX_NOTES_CHARS) {
        Some((end, _)) => (clean[..end].trim_end().to_string(), true),
        None => (clean.to_string(), false),
    }
}

/// Sanitizes and trims a staging failure reason for display in the update dialog.
pub fn format_staging_error(raw: &str) -> Option<String> {
    let clean = sanitize(raw);
    let collapsed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    match collapsed.char_indices().nth(MAX_STAGING_ERROR_CHARS) {
        Some((end, _)) => Some(format!("{}...", collapsed[..end].trim_end())),
        None => Some(collapsed),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag_name: String,
    pub html_url: String,
    pub body: String,
    pub prerelease: bool,
    pub draft: bool,
    pub published_at: String,
}

impl Release {
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.tag_name)
    }

    pub fn page_url(&self) -> String {
        release_page_url(&self.tag_name)
    }
}

/// Formats the localized "Current version" / "Latest version (Pre-release)" lines.
pub fn version_lines(current: &str, release: &Release) -> (String, String) {
    let latest = sanitize(&release.tag_name);
    let mut latest_line = format!(
        "{}: {latest}",
        tr(h::UpdateMessageBox_UpdateMessageBox_LatestVersion)
    );
    if release.prerelease {
        latest_line.push_str(&format!(" ({})", tr(h::UpdateChannel_PreRelease)));
    }
    let current_line = format!(
        "{}: {}",
        tr(h::UpdateMessageBox_UpdateMessageBox_CurrentVersion),
        sanitize(current)
    );
    (current_line, latest_line)
}

pub fn parse_releases(json: &str) -> Option<Vec<Release>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |item: &serde_json::Value, key: &str| {
        item.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let flag = |item: &serde_json::Value, key: &str| {
        item.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
    };
    let releases = value
        .as_array()?
        .iter()
        .map(|item| Release {
            tag_name: text(item, "tag_name"),
            html_url: text(item, "html_url"),
            body: text(item, "body"),
            prerelease: flag(item, "prerelease"),
            draft: flag(item, "draft"),
            published_at: text(item, "published_at"),
        })
        .filter(|r| !r.tag_name.is_empty())
        .collect();
    Some(releases)
}

pub fn newest_update(
    releases: &[Release],
    current: &Version,
    include_pre_release: bool,
) -> Option<Release> {
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| r.version().map(|v| (v, r)))
        .filter(|(v, _)| v.major() <= MAX_RUST_MAJOR)
        .filter(|(v, r)| include_pre_release || !(r.prerelease || v.is_pre_release()))
        .filter(|(v, _)| v > current)
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Disabled,
    UpToDate,
    Failed(String),
    /// GitHub's hourly request limit for this internet connection is used up until this time.
    RateLimited(DateTime<Utc>),
    Available(Release),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedAction {
    RestartToSlot,
    SwapAppImageAndRestart,
    SwapMacOsBundleAndRestart,
    LaunchInstaller { path: PathBuf, sha256: Digest },
}

#[derive(Clone, Debug)]
pub struct StagedUpdate {
    pub tag: String,
    pub action: StagedAction,
    pub appimage: Option<Vec<u8>>,
    pub bundle: Option<PathBuf>,
}

fn job_for_config(config: &ApplicationConfig) -> Job {
    Job {
        proxy: Some(ProxySettings {
            method: config.other_str("ProxySettings.ProxyMethod"),
            host: config.other_str("ProxySettings.Host"),
            port: config.other_i64("ProxySettings.Port", 0),
            username: config.other_str("ProxySettings.Username"),
            password: config.other_str("ProxySettings.Password"),
        }),
        ..Default::default()
    }
}

/// Whether automatic update checks are permitted (policy + user preference).
pub fn should_auto_check(config: &ApplicationConfig) -> bool {
    !config.disable_update_check() && config.auto_check_update
}

/// Pure helper deciding whether self-update staging is permitted for a given `InstallMode`.
pub fn can_self_update_for_mode(
    config: &ApplicationConfig,
    mode: &InstallMode,
    has_launcher: bool,
) -> bool {
    if config.disable_self_update() {
        return false;
    }
    match mode {
        InstallMode::NotifyOnly { .. } => false,
        InstallMode::AbSlot { .. } => has_launcher,
        InstallMode::WindowsInstallerFallback { .. }
        | InstallMode::LinuxAppImage { .. }
        | InstallMode::MacOsBundle { .. } => true,
    }
}

/// Whether this installation can silently download and stage an update in the background.
pub fn can_self_update(config: &ApplicationConfig) -> bool {
    let mode = detect_install_mode();
    let has_launcher = sharex_core::paths::launcher_path().is_some();
    can_self_update_for_mode(config, &mode, has_launcher)
}

/// When GitHub accepts requests again, after it reported a rate limit.
static RATE_LIMITED_UNTIL: Mutex<Option<DateTime<Utc>>> = Mutex::new(None);

/// The end of a rate limit that is still running at `now`. A stored time further away than any
/// real limit means the clock moved back, so it no longer counts.
fn active_rate_limit(until: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    until.filter(|until| *until > now && *until - now <= MAX_RATE_LIMIT_WAIT)
}

/// When to ask again if `response` is GitHub's rate limit reply. Any other 403 returns `None`.
fn rate_limit_reset(response: &http::ResponseInfo, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if !matches!(response.status, 403 | 429) {
        return None;
    }
    let number = |name| {
        response
            .header(name)
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let wait = if let Some(seconds) = number("retry-after") {
        chrono::TimeDelta::try_seconds(seconds).unwrap_or(MAX_RATE_LIMIT_WAIT)
    } else if number("x-ratelimit-remaining") == Some(0) {
        number("x-ratelimit-reset")
            .and_then(|epoch| DateTime::from_timestamp(epoch, 0))
            .map_or(DEFAULT_RATE_LIMIT_WAIT, |reset| reset - now)
    } else if response.status == 429 {
        DEFAULT_RATE_LIMIT_WAIT
    } else {
        return None;
    };
    Some(now + wait.clamp(chrono::TimeDelta::seconds(1), MAX_RATE_LIMIT_WAIT))
}

/// Lets the next check ask GitHub again. Retry uses this, because the limit belongs to an internet
/// address and may be gone after switching network, VPN or proxy.
pub fn forget_rate_limit() {
    *RATE_LIMITED_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The localized About message for a rate limit, with the end in local time, rounded up to the
/// next minute so that the time shown is never too early.
pub fn rate_limit_message(until: DateTime<Utc>) -> String {
    let shown = (until + chrono::TimeDelta::milliseconds(59_999)).with_timezone(&chrono::Local);
    tr(m::AboutWindow_UpdateCheckRateLimited).replace("{0}", &shown.format("%H:%M").to_string())
}

/// Checks GitHub Releases for an update newer than `CURRENT_VERSION`.
pub fn check_for_update(config: &ApplicationConfig) -> UpdateStatus {
    if config.disable_update_check() {
        return UpdateStatus::Disabled;
    }
    let Some(current) = Version::parse(CURRENT_VERSION) else {
        return UpdateStatus::Failed(format!("invalid build version {CURRENT_VERSION:?}"));
    };
    let blocked = *RATE_LIMITED_UNTIL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(until) = active_rate_limit(blocked, Utc::now()) {
        return UpdateStatus::RateLimited(until);
    }
    let job = job_for_config(config);
    let include_pre = config.update_channel == UpdateChannel::PreRelease;
    let url = format!("{API_URL}/repos/{REPOSITORY}/releases?per_page=30");
    let headers = [(
        "Accept".to_string(),
        "application/vnd.github+json".to_string(),
    )];
    let response =
        match http::send_with_timeout(&job, Method::Get, &url, &headers, Body::None, Some(TIMEOUT))
        {
            Ok(resp) => resp,
            Err(e) => return UpdateStatus::Failed(format!("{e:#}")),
        };
    if let Some(until) = rate_limit_reset(&response, Utc::now()) {
        *RATE_LIMITED_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = Some(until);
        return UpdateStatus::RateLimited(until);
    }
    if !response.is_success() {
        return UpdateStatus::Failed(format!("HTTP {}", response.status));
    }
    match parse_releases(&response.text) {
        Some(releases) => match newest_update(&releases, &current, include_pre) {
            Some(release) => UpdateStatus::Available(release),
            None => UpdateStatus::UpToDate,
        },
        None => UpdateStatus::Failed("release list is not valid JSON".to_owned()),
    }
}

fn artifact_kind(mode: &InstallMode) -> Option<ArtifactKind> {
    match mode {
        InstallMode::AbSlot { .. } => Some(ArtifactKind::Slot),
        InstallMode::WindowsInstallerFallback { .. } => Some(ArtifactKind::Installer),
        InstallMode::LinuxAppImage { .. } => Some(ArtifactKind::AppImage),
        InstallMode::MacOsBundle { .. } => Some(ArtifactKind::MacOsApp),
        InstallMode::NotifyOnly { .. } => None,
    }
}

fn slot_root() -> Option<PathBuf> {
    std::env::var_os(sharex_updater::sys::SLOT_ROOT_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn active_slot_from_env() -> Option<Slot> {
    let raw = std::env::var_os(sharex_updater::sys::ACTIVE_SLOT_ENV)?;
    match raw.to_string_lossy().trim() {
        "slot_a" => Some(Slot::A),
        "slot_b" => Some(Slot::B),
        _ => None,
    }
}

/// Promotes the currently running pending A/B slot once startup succeeds.
///
/// Without this, a long-running tray instance started from a freshly updated pending slot
/// would stay `pending` until a clean exit (risking rollback on reboot or overwriting the
/// running slot on the next update).
pub fn confirm_running_slot_healthy() {
    let (Some(root), Some(slot)) = (slot_root(), active_slot_from_env()) else {
        return;
    };
    confirm_slot_healthy_in(&root, slot, CURRENT_VERSION);
}

fn confirm_slot_healthy_in(root: &Path, slot: Slot, running_version: &str) {
    let store = SlotStore::new(root.to_path_buf());
    let Ok(mut state) = store.load() else {
        return;
    };
    let matches_pending = state
        .pending
        .as_ref()
        .is_some_and(|pending| pending.slot == slot && pending.version == running_version);
    if matches_pending {
        match store.mark_healthy(&mut state) {
            Ok(Some(old)) => log::info!(
                "Promoted update slot {slot:?} ({running_version}) to active; old slot {old:?} queued for cleanup"
            ),
            Ok(None) => {}
            Err(err) => log::warn!("Failed to promote healthy update slot {slot:?}: {err}"),
        }
    }
}

fn download_file(job: &Job, tag: &str, file: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let url = release_file_url(RELEASE_BASE, tag, file);
    let response = http::send_with_timeout(
        job,
        Method::Get,
        &url,
        &[],
        Body::None,
        Some(DOWNLOAD_TIMEOUT),
    )
    .map_err(|e| format!("{e:#}"))?;
    if !response.is_success() {
        return Err(format!("{file}: HTTP {}", response.status));
    }
    if response.bytes.len() > max_bytes {
        return Err(format!("{file} exceeds {max_bytes} bytes"));
    }
    Ok(response.bytes)
}

fn read_manifest(job: &Job, tag: &str, now: DateTime<Utc>) -> Result<ParsedManifest, String> {
    let bytes = download_file(job, tag, MANIFEST_FILE, MAX_MANIFEST_BYTES)?;
    manifest::parse_at(&bytes, now, manifest::running_version()).map_err(|e| e.to_string())
}

fn stage_macos_bundle(artifact: &Artifact, bytes: &[u8], bundle: &Path) -> Result<PathBuf, String> {
    let format = ArchiveFormat::from_file_name(&artifact.file)
        .ok_or_else(|| format!("{} is not a supported archive", artifact.file))?;
    let root = bundle
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", bundle.display()))?;
    let budget = Budget::for_files(&artifact.files);
    let (staging, _) = extract::extract_into_staging(bytes, format, &artifact.files, root, &budget)
        .map_err(|e| e.to_string())?;
    let found = std::fs::read_dir(&staging)
        .map_err(|e| e.to_string())
        .and_then(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|ext| ext == "app"))
                .ok_or_else(|| "release payload contains no .app bundle".to_string())
        });
    if found.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    found
}

fn check_ab_slot_preconditions(
    store: &SlotStore,
    manifest: &manifest::ReleaseManifest,
) -> Result<(), String> {
    let state = store.load().map_err(|e| e.to_string())?;
    if manifest.seq <= state.last_seq {
        return Err(format!(
            "manifest seq {} is not newer than {}",
            manifest.seq, state.last_seq
        ));
    }
    manifest::check_not_failed(manifest, &state.failed_versions).map_err(|e| e.to_string())?;
    Ok(())
}

fn stage_with_downloader<F>(
    mode: &InstallMode,
    slot_root_override: Option<PathBuf>,
    manifest: &manifest::ReleaseManifest,
    artifact: &Artifact,
    tag: String,
    download_artifact: F,
) -> Result<Option<StagedUpdate>, String>
where
    F: FnOnce(&Artifact) -> Result<Vec<u8>, String>,
{
    let ab_store = match mode {
        InstallMode::AbSlot { root } => {
            let root = slot_root_override.unwrap_or_else(|| root.clone());
            let store = SlotStore::new(root);
            check_ab_slot_preconditions(&store, manifest)?;
            Some(store)
        }
        _ => None,
    };

    let bytes = download_artifact(artifact)?;
    extract::verify_download(&bytes, artifact.size, &artifact.sha256).map_err(|e| e.to_string())?;

    match mode {
        InstallMode::AbSlot { .. } => {
            let store = ab_store.expect("ab_store initialized for AbSlot mode");
            // Re-check after download in case slot state changed while fetching.
            check_ab_slot_preconditions(&store, manifest)?;
            swap::stage_into_inactive_slot(&store, manifest, artifact, &bytes)
                .map_err(|e| e.to_string())?;
            Ok(Some(StagedUpdate {
                tag,
                action: StagedAction::RestartToSlot,
                appimage: None,
                bundle: None,
            }))
        }
        InstallMode::WindowsInstallerFallback { installer_dir } => {
            let path = swap::prepare_windows_installer(installer_dir, manifest, artifact, &bytes)
                .map_err(|e| e.to_string())?;
            Ok(Some(StagedUpdate {
                tag,
                action: StagedAction::LaunchInstaller {
                    path,
                    sha256: artifact.sha256,
                },
                appimage: None,
                bundle: None,
            }))
        }
        InstallMode::LinuxAppImage { .. } => Ok(Some(StagedUpdate {
            tag,
            action: StagedAction::SwapAppImageAndRestart,
            appimage: Some(bytes),
            bundle: None,
        })),
        InstallMode::MacOsBundle { bundle } => {
            let staged = stage_macos_bundle(artifact, &bytes, bundle)?;
            Ok(Some(StagedUpdate {
                tag,
                action: StagedAction::SwapMacOsBundleAndRestart,
                appimage: None,
                bundle: Some(staged),
            }))
        }
        InstallMode::NotifyOnly { .. } => Ok(None),
    }
}

/// Downloads, validates (`sharex-release.json` + SHA-256), and stages `release` for the detected `InstallMode`.
/// Returns `Ok(None)` when `DisableSelfUpdate` is set or `InstallMode::NotifyOnly` applies.
pub fn stage_release(
    config: &ApplicationConfig,
    release: &Release,
) -> Result<Option<StagedUpdate>, String> {
    if config.disable_self_update() {
        return Ok(None);
    }
    let mode = detect_install_mode();
    let Some(kind) = artifact_kind(&mode) else {
        return Ok(None);
    };
    if matches!(mode, InstallMode::AbSlot { .. }) && sharex_core::paths::launcher_path().is_none() {
        return Ok(None);
    }
    let job = job_for_config(config);
    let channel = match config.update_channel {
        UpdateChannel::PreRelease => Channel::Prerelease,
        UpdateChannel::Release => Channel::Stable,
    };

    let parsed = read_manifest(&job, &release.tag_name, Utc::now())?;
    let manifest = &parsed.manifest;
    if parsed.expired {
        log::warn!(
            "the manifest of {} expired at {}",
            manifest.version,
            parsed
                .expires_at
                .map_or_else(String::new, |at| at.to_rfc3339())
        );
    }
    let found = Version::parse(&manifest.version)
        .ok_or_else(|| format!("invalid manifest version {:?}", manifest.version))?;
    let tag_ver = Version::parse(&release.tag_name)
        .ok_or_else(|| format!("invalid tag {:?}", release.tag_name))?;
    if found != tag_ver {
        return Err(format!(
            "manifest version {} does not match tag {}",
            manifest.version, release.tag_name
        ));
    }
    let current = Version::parse(CURRENT_VERSION)
        .ok_or_else(|| format!("invalid running version {CURRENT_VERSION:?}"))?;
    if found <= current {
        return Err(format!(
            "{} is not newer than running {current}",
            manifest.version
        ));
    }
    manifest::check_channel(manifest, channel).map_err(|e| e.to_string())?;

    let artifact =
        manifest::select_artifact(manifest, std::env::consts::OS, std::env::consts::ARCH, kind)
            .map_err(|e| e.to_string())?;
    if artifact.size > MAX_ARTIFACT_BYTES as u64 {
        return Err(format!(
            "{} exceeds {MAX_ARTIFACT_BYTES} byte limit",
            artifact.file
        ));
    }
    let url = release_file_url(RELEASE_BASE, &release.tag_name, &artifact.file);
    stage_with_downloader(
        &mode,
        slot_root(),
        manifest,
        artifact,
        release.tag_name.clone(),
        |artifact| {
            http::download_bytes_with_timeout(&job, &url, artifact.size as usize, DOWNLOAD_TIMEOUT)
                .map_err(|e| format!("{e:#}"))
        },
    )
}

pub fn effective_executable_path() -> PathBuf {
    if let Some(appimage) = sharex_updater::sys::appimage_path() {
        return appimage;
    }
    sharex_core::paths::effective_executable_path().unwrap_or_default()
}

/// Applies a staged update (slot restart, AppImage swap, macOS bundle swap, or Windows installer).
pub fn apply_staged(staged: &StagedUpdate) -> Result<(), String> {
    match &staged.action {
        StagedAction::RestartToSlot => restart_via_launcher_or_nsh(),
        StagedAction::SwapAppImageAndRestart => {
            let bytes = staged
                .appimage
                .as_deref()
                .ok_or_else(|| "missing staged AppImage bytes".to_string())?;
            let path = sharex_updater::sys::appimage_path()
                .ok_or_else(|| "APPIMAGE path is not set".to_string())?;
            swap::swap_linux_appimage(&path, bytes).map_err(|e| e.to_string())?;
            restart_via_launcher_or_nsh()
        }
        StagedAction::SwapMacOsBundleAndRestart => {
            let staged_bundle = staged
                .bundle
                .as_deref()
                .ok_or_else(|| "missing staged macOS bundle".to_string())?;
            let mode = detect_install_mode();
            let InstallMode::MacOsBundle { bundle } = mode else {
                return Err("not running inside a macOS .app bundle".to_string());
            };
            let team_id = sharex_updater::sys::macos_team_id();
            swap::swap_macos_bundle(&bundle, staged_bundle, team_id.as_deref())
                .map_err(|e| e.to_string())?;
            restart_via_launcher_or_nsh()
        }
        StagedAction::LaunchInstaller { path, sha256 } => {
            swap::launch_windows_installer(path, sha256).map_err(|e| e.to_string())
        }
    }
}

fn restart_via_launcher_or_nsh() -> Result<(), String> {
    let path = effective_executable_path();
    if !path.as_os_str().is_empty() {
        let mut args = vec!["-restart-after".to_string(), std::process::id().to_string()];
        for arg in std::env::args().skip(1) {
            let lower = arg.trim_start_matches(['-', '/']).to_ascii_lowercase();
            if matches!(lower.as_str(), "p" | "portable" | "sandbox") {
                args.push(arg);
            }
        }
        if std::process::Command::new(&path)
            .args(&args)
            .spawn()
            .is_ok()
        {
            std::process::exit(0);
        }
    }
    nsh_core::element::desktop::restart();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_page_url_encodes_tag_safely() {
        assert_eq!(
            release_page_url("v0.5.0-rc.1"),
            "https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.0-rc.1"
        );
        assert_eq!(
            release_page_url("v0.5.0/../../evil"),
            "https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.0%2F..%2F..%2Fevil"
        );
    }

    #[test]
    fn newest_update_skips_csharp_major_versions_and_respects_channel() {
        let releases = parse_releases(
            r#"[
              {"tag_name": "v22.4.0", "prerelease": false, "draft": false, "body": "C#"},
              {"tag_name": "v0.9.0-rc.1", "prerelease": true, "draft": false, "body": "pre"},
              {"tag_name": "v0.8.0", "prerelease": false, "draft": false, "body": "stable"}
            ]"#,
        )
        .unwrap();
        let current = Version::parse("0.7.0").unwrap();
        assert_eq!(
            newest_update(&releases, &current, false).unwrap().tag_name,
            "v0.8.0"
        );
        assert_eq!(
            newest_update(&releases, &current, true).unwrap().tag_name,
            "v0.9.0-rc.1"
        );
    }

    fn response(status: u16, headers: &[(&str, &str)]) -> http::ResponseInfo {
        http::ResponseInfo {
            status,
            status_text: String::new(),
            url: String::new(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            text: String::new(),
            bytes: Vec::new(),
        }
    }

    #[test]
    fn rate_limit_reset_reads_github_headers() {
        let now = DateTime::from_timestamp(1_797_990_000, 0).unwrap();
        let after = |seconds| Some(now + chrono::TimeDelta::seconds(seconds));
        let used_up = |reset| {
            response(
                403,
                &[("X-RateLimit-Remaining", "0"), ("X-RateLimit-Reset", reset)],
            )
        };

        assert_eq!(rate_limit_reset(&used_up("1797991800"), now), after(1800));
        // A reset in the past or far away (wrong local clock) stays within sane bounds.
        assert_eq!(rate_limit_reset(&used_up("1"), now), after(1));
        assert_eq!(rate_limit_reset(&used_up("1897990000"), now), after(3600));
        assert_eq!(rate_limit_reset(&used_up("soon"), now), after(60));

        assert_eq!(
            rate_limit_reset(&response(403, &[("Retry-After", "90")]), now),
            after(90)
        );
        assert_eq!(
            rate_limit_reset(
                &response(429, &[("Retry-After", "9223372036854775807")]),
                now
            ),
            after(3600)
        );
        assert_eq!(rate_limit_reset(&response(429, &[]), now), after(60));

        // An ordinary refusal and a success that used the last request are not rate limits.
        let left = [
            ("X-RateLimit-Remaining", "12"),
            ("X-RateLimit-Reset", "1797991800"),
        ];
        assert_eq!(rate_limit_reset(&response(403, &left), now), None);
        assert_eq!(
            rate_limit_reset(&response(200, &[("X-RateLimit-Remaining", "0")]), now),
            None
        );
    }

    #[test]
    fn active_rate_limit_ends_on_time_and_ignores_clock_jumps() {
        let now = DateTime::from_timestamp(1_797_990_000, 0).unwrap();
        let at = |seconds| Some(now + chrono::TimeDelta::seconds(seconds));
        assert_eq!(active_rate_limit(None, now), None);
        assert_eq!(active_rate_limit(at(10), now), at(10));
        assert_eq!(active_rate_limit(at(0), now), None);
        assert_eq!(active_rate_limit(at(7200), now), None);
    }

    #[test]
    fn display_notes_sanitizes_control_and_truncates() {
        let (notes, cut) = display_notes("Hello\u{202E}World\r\nNext");
        assert!(!cut);
        assert_eq!(notes, "HelloWorld\nNext");
    }

    #[test]
    fn format_staging_error_sanitizes_collapses_and_truncates() {
        assert_eq!(format_staging_error("  \r\n\t\u{202E}  "), None);
        assert_eq!(
            format_staging_error("  manifest\u{202E} seq 9\n  is not\tnewer than 9  "),
            Some("manifest seq 9 is not newer than 9".to_string())
        );
        let long = "x".repeat(MAX_STAGING_ERROR_CHARS + 25);
        let formatted = format_staging_error(&long).unwrap();
        assert_eq!(formatted.len(), MAX_STAGING_ERROR_CHARS + 3);
        assert!(formatted.ends_with("..."));
    }

    #[test]
    fn bare_executable_without_launcher_skips_slot_download() {
        let release = Release {
            tag_name: "v0.99.0".to_string(),
            html_url: String::new(),
            body: String::new(),
            prerelease: false,
            draft: false,
            published_at: String::new(),
        };
        if sharex_core::paths::launcher_path().is_none() {
            let staged = stage_release(&ApplicationConfig::default(), &release)
                .expect("bare binary without launcher should skip staging cleanly");
            assert!(staged.is_none());
        }
    }

    #[test]
    fn confirm_slot_healthy_promotes_matching_pending_slot() {
        let base =
            std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("sharex-nsh-slot-healthy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let store = SlotStore::new(root.clone());
        let mut state = store.load().unwrap();
        store
            .stage_complete(&mut state, Slot::B, "0.5.1", 6, Digest::of(b"exe"))
            .unwrap();

        // Wrong slot or wrong version does not promote.
        confirm_slot_healthy_in(&root, Slot::A, "0.5.1");
        confirm_slot_healthy_in(&root, Slot::B, "0.4.1");
        assert!(store.load().unwrap().pending.is_some());

        // Matching slot and version promotes to active.
        confirm_slot_healthy_in(&root, Slot::B, "0.5.1");
        let after = store.load().unwrap();
        assert_eq!(after.active, Slot::B);
        assert_eq!(after.active_version, "0.5.1");
        assert_eq!(after.last_seq, 6);
        assert!(after.pending.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn should_auto_check_and_can_self_update_respect_config_and_install_mode() {
        let mut cfg = ApplicationConfig::default();
        assert!(should_auto_check(&cfg));

        cfg.auto_check_update = false;
        assert!(!should_auto_check(&cfg));

        cfg.auto_check_update = true;
        let notify = InstallMode::NotifyOnly {
            reason: "test".to_string(),
        };
        let ab_slot = InstallMode::AbSlot {
            root: PathBuf::from("/tmp/slots"),
        };
        let installer = InstallMode::WindowsInstallerFallback {
            installer_dir: PathBuf::from(r"C:\Program Files\ShareX"),
        };
        let appimage = InstallMode::LinuxAppImage {
            path: PathBuf::from("/home/user/Applications/ShareX.AppImage"),
        };
        let macos_bundle = InstallMode::MacOsBundle {
            bundle: PathBuf::from("/Applications/ShareX.app"),
        };

        assert!(!can_self_update_for_mode(&cfg, &notify, true));
        assert!(!can_self_update_for_mode(&cfg, &ab_slot, false));
        assert!(can_self_update_for_mode(&cfg, &ab_slot, true));
        assert!(can_self_update_for_mode(&cfg, &installer, false));
        assert!(can_self_update_for_mode(&cfg, &appimage, false));
        assert!(can_self_update_for_mode(&cfg, &macos_bundle, false));

        let disabled: ApplicationConfig =
            serde_json::from_str(r#"{"DisableSelfUpdate": true}"#).unwrap();
        assert!(!can_self_update_for_mode(&disabled, &ab_slot, true));
        assert!(!can_self_update_for_mode(&disabled, &installer, true));
        assert!(!can_self_update_for_mode(&disabled, &appimage, true));
        assert!(!can_self_update_for_mode(&disabled, &macos_bundle, true));
    }

    #[test]
    fn ab_slot_preflight_rejects_stale_seq_and_failed_version_before_download() {
        let base =
            std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
        let root = base.join(format!("sharex-nsh-preflight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let store = SlotStore::new(root.clone());
        let mut state = store.load().unwrap();
        state.active_version = "0.6.1".to_string();
        state.last_seq = 9;
        state.failed_versions = vec!["0.7.1".to_string()];
        store.save(&state).unwrap();

        let make_manifest = |version: &str, seq: u64| {
            let artifact = Artifact {
                id: "slot".to_string(),
                kind: ArtifactKind::Slot,
                os: std::env::consts::OS.to_string(),
                arch: std::env::consts::ARCH.to_string(),
                file: "payload.tar.gz".to_string(),
                size: 100,
                sha256: Digest::of(b"payload"),
                files: Vec::new(),
            };
            let manifest = manifest::ReleaseManifest {
                schema: manifest::SCHEMA,
                product: manifest::PRODUCT.to_string(),
                repo: manifest::REPO.to_string(),
                seq,
                version: version.to_string(),
                channel: Channel::Stable,
                issued_at: "2026-12-29T00:00:00Z".to_string(),
                expires_at: None,
                min_updater_version: None,
                artifacts: vec![artifact.clone()],
            };
            (manifest, artifact)
        };

        let mode = InstallMode::AbSlot { root: root.clone() };

        // seq collision must fail before invoking the downloader.
        let (manifest, artifact) = make_manifest("0.7.0", 9);
        let mut downloaded = false;
        let err = stage_with_downloader(&mode, None, &manifest, &artifact, "v0.7.0".into(), |_| {
            downloaded = true;
            Ok(Vec::new())
        })
        .expect_err("stale seq must be rejected");
        assert!(
            !downloaded,
            "artifact download must not start when seq <= last_seq"
        );
        assert!(err.contains("manifest seq 9 is not newer than 9"), "{err}");

        // Failed version skiplist must also fail before invoking the downloader.
        let (manifest, artifact) = make_manifest("0.7.1", 10);
        let mut downloaded = false;
        let err = stage_with_downloader(&mode, None, &manifest, &artifact, "v0.7.1".into(), |_| {
            downloaded = true;
            Ok(Vec::new())
        })
        .expect_err("failed version must be rejected");
        assert!(
            !downloaded,
            "artifact download must not start for failed_versions"
        );
        assert!(err.contains("0.7.1"), "{err}");

        let _ = std::fs::remove_dir_all(&root);
    }
}
