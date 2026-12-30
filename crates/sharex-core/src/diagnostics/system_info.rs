//! Collects non-identifying system facts attached to a diagnostics report.
//! Nothing here reads user content, account details, serial numbers, or hostnames.

use super::model::{FfmpegInfo, GpuInfo, HardwareInfo, OsInfo};
use regex::Regex;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

static FFMPEG_VERSION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"ffmpeg version (\S+)").unwrap());
static HW_ENCODER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^\s*V\S*\s+(\S*(?:nvenc|qsv|amf|vaapi|videotoolbox|_mf|v4l2m2m|vulkan|d3d12va)\S*)",
    )
    .unwrap()
});

pub fn collect_os() -> OsInfo {
    let family = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        "linux" => "linux",
        _ => "other",
    }
    .to_owned();

    let arch = arch_name(std::env::consts::ARCH).to_owned();
    let description = os_description();
    let session_type = match std::env::consts::OS {
        "windows" => Some("windows".to_owned()),
        "macos" => Some("macos".to_owned()),
        _ => std::env::var("XDG_SESSION_TYPE")
            .ok()
            .filter(|s| !s.trim().is_empty()),
    };
    let desktop_environment = if cfg!(target_os = "linux") {
        std::env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .filter(|s| !s.trim().is_empty())
    } else {
        None
    };

    let ui_language = {
        let lang = sharex_l10n::language();
        let short = lang.split(['-', '_']).next().unwrap_or(lang);
        (!short.is_empty()).then(|| short.to_owned())
    };

    OsInfo {
        family,
        description: Some(description),
        version: None,
        architecture: Some(arch.clone()),
        process_architecture: Some(arch),
        elevated: Some(is_elevated()),
        sandbox: detect_sandbox(),
        session_type,
        desktop_environment,
        ui_language,
    }
}

fn arch_name(arch: &str) -> &str {
    match arch {
        "x86_64" => "X64",
        "aarch64" => "Arm64",
        "x86" => "X86",
        other => other,
    }
}

fn os_description() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("PRETTY_NAME=") {
                let value = rest.trim().trim_matches('"').trim_matches('\'').trim();
                if !value.is_empty() {
                    return value.to_owned();
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(ver) = run_command_stdout("sw_vers", &["-productVersion"]) {
        let v = ver.trim();
        if !v.is_empty() {
            return format!("macOS {v}");
        }
    }
    format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH)
}

fn is_elevated() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` is a POSIX libc function with no arguments or preconditions.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

fn detect_sandbox() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        return Some("flatpak".to_owned());
    }
    if std::env::var_os("SNAP").is_some() {
        return Some("snap".to_owned());
    }
    if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
        return Some("container".to_owned());
    }
    Some("none".to_owned())
}

pub fn collect_hardware() -> HardwareInfo {
    let logical_cores = std::thread::available_parallelism()
        .ok()
        .map(|n| n.get().min(4096) as u32);
    HardwareInfo {
        cpu_model: collect_cpu_model(),
        logical_cores,
        ram_gb_bucket: total_memory_bytes().and_then(ram_gb_bucket),
        gpus: collect_gpus(),
    }
}

/// Installed memory rounded up to a power of two, so it does not fingerprint a machine.
pub fn ram_gb_bucket(total_bytes: u64) -> Option<u32> {
    if total_bytes == 0 {
        return None;
    }
    let gb = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    let mut bucket: u32 = 1;
    while (bucket as f64) < gb * 0.95 && bucket < 65_536 {
        bucket = bucket.saturating_mul(2);
    }
    Some(bucket)
}

pub fn vram_mb_bucket(bytes: u64) -> Option<u32> {
    if bytes == 0 {
        return None;
    }
    let mb = bytes / (1024 * 1024);
    let mut bucket: u32 = 256;
    while (bucket as f64) < (mb as f64) * 0.95 && bucket < 1_048_576 {
        bucket = bucket.saturating_mul(2);
    }
    Some(bucket)
}

fn collect_cpu_model() -> Option<String> {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if (line.starts_with("model name") || line.starts_with("Model"))
                && let Some((_, val)) = line.split_once(':')
            {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.chars().take(256).collect());
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(brand) = run_command_stdout("sysctl", &["-n", "machdep.cpu.brand_string"]) {
        let trimmed = brand.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.chars().take(256).collect());
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(name) = windows_cpu_model() {
        return Some(name);
    }
    None
}

#[cfg(target_os = "windows")]
fn windows_cpu_model() -> Option<String> {
    if let Ok(id) = std::env::var("PROCESSOR_IDENTIFIER") {
        let trimmed = id.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.chars().take(256).collect());
        }
    }
    None
}

fn total_memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
                return Some(kb.saturating_mul(1024));
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(out) = run_command_stdout("sysctl", &["-n", "hw.memsize"]) {
        return out.trim().parse::<u64>().ok();
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: `status` is properly initialized with its struct size.
        if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
            return Some(status.ullTotalPhys);
        }
    }
    None
}

fn collect_gpus() -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    #[cfg(target_os = "linux")]
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut cards: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let suffix = name.strip_prefix("card")?;
                if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
                    Some((name, e.path()))
                } else {
                    None
                }
            })
            .collect();
        cards.sort_by(|a, b| a.0.cmp(&b.0));

        for (_, card_path) in cards.into_iter().take(16) {
            let device = card_path.join("device");
            let vendor = read_trimmed(&device.join("vendor"))
                .map(|s| s.trim_start_matches("0x").to_ascii_lowercase());
            let device_id = read_trimmed(&device.join("device"))
                .map(|s| s.trim_start_matches("0x").to_ascii_lowercase());
            let driver = read_trimmed(&device.join("uevent")).and_then(|u| {
                u.lines()
                    .find_map(|l| l.strip_prefix("DRIVER="))
                    .map(str::to_owned)
            });
            let driver_version = driver
                .as_deref()
                .and_then(|d| read_trimmed(&Path::new("/sys/module").join(d).join("version")));
            let name = match driver.as_deref() {
                Some(d) => format!("{} ({d})", vendor_name(vendor.as_deref())),
                None => vendor_name(vendor.as_deref()),
            };
            let is_software = matches!(driver.as_deref(), Some("simpledrm" | "vkms"));
            gpus.push(GpuInfo {
                name: Some(name),
                vendor_id: vendor,
                device_id,
                driver_version,
                vram_mb_bucket: None,
                is_software_renderer: Some(is_software),
            });
        }
    }
    gpus
}

#[cfg(target_os = "linux")]
fn vendor_name(vendor_id: Option<&str>) -> String {
    match vendor_id {
        Some("10de") => "NVIDIA".to_owned(),
        Some("1002") => "AMD".to_owned(),
        Some("8086") => "Intel".to_owned(),
        Some("106b") => "Apple".to_owned(),
        Some("5143") => "Qualcomm".to_owned(),
        Some("1af4") => "Virtio".to_owned(),
        Some("15ad") => "VMware".to_owned(),
        None => "Unknown GPU".to_owned(),
        Some(other) => format!("GPU {other}"),
    }
}

#[cfg(target_os = "linux")]
fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// Collects FFmpeg version, source (`bundled` / `system` / `none`), and hardware encoders.
pub fn collect_ffmpeg(ffmpeg_path: Option<&Path>, bundled: bool) -> FfmpegInfo {
    let Some(path) = ffmpeg_path else {
        return FfmpegInfo {
            version: None,
            source: Some("none".to_owned()),
            hw_encoders: Vec::new(),
        };
    };
    let Some(version_out) = run_command_stdout(path.as_os_str(), &["-hide_banner", "-version"])
    else {
        return FfmpegInfo {
            version: None,
            source: Some("none".to_owned()),
            hw_encoders: Vec::new(),
        };
    };
    let version = FFMPEG_VERSION_RE
        .captures(&version_out)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().chars().take(128).collect());
    let mut hw_encoders = Vec::new();
    if let Some(enc_out) = run_command_stdout(path.as_os_str(), &["-hide_banner", "-encoders"]) {
        for cap in HW_ENCODER_RE.captures_iter(&enc_out) {
            if let Some(m) = cap.get(1) {
                let enc = m.as_str().to_owned();
                if !hw_encoders.contains(&enc) {
                    hw_encoders.push(enc);
                    if hw_encoders.len() >= 64 {
                        break;
                    }
                }
            }
        }
    }
    FfmpegInfo {
        version,
        source: Some(if bundled { "bundled" } else { "system" }.to_owned()),
        hw_encoders,
    }
}

fn run_command_stdout<S: AsRef<std::ffi::OsStr>>(program: S, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}
