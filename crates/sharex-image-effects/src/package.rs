//! Image effect packages (`ImageEffectPackager`): a `.sxie` file is a zip of the preset (`Config.json`) and the images
//! its effects draw, kept in a folder under the image effects folder (`%ShareXImageEffects%`).

use sharex_core::image_effects::ImageEffectPreset;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

/// `ImageEffectPackager.ConfigFileName`.
pub const CONFIG_FILE_NAME: &str = "Config.json";

/// `ZipManager.Extract`'s limit for a package (`maxUncompressedSize: 100_000_000`).
pub const MAX_UNCOMPRESSED: u64 = 100_000_000;

/// The preset as a package holds it (`JsonHelpers.SerializeToString(preset, binder: ImageEffectsSerializationBinder)`):
/// indented, each effect's `$type` only its class name (`KnownTypesSerializationBinder.BindToName`).
pub fn package_json(preset: &ImageEffectPreset) -> String {
    let mut preset = preset.clone();
    // Never leak a local browser catalog identity into exported packages.
    preset.other.retain(|(k, _)| k != "CatalogFile");
    for effect in &mut preset.effects {
        let short = effect.type_name().to_string();
        effect.set_raw("$type", serde_json::Value::String(short));
    }
    serde_json::to_string_pretty(&preset).unwrap_or_default()
}

/// `ImageEffectPackager.Package`: `Config.json` and every image file under `assets` (named from the assets folder's
/// own name down, so they extract into a folder of that name).
pub fn package(output: &Path, json: &str, assets: Option<&Path>) -> std::io::Result<()> {
    let file = std::fs::File::create(output)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(CONFIG_FILE_NAME, options)
        .map_err(std::io::Error::other)?;
    zip.write_all(json.as_bytes())?;
    if let Some(assets) = assets.filter(|a| a.is_dir()) {
        let parent = assets.parent().unwrap_or(assets);
        let mut files = Vec::new();
        collect_files(assets, &mut files);
        for path in files
            .into_iter()
            .filter(|p| sharex_core::files::is_image_file(p))
        {
            let Ok(relative) = path.strip_prefix(parent) else {
                continue;
            };
            let name = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            zip.start_file(name, options)
                .map_err(std::io::Error::other)?;
            zip.write_all(&std::fs::read(&path)?)?;
        }
    }
    zip.finish().map_err(std::io::Error::other)?;
    Ok(())
}

fn collect_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect_files(&path, out),
            Ok(t) if t.is_file() => out.push(path),
            _ => {}
        }
    }
}

/// A package extracted into a private staging directory inside the effects folder.
/// Dropping without calling [`StagedPackage::commit_into`] deletes the staging directory.
pub struct StagedPackage {
    pub config_json: String,
    staging_dir: PathBuf,
    has_assets: bool,
    committed: bool,
}

impl StagedPackage {
    pub fn has_assets(&self) -> bool {
        self.has_assets
    }

    /// Publishes staged assets into a freshly created, package-owned folder inside `effects_folder`.
    /// Returns `Ok(None)` when the package had no image assets (and cleans up the staging directory).
    pub fn commit_into(
        mut self,
        effects_folder: &Path,
        slug: &str,
    ) -> std::io::Result<Option<PathBuf>> {
        if !self.has_assets {
            let _ = std::fs::remove_dir_all(&self.staging_dir);
            self.committed = true;
            return Ok(None);
        }
        let pkg_dir = create_unique_dir(effects_folder, slug)?;
        let move_res = move_dir_contents(&self.staging_dir, &pkg_dir);
        if let Err(err) = move_res {
            let _ = std::fs::remove_dir_all(&pkg_dir);
            return Err(err);
        }
        let _ = std::fs::remove_dir_all(&self.staging_dir);
        self.committed = true;
        Ok(Some(pkg_dir))
    }
}

impl Drop for StagedPackage {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_dir_all(&self.staging_dir);
        }
    }
}

fn sanitize_slug(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect();
    if cleaned.is_empty() {
        "effect".to_owned()
    } else {
        cleaned
    }
}

fn create_unique_dir(parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(parent)?;
    if std::fs::symlink_metadata(parent).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other(
            "refusing to create directory inside a symlink",
        ));
    }
    let slug = sanitize_slug(prefix);
    let pid = std::process::id();
    for attempt in 0..1000u32 {
        let name = if attempt == 0 && !prefix.starts_with(".staging-") {
            slug.clone()
        } else {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            if prefix.starts_with(".staging-") {
                format!("{prefix}-{pid}-{nanos}-{attempt}")
            } else {
                format!("{slug}-{attempt}")
            }
        };
        let candidate = parent.join(name);
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create unique package directory",
    ))
}

fn move_dir_contents(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        std::fs::rename(&src, &dst)?;
    }
    Ok(())
}

fn check_no_symlink_under(root: &Path, relative: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other("refusing to extract into a symlink"));
    }
    let mut current = root.to_path_buf();
    for comp in relative.components() {
        current.push(comp.as_os_str());
        if let Ok(meta) = std::fs::symlink_metadata(&current)
            && meta.file_type().is_symlink()
        {
            return Err(std::io::Error::other(
                "refusing to extract through a symlink",
            ));
        }
    }
    Ok(())
}

/// Extracts `package` into an exclusive private staging directory under `effects_folder` so invalid or
/// duplicate imports never leave files behind or overwrite existing presets' assets.
pub fn stage(package: &Path, effects_folder: &Path) -> std::io::Result<Option<StagedPackage>> {
    std::fs::create_dir_all(effects_folder)?;
    let staging_dir = create_unique_dir(effects_folder, ".staging-sxie")?;
    let mut guard = StagedPackage {
        config_json: String::new(),
        staging_dir: staging_dir.clone(),
        has_assets: false,
        committed: false,
    };
    let (config, has_assets) = extract_within_counting(package, &staging_dir, MAX_UNCOMPRESSED)?;
    let Some(config_json) = config else {
        return Ok(None);
    };
    guard.config_json = config_json;
    guard.has_assets = has_assets;
    Ok(Some(guard))
}

/// `ImageEffectPackager.ExtractPackage`: the package's images into `destination` (keeping their folders, never
/// outside it or through symlinks) and its `Config.json`, or `None` without one. A package over 100 MB unpacked is refused.
pub fn extract(package: &Path, destination: &Path) -> std::io::Result<Option<String>> {
    Ok(extract_within_counting(package, destination, MAX_UNCOMPRESSED)?.0)
}

#[cfg(test)]
fn extract_within(
    package: &Path,
    destination: &Path,
    limit: u64,
) -> std::io::Result<Option<String>> {
    Ok(extract_within_counting(package, destination, limit)?.0)
}

fn extract_within_counting(
    package: &Path,
    destination: &Path,
    limit: u64,
) -> std::io::Result<(Option<String>, bool)> {
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(package)?))
        .map_err(std::io::Error::other)?;
    let total: u64 = (0..archive.len())
        .filter_map(|i| archive.by_index_raw(i).ok().map(|e| e.size()))
        .sum();
    if total > limit {
        return Err(std::io::Error::other(format!(
            "the package is {total} bytes unpacked, more than {limit}"
        )));
    }
    std::fs::create_dir_all(destination)?;
    if std::fs::symlink_metadata(destination).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(std::io::Error::other("refusing to extract into a symlink"));
    }
    // The declared sizes can lie: the bytes really written count against the same limit.
    let mut budget = limit;
    let mut config = None;
    let mut has_assets = false;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(std::io::Error::other)?;
        if entry.is_dir() || entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            continue;
        }
        let name = entry
            .name()
            .map_err(std::io::Error::other)?
            .replace('\\', "/");
        let file_name = name.rsplit('/').next().unwrap_or("").to_string();
        if sharex_core::files::is_image_file(Path::new(&file_name)) {
            // Only plain relative names: no root, no drive, no `..` (`fullPath.StartsWith(destination)`).
            let relative = Path::new(&name);
            if file_name.is_empty()
                || !relative
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)))
            {
                continue;
            }
            check_no_symlink_under(destination, relative)?;
            let target = destination.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
                check_no_symlink_under(destination, relative.parent().unwrap_or(Path::new("")))?;
            }
            let mut out = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
            {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink())
                    {
                        return Err(std::io::Error::other("refusing to extract over a symlink"));
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            let written = std::io::copy(&mut entry.by_ref().take(budget + 1), &mut out)?;
            if written > budget {
                drop(out);
                let _ = std::fs::remove_file(&target);
                return Err(std::io::Error::other(format!(
                    "the package unpacks to more than {limit} bytes"
                )));
            }
            budget -= written;
            has_assets = true;
        } else if config.is_none() && name.eq_ignore_ascii_case(CONFIG_FILE_NAME) {
            let mut text = String::new();
            let read = entry.by_ref().take(budget + 1).read_to_string(&mut text)? as u64;
            if read > budget {
                return Err(std::io::Error::other(format!(
                    "the package unpacks to more than {limit} bytes"
                )));
            }
            budget -= read;
            config = Some(sharex_core::settings::strip_bom(&text).to_string());
        }
    }
    Ok((config, has_assets))
}

/// Sanitizes an imported preset against its own package-owned directory. When `package_folder` is `None`
/// (the package bundled no images), all image/folder effect paths are cleared so it cannot reference
/// other presets' assets or arbitrary files on disk.
pub fn sanitize_imported_in_package(preset: &mut ImageEffectPreset, package_folder: Option<&Path>) {
    let Some(pkg_dir) = package_folder else {
        for effect in &mut preset.effects {
            let prop = match effect.type_name() {
                "DrawImage" => "ImageLocation",
                "DrawBackgroundImage" => "ImageFilePath",
                "DrawParticles" => "ImageFolder",
                _ => continue,
            };
            if !effect.text(prop).is_empty() {
                effect.set_text(prop, "");
            }
        }
        return;
    };
    sanitize_imported(preset, pkg_dir);
}

/// `ImageEffectsViewModel.SanitizeImportedPreset`: an imported preset's image paths are kept only when they are in
/// the image effects folder, so a package can't point an effect at any file on the computer.
///
/// Package paths written on Windows commonly use `%ShareXImageEffects%\Folder\file.png`; we resolve that prefix
/// against `effects_folder` with native path separators and still verify strict containment inside `effects_folder`.
pub fn sanitize_imported(preset: &mut ImageEffectPreset, effects_folder: &Path) {
    let folder = effects_folder.to_string_lossy();
    for effect in &mut preset.effects {
        let prop = match effect.type_name() {
            "DrawImage" => "ImageLocation",
            "DrawBackgroundImage" => "ImageFilePath",
            "DrawParticles" => "ImageFolder",
            _ => continue,
        };
        let raw = effect.text(prop);
        if raw.is_empty() {
            continue;
        }
        let candidate = resolve_package_var(&raw, effects_folder).unwrap_or_else(|| raw.clone());
        if crate::drawings::is_path_in_folder(&candidate, &folder) {
            if candidate != raw {
                effect.set_text(prop, &candidate);
            }
        } else {
            effect.set_text(prop, "");
        }
    }
}

fn resolve_package_var(raw: &str, effects_folder: &Path) -> Option<String> {
    const VAR: &str = "%shareximageeffects%";
    let trimmed = raw.trim();
    // Boundary-safe prefix check so malformed UTF-8 near byte 20 never panics.
    let prefix = trimmed.get(..VAR.len())?;
    if trimmed.len() <= VAR.len() || !prefix.eq_ignore_ascii_case(VAR) {
        return None;
    }
    let after = &trimmed[VAR.len()..];
    let after = after.strip_prefix(['/', '\\'])?;
    let normalized = after.replace('\\', "/");
    let rel = Path::new(&normalized);
    if normalized.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let mut full = effects_folder.to_path_buf();
    for comp in rel.components() {
        full.push(comp.as_os_str());
    }
    Some(full.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_core::image_effects::{PresetEffect, effect_def};

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sharex-sxie-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn package_json_names_types_by_class_only() {
        let mut preset = sharex_core::image_effects::default_presets().remove(0);
        preset.other.push((
            "CatalogFile".to_owned(),
            serde_json::Value::String("Demo.sxie".to_owned()),
        ));
        let json = package_json(&preset);
        assert!(json.contains(r#""$type": "Canvas""#), "{json}");
        assert!(!json.contains("CatalogFile"), "{json}");
        // It reads back with the short names.
        let back: ImageEffectPreset = serde_json::from_str(&json).unwrap();
        assert_eq!(back.effects[0].type_name(), "Canvas");
    }

    #[test]
    fn a_package_round_trips_its_preset_and_images() {
        let dir = temp_dir("roundtrip");
        let effects = dir.join("effects");
        let assets = effects.join("Frame");
        std::fs::create_dir_all(assets.join("sub")).unwrap();
        std::fs::write(assets.join("logo.png"), b"png").unwrap();
        std::fs::write(assets.join("sub").join("bg.jpg"), b"jpg").unwrap();
        std::fs::write(assets.join("notes.txt"), b"not an image").unwrap();
        let file = dir.join("Frame.sxie");
        package(&file, "{\"Name\":\"Frame\"}", Some(&assets)).unwrap();

        let out = dir.join("out");
        let json = extract(&file, &out).unwrap();
        assert_eq!(json.as_deref(), Some("{\"Name\":\"Frame\"}"));
        assert_eq!(
            std::fs::read(out.join("Frame").join("logo.png")).unwrap(),
            b"png"
        );
        assert_eq!(
            std::fs::read(out.join("Frame").join("sub").join("bg.jpg")).unwrap(),
            b"jpg"
        );
        assert!(!out.join("Frame").join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracting_never_writes_outside_the_destination() {
        let dir = temp_dir("slip");
        let file = dir.join("evil.sxie");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("../escape.png", options).unwrap();
            zip.write_all(b"x").unwrap();
            zip.start_file("Config.json", options).unwrap();
            zip.write_all(b"{}").unwrap();
            zip.finish().unwrap();
        }
        let out = dir.join("out");
        assert_eq!(extract(&file, &out).unwrap().as_deref(), Some("{}"));
        assert!(!dir.join("escape.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bytes_written_count_against_one_limit() {
        let dir = temp_dir("budget");
        let file = dir.join("big.sxie");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            for name in ["a.png", "b.png", "c.png"] {
                zip.start_file(name, options).unwrap();
                zip.write_all(&[7u8; 400]).unwrap();
            }
            zip.finish().unwrap();
        }
        // Each entry fits, the three together don't.
        assert!(extract_within(&file, &dir.join("out"), 1000).is_err());
        assert!(extract_within(&file, &dir.join("out2"), 1200).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imported_image_paths_outside_the_effects_folder_are_cleared() {
        let dir = temp_dir("sanitize");
        // A path through a link is refused (as C# `HasReparsePoint`), and macOS's temp folder is under the `/var` link.
        // Only there: on Windows `canonicalize` gives a `\\?\` path, which is refused as a device path.
        let dir = if cfg!(target_os = "macos") {
            dir.canonicalize().unwrap()
        } else {
            dir
        };
        let effects = dir.join("ImageEffects");
        std::fs::create_dir_all(effects.join("Frame")).unwrap();
        let mut preset = ImageEffectPreset::default();
        let mut inside = PresetEffect::new(effect_def("DrawImage").unwrap());
        inside.set_text(
            "ImageLocation",
            &effects.join("Frame").join("logo.png").to_string_lossy(),
        );
        let mut outside = PresetEffect::new(effect_def("DrawBackgroundImage").unwrap());
        outside.set_text("ImageFilePath", &dir.join("secret.png").to_string_lossy());
        preset.effects = vec![inside, outside];
        sanitize_imported(&mut preset, &effects);
        assert!(!preset.effects[0].text("ImageLocation").is_empty());
        assert_eq!(preset.effects[1].text("ImageFilePath"), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_package_var_paths_resolve_inside_effects_folder_and_reject_escapes() {
        let dir = temp_dir("pkgvar");
        let dir = if cfg!(target_os = "macos") {
            dir.canonicalize().unwrap()
        } else {
            dir
        };
        let effects = dir.join("ImageEffects");
        std::fs::create_dir_all(effects.join("Frame")).unwrap();
        let mut preset = ImageEffectPreset::default();
        let mut ok_img = PresetEffect::new(effect_def("DrawImage").unwrap());
        ok_img.set_text("ImageLocation", r"%ShareXImageEffects%\Frame\logo.png");
        let mut escape = PresetEffect::new(effect_def("DrawBackgroundImage").unwrap());
        escape.set_text("ImageFilePath", r"%ShareXImageEffects%\..\secret.png");
        preset.effects = vec![ok_img, escape];
        sanitize_imported(&mut preset, &effects);
        let resolved = preset.effects[0].text("ImageLocation");
        assert_eq!(
            resolved,
            effects.join("Frame").join("logo.png").to_string_lossy()
        );
        assert_eq!(preset.effects[1].text("ImageFilePath"), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unicode_near_package_var_boundary_does_not_panic() {
        let dir = temp_dir("pkgvar-utf8");
        let effects = dir.join("ImageEffects");
        let mut preset = ImageEffectPreset::default();
        let mut eff = PresetEffect::new(effect_def("DrawImage").unwrap());
        // 19 ASCII bytes followed by 2-byte 'é' splits across byte index 20 (VAR.len()).
        eff.set_text("ImageLocation", "aaaaaaaaaaaaaaaaaaaé\\logo.png");
        preset.effects = vec![eff];
        sanitize_imported(&mut preset, &effects);
        assert_eq!(preset.effects[0].text("ImageLocation"), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn extract_refuses_symlinks_in_destination_and_stage_cleans_up_invalid_package() {
        let dir = temp_dir("symlink-stage");
        let effects = dir.join("ImageEffects");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&effects).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let link = effects.join("Frame");
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        let sxie = dir.join("Frame.sxie");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&sxie).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("Frame/logo.png", opts).unwrap();
            zip.write_all(b"evil").unwrap();
            zip.start_file("Config.json", opts).unwrap();
            zip.write_all(b"{invalid").unwrap();
            zip.finish().unwrap();
        }
        assert!(extract(&sxie, &effects).is_err());
        assert!(!outside.join("logo.png").exists());

        // Staging extracts privately and cleans up on drop without touching effects folder.
        let staged = stage(&sxie, &effects).unwrap().unwrap();
        let staging_path = staged.staging_dir.clone();
        assert!(staging_path.exists());
        drop(staged);
        assert!(!staging_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn case_sensitive_containment_does_not_fold_case() {
        let dir = temp_dir("case-exact");
        let dir = if cfg!(target_os = "macos") {
            dir.canonicalize().unwrap()
        } else {
            dir
        };
        let effects = dir.join("ImageEffects");
        let sibling = dir.join("imageeffects");
        std::fs::create_dir_all(&effects).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        assert!(!crate::drawings::is_path_in_folder(
            &sibling.join("a.png").to_string_lossy(),
            &effects.to_string_lossy(),
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Optional live check over all downloaded `.sxie` packages (set `SHAREX_SXIE_CORPUS_DIR` to run).
    #[test]
    fn corpus_packages_import_and_render_without_error() {
        let Ok(corpus) = std::env::var("SHAREX_SXIE_CORPUS_DIR") else {
            return;
        };
        let corpus_dir = Path::new(&corpus);
        let mut sxies: Vec<_> = std::fs::read_dir(corpus_dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("sxie"))
            })
            .collect();
        sxies.sort();
        assert!(!sxies.is_empty(), "No .sxie files in {corpus}");

        let work = temp_dir("corpus");
        let work = if cfg!(target_os = "macos") {
            work.canonicalize().unwrap()
        } else {
            work
        };
        let effects_dir = work.join("ImageEffects");
        let mut sample = image::RgbaImage::new(320, 200);
        for (x, y, px) in sample.enumerate_pixels_mut() {
            *px = image::Rgba([((x * 255) / 320) as u8, ((y * 255) / 200) as u8, 200, 255]);
        }

        let mut failures = Vec::new();
        for path in &sxies {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let staged = match stage(path, &effects_dir) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    failures.push(format!("{name}: missing Config.json"));
                    continue;
                }
                Err(e) => {
                    failures.push(format!("{name}: stage error: {e}"));
                    continue;
                }
            };
            let mut preset: ImageEffectPreset = match serde_json::from_str(&staged.config_json) {
                Ok(p) => p,
                Err(e) => {
                    failures.push(format!("{name}: parse error: {e}"));
                    continue;
                }
            };
            for eff in &preset.effects {
                if eff.def().is_none() {
                    failures.push(format!("{name}: unknown effect type {}", eff.type_name()));
                }
            }
            let pkg_dir = match staged.commit_into(&effects_dir, &name) {
                Ok(d) => d,
                Err(e) => {
                    failures.push(format!("{name}: commit error: {e}"));
                    continue;
                }
            };
            sanitize_imported_in_package(&mut preset, pkg_dir.as_deref());
            if let Some(rendered) = crate::apply_preset(&preset, &sample) {
                if let Ok(out_dir) = std::env::var("SHAREX_SXIE_RENDER_DIR") {
                    let out_path = Path::new(&out_dir).join(format!("{name}.png"));
                    let _ = rendered.save(out_path);
                }
            } else {
                failures.push(format!("{name}: apply_preset returned None"));
            }
        }
        let _ = std::fs::remove_dir_all(&work);
        assert!(
            failures.is_empty(),
            "Corpus failures ({}/{}):\n{}",
            failures.len(),
            sxies.len(),
            failures.join("\n")
        );
    }
}
