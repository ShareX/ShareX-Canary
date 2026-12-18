//! Native Shell (`nsh-updater`) integration for ShareX-Canary.
//!
//! Reads `nsh-updater.json` bundled by `nsh package` (or falls back to the built-in
//! `ShareX/ShareX-Canary` GitHub Releases config), verifies `latest.json` (+ `.sig`),
//! downloads & SHA-256 checks the platform archive, installs it in place via
//! `nsh_updater::install::Installation`, and hands off to `nsh_core::element::desktop::restart()`.

use anyhow::{Context, Result, anyhow};
use nsh_updater::{Available, CONFIG_ASSET, Config, Download, install::Installation};
use std::io::Write;
use std::path::PathBuf;

pub const APP_ID: &str = "com.getsharex.ShareX.Canary";
pub const GITHUB_REPO: &str = "ShareX/ShareX-Canary";

/// Loads `nsh-updater.json` next to the running binary, or builds the default GitHub config.
pub fn load_config() -> (Config, Vec<u8>) {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let asset_path = dir.join(CONFIG_ASSET);
        if let Ok(bytes) = std::fs::read(&asset_path)
            && let Ok(cfg) = Config::parse(&bytes)
        {
            return (cfg, bytes);
        }
    }

    let mut cfg = Config::default();
    cfg.id = APP_ID.to_owned();
    cfg.version = env!("CARGO_PKG_VERSION").to_owned();
    cfg.name = Some("ShareX Canary".to_owned());
    cfg.github = Some(GITHUB_REPO.to_owned());
    let bytes = serde_json::to_vec(&cfg).unwrap_or_default();
    (cfg, bytes)
}

/// Checks GitHub Releases (`releases/latest/download/latest.json`) for a newer version.
pub fn check_for_update() -> Result<Option<Available>> {
    let (cfg, _) = load_config();
    let manifest_url = cfg.manifest_url();
    let manifest_bytes = http_get_bytes(&manifest_url)
        .with_context(|| format!("failed to fetch update manifest from {manifest_url}"))?;

    let sig_bytes = if let Some(sig_url) = cfg.signature_url() {
        Some(
            http_get_bytes(&sig_url)
                .with_context(|| format!("failed to fetch manifest signature from {sig_url}"))?,
        )
    } else {
        None
    };

    let platform = nsh_updater::platform();
    cfg.check(&manifest_bytes, sig_bytes.as_deref(), &platform)
        .map_err(|e| anyhow!("{e}"))
}

/// Downloads, SHA-256 verifies, and installs `available` in place.
/// Returns `Ok(true)` if installed and ready to restart, or `Ok(false)` if this run is not
/// a packaged install (caller should open `available.url` instead).
pub fn download_and_install(available: &Available) -> Result<bool> {
    let (cfg, cfg_bytes) = load_config();
    let Some(installation) = Installation::current(&cfg.id, &cfg_bytes) else {
        return Ok(false);
    };
    if !installation.can_install() {
        return Ok(false);
    }

    let archive_bytes = http_get_bytes(&available.url)
        .with_context(|| format!("failed to download update archive from {}", available.url))?;

    let sha256 = available
        .sha256
        .as_deref()
        .ok_or_else(|| anyhow!("manifest asset is missing sha256"))?;
    let mut verifier = Download::new(sha256, available.size);
    verifier.update(&archive_bytes).map_err(|e| anyhow!("{e}"))?;
    verifier.finish().map_err(|e| anyhow!("{e}"))?;

    let updates_dir = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("sharex-canary")
        .join("updates");
    std::fs::create_dir_all(&updates_dir)?;
    let archive_path = updates_dir.join(format!("download-{sha256}.archive"));
    let mut file = std::fs::File::create(&archive_path)?;
    file.write_all(&archive_bytes)?;
    file.sync_all()?;
    drop(file);

    installation
        .install(&archive_path)
        .map_err(|e| anyhow!("{e}"))?;
    let _ = std::fs::remove_file(&archive_path);
    Ok(true)
}

fn http_get_bytes(url: &str) -> Result<Vec<u8>> {
    let mut resp = ureq::get(url)
        .header("User-Agent", concat!("ShareX-Canary/", env!("CARGO_PKG_VERSION")))
        .call()?;
    let bytes = resp.body_mut().read_to_vec()?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_points_to_sharex_canary_github_latest_json() {
        let (cfg, _) = load_config();
        assert_eq!(
            cfg.manifest_url(),
            "https://github.com/ShareX/ShareX-Canary/releases/latest/download/latest.json"
        );
    }

    #[test]
    fn manifest_check_detects_newer_version_for_current_platform() {
        let (cfg, _) = load_config();
        let plat = nsh_updater::platform();
        let manifest = format!(
            r#"{{
              "id": "{APP_ID}",
              "version": "99.0.0",
              "notes": "Test release notes",
              "platforms": {{
                "{plat}": {{
                  "url": "https://github.com/ShareX/ShareX-Canary/releases/download/v99.0.0/ShareX-Canary-99.0.0-{plat}.tar.gz",
                  "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                  "size": 1234
                }}
              }}
            }}"#
        );
        let avail = cfg
            .check(manifest.as_bytes(), None, &plat)
            .expect("valid manifest")
            .expect("99.0.0 is newer than current");
        assert_eq!(avail.version, "99.0.0");
    }
}
