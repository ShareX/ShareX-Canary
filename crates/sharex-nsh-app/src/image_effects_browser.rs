//! Online browser and `.sxie` package importer for ShareX Image Effects.
//!
//! Fetches the catalog from `https://getsharex.com/image-effects.json` only when the user opens
//! the browser window (never at startup). Enforces strict HTTPS + exact `getsharex.com` origin on
//! every request and redirect hop, plain asset file names built onto fixed base URLs, byte limits
//! (1 MB list, 5 MB preview, 25 MB package), timeouts, app proxy settings, and ETag disk caching
//! so the browser works offline with previously cached data.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use nsh_base::button;
use nsh_core::{
    geometry::{bounds, point, px, size},
    prelude::*,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sharex_core::image_effects::ImageEffectPreset;
use sharex_icons::app as i;
use sharex_l10n::{image_effects as s, tr};
use sharex_nsh_ui::{ActionVariant, card, choice_chip, status_badge};
use sharex_uploaders::http::{self, Job, Method, ProxySettings};

use crate::{
    store::AppStore,
    tool_windows::{
        body_text, caption, fit_rect, panel_heading, rgba_to_src, tool_btn, tool_icon_btn,
        tool_input, tool_window,
    },
};

pub(crate) const CATALOG_VERSION: u64 = 1;
pub(crate) const CATALOG_ID_KEY: &str = "CatalogFile";
pub(crate) const ALLOWED_HOST: &str = "getsharex.com";
pub(crate) const BASE_URL: &str = "https://getsharex.com";
pub(crate) const LIST_URL: &str = "https://getsharex.com/image-effects.json";
pub(crate) const EFFECTS_PREFIX: &str = "/image-effects/";
pub(crate) const PREVIEWS_PREFIX: &str = "/img/image-effects/";

pub(crate) const MAX_LIST_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_PREVIEW_BYTES: usize = 5 * 1024 * 1024;
pub(crate) const MAX_PACKAGE_BYTES: usize = 25 * 1024 * 1024;
pub(crate) const MAX_PREVIEW_DIM: u32 = 4096;
pub(crate) const MAX_PREVIEW_DECODED_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const PREVIEW_THUMB_MAX_W: u32 = 480;
pub(crate) const PREVIEW_THUMB_MAX_H: u32 = 320;
pub(crate) const PAGE_SIZE: usize = 24;
pub(crate) const MAX_CACHED_PREVIEWS: usize = 48;
pub(crate) const MAX_PREVIEW_MEMORY_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const LIST_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const PREVIEW_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const PACKAGE_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const MAX_REDIRECTS: usize = 5;

/// Returns true when `path` has a `.sxie` extension (case-insensitive).
pub(crate) fn is_sxie_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sxie"))
}

/// Returns the app's `ImageEffects` folder where imported package assets live.
pub(crate) fn effects_folder() -> PathBuf {
    crate::store_settings::config_dir()
        .unwrap_or_else(sharex_core::paths::default_personal_folder)
        .join("ImageEffects")
}

/// Duplicate handling policy for importing a `.sxie` preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DuplicatePolicy {
    /// Local imports never overwrite an existing preset with the same name; appends ` (2)`, ` (3)`, ...
    AddUnique,
    /// Online browser loads select an already-loaded preset instead of adding a duplicate.
    SelectExisting,
}

/// Result of importing a `.sxie` package into a preset list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImportOutcome {
    Added { index: usize, name: String },
    AlreadyLoaded { index: usize, name: String },
}

fn preset_catalog_file(preset: &ImageEffectPreset) -> Option<&str> {
    preset
        .other
        .iter()
        .find(|(k, _)| k == CATALOG_ID_KEY)
        .and_then(|(_, v)| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn set_preset_catalog_file(preset: &mut ImageEffectPreset, file_name: &str) {
    preset.other.retain(|(k, _)| k != CATALOG_ID_KEY);
    preset.other.push((
        CATALOG_ID_KEY.to_owned(),
        Value::String(file_name.to_owned()),
    ));
}

fn find_preset_by_catalog_file(presets: &[ImageEffectPreset], file_name: &str) -> Option<usize> {
    let target = file_name.trim();
    if target.is_empty() {
        return None;
    }
    presets
        .iter()
        .position(|p| preset_catalog_file(p).is_some_and(|id| id.eq_ignore_ascii_case(target)))
}

fn find_preset_by_name(presets: &[ImageEffectPreset], name: &str) -> Option<usize> {
    let target = name.trim();
    if target.is_empty() {
        return None;
    }
    presets
        .iter()
        .position(|p| p.name.trim().eq_ignore_ascii_case(target))
}

fn unique_preset_name(presets: &[ImageEffectPreset], base: &str) -> String {
    let trimmed = base.trim();
    let base = if trimmed.is_empty() {
        "Imported preset"
    } else {
        trimmed
    };
    if find_preset_by_name(presets, base).is_none() {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} ({n})");
        if find_preset_by_name(presets, &candidate).is_none() {
            return candidate;
        }
        n += 1;
    }
}

struct TempFileGuard {
    path: PathBuf,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn create_exclusive_temp_sxie(stem: &str, bytes: &[u8]) -> std::io::Result<TempFileGuard> {
    let temp_dir = std::env::temp_dir();
    let safe_stem: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    let stem = if safe_stem.is_empty() {
        "effect"
    } else {
        &safe_stem
    };
    let pid = std::process::id();
    for attempt in 0..1000u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let temp_path = temp_dir.join(format!("sharex-import-{stem}-{pid}-{nanos}-{attempt}.sxie"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&temp_path) {
            Ok(mut file) => {
                let guard = TempFileGuard { path: temp_path };
                file.write_all(bytes)?;
                file.sync_all()?;
                return Ok(guard);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create temporary package file",
    ))
}

fn import_sxie_file_inner(
    path: &Path,
    presets: &mut Vec<ImageEffectPreset>,
    effects_folder: &Path,
    policy: DuplicatePolicy,
    catalog_file: Option<&str>,
) -> Result<(ImportOutcome, Option<PathBuf>), String> {
    if !path.is_file() {
        return Err("Package file does not exist.".to_owned());
    }
    // Stage into a private directory first so invalid or duplicate imports leave zero files behind.
    let staged = sharex_image_effects::package::stage(path, effects_folder)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Package is missing Config.json.".to_owned())?;
    let mut preset: ImageEffectPreset = serde_json::from_str(&staged.config_json)
        .map_err(|e| format!("Invalid Config.json: {e}"))?;
    let fallback_name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base_name = if preset.name.trim().is_empty() {
        fallback_name.clone()
    } else {
        preset.name.trim().to_owned()
    };

    if policy == DuplicatePolicy::SelectExisting {
        let existing_idx = catalog_file
            .and_then(|cf| find_preset_by_catalog_file(presets, cf))
            .or_else(|| {
                if catalog_file.is_none() {
                    find_preset_by_name(presets, &base_name)
                } else {
                    None
                }
            });
        if let Some(idx) = existing_idx {
            let existing = presets[idx].name.clone();
            drop(staged);
            return Ok((
                ImportOutcome::AlreadyLoaded {
                    index: idx,
                    name: existing,
                },
                None,
            ));
        }
    }

    let pkg_slug = catalog_file
        .and_then(|cf| Path::new(cf).file_stem().and_then(|s| s.to_str()))
        .unwrap_or(&base_name);
    let pkg_dir = staged
        .commit_into(effects_folder, pkg_slug)
        .map_err(|e| e.to_string())?;
    sharex_image_effects::package::sanitize_imported_in_package(&mut preset, pkg_dir.as_deref());

    // Never trust a CatalogFile embedded inside an imported .sxie; only the browser sets it.
    preset.other.retain(|(k, _)| k != CATALOG_ID_KEY);

    let final_name = if policy == DuplicatePolicy::AddUnique {
        unique_preset_name(presets, &base_name)
    } else if find_preset_by_name(presets, &base_name).is_some() && catalog_file.is_some() {
        unique_preset_name(presets, &base_name)
    } else {
        base_name
    };
    preset.name = final_name.clone();
    if let Some(cf) = catalog_file {
        set_preset_catalog_file(&mut preset, cf);
    }
    presets.push(preset);
    Ok((
        ImportOutcome::Added {
            index: presets.len() - 1,
            name: final_name,
        },
        pkg_dir,
    ))
}

/// Shared `.sxie` importer: stages and validates `Config.json` before publishing assets into a
/// package-owned folder inside `effects_folder`, sanitizes image/folder paths, enforces duplicate
/// policy, and appends the preset to `presets`.
pub(crate) fn import_sxie_file(
    path: &Path,
    presets: &mut Vec<ImageEffectPreset>,
    effects_folder: &Path,
    policy: DuplicatePolicy,
) -> Result<ImportOutcome, String> {
    import_sxie_file_inner(path, presets, effects_folder, policy, None).map(|(out, _)| out)
}

/// Writes downloaded `.sxie` bytes to an exclusively created temp file (removed on drop),
/// verifies size limit, stages and validates before publishing, and tags the preset with its
/// catalog identity when `catalog_file` is supplied.
pub(crate) fn import_sxie_bytes_with_catalog(
    bytes: &[u8],
    suggested_stem: &str,
    catalog_file: Option<&str>,
    presets: &mut Vec<ImageEffectPreset>,
    effects_folder: &Path,
    policy: DuplicatePolicy,
) -> Result<(ImportOutcome, Option<PathBuf>), String> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(format!(
            "Package exceeds maximum allowed size of {MAX_PACKAGE_BYTES} bytes."
        ));
    }
    let guard = create_exclusive_temp_sxie(suggested_stem, bytes).map_err(|e| e.to_string())?;
    import_sxie_file_inner(&guard.path, presets, effects_folder, policy, catalog_file)
}

#[cfg(test)]
pub(crate) fn import_sxie_bytes(
    bytes: &[u8],
    suggested_stem: &str,
    presets: &mut Vec<ImageEffectPreset>,
    effects_folder: &Path,
    policy: DuplicatePolicy,
) -> Result<ImportOutcome, String> {
    import_sxie_bytes_with_catalog(bytes, suggested_stem, None, presets, effects_folder, policy)
        .map(|(out, _)| out)
}

/// Persists a `.sxie` import from outside the Image Effects window (CLI, file manager, drop).
pub(crate) fn import_sxie_into_config(
    path: &Path,
    policy: DuplicatePolicy,
) -> Result<ImportOutcome, String> {
    let dir = effects_folder();
    let mut result = Err("Config update did not run.".to_owned());
    crate::store_settings::update_app_config(|cfg| {
        let mut img = cfg.default_task_settings.image();
        let mut presets = img.image_effect_presets;
        if presets.is_empty() {
            presets = sharex_core::image_effects::default_presets();
        }
        match import_sxie_file(path, &mut presets, &dir, policy) {
            Ok(outcome) => {
                let idx = match &outcome {
                    ImportOutcome::Added { index, .. }
                    | ImportOutcome::AlreadyLoaded { index, .. } => *index,
                };
                img.image_effect_presets = presets;
                img.selected_image_effect_preset = idx as i32;
                cfg.default_task_settings.image_settings = Some(img);
                result = Ok(outcome);
            }
            Err(e) => result = Err(e),
        }
    });
    result
}

/// Error returned by URL validation, network fetches, or catalog parsing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchError {
    DisallowedUrl(String),
    TooManyRedirects,
    TooLarge(usize),
    HttpStatus(u16),
    Network(String),
    UnsupportedVersion(u64),
    InvalidCatalog(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DisallowedUrl(url) => write!(f, "Blocked URL outside {ALLOWED_HOST}: {url}"),
            Self::TooManyRedirects => write!(f, "Too many redirects."),
            Self::TooLarge(limit) => write!(f, "Response exceeded {limit} bytes."),
            Self::HttpStatus(code) => write!(f, "Server returned HTTP {code}."),
            Self::Network(msg) => write!(f, "{msg}"),
            Self::UnsupportedVersion(v) => write!(f, "Unsupported catalog version {v}."),
            Self::InvalidCatalog(msg) => write!(f, "Invalid effects list: {msg}"),
        }
    }
}

/// Strictly validates that `url` uses HTTPS and targets `getsharex.com` directly
/// (no userinfo, no alternate port, no subdomains, no backslashes or control chars).
pub(crate) fn validate_getsharex_https_url(url: &str) -> Result<String, FetchError> {
    if url.is_empty()
        || url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(FetchError::DisallowedUrl(url.to_owned()));
    }
    let Some(rest) = url
        .get(..8)
        .filter(|s| s.eq_ignore_ascii_case("https://"))
        .map(|_| &url[8..])
    else {
        return Err(FetchError::DisallowedUrl(url.to_owned()));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(FetchError::DisallowedUrl(url.to_owned()));
    }
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return Err(FetchError::DisallowedUrl(url.to_owned())),
        None => authority,
    };
    if !host.eq_ignore_ascii_case(ALLOWED_HOST) {
        return Err(FetchError::DisallowedUrl(url.to_owned()));
    }
    Ok(url.to_owned())
}

/// Resolves a redirect `Location` header and enforces that the destination stays on `https://getsharex.com`.
pub(crate) fn resolve_same_origin_redirect(
    current: &str,
    location: &str,
) -> Result<String, FetchError> {
    let resolved = http::resolve_location_url(current, location);
    validate_getsharex_https_url(&resolved)
}

fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn percent_encode_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Extracts and validates a plain file name under `prefix` with the expected extension (e.g. `"sxie"` or `"png"`).
/// Rejects slashes, backslashes, `..`, leading `.`, colons, control chars, query strings, and wrong extensions.
pub(crate) fn parse_plain_asset_name(site_path: &str, prefix: &str, ext: &str) -> Option<String> {
    let trimmed = site_path.trim();
    if trimmed.contains(['?', '#']) {
        return None;
    }
    let raw_name = trimmed.strip_prefix(prefix)?;
    let decoded = percent_decode_strict(raw_name)?;
    if decoded.is_empty()
        || decoded.len() > 200
        || decoded.starts_with('.')
        || decoded.contains("..")
        || decoded
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '\0'))
    {
        return None;
    }
    let suffix = format!(".{ext}");
    let db = decoded.as_bytes();
    let sb = suffix.as_bytes();
    if db.len() <= sb.len() || !db[db.len() - sb.len()..].eq_ignore_ascii_case(sb) {
        return None;
    }
    Some(decoded)
}

/// Builds a canonical `https://getsharex.com` URL from a fixed prefix and validated plain file name.
pub(crate) fn build_asset_url(prefix: &str, plain_name: &str) -> String {
    format!("{BASE_URL}{prefix}{}", percent_encode_segment(plain_name))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EffectCategory {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogEffect {
    pub name: String,
    pub title: String,
    pub author: Option<String>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
    pub file_name: String,
    pub preview_name: Option<String>,
}

impl CatalogEffect {
    pub(crate) fn matches(&self, query_lower: &str, category: Option<&str>) -> bool {
        if let Some(cat) = category
            && !self.categories.iter().any(|c| c.eq_ignore_ascii_case(cat))
        {
            return false;
        }
        if query_lower.is_empty() {
            return true;
        }
        self.title.to_lowercase().contains(query_lower)
            || self.name.to_lowercase().contains(query_lower)
            || self
                .author
                .as_deref()
                .is_some_and(|a| a.to_lowercase().contains(query_lower))
            || self
                .tags
                .iter()
                .any(|t| t.to_lowercase().contains(query_lower))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Catalog {
    pub version: u64,
    pub categories: Vec<EffectCategory>,
    pub effects: Vec<CatalogEffect>,
}

/// Parses untrusted `image-effects.json` bytes: enforces size limit and schema version,
/// skips individual malformed category or effect entries.
pub(crate) fn parse_catalog(bytes: &[u8]) -> Result<Catalog, FetchError> {
    if bytes.len() > MAX_LIST_BYTES {
        return Err(FetchError::TooLarge(MAX_LIST_BYTES));
    }
    let root: Value =
        serde_json::from_slice(bytes).map_err(|e| FetchError::InvalidCatalog(e.to_string()))?;
    let Some(obj) = root.as_object() else {
        return Err(FetchError::InvalidCatalog(
            "Expected JSON object.".to_owned(),
        ));
    };
    let version = obj
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| FetchError::InvalidCatalog("Missing version field.".to_owned()))?;
    if version != CATALOG_VERSION {
        return Err(FetchError::UnsupportedVersion(version));
    }

    let mut categories = Vec::new();
    let mut seen_cats = HashSet::new();
    if let Some(items) = obj.get("categories").and_then(Value::as_array) {
        for item in items {
            let Some(o) = item.as_object() else { continue };
            let Some(id) = o
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if !seen_cats.insert(id.to_ascii_lowercase()) {
                continue;
            }
            let title = o
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(id)
                .to_owned();
            categories.push(EffectCategory {
                id: id.to_owned(),
                title,
            });
        }
    }

    let mut effects = Vec::new();
    let mut seen_names = HashSet::new();
    if let Some(items) = obj.get("effects").and_then(Value::as_array) {
        for item in items {
            let Some(o) = item.as_object() else { continue };
            let Some(name) = o
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(file_raw) = o.get("file").and_then(Value::as_str) else {
                continue;
            };
            let Some(file_name) = parse_plain_asset_name(file_raw, EFFECTS_PREFIX, "sxie") else {
                continue;
            };
            if !seen_names.insert(name.to_ascii_lowercase()) {
                continue;
            }
            let title = o
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(name)
                .to_owned();
            let author = o
                .get("author")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let categories_vec = o
                .get("categories")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let tags_vec = o
                .get("tags")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let preview_name = o
                .get("preview")
                .and_then(Value::as_str)
                .and_then(|p| parse_plain_asset_name(p, PREVIEWS_PREFIX, "png"));
            effects.push(CatalogEffect {
                name: name.to_owned(),
                title,
                author,
                categories: categories_vec,
                tags: tags_vec,
                file_name,
                preview_name,
            });
        }
    }

    Ok(Catalog {
        version,
        categories,
        effects,
    })
}

/// Disk cache for `image-effects.json`, preview PNGs, and their ETags.
#[derive(Clone, Debug)]
pub(crate) struct CacheStore {
    root: PathBuf,
}

impl CacheStore {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn default_dir() -> Option<PathBuf> {
        if crate::store_settings::headless() {
            return None;
        }
        let base = dirs::cache_dir()?;
        Some(base.join("ShareX-Canary").join("image-effects-browser"))
    }

    fn preview_key(plain_name: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(plain_name.as_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(32);
        for b in &digest[..16] {
            use std::fmt::Write;
            let _ = write!(hex, "{b:02x}");
        }
        hex
    }

    fn read_limited(path: &Path, max_bytes: usize) -> Option<Vec<u8>> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > max_bytes as u64 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        (bytes.len() <= max_bytes).then_some(bytes)
    }

    fn write_atomic(path: &Path, bytes: &[u8]) {
        let Some(parent) = path.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let tmp = parent.join(format!(
            ".{}.tmp-{}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("cache"),
            std::process::id()
        ));
        if let Ok(mut f) = std::fs::File::create(&tmp)
            && f.write_all(bytes).is_ok()
            && f.sync_all().is_ok()
        {
            let _ = std::fs::rename(&tmp, path);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    pub(crate) fn read_list(&self) -> Option<(Vec<u8>, Option<String>)> {
        let bytes = Self::read_limited(&self.root.join("list.json"), MAX_LIST_BYTES)?;
        let etag = std::fs::read_to_string(self.root.join("list.etag"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Some((bytes, etag))
    }

    pub(crate) fn write_list(&self, bytes: &[u8], etag: Option<&str>) {
        if bytes.len() > MAX_LIST_BYTES {
            return;
        }
        Self::write_atomic(&self.root.join("list.json"), bytes);
        let etag_path = self.root.join("list.etag");
        if let Some(tag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
            Self::write_atomic(&etag_path, tag.as_bytes());
        } else {
            let _ = std::fs::remove_file(&etag_path);
        }
    }

    pub(crate) fn read_preview(&self, plain_name: &str) -> Option<(Vec<u8>, Option<String>)> {
        let key = Self::preview_key(plain_name);
        let dir = self.root.join("previews");
        let bytes = Self::read_limited(&dir.join(format!("{key}.png")), MAX_PREVIEW_BYTES)?;
        let etag = std::fs::read_to_string(dir.join(format!("{key}.etag")))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Some((bytes, etag))
    }

    pub(crate) fn write_preview(&self, plain_name: &str, bytes: &[u8], etag: Option<&str>) {
        if bytes.len() > MAX_PREVIEW_BYTES {
            return;
        }
        let key = Self::preview_key(plain_name);
        let dir = self.root.join("previews");
        Self::write_atomic(&dir.join(format!("{key}.png")), bytes);
        let etag_path = dir.join(format!("{key}.etag"));
        if let Some(tag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
            Self::write_atomic(&etag_path, tag.as_bytes());
        } else {
            let _ = std::fs::remove_file(&etag_path);
        }
    }
}

#[derive(Debug)]
pub(crate) enum FetchOutcome {
    NotModified,
    Bytes {
        bytes: Vec<u8>,
        etag: Option<String>,
    },
}

/// Fetches a single resource on `https://getsharex.com`, validating every redirect hop before following.
fn fetch_checked_with(
    url: &str,
    etag: Option<&str>,
    max_bytes: usize,
    timeout: Duration,
    mut send: impl FnMut(
        &str,
        &[(String, String)],
        usize,
        Duration,
    ) -> Result<http::ResponseInfo, String>,
) -> Result<FetchOutcome, FetchError> {
    let mut current = validate_getsharex_https_url(url)?;
    let mut headers = Vec::new();
    if let Some(tag) = etag.map(str::trim).filter(|s| !s.is_empty()) {
        headers.push(("If-None-Match".to_owned(), tag.to_owned()));
    }
    for _ in 0..=MAX_REDIRECTS {
        let resp = send(&current, &headers, max_bytes, timeout).map_err(|msg| {
            if msg.contains("exceeds maximum allowed size") {
                FetchError::TooLarge(max_bytes)
            } else {
                FetchError::Network(msg)
            }
        })?;
        // Check 304 before the generic 3xx redirect range so ETag revalidation succeeds.
        if resp.status == 304 {
            return Ok(FetchOutcome::NotModified);
        }
        if (300..400).contains(&resp.status) {
            let Some(location) = resp.header("location") else {
                return Err(FetchError::HttpStatus(resp.status));
            };
            current = resolve_same_origin_redirect(&current, location)?;
            continue;
        }
        if !resp.is_success() {
            return Err(FetchError::HttpStatus(resp.status));
        }
        if resp.bytes.len() > max_bytes {
            return Err(FetchError::TooLarge(max_bytes));
        }
        let next_etag = resp.header("etag").map(str::to_owned);
        return Ok(FetchOutcome::Bytes {
            bytes: resp.bytes,
            etag: next_etag,
        });
    }
    Err(FetchError::TooManyRedirects)
}

fn fetch_checked(
    job: &Job,
    url: &str,
    etag: Option<&str>,
    max_bytes: usize,
    timeout: Duration,
) -> Result<FetchOutcome, FetchError> {
    fetch_checked_with(url, etag, max_bytes, timeout, |u, headers, limit, t| {
        http::send_no_redirect_limited(job, Method::Get, u, headers, limit, t)
            .map_err(|e| e.to_string())
    })
}

#[derive(Clone, Debug)]
pub(crate) struct CatalogLoad {
    pub catalog: Catalog,
    pub offline: bool,
}

/// Loads `image-effects.json` with ETag validation and offline cache fallback.
pub(crate) fn load_catalog_with(
    cache: Option<&CacheStore>,
    proxy: Option<ProxySettings>,
    fetch: impl FnOnce(&Job, &str, Option<&str>, usize, Duration) -> Result<FetchOutcome, FetchError>,
) -> Result<CatalogLoad, FetchError> {
    let cached = cache.and_then(CacheStore::read_list);
    let cached_etag = cached.as_ref().and_then(|(_, tag)| tag.as_deref());
    let job = Job {
        proxy,
        ..Default::default()
    };
    match fetch(&job, LIST_URL, cached_etag, MAX_LIST_BYTES, LIST_TIMEOUT) {
        Ok(FetchOutcome::NotModified) => {
            if let Some((bytes, _)) = cached {
                let catalog = parse_catalog(&bytes)?;
                Ok(CatalogLoad {
                    catalog,
                    offline: false,
                })
            } else {
                Err(FetchError::InvalidCatalog(
                    "Server returned 304 with no cache.".to_owned(),
                ))
            }
        }
        Ok(FetchOutcome::Bytes { bytes, etag }) => {
            let catalog = parse_catalog(&bytes)?;
            if let Some(store) = cache {
                store.write_list(&bytes, etag.as_deref());
            }
            Ok(CatalogLoad {
                catalog,
                offline: false,
            })
        }
        Err(FetchError::UnsupportedVersion(v)) => Err(FetchError::UnsupportedVersion(v)),
        Err(err) => {
            if let Some((bytes, _)) = cached
                && let Ok(catalog) = parse_catalog(&bytes)
            {
                return Ok(CatalogLoad {
                    catalog,
                    offline: true,
                });
            }
            Err(err)
        }
    }
}

fn load_catalog(
    cache: Option<&CacheStore>,
    proxy: Option<ProxySettings>,
) -> Result<CatalogLoad, FetchError> {
    load_catalog_with(cache, proxy, fetch_checked)
}

/// Decodes a preview PNG with strict dimension and decoded-memory limits, returning a display-sized
/// image so full-resolution images never accumulate in memory.
pub(crate) fn decode_preview_bounded(bytes: &[u8]) -> Option<RgbaImage> {
    use image::ImageDecoder;
    if bytes.len() > MAX_PREVIEW_BYTES {
        return None;
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PREVIEW_DIM);
    limits.max_image_height = Some(MAX_PREVIEW_DIM);
    limits.max_alloc = Some(MAX_PREVIEW_DECODED_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || w > MAX_PREVIEW_DIM
        || h > MAX_PREVIEW_DIM
        || decoder.total_bytes() > MAX_PREVIEW_DECODED_BYTES
    {
        return None;
    }
    let img = image::DynamicImage::from_decoder(decoder).ok()?;
    let sized = if img.width() > PREVIEW_THUMB_MAX_W || img.height() > PREVIEW_THUMB_MAX_H {
        img.thumbnail(PREVIEW_THUMB_MAX_W, PREVIEW_THUMB_MAX_H)
    } else {
        img
    };
    Some(sized.into_rgba8())
}

fn fetch_preview_image(
    cache: Option<&CacheStore>,
    proxy: Option<ProxySettings>,
    plain_name: &str,
) -> Option<RgbaImage> {
    let cached = cache.and_then(|c| c.read_preview(plain_name));
    let cached_etag = cached.as_ref().and_then(|(_, tag)| tag.as_deref());
    let url = build_asset_url(PREVIEWS_PREFIX, plain_name);
    let job = Job {
        proxy,
        ..Default::default()
    };
    let bytes = match fetch_checked(&job, &url, cached_etag, MAX_PREVIEW_BYTES, PREVIEW_TIMEOUT) {
        Ok(FetchOutcome::NotModified) => cached.map(|(b, _)| b)?,
        Ok(FetchOutcome::Bytes { bytes, etag }) => {
            if let Some(store) = cache {
                store.write_preview(plain_name, &bytes, etag.as_deref());
            }
            bytes
        }
        Err(_) => cached.map(|(b, _)| b)?,
    };
    decode_preview_bounded(&bytes)
}

fn download_package_bytes(
    proxy: Option<ProxySettings>,
    plain_name: &str,
) -> Result<Vec<u8>, FetchError> {
    let url = build_asset_url(EFFECTS_PREFIX, plain_name);
    let job = Job {
        proxy,
        ..Default::default()
    };
    match fetch_checked(&job, &url, None, MAX_PACKAGE_BYTES, PACKAGE_TIMEOUT)? {
        FetchOutcome::Bytes { bytes, .. } => Ok(bytes),
        FetchOutcome::NotModified => Err(FetchError::HttpStatus(304)),
    }
}

fn loaded_catalog_files() -> HashSet<String> {
    let cfg = crate::store_settings::load_app_config();
    cfg.default_task_settings
        .image()
        .image_effect_presets
        .iter()
        .filter_map(preset_catalog_file)
        .map(|s| s.to_ascii_lowercase())
        .collect()
}

#[derive(Clone, Default)]
pub(crate) struct PreviewCache {
    entries: HashMap<String, Option<Arc<RgbaImage>>>,
    order: VecDeque<String>,
    total_bytes: usize,
}

impl PreviewCache {
    fn image_bytes(img: &Option<Arc<RgbaImage>>) -> usize {
        img.as_ref().map_or(0, |a| a.len())
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Option<Arc<RgbaImage>>> {
        self.entries.get(key)
    }

    pub(crate) fn clear_failed(&mut self) {
        self.entries.retain(|_, v| v.is_some());
        self.order.retain(|k| self.entries.contains_key(k));
    }

    pub(crate) fn insert(
        &mut self,
        key: String,
        img: Option<Arc<RgbaImage>>,
        protected: Option<&str>,
    ) {
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(Self::image_bytes(&prev));
            self.order.retain(|k| k != &key);
        }
        let added_bytes = Self::image_bytes(&img);
        self.entries.insert(key.clone(), img);
        self.order.push_back(key);
        self.total_bytes = self.total_bytes.saturating_add(added_bytes);
        self.evict(protected);
    }

    fn evict(&mut self, protected: Option<&str>) {
        let mut attempts = self.order.len();
        while attempts > 0
            && (self.entries.len() > MAX_CACHED_PREVIEWS
                || self.total_bytes > MAX_PREVIEW_MEMORY_BYTES)
        {
            attempts -= 1;
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if protected == Some(oldest.as_str()) {
                self.order.push_back(oldest);
                continue;
            }
            if let Some(removed) = self.entries.remove(&oldest) {
                self.total_bytes = self.total_bytes.saturating_sub(Self::image_bytes(&removed));
            }
        }
    }
}

fn format_error_for_user(err: &FetchError) -> String {
    match err {
        FetchError::UnsupportedVersion(v) => {
            tr(s::ImageEffectsBrowserWindow_Unsupported_version).replace("{0}", &v.to_string())
        }
        FetchError::Network(_) => tr(s::ImageEffectsBrowserWindow_Offline).to_owned(),
        _ => tr(s::ImageEffectsBrowserWindow_Error).replace("{0}", &err.to_string()),
    }
}

/// Dedicated online browser window for ShareX Image Effects (`https://getsharex.com/image-effects.json`).
pub(crate) fn image_effects_browser_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;

    let loading = signal(false);
    let offline = signal(false);
    let error_msg = signal(Option::<String>::None);
    let catalog = signal(Option::<Catalog>::None);
    let search_query = signal(String::new());
    let selected_cat = signal(Option::<String>::None);
    let selected_name = signal(Option::<String>::None);
    let current_page = signal(0usize);
    let loaded_names = signal(HashSet::<String>::new());
    let busy_loading_effect = signal(Option::<String>::None);
    let action_status = signal(String::new());
    let previews = signal_with(PreviewCache::default(), SignalEquals::Never);
    // Non-reactive set so queueing previews inside `dynamic(...)` never triggers re-entrant signal writes.
    let preview_inflight = std::rc::Rc::new(std::cell::RefCell::new(HashSet::<String>::new()));
    let fetch_started = signal(false);
    // Run async tasks under the app owner (outside `dynamic(...)`) so reactive redraws never cancel them.
    let task_owner = store
        .app_owner
        .filter(nsh_core::element::Owner::is_live)
        .unwrap_or_else(nsh_core::element::Owner::current);

    let cache = CacheStore::default_dir().map(CacheStore::new);

    let start_fetch_catalog = {
        let cache = cache.clone();
        move || {
            if loading.get_untracked() {
                return;
            }
            loading.set(true);
            error_msg.set(None);
            offline.set(false);
            previews.update(PreviewCache::clear_failed);
            loaded_names.set(loaded_catalog_files());
            let cache_bg = cache.clone();
            let proxy = crate::store_settings::job_proxy();
            task_owner.run(|| {
                let job = blocking(move || load_catalog(cache_bg.as_ref(), proxy));
                spawn(async move {
                    match job.await {
                        Ok(Ok(loaded)) => {
                            offline.set(loaded.offline);
                            let first_name = loaded.catalog.effects.first().map(|e| e.name.clone());
                            catalog.set(Some(loaded.catalog));
                            if selected_name.with_untracked(|s| s.is_none()) {
                                selected_name.set(first_name);
                            }
                            error_msg.set(None);
                        }
                        Ok(Err(err)) => {
                            error_msg.set(Some(format_error_for_user(&err)));
                        }
                        Err(err) => {
                            error_msg.set(Some(
                                tr(s::ImageEffectsBrowserWindow_Error)
                                    .replace("{0}", &err.to_string()),
                            ));
                        }
                    }
                    loading.set(false);
                });
            });
        }
    };

    let request_preview = {
        let cache = cache.clone();
        let preview_inflight = preview_inflight.clone();
        move |plain_name: String, protected: Option<String>| {
            let already_done = previews.with_untracked(|m| m.contains(&plain_name));
            let already_busy = {
                let busy = preview_inflight.borrow();
                busy.contains(&plain_name) || busy.len() >= 4
            };
            if already_done || already_busy {
                return;
            }
            preview_inflight.borrow_mut().insert(plain_name.clone());
            let cache_bg = cache.clone();
            let proxy = crate::store_settings::job_proxy();
            let key = plain_name.clone();
            let inflight_done = preview_inflight.clone();
            task_owner.run(|| {
                let job = blocking(move || fetch_preview_image(cache_bg.as_ref(), proxy, &key));
                spawn(async move {
                    // Always record completion (even on failure) so the slot is freed and the queue advances.
                    let decoded = job.await.ok().flatten().map(Arc::new);
                    inflight_done.borrow_mut().remove(&plain_name);
                    previews.update(|m| {
                        m.insert(plain_name.clone(), decoded, protected.as_deref());
                    });
                });
            });
        }
    };

    let load_effect = move |eff: CatalogEffect| {
        if busy_loading_effect.with_untracked(|b| b.is_some()) {
            return;
        }
        let existing_match = {
            let cfg = crate::store_settings::load_app_config();
            let presets = cfg.default_task_settings.image().image_effect_presets;
            find_preset_by_catalog_file(&presets, &eff.file_name)
                .map(|idx| (idx, presets[idx].name.clone()))
        };
        if let Some((idx, existing_name)) = existing_match {
            crate::store_settings::update_app_config(move |cfg| {
                let mut img = cfg.default_task_settings.image();
                img.selected_image_effect_preset = idx as i32;
                cfg.default_task_settings.image_settings = Some(img);
            });
            store.selected_image_effect_preset.set(idx as i32);
            tools.image_effects_presets_rev.update(|n| *n += 1);
            tools.image_effects_open.set(true);
            action_status.set(
                tr(s::ImageEffectsBrowserWindow_Selected_status).replace("{0}", &existing_name),
            );
            return;
        }

        let name = eff.name.clone();
        let title = eff.title.clone();
        let file_name = eff.file_name.clone();
        let file_name_for_cfg = file_name.clone();
        busy_loading_effect.set(Some(name.clone()));
        action_status.set(tr(s::ImageEffectsBrowserWindow_Loading_effect).replace("{0}", &title));
        let proxy = crate::store_settings::job_proxy();
        let dir = effects_folder();
        // Run under `task_owner` so setting `busy_loading_effect` (which redraws `dynamic`) never cancels the load.
        task_owner.run(|| {
            let job = blocking(
                move || -> Result<(ImageEffectPreset, Option<PathBuf>), String> {
                    let bytes =
                        download_package_bytes(proxy, &file_name).map_err(|e| e.to_string())?;
                    let mut single = Vec::new();
                    let (_outcome, pkg_dir) = import_sxie_bytes_with_catalog(
                        &bytes,
                        &name,
                        Some(&file_name),
                        &mut single,
                        &dir,
                        DuplicatePolicy::AddUnique,
                    )?;
                    let preset = single
                        .into_iter()
                        .next()
                        .ok_or_else(|| "Empty preset.".to_owned())?;
                    Ok((preset, pkg_dir))
                },
            );
            spawn(async move {
                match job.await {
                    Ok(Ok((mut preset, pkg_dir))) => {
                        let mut outcome_res: Option<ImportOutcome> = None;
                        let mut synced_names: Option<Vec<String>> = None;
                        let mut discard_pkg_dir = false;
                        crate::store_settings::update_app_config(|cfg| {
                            let mut img = cfg.default_task_settings.image();
                            let mut presets = std::mem::take(&mut img.image_effect_presets);
                            if presets.is_empty() {
                                presets = sharex_core::image_effects::default_presets();
                            }
                            if let Some(idx) =
                                find_preset_by_catalog_file(&presets, &file_name_for_cfg)
                            {
                                discard_pkg_dir = true;
                                let existing = presets[idx].name.clone();
                                synced_names =
                                    Some(presets.iter().map(|p| p.name.clone()).collect());
                                img.image_effect_presets = presets;
                                img.selected_image_effect_preset = idx as i32;
                                cfg.default_task_settings.image_settings = Some(img);
                                outcome_res = Some(ImportOutcome::AlreadyLoaded {
                                    index: idx,
                                    name: existing,
                                });
                            } else {
                                let final_name = unique_preset_name(&presets, &preset.name);
                                preset.name = final_name.clone();
                                let idx = presets.len();
                                presets.push(preset);
                                synced_names =
                                    Some(presets.iter().map(|p| p.name.clone()).collect());
                                img.image_effect_presets = presets;
                                img.selected_image_effect_preset = idx as i32;
                                cfg.default_task_settings.image_settings = Some(img);
                                outcome_res = Some(ImportOutcome::Added {
                                    index: idx,
                                    name: final_name,
                                });
                            }
                        });
                        if discard_pkg_dir && let Some(dir) = pkg_dir {
                            let _ = std::fs::remove_dir_all(dir);
                        }
                        if let Some(names) = synced_names {
                            store.image_effect_presets.set(names);
                        }
                        match outcome_res {
                            Some(ImportOutcome::Added {
                                name: imported_name,
                                index,
                            }) => {
                                store.selected_image_effect_preset.set(index as i32);
                                tools.image_effects_presets_rev.update(|n| *n += 1);
                                tools.image_effects_open.set(true);
                                loaded_names.set(loaded_catalog_files());
                                action_status.set(
                                    tr(s::ImageEffectsBrowserWindow_Loaded_status)
                                        .replace("{0}", &imported_name),
                                );
                            }
                            Some(ImportOutcome::AlreadyLoaded {
                                name: existing_name,
                                index,
                            }) => {
                                store.selected_image_effect_preset.set(index as i32);
                                tools.image_effects_presets_rev.update(|n| *n += 1);
                                tools.image_effects_open.set(true);
                                loaded_names.set(loaded_catalog_files());
                                action_status.set(
                                    tr(s::ImageEffectsBrowserWindow_Selected_status)
                                        .replace("{0}", &existing_name),
                                );
                            }
                            None => {
                                action_status.set(
                                    tr(s::ImageEffectsBrowserWindow_Download_failed)
                                        .replace("{0}", "Config update did not run."),
                                );
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        action_status.set(
                            tr(s::ImageEffectsBrowserWindow_Download_failed).replace("{0}", &err),
                        );
                    }
                    Err(err) => {
                        action_status.set(
                            tr(s::ImageEffectsBrowserWindow_Download_failed)
                                .replace("{0}", &err.to_string()),
                        );
                    }
                }
                busy_loading_effect.set(None);
            });
        });
    };

    tool_window(
        "image-effects-browser-window",
        tr(s::ImageEffectsBrowserWindow_Title),
        1040.0,
        700.0,
        660.0,
        500.0,
        tools.image_effects_browser_open,
        || {},
        move || {
            effect(move || {
                let _ = tools.image_effects_presets_rev.get();
                loaded_names.set(loaded_catalog_files());
            });
            effect(move || {
                let _ = search_query.get();
                let _ = selected_cat.get();
                current_page.set(0);
            });
            if !fetch_started.get_untracked() {
                fetch_started.set(true);
                start_fetch_catalog();
            } else {
                loaded_names.set(loaded_catalog_files());
            }

            // Keep the search input outside `dynamic(...)` so typing never loses focus.
            let cat_row = dynamic(move || {
                let cur_catalog = catalog.get();
                let cat_filter = selected_cat.get();
                let mut row = view().flex_row().flex_wrap().gap_1().child(choice_chip(
                    t,
                    tr(s::ImageEffectsBrowserWindow_All_categories),
                    move || selected_cat.with(|c| c.is_none()),
                    move || selected_cat.set(None),
                ));
                if let Some(ref cat_data) = cur_catalog {
                    for c in &cat_data.categories {
                        let cid = c.id.clone();
                        let is_cat_sel = cat_filter.as_deref() == Some(cid.as_str());
                        let title = c.title.clone();
                        row = row.child(choice_chip(
                            t,
                            title,
                            move || is_cat_sel,
                            move || selected_cat.set(Some(cid.clone())),
                        ));
                    }
                }
                row
            });

            let top_bar = view()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().flex_1().child(tool_input(
                            t,
                            search_query,
                            tr(s::ImageEffectsBrowserWindow_Search_placeholder),
                        )))
                        .child(when(
                            move || offline.get(),
                            move || {
                                status_badge(t, tr(s::ImageEffectsBrowserWindow_Offline_cached))
                            },
                        ))
                        .child(tool_icon_btn(
                            t,
                            i::REFRESH,
                            tr(s::ImageEffectsBrowserWindow_Refresh),
                            move || !loading.get(),
                            {
                                let f = start_fetch_catalog.clone();
                                move || f()
                            },
                        )),
                )
                .child(cat_row);

            let request_preview_dyn = request_preview.clone();
            let start_fetch_retry = start_fetch_catalog.clone();
            let content_area = dynamic(move || {
                let cur_catalog = catalog.get();
                let is_loading = loading.get();
                let cur_error = error_msg.get();
                let query = search_query.get().trim().to_lowercase();
                let cat_filter = selected_cat.get();
                let sel_name = selected_name.get();
                let loaded = loaded_names.get();
                let busy = busy_loading_effect.get();
                let prev_map = previews.get();
                let requested_page = current_page.get();

                let filtered: Vec<CatalogEffect> = cur_catalog
                    .as_ref()
                    .map(|c| {
                        c.effects
                            .iter()
                            .filter(|e| e.matches(&query, cat_filter.as_deref()))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();

                let total_pages = filtered.len().div_ceil(PAGE_SIZE).max(1);
                let page_idx = requested_page.min(total_pages - 1);
                let start = page_idx * PAGE_SIZE;
                let end = (start + PAGE_SIZE).min(filtered.len());
                let page_items = if start < filtered.len() {
                    &filtered[start..end]
                } else {
                    &[]
                };

                let selected_effect = sel_name
                    .as_deref()
                    .and_then(|n| filtered.iter().find(|e| e.name == n))
                    .or_else(|| page_items.first())
                    .or_else(|| filtered.first())
                    .cloned();
                let protected_preview = selected_effect
                    .as_ref()
                    .and_then(|e| e.preview_name.clone());

                if is_loading && cur_catalog.is_none() {
                    return card(t)
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(body_text(t, tr(s::ImageEffectsBrowserWindow_Loading)))
                        .into_element();
                }
                if let Some(ref err_text) = cur_error
                    && cur_catalog.is_none()
                {
                    let err_owned = err_text.clone();
                    let retry = start_fetch_retry.clone();
                    return card(t)
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(body_text(t, err_owned))
                        .child(tool_btn(
                            t,
                            Some(i::REFRESH),
                            tr(s::ImageEffectsBrowserWindow_Retry),
                            ActionVariant::Primary,
                            || true,
                            move || retry(),
                        ))
                        .into_element();
                }
                if filtered.is_empty() {
                    return card(t)
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(body_text(t, tr(s::ImageEffectsBrowserWindow_No_results)))
                        .into_element();
                }

                // Queue only previews for the active page plus the selected effect (bounded memory).
                if let Some(ref pn) = protected_preview
                    && !prev_map.contains(pn)
                {
                    request_preview_dyn(pn.clone(), protected_preview.clone());
                }

                let mut grid = view().flex_row().flex_wrap().gap_2();
                for eff in page_items.iter() {
                    let eff_name = eff.name.clone();
                    let eff_title = eff.title.clone();
                    let eff_author = eff
                        .author
                        .as_deref()
                        .map(|a| tr(s::ImageEffectsBrowserWindow_By_author).replace("{0}", a))
                        .unwrap_or_default();
                    let is_selected = selected_effect
                        .as_ref()
                        .is_some_and(|s_eff| s_eff.name == eff.name);
                    let is_loaded = loaded.contains(&eff.file_name.to_ascii_lowercase());
                    let preview_entry = eff.preview_name.as_ref().and_then(|pn| prev_map.get(pn));
                    let preview_arc = preview_entry.and_then(|opt| opt.clone());
                    if preview_entry.is_none()
                        && let Some(ref pn) = eff.preview_name
                    {
                        request_preview_dyn(pn.clone(), protected_preview.clone());
                    }

                    let a11y = if let Some(ref a) = eff.author {
                        format!("{eff_title}, {a}")
                    } else {
                        eff_title.clone()
                    };
                    let thumb: AnyElement = if let Some(img) = preview_arc {
                        canvas(move || {
                            let mut p = Painter::new();
                            let src = rgba_to_src(&img);
                            let (ox, oy, dw, dh) =
                                fit_rect(img.width() as f32, img.height() as f32, 168.0, 104.0);
                            p = p.draw_image_src(
                                &src,
                                bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                            );
                            p
                        })
                        .w(px(168.0))
                        .h(px(104.0))
                        .into_element()
                    } else {
                        view()
                            .w(px(168.0))
                            .h(px(104.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .bg(move || t.bg_panel())
                            .child(caption(t, tr(s::ImageEffectsBrowserWindow_No_preview)))
                            .into_element()
                    };

                    grid = grid.child(
                        button()
                            .accessibility_label(a11y)
                            .on_press(move || {
                                selected_name.set(Some(eff_name.clone()));
                            })
                            .w(px(184.0))
                            .p_2()
                            .gap_1()
                            .rounded(px(6.0))
                            .bg(move || {
                                if is_selected {
                                    t.control_bg_hover()
                                } else {
                                    t.control_bg()
                                }
                            })
                            .border_1()
                            .border_color(move || {
                                if is_selected {
                                    t.accent_border()
                                } else {
                                    t.control_border()
                                }
                            })
                            .child(thumb)
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(
                                        text(eff_title)
                                            .text_size(px(12.0))
                                            .text_color(move || t.text()),
                                    )
                                    .child(when(
                                        move || is_loaded,
                                        move || {
                                            status_badge(
                                                t,
                                                tr(s::ImageEffectsBrowserWindow_Loaded_badge),
                                            )
                                        },
                                    )),
                            )
                            .child(caption(t, eff_author)),
                    );
                }

                let preview_pane = if let Some(ref eff) = selected_effect {
                    let eff_clone = eff.clone();
                    let is_loaded = loaded.contains(&eff.file_name.to_ascii_lowercase());
                    let is_busy_here = busy.is_some();
                    let big_img = eff
                        .preview_name
                        .as_ref()
                        .and_then(|pn| prev_map.get(pn))
                        .and_then(|opt| opt.clone());
                    let big_preview: AnyElement = if let Some(img) = big_img {
                        canvas(move || {
                            let mut p = Painter::new();
                            let src = rgba_to_src(&img);
                            let (ox, oy, dw, dh) =
                                fit_rect(img.width() as f32, img.height() as f32, 300.0, 240.0);
                            p = p.draw_image_src(
                                &src,
                                bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                            );
                            p
                        })
                        .w(px(300.0))
                        .h(px(240.0))
                        .into_element()
                    } else {
                        view()
                            .w(px(300.0))
                            .h(px(240.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .bg(move || t.bg_panel())
                            .child(caption(t, tr(s::ImageEffectsBrowserWindow_No_preview)))
                            .into_element()
                    };
                    let author_line = eff
                        .author
                        .as_deref()
                        .map(|a| tr(s::ImageEffectsBrowserWindow_By_author).replace("{0}", a))
                        .unwrap_or_default();
                    let tags_line = eff.tags.join(", ");
                    let has_author = !author_line.is_empty();
                    let has_tags = !tags_line.is_empty();
                    let load_lbl = if is_loaded {
                        tr(s::ImageEffectsBrowserWindow_Select_preset)
                    } else {
                        tr(s::ImageEffectsBrowserWindow_Load)
                    };
                    card(t)
                        .w(px(332.0))
                        .gap_2()
                        .child(big_preview)
                        .child(panel_heading(t, eff.title.clone()))
                        .child(when(
                            move || has_author,
                            move || caption(t, author_line.clone()),
                        ))
                        .child(when(
                            move || has_tags,
                            move || caption(t, tags_line.clone()),
                        ))
                        .child(tool_btn(
                            t,
                            Some(if is_loaded { i::CHECK } else { i::DOWNLOAD }),
                            load_lbl,
                            ActionVariant::Primary,
                            move || !is_busy_here,
                            move || load_effect(eff_clone.clone()),
                        ))
                        .into_element()
                } else {
                    card(t)
                        .w(px(332.0))
                        .items_center()
                        .justify_center()
                        .child(caption(t, tr(s::ImageEffectsBrowserWindow_Select_effect)))
                        .into_element()
                };

                let pager = when(
                    move || total_pages > 1,
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .pt_2()
                            .child(tool_icon_btn(
                                t,
                                i::CHEVRON_LEFT,
                                tr(s::ImageEffectsBrowserWindow_Previous_page),
                                move || page_idx > 0,
                                move || current_page.set(page_idx.saturating_sub(1)),
                            ))
                            .child(caption(t, format!("{} / {}", page_idx + 1, total_pages)))
                            .child(tool_icon_btn(
                                t,
                                i::CHEVRON_RIGHT,
                                tr(s::ImageEffectsBrowserWindow_Next_page),
                                move || page_idx + 1 < total_pages,
                                move || current_page.set((page_idx + 1).min(total_pages - 1)),
                            ))
                    },
                );

                let left_col = view()
                    .flex_1()
                    .min_w(px(280.0))
                    .min_h(px(0.0))
                    .h_full()
                    .gap_2()
                    .child(scroll().flex_1().min_h(px(0.0)).child(grid))
                    .child(pager);

                view()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex_row()
                    .gap_3()
                    .child(left_col)
                    .child(view().w(px(332.0)).flex_shrink_0().child(preview_pane))
                    .into_element()
            });

            let bottom = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    view()
                        .flex_1()
                        .child(caption(t, move || action_status.get())),
                )
                .child(tool_btn(
                    t,
                    None,
                    tr(s::ImageEffectsBrowserWindow_Close),
                    ActionVariant::Secondary,
                    || true,
                    move || tools.image_effects_browser_open.set(false),
                ));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(top_bar)
                .child(content_area)
                .child(bottom)
                .into_element()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sharex-ie-browser-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn url_validation_allows_only_exact_https_getsharex_com() {
        assert!(validate_getsharex_https_url("https://getsharex.com/image-effects.json").is_ok());
        assert!(
            validate_getsharex_https_url("https://GETSHAREX.COM:443/image-effects/A.sxie").is_ok()
        );
        assert!(validate_getsharex_https_url("http://getsharex.com/image-effects.json").is_err());
        assert!(validate_getsharex_https_url("https://evil.example/image-effects.json").is_err());
        assert!(validate_getsharex_https_url("https://getsharex.com.evil.example/a.sxie").is_err());
        assert!(validate_getsharex_https_url("https://user@getsharex.com/a.sxie").is_err());
        assert!(validate_getsharex_https_url("https://getsharex.com:8443/a.sxie").is_err());
        assert!(validate_getsharex_https_url("https://getsharex.com\\evil").is_err());
    }

    #[test]
    fn redirect_validation_rejects_other_hosts_and_http_downgrade() {
        let base = "https://getsharex.com/image-effects.json";
        assert_eq!(
            resolve_same_origin_redirect(base, "/v2/image-effects.json").unwrap(),
            "https://getsharex.com/v2/image-effects.json"
        );
        assert!(resolve_same_origin_redirect(base, "https://other.example/evil.sxie").is_err());
        assert!(
            resolve_same_origin_redirect(base, "http://getsharex.com/image-effects.json").is_err()
        );
        assert!(resolve_same_origin_redirect(base, "//evil.example/x.sxie").is_err());
    }

    #[test]
    fn plain_asset_names_reject_traversal_and_build_from_fixed_base() {
        assert_eq!(
            parse_plain_asset_name("/image-effects/RegionCapture.sxie", EFFECTS_PREFIX, "sxie")
                .as_deref(),
            Some("RegionCapture.sxie")
        );
        assert_eq!(
            parse_plain_asset_name("/image-effects/Windows3.1.sxie", EFFECTS_PREFIX, "sxie")
                .as_deref(),
            Some("Windows3.1.sxie")
        );
        assert_eq!(
            parse_plain_asset_name("/image-effects/My%20Effect.sxie", EFFECTS_PREFIX, "sxie")
                .as_deref(),
            Some("My Effect.sxie")
        );
        assert_eq!(
            build_asset_url(EFFECTS_PREFIX, "My Effect.sxie"),
            "https://getsharex.com/image-effects/My%20Effect.sxie"
        );
        assert!(
            parse_plain_asset_name("/image-effects/../evil.sxie", EFFECTS_PREFIX, "sxie").is_none()
        );
        assert!(
            parse_plain_asset_name("/image-effects/%2e%2e/evil.sxie", EFFECTS_PREFIX, "sxie")
                .is_none()
        );
        assert!(
            parse_plain_asset_name("/image-effects/sub/a.sxie", EFFECTS_PREFIX, "sxie").is_none()
        );
        assert!(
            parse_plain_asset_name("/image-effects/a\\b.sxie", EFFECTS_PREFIX, "sxie").is_none()
        );
        assert!(
            parse_plain_asset_name("https://evil.example/a.sxie", EFFECTS_PREFIX, "sxie").is_none()
        );
        assert!(parse_plain_asset_name("/image-effects/a.png", EFFECTS_PREFIX, "sxie").is_none());
        assert!(
            parse_plain_asset_name("/image-effects/.hidden.sxie", EFFECTS_PREFIX, "sxie").is_none()
        );
    }

    #[test]
    fn parse_catalog_skips_bad_entries_and_rejects_unknown_version() {
        let bad_ver = br#"{"version":99,"categories":[],"effects":[]}"#;
        assert_eq!(
            parse_catalog(bad_ver).unwrap_err(),
            FetchError::UnsupportedVersion(99)
        );

        let mixed = br#"{
            "version": 1,
            "categories": [
                {"id": "borders", "title": "Borders"},
                {"id": "", "title": "Empty"},
                "not-an-object"
            ],
            "effects": [
                {"name": "Escape", "file": "/image-effects/../evil.sxie", "preview": null},
                {"name": "MissingFile"},
                {"name": "Good", "title": "Good effect", "author": "Jaex", "categories": ["borders", 42], "tags": ["a", null, "b"], "file": "/image-effects/Good.sxie", "preview": "/img/image-effects/Good.png"},
                {"name": "BadPreview", "file": "/image-effects/BadPreview.sxie", "preview": "https://evil.example/x.png"}
            ]
        }"#;
        let cat = parse_catalog(mixed).unwrap();
        assert_eq!(cat.categories.len(), 1);
        assert_eq!(cat.effects.len(), 2);
        assert_eq!(cat.effects[0].name, "Good");
        assert_eq!(cat.effects[0].categories, vec!["borders"]);
        assert_eq!(cat.effects[0].tags, vec!["a", "b"]);
        assert_eq!(cat.effects[0].preview_name.as_deref(), Some("Good.png"));
        assert_eq!(cat.effects[1].name, "BadPreview");
        assert_eq!(cat.effects[1].preview_name, None);
    }

    #[test]
    fn offline_cache_and_etag_304_work() {
        let dir = temp_dir("cache");
        let cache = CacheStore::new(dir.clone());
        let json = br#"{"version":1,"categories":[{"id":"fun","title":"Fun"}],"effects":[{"name":"Demo","title":"Demo","author":"Jaex","categories":["fun"],"tags":["test"],"file":"/image-effects/Demo.sxie","preview":null}]}"#;
        cache.write_list(json, Some("\"etag-1\""));

        // 304 uses cached list and marks online.
        let mut saw_etag = None;
        let loaded = load_catalog_with(Some(&cache), None, |_job, _url, etag, _max, _timeout| {
            saw_etag = etag.map(str::to_owned);
            Ok(FetchOutcome::NotModified)
        })
        .unwrap();
        assert_eq!(saw_etag.as_deref(), Some("\"etag-1\""));
        assert!(!loaded.offline);
        assert_eq!(loaded.catalog.effects.len(), 1);

        // Network error falls back to cache and marks offline.
        let loaded_offline =
            load_catalog_with(Some(&cache), None, |_job, _url, _etag, _max, _timeout| {
                Err(FetchError::Network("offline".to_owned()))
            })
            .unwrap();
        assert!(loaded_offline.offline);
        assert_eq!(loaded_offline.catalog.effects[0].name, "Demo");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_never_overwrites_on_local_and_deduplicates_on_browser() {
        let dir = temp_dir("import");
        let effects_dir = dir.join("ImageEffects");
        let sxie = dir.join("Demo.sxie");
        sharex_image_effects::package::package(&sxie, r#"{"Name":"Demo","Effects":[]}"#, None)
            .unwrap();
        let mut presets = Vec::new();
        let first = import_sxie_file(
            &sxie,
            &mut presets,
            &effects_dir,
            DuplicatePolicy::AddUnique,
        )
        .unwrap();
        assert_eq!(
            first,
            ImportOutcome::Added {
                index: 0,
                name: "Demo".to_owned()
            }
        );
        let second = import_sxie_file(
            &sxie,
            &mut presets,
            &effects_dir,
            DuplicatePolicy::AddUnique,
        )
        .unwrap();
        assert_eq!(
            second,
            ImportOutcome::Added {
                index: 1,
                name: "Demo (2)".to_owned()
            }
        );
        let browser = import_sxie_file(
            &sxie,
            &mut presets,
            &effects_dir,
            DuplicatePolicy::SelectExisting,
        )
        .unwrap();
        assert_eq!(
            browser,
            ImportOutcome::AlreadyLoaded {
                index: 0,
                name: "Demo".to_owned()
            }
        );
        assert_eq!(presets.len(), 2);

        // Broken zip fails cleanly.
        let broken = dir.join("broken.sxie");
        std::fs::write(&broken, b"not a zip").unwrap();
        assert!(
            import_sxie_file(
                &broken,
                &mut presets,
                &effects_dir,
                DuplicatePolicy::AddUnique
            )
            .is_err()
        );

        // Oversize bytes rejected.
        let huge = vec![0u8; MAX_PACKAGE_BYTES + 1];
        assert!(
            import_sxie_bytes(
                &huge,
                "huge",
                &mut presets,
                &effects_dir,
                DuplicatePolicy::SelectExisting
            )
            .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unicode_near_asset_suffix_boundary_does_not_panic() {
        // "aééé" is 7 bytes; 7 - 5 = 2 falls inside the first 'é' (bytes 1..3).
        assert!(parse_plain_asset_name("/image-effects/aééé", EFFECTS_PREFIX, "sxie").is_none());
        assert_eq!(
            parse_plain_asset_name("/image-effects/Café.sxie", EFFECTS_PREFIX, "sxie").as_deref(),
            Some("Café.sxie")
        );
    }

    #[test]
    fn fetch_checked_handles_http_304_and_clears_stale_etag() {
        let res = fetch_checked_with(
            LIST_URL,
            Some("\"etag-1\""),
            MAX_LIST_BYTES,
            LIST_TIMEOUT,
            |_url, headers, _limit, _timeout| {
                assert!(
                    headers
                        .iter()
                        .any(|(k, v)| k == "If-None-Match" && v == "\"etag-1\"")
                );
                Ok(http::ResponseInfo {
                    status: 304,
                    status_text: "Not Modified".to_owned(),
                    url: LIST_URL.to_owned(),
                    headers: Vec::new(),
                    text: String::new(),
                    bytes: Vec::new(),
                })
            },
        )
        .unwrap();
        assert!(matches!(res, FetchOutcome::NotModified));

        let dir = temp_dir("etag-clear");
        let cache = CacheStore::new(dir.clone());
        cache.write_list(b"{}", Some("\"old\""));
        assert_eq!(cache.read_list().unwrap().1.as_deref(), Some("\"old\""));
        cache.write_list(b"{}", None);
        assert_eq!(cache.read_list().unwrap().1, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_preview_decode_downscales_large_images() {
        let big = image::RgbaImage::new(1200, 900);
        let mut png = Vec::new();
        big.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let decoded = decode_preview_bounded(&png).unwrap();
        assert!(decoded.width() <= PREVIEW_THUMB_MAX_W);
        assert!(decoded.height() <= PREVIEW_THUMB_MAX_H);
    }

    #[test]
    fn catalog_identity_tracks_online_effect_separately_from_local_name() {
        let dir = temp_dir("catalog-id");
        let effects_dir = dir.join("ImageEffects");
        let sxie_path = dir.join("Demo.sxie");
        sharex_image_effects::package::package(&sxie_path, r#"{"Name":"Demo","Effects":[]}"#, None)
            .unwrap();
        let zip_bytes = std::fs::read(&sxie_path).unwrap();

        // Unrelated local preset with the same display name.
        let mut presets = vec![ImageEffectPreset {
            name: "Demo".to_owned(),
            effects: Vec::new(),
            other: Vec::new(),
        }];
        assert!(find_preset_by_catalog_file(&presets, "Demo.sxie").is_none());

        // First import adds online effect with a unique name and CatalogFile tag.
        let (first, _) = import_sxie_bytes_with_catalog(
            &zip_bytes,
            "Demo",
            Some("Demo.sxie"),
            &mut presets,
            &effects_dir,
            DuplicatePolicy::SelectExisting,
        )
        .unwrap();
        assert_eq!(
            first,
            ImportOutcome::Added {
                index: 1,
                name: "Demo (2)".to_owned()
            }
        );
        assert_eq!(find_preset_by_catalog_file(&presets, "Demo.sxie"), Some(1));

        // Renaming the imported preset still tracks it by CatalogFile.
        presets[1].name = "My Renamed Demo".to_owned();
        let (repeat, _) = import_sxie_bytes_with_catalog(
            &zip_bytes,
            "Demo",
            Some("Demo.sxie"),
            &mut presets,
            &effects_dir,
            DuplicatePolicy::SelectExisting,
        )
        .unwrap();
        assert_eq!(
            repeat,
            ImportOutcome::AlreadyLoaded {
                index: 1,
                name: "My Renamed Demo".to_owned()
            }
        );
        assert_eq!(presets.len(), 2);

        // Invalid package with bundled image leaves zero files in effects_folder.
        let asset_dir = dir.join("Asset");
        std::fs::create_dir_all(&asset_dir).unwrap();
        std::fs::write(asset_dir.join("pic.png"), b"png").unwrap();
        let bad_path = dir.join("Bad.sxie");
        sharex_image_effects::package::package(&bad_path, "{broken", Some(&asset_dir)).unwrap();
        let bad_zip = std::fs::read(&bad_path).unwrap();
        assert!(
            import_sxie_bytes_with_catalog(
                &bad_zip,
                "Bad",
                Some("Bad.sxie"),
                &mut presets,
                &effects_dir,
                DuplicatePolicy::AddUnique,
            )
            .is_err()
        );
        let leftover: Vec<_> = std::fs::read_dir(&effects_dir).unwrap().flatten().collect();
        assert!(
            leftover.is_empty(),
            "expected clean effects folder, got {leftover:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_import_strips_embedded_catalog_identity() {
        let dir = temp_dir("strip-cat-id");
        let effects_dir = dir.join("ImageEffects");
        let sxie_path = dir.join("Spoofed.sxie");
        sharex_image_effects::package::package(
            &sxie_path,
            r#"{"Name":"Spoofed","Effects":[],"CatalogFile":"RegionCapture.sxie"}"#,
            None,
        )
        .unwrap();
        let mut presets = Vec::new();
        import_sxie_file(
            &sxie_path,
            &mut presets,
            &effects_dir,
            DuplicatePolicy::AddUnique,
        )
        .unwrap();
        assert!(find_preset_by_catalog_file(&presets, "RegionCapture.sxie").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_cache_enforces_count_and_byte_budget_and_keeps_selected() {
        let mut cache = PreviewCache::default();
        let protected = "keep.png";
        cache.insert(
            protected.to_owned(),
            Some(Arc::new(image::RgbaImage::new(16, 16))),
            Some(protected),
        );
        for i in 0..(MAX_CACHED_PREVIEWS + 10) {
            cache.insert(
                format!("p{i}.png"),
                Some(Arc::new(image::RgbaImage::new(16, 16))),
                Some(protected),
            );
        }
        assert!(cache.entries.len() <= MAX_CACHED_PREVIEWS);
        assert!(cache.contains(protected));

        // Byte budget: 500x500 RGBA = 1 MiB each; inserting 40 exceeds 32 MiB.
        let mut byte_cache = PreviewCache::default();
        for i in 0..40 {
            byte_cache.insert(
                format!("big{i}.png"),
                Some(Arc::new(image::RgbaImage::new(500, 500))),
                None,
            );
        }
        assert!(byte_cache.total_bytes <= MAX_PREVIEW_MEMORY_BYTES);
    }
}
