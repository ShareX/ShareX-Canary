//! Optional Linux/Hyprland region capture via official upstream OmaSnap (`tobi/omasnap` / `omacom/omasnap`).
//!
//! Uses only upstream CLI flags and environment overrides:
//! - `--save smart` (or `--save --capture-region` when window detection is off)
//! - `OMASNAP_SCREENSHOT_DIR=<private empty dir>`
//! - `OMASNAP_RECENT_DIR=<private temp dir>/recent`
//! - `OMASNAP_NOTIFY` removed from the child environment
//!
//! Exit `0` with a PNG hands the decoded image back to ShareX-Canary's after-capture pipeline.
//! Exit `0` with no PNG means the user cancelled. Non-zero exit or spawn failure falls back to the built-in overlay.

use image::RgbaImage;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};

/// Outcome of running an OmaSnap region capture.
#[derive(Debug)]
pub enum OmaSnapOutcome {
    /// OmaSnap saved a PNG into the private output directory and it decoded cleanly.
    Captured(RgbaImage),
    /// OmaSnap exited `0` without saving a PNG (user cancelled or dismissed the overlay).
    Cancelled,
    /// OmaSnap could not be spawned, exited non-zero, or wrote invalid/ambiguous output.
    Failed(String),
}

/// Returns `true` when OmaSnap can be used for region capture on this system.
#[cfg(target_os = "linux")]
pub fn is_available() -> bool {
    let wayland = std::env::var("WAYLAND_DISPLAY").ok();
    let hyprland = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    let exe = resolve_executable();
    is_available_in(wayland.as_deref(), hyprland.as_deref(), exe.as_deref())
}

/// Always `false` outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn is_available() -> bool {
    false
}

/// Resolves the `omasnap` executable from `SHAREX_OMASNAP_PATH` or `PATH`.
#[cfg(target_os = "linux")]
pub fn resolve_executable() -> Option<PathBuf> {
    let override_path = std::env::var_os("SHAREX_OMASNAP_PATH");
    let path_var = std::env::var_os("PATH");
    resolve_executable_from(override_path.as_deref(), path_var.as_deref())
}

/// Runs official upstream OmaSnap for a single region capture.
#[cfg(target_os = "linux")]
pub fn capture_region(detect_windows: bool) -> OmaSnapOutcome {
    let Some(exe) = resolve_executable() else {
        return OmaSnapOutcome::Failed("omasnap executable not found".to_owned());
    };
    capture_region_with_exe(&exe, detect_windows)
}

/// Always returns [`OmaSnapOutcome::Failed`] outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn capture_region(_detect_windows: bool) -> OmaSnapOutcome {
    OmaSnapOutcome::Failed("OmaSnap is only available on Linux".to_owned())
}

#[cfg(target_os = "linux")]
fn is_available_in(wayland: Option<&str>, hyprland: Option<&str>, exe: Option<&Path>) -> bool {
    let has_env = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    has_env(wayland) && has_env(hyprland) && exe.is_some()
}

#[cfg(target_os = "linux")]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && (meta.permissions().mode() & 0o111 != 0))
}

#[cfg(target_os = "linux")]
fn resolve_executable_from(
    override_path: Option<&std::ffi::OsStr>,
    path_var: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(raw) = override_path
        && !raw.is_empty()
    {
        let candidate = PathBuf::from(raw);
        return is_executable_file(&candidate).then_some(candidate);
    }
    let path_var = path_var?;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join("omasnap");
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn capture_target_arg(detect_windows: bool) -> &'static str {
    if detect_windows { "smart" } else { "--capture-region" }
}

#[cfg(target_os = "linux")]
struct TempCaptureDir {
    root: PathBuf,
    shots: PathBuf,
    recent: PathBuf,
}

#[cfg(target_os = "linux")]
impl TempCaptureDir {
    fn create() -> std::io::Result<Self> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        use std::sync::atomic::{AtomicU64, Ordering};

        static COUNTER: AtomicU64 = AtomicU64::new(0);

        let (parent, prefix) = match std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
            Some(runtime_dir) => {
                let parent = PathBuf::from(runtime_dir).join("sharex");
                match std::fs::DirBuilder::new().mode(0o700).create(&parent) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        let meta = std::fs::symlink_metadata(&parent)?;
                        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidInput,
                                format!("refusing to use non-directory runtime path: {}", parent.display()),
                            ));
                        }
                    }
                    Err(err) => return Err(err),
                }
                let _ = std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700));
                (parent, "omasnap")
            }
            None => (std::env::temp_dir(), "sharex-omasnap"),
        };

        let pid = std::process::id();
        let root = loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!("{prefix}-{pid}-{n}"));
            match std::fs::DirBuilder::new().mode(0o700).create(&candidate) {
                Ok(()) => break candidate,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        };
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));

        let shots = root.join("shots");
        let recent = root.join("recent");
        if let Err(err) = std::fs::DirBuilder::new().mode(0o700).create(&shots) {
            let _ = std::fs::remove_dir_all(&root);
            return Err(err);
        }
        if let Err(err) = std::fs::DirBuilder::new().mode(0o700).create(&recent) {
            let _ = std::fs::remove_dir_all(&root);
            return Err(err);
        }
        let _ = std::fs::set_permissions(&shots, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::set_permissions(&recent, std::fs::Permissions::from_mode(0o700));

        Ok(Self { root, shots, recent })
    }
}

#[cfg(target_os = "linux")]
impl Drop for TempCaptureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(target_os = "linux")]
fn find_png_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut pngs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("refusing to read symlinked PNG: {}", path.display()),
            ));
        }
        if file_type.is_file() {
            pngs.push(path);
        }
    }
    pngs.sort();
    Ok(pngs)
}

#[cfg(target_os = "linux")]
fn capture_region_with_exe(exe: &Path, detect_windows: bool) -> OmaSnapOutcome {
    let dir = match TempCaptureDir::create() {
        Ok(dir) => dir,
        Err(err) => {
            return OmaSnapOutcome::Failed(format!("failed to create temporary directory: {err}"));
        }
    };

    let output = match std::process::Command::new(exe)
        .args(["--save", capture_target_arg(detect_windows)])
        .env("OMASNAP_SCREENSHOT_DIR", &dir.shots)
        .env("OMASNAP_RECENT_DIR", &dir.recent)
        .env_remove("OMASNAP_NOTIFY")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
    {
        Ok(output) => output,
        Err(err) => return OmaSnapOutcome::Failed(format!("failed to spawn omasnap: {err}")),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let message = if detail.is_empty() {
            format!("omasnap exited with {}", output.status)
        } else {
            format!("omasnap exited with {}: {detail}", output.status)
        };
        return OmaSnapOutcome::Failed(message);
    }

    let pngs = match find_png_files(&dir.shots) {
        Ok(pngs) => pngs,
        Err(err) => {
            return OmaSnapOutcome::Failed(format!("failed to read OmaSnap output directory: {err}"));
        }
    };

    match pngs.as_slice() {
        [] => OmaSnapOutcome::Cancelled,
        [path] => match std::fs::symlink_metadata(path) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.file_type().is_file() => {
                match image::open(path) {
                    Ok(img) => OmaSnapOutcome::Captured(img.into_rgba8()),
                    Err(err) => {
                        OmaSnapOutcome::Failed(format!("failed to decode OmaSnap screenshot: {err}"))
                    }
                }
            }
            Ok(_) => OmaSnapOutcome::Failed(format!(
                "refusing to read non-regular OmaSnap output: {}",
                path.display()
            )),
            Err(err) => {
                OmaSnapOutcome::Failed(format!("failed to inspect OmaSnap screenshot: {err}"))
            }
        },
        _ => OmaSnapOutcome::Failed(format!(
            "omasnap produced {} PNG files instead of one",
            pngs.len()
        )),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};

    fn test_temp_dir(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sharex-omasnap-test-{label}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_script(path: &Path, body: &str, executable: bool) {
        // A child process writes the file. If this process held it open for writing, a test starting a program at that
        // moment would copy the handle, and running the script would then fail with "Text file busy".
        let mut writer = Command::new("sh")
            .args(["-c", "cat > \"$1\"", "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writer.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
        assert!(writer.wait().unwrap().success());
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn write_sample_png(path: &Path) {
        let mut img = RgbaImage::new(2, 2);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(1, 0, image::Rgba([0, 255, 0, 255]));
        img.put_pixel(0, 1, image::Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 1, image::Rgba([255, 255, 0, 255]));
        img.save(path).unwrap();
    }

    #[test]
    fn availability_requires_wayland_hyprland_and_executable() {
        let exe = Path::new("/usr/bin/omasnap");
        assert!(is_available_in(Some("wayland-1"), Some("sig"), Some(exe)));
        assert!(!is_available_in(None, Some("sig"), Some(exe)));
        assert!(!is_available_in(Some("  "), Some("sig"), Some(exe)));
        assert!(!is_available_in(Some("wayland-1"), None, Some(exe)));
        assert!(!is_available_in(Some("wayland-1"), Some(""), Some(exe)));
        assert!(!is_available_in(Some("wayland-1"), Some("sig"), None));
    }

    #[test]
    fn resolve_executable_checks_override_and_path() {
        let dir = test_temp_dir("resolve");
        let bin_dir = dir.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let path_exe = bin_dir.join("omasnap");
        write_script(&path_exe, "#!/bin/sh\nexit 0\n", true);

        let found = resolve_executable_from(None, Some(bin_dir.as_os_str()));
        assert_eq!(found.as_deref(), Some(path_exe.as_path()));

        let non_exec = dir.join("not-exec");
        write_script(&non_exec, "#!/bin/sh\nexit 0\n", false);
        assert_eq!(
            resolve_executable_from(Some(non_exec.as_os_str()), Some(bin_dir.as_os_str())),
            None
        );

        let custom = dir.join("custom-omasnap");
        write_script(&custom, "#!/bin/sh\nexit 0\n", true);
        assert_eq!(
            resolve_executable_from(Some(custom.as_os_str()), Some(bin_dir.as_os_str())),
            Some(custom)
        );
        assert_eq!(
            resolve_executable_from(Some(dir.as_os_str()), Some(bin_dir.as_os_str())),
            None
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn capture_passes_upstream_flags_and_decodes_png_then_cleans_temp_dir() {
        let dir = test_temp_dir("capture");
        let sample_png = dir.join("sample.png");
        write_sample_png(&sample_png);
        let log_file = dir.join("invocation.log");
        let shot_dir_file = dir.join("shot_dir.txt");
        let recent_dir_file = dir.join("recent_dir.txt");
        let script = dir.join("fake-omasnap");
        write_script(
            &script,
            &format!(
                "#!/bin/sh\n\
                 printf '%s\\n' \"$*\" > '{}'\n\
                 printf '%s' \"$OMASNAP_SCREENSHOT_DIR\" > '{}'\n\
                 printf '%s' \"$OMASNAP_RECENT_DIR\" > '{}'\n\
                 if [ \"${{OMASNAP_NOTIFY+set}}\" = set ]; then echo notify-set >&2; exit 9; fi\n\
                 cp '{}' \"$OMASNAP_SCREENSHOT_DIR/capture.png\"\n\
                 exit 0\n",
                log_file.display(),
                shot_dir_file.display(),
                recent_dir_file.display(),
                sample_png.display()
            ),
            true,
        );

        let outcome = capture_region_with_exe(&script, true);
        match outcome {
            OmaSnapOutcome::Captured(img) => {
                assert_eq!(img.dimensions(), (2, 2));
                assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
                assert_eq!(img.get_pixel(1, 1).0, [255, 255, 0, 255]);
            }
            other => panic!("expected Captured, got {other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&log_file).unwrap().trim(), "--save smart");
        let recorded_shot_dir = PathBuf::from(std::fs::read_to_string(&shot_dir_file).unwrap());
        let recorded_recent_dir = PathBuf::from(std::fs::read_to_string(&recent_dir_file).unwrap());
        assert!(!recorded_shot_dir.exists(), "screenshot temp dir should be cleaned up");
        assert!(!recorded_recent_dir.exists(), "recent temp dir should be cleaned up");
        assert_eq!(recorded_shot_dir.parent(), recorded_recent_dir.parent());
        assert!(!recorded_shot_dir.parent().unwrap().exists());

        let outcome_region = capture_region_with_exe(&script, false);
        assert!(matches!(outcome_region, OmaSnapOutcome::Captured(_)));
        assert_eq!(
            std::fs::read_to_string(&log_file).unwrap().trim(),
            "--save --capture-region"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_zero_without_png_cancels_and_cleans_up() {
        let dir = test_temp_dir("cancel");
        let shot_dir_file = dir.join("shot_dir.txt");
        let script = dir.join("fake-omasnap");
        write_script(
            &script,
            &format!(
                "#!/bin/sh\nprintf '%s' \"$OMASNAP_SCREENSHOT_DIR\" > '{}'\nexit 0\n",
                shot_dir_file.display()
            ),
            true,
        );

        assert!(matches!(capture_region_with_exe(&script, true), OmaSnapOutcome::Cancelled));
        let recorded = PathBuf::from(std::fs::read_to_string(&shot_dir_file).unwrap());
        assert!(!recorded.exists());
        assert!(!recorded.parent().unwrap().exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nonzero_exit_and_spawn_error_fail_and_clean_up() {
        let dir = test_temp_dir("fail");
        let shot_dir_file = dir.join("shot_dir.txt");
        let script = dir.join("fake-omasnap");
        write_script(
            &script,
            &format!(
                "#!/bin/sh\nprintf '%s' \"$OMASNAP_SCREENSHOT_DIR\" > '{}'\necho 'boom' >&2\nexit 2\n",
                shot_dir_file.display()
            ),
            true,
        );

        match capture_region_with_exe(&script, true) {
            OmaSnapOutcome::Failed(msg) => assert!(msg.contains("boom"), "{msg}"),
            other => panic!("expected Failed, got {other:?}"),
        }
        let recorded = PathBuf::from(std::fs::read_to_string(&shot_dir_file).unwrap());
        assert!(!recorded.exists());

        let missing = dir.join("does-not-exist");
        assert!(matches!(capture_region_with_exe(&missing, true), OmaSnapOutcome::Failed(_)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiple_or_corrupt_pngs_return_failed_and_clean_up() {
        let dir = test_temp_dir("invalid");
        let sample_png = dir.join("sample.png");
        write_sample_png(&sample_png);
        let multi = dir.join("multi");
        write_script(
            &multi,
            &format!(
                "#!/bin/sh\ncp '{}' \"$OMASNAP_SCREENSHOT_DIR/a.png\"\ncp '{}' \"$OMASNAP_SCREENSHOT_DIR/b.png\"\nexit 0\n",
                sample_png.display(),
                sample_png.display()
            ),
            true,
        );
        match capture_region_with_exe(&multi, true) {
            OmaSnapOutcome::Failed(msg) => assert!(msg.contains("2 PNG files"), "{msg}"),
            other => panic!("expected Failed, got {other:?}"),
        }

        let corrupt = dir.join("corrupt");
        write_script(
            &corrupt,
            "#!/bin/sh\nprintf 'not-a-png' > \"$OMASNAP_SCREENSHOT_DIR/bad.png\"\nexit 0\n",
            true,
        );
        match capture_region_with_exe(&corrupt, true) {
            OmaSnapOutcome::Failed(msg) => assert!(msg.contains("decode"), "{msg}"),
            other => panic!("expected Failed, got {other:?}"),
        }

        let symlink_script = dir.join("symlink");
        write_script(
            &symlink_script,
            &format!(
                "#!/bin/sh\nln -s '{}' \"$OMASNAP_SCREENSHOT_DIR/link.png\"\nexit 0\n",
                sample_png.display()
            ),
            true,
        );
        match capture_region_with_exe(&symlink_script, true) {
            OmaSnapOutcome::Failed(msg) => assert!(msg.contains("symlink"), "{msg}"),
            other => panic!("expected Failed on symlinked PNG, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
