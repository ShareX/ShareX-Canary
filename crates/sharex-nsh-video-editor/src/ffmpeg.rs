//! FFmpeg / FFprobe wrapper ported from `omacom/omacut` (`src/ffmpeg.{h,cpp}` and `src/backend.cpp`).
//!
//! All functions here are blocking and intended to run off the UI thread.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde_json::Value;

use crate::edit::Clip;

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const THUMB_TIMEOUT: Duration = Duration::from_secs(30);
const THUMB_POLL: Duration = Duration::from_millis(50);
const SAVE_FRAME_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_TOLERANCE: f64 = 0.0005;

/// Metadata reported by `ffprobe` for a video file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub duration: f64,
    /// Container start timestamp (`format.start_time`). Packet times include it;
    /// seeks and player positions count from it as 0.
    pub start: f64,
    /// Displayed dimensions (SAR-scaled and swapped when rotated a quarter turn).
    pub width: u32,
    pub height: u32,
    pub audio: bool,
    pub ok: bool,
    pub error: String,
}

/// Frame timing entry parsed from `ffprobe` packet listings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownFrame {
    pub time: f64,
    pub keyframe: f64,
    pub has_keyframe: bool,
}

/// A stretch `[start, end]` seconds of one video, as exported.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub path: PathBuf,
    pub start: f64,
    pub end: f64,
    pub audio: bool,
}

/// Derives the sibling `ffprobe` binary for an `ffmpeg` path, falling back to `PATH`.
pub fn ffprobe_for(ffmpeg_path: &Path) -> PathBuf {
    let exe_name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    if let Some(parent) = ffmpeg_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let sibling = parent.join(exe_name);
        if sibling.is_file() {
            return sibling;
        }
    }
    find_on_path(exe_name).unwrap_or_else(|| PathBuf::from(exe_name))
}

/// Resolves `ffmpeg_path` if it exists, otherwise searches `PATH`.
pub fn resolve_ffmpeg(ffmpeg_path: &Path) -> PathBuf {
    if ffmpeg_path.is_file() {
        return ffmpeg_path.to_path_buf();
    }
    let exe_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    find_on_path(exe_name).unwrap_or_else(|| ffmpeg_path.to_path_buf())
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn command_for(bin: &Path) -> Command {
    let cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = cmd;
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        cmd
    }
}

/// Rejects relative paths (which ffprobe could interpret as flags/URLs) and `//host/...` shares.
pub fn is_local_absolute_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let s = path.to_string_lossy();
    !s.starts_with("//") && !s.starts_with("\\\\")
}

/// Parses a `file://` URI into an absolute local path, rejecting non-local/host-bearing URIs.
pub fn parse_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if let Some(after_local) = rest.strip_prefix("localhost/") {
        format!("/{after_local}")
    } else if rest.starts_with('/') {
        rest.to_owned()
    } else {
        return None;
    };
    if path_part.starts_with("//") {
        return None;
    }
    let decoded = percent_decode(&path_part)?;
    // On Windows, `file:///C:/foo` becomes `/C:/foo`; strip the leading slash.
    #[cfg(windows)]
    let decoded = {
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
            decoded[1..].to_owned()
        } else {
            decoded
        }
    };
    let path = PathBuf::from(decoded);
    is_local_absolute_path(&path).then_some(path)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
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

/// Ensures output path ends in `.mp4` (replacing any other extension).
pub fn mp4_path_for(path: &Path) -> PathBuf {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");
    match path.parent() {
        Some(parent) => parent.join(format!("{stem}.mp4")),
        None => PathBuf::from(format!("{stem}.mp4")),
    }
}

/// Suggested `<stem>_trimmed.mp4` destination beside the source video.
pub fn suggested_export_path(first_source: &Path) -> PathBuf {
    let stem = first_source
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");
    let name = format!("{stem}_trimmed.mp4");
    match first_source.parent() {
        Some(parent) => parent.join(name),
        None => PathBuf::from(name),
    }
}

/// Downscale heights worth offering strictly below the source's shorter side (never upscales).
pub fn export_heights(width: u32, height: u32) -> Vec<u32> {
    let short_side = width.min(height);
    [1080, 720]
        .into_iter()
        .filter(|&candidate| short_side > candidate)
        .collect()
}

fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<(i32, Vec<u8>, Vec<u8>), String> {
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stdout {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut r) = stderr {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = out_handle.join().unwrap_or_default();
                let err = err_handle.join().unwrap_or_default();
                return Ok((status.code().unwrap_or(-1), out, err));
            }
            Ok(None) => {
                if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err("cancelled".to_owned());
                }
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err("timeout".to_owned());
                }
                thread::sleep(THUMB_POLL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(e.to_string());
            }
        }
    }
}

fn parse_finite_double(value: Option<&Value>) -> Option<f64> {
    let v = value?;
    let parsed = match v {
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    parsed.is_finite().then_some(parsed)
}

/// Parses `ffprobe -v error -print_format json -show_format -show_streams` output.
/// Returns `(info, video_stream_index, needs_packet_duration_fallback)`.
pub fn parse_probe_json(path: &Path, json_bytes: &[u8]) -> Result<(VideoInfo, Option<i64>), String> {
    let root: Value = serde_json::from_slice(json_bytes).map_err(|e| e.to_string())?;
    let mut info = VideoInfo {
        path: path.to_path_buf(),
        ..Default::default()
    };

    let streams = root
        .get("streams")
        .and_then(Value::as_array)
        .ok_or_else(|| "no_video_stream".to_owned())?;

    let mut video_stream: Option<&Value> = None;
    for candidate in streams {
        let codec_type = candidate.get("codec_type").and_then(Value::as_str).unwrap_or("");
        let attached_pic = candidate
            .get("disposition")
            .and_then(|d| d.get("attached_pic"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        if codec_type == "video" && video_stream.is_none() && attached_pic != 1 {
            video_stream = Some(candidate);
        } else if codec_type == "audio" {
            info.audio = true;
        }
    }

    let Some(stream) = video_stream else {
        return Err("no_video_stream".to_owned());
    };

    let mut w = stream.get("width").and_then(Value::as_i64).unwrap_or(0).max(0) as u32;
    let mut h = stream.get("height").and_then(Value::as_i64).unwrap_or(0).max(0) as u32;

    let mut rotation = stream
        .get("tags")
        .and_then(|t| t.get("rotate"))
        .and_then(|v| match v {
            Value::String(s) => s.trim().parse::<i64>().ok(),
            Value::Number(n) => n.as_i64(),
            _ => None,
        })
        .unwrap_or(0);

    if let Some(side_data) = stream.get("side_data_list").and_then(Value::as_array) {
        for item in side_data {
            if let Some(rot) = item.get("rotation").and_then(|v| match v {
                Value::Number(n) => n.as_f64().map(|f| f.round() as i64),
                Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.round() as i64),
                _ => None,
            }) {
                rotation = rot;
            }
        }
    }

    if let Some(sar) = stream.get("sample_aspect_ratio").and_then(Value::as_str) {
        let mut parts = sar.split(':');
        if let (Some(n), Some(d)) = (
            parts.next().and_then(|s| s.parse::<f64>().ok()),
            parts.next().and_then(|s| s.parse::<f64>().ok()),
        ) && n > 0.0
            && d > 0.0
        {
            w = ((w as f64) * n / d).round().max(0.0) as u32;
        }
    }

    if rotation.abs() % 180 == 90 {
        std::mem::swap(&mut w, &mut h);
    }
    info.width = w;
    info.height = h;

    if let Some(start) = parse_finite_double(root.get("format").and_then(|f| f.get("start_time"))) {
        info.start = start;
    }

    let dur = parse_finite_double(stream.get("duration"))
        .or_else(|| parse_finite_double(root.get("format").and_then(|f| f.get("duration"))));
    let stream_index = stream.get("index").and_then(Value::as_i64);
    if let Some(d) = dur
        && d > 0.0
    {
        info.duration = d;
        info.ok = true;
    }

    Ok((info, stream_index))
}

/// Parses CSV `pts_time,duration_time` output from `ffprobe` for streamed WebM/MKV captures
/// lacking header duration.
pub fn parse_packet_duration(csv_bytes: &[u8]) -> f64 {
    let text = String::from_utf8_lossy(csv_bytes);
    let mut first: f64 = 0.0;
    let mut end: f64 = 0.0;
    let mut packets = 0usize;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let mut fields = line.split(',');
        let Ok(pts) = fields.next().unwrap_or("").trim().parse::<f64>() else {
            continue;
        };
        if !pts.is_finite() {
            continue;
        }
        let pkt_dur = fields
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(0.0);
        first = if packets == 0 { pts } else { first.min(pts) };
        end = end.max(pts + pkt_dur);
        packets += 1;
    }

    if packets > 1 { (end - first).max(0.0) } else { 0.0 }
}

fn probe_packet_duration(ffprobe: &Path, path: &Path, stream_index: i64) -> f64 {
    let mut child = match command_for(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            &stream_index.to_string(),
            "-show_entries",
            "packet=pts_time,duration_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return 0.0,
    };

    match wait_with_timeout(&mut child, PROBE_TIMEOUT, None) {
        Ok((0, out, _)) => parse_packet_duration(&out),
        _ => 0.0,
    }
}

/// Probes `path` with `ffprobe` for a usable video stream and duration.
/// Error strings are localized via `sharex_l10n::tools::VideoEditor_*`.
pub fn probe(ffprobe: &Path, path: &Path) -> VideoInfo {
    use sharex_l10n::{tools as tl, tr};

    let mut info = VideoInfo {
        path: path.to_path_buf(),
        ..Default::default()
    };

    let mut child = match command_for(ffprobe)
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            info.error = tr(tl::VideoEditor_FfprobeNotFound).to_owned();
            return info;
        }
        Err(e) => {
            info.error = e.to_string();
            return info;
        }
    };

    let (code, out, err) = match wait_with_timeout(&mut child, PROBE_TIMEOUT, None) {
        Ok(res) => res,
        Err(msg) if msg == "timeout" => {
            info.error = tr(tl::VideoEditor_FfprobeTimedOut).to_owned();
            return info;
        }
        Err(msg) => {
            info.error = msg;
            return info;
        }
    };

    if code != 0 {
        let stderr = String::from_utf8_lossy(&err).trim().to_owned();
        info.error = if stderr.is_empty() {
            tr(tl::VideoEditor_FfprobeFailed).to_owned()
        } else {
            stderr
        };
        return info;
    }

    match parse_probe_json(path, &out) {
        Ok((mut parsed, stream_idx)) => {
            if !parsed.ok {
                if let Some(idx) = stream_idx {
                    parsed.duration = probe_packet_duration(ffprobe, path, idx);
                }
                if parsed.duration <= 0.0 {
                    parsed.error = tr(tl::VideoEditor_CouldNotDetermineDuration).to_owned();
                    return parsed;
                }
                parsed.ok = true;
            }
            parsed
        }
        Err(code) if code == "no_video_stream" => {
            info.error = tr(tl::VideoEditor_NoVideoStream).to_owned();
            info
        }
        Err(err) => {
            info.error = err;
            info
        }
    }
}

/// Sorted, deduplicated presentation timestamps relative to `start`.
pub fn parse_frame_times(csv_bytes: &[u8], start: f64) -> Vec<f64> {
    let text = String::from_utf8_lossy(csv_bytes);
    let mut times = Vec::new();
    for raw in text.lines() {
        let field = raw.trim().split(',').next().unwrap_or("").trim();
        if let Ok(t) = field.parse::<f64>()
            && t.is_finite()
        {
            times.push(t - start);
        }
    }
    times.sort_by(|a, b| a.total_cmp(b));
    times.dedup();
    times
}

/// Reads video presentation timestamps relative to `start` via `ffprobe`.
pub fn frame_times(ffprobe: &Path, path: &Path, start: f64) -> Vec<f64> {
    let mut child = match command_for(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "V:0",
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };

    match wait_with_timeout(&mut child, PROBE_TIMEOUT, None) {
        Ok((0, out, _)) => parse_frame_times(&out, start),
        _ => Vec::new(),
    }
}

/// Resolves the adjacent displayed frame timestamp within `clip` from sorted `times`.
pub fn resolve_step_target(
    times: &[f64],
    clip: &Clip,
    source_time: f64,
    at_clip_end: bool,
    direction: i32,
) -> f64 {
    if direction > 0 {
        let idx = times.partition_point(|&t| t <= source_time + FRAME_TOLERANCE);
        return times
            .get(idx)
            .copied()
            .filter(|&t| t < clip.out_sec)
            .unwrap_or(clip.out_sec);
    }

    let end = if source_time + FRAME_TOLERANCE < clip.out_sec {
        times.partition_point(|&t| t <= source_time + FRAME_TOLERANCE)
    } else {
        times.partition_point(|&t| t < clip.out_sec)
    };
    let first = times[..end].partition_point(|&t| t < clip.in_sec);
    if first == end {
        return clip.in_sec;
    }
    if at_clip_end {
        return times[end - 1];
    }
    if end - first >= 2 {
        times[end - 2]
    } else {
        clip.in_sec
    }
}

/// `ffprobe` arguments listing video packet times around `pts` (a packet time, not a seek time).
pub fn shown_frame_args(path: &Path, pts: f64) -> Vec<String> {
    let from = pts - 30.0;
    let interval = if from > 0.0 {
        format!("{from:.3}%{:.3}", pts + 10.0)
    } else {
        format!("%{:.3}", pts + 10.0)
    };
    vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        "V:0".into(),
        "-read_intervals".into(),
        interval,
        "-show_entries".into(),
        "packet=pts_time,flags".into(),
        "-of".into(),
        "csv=p=0".into(),
        path.to_string_lossy().into_owned(),
    ]
}

/// Finds the frame on screen at `pts` and the keyframe it decodes from.
pub fn shown_frame(packets: &[u8], pts: f64) -> ShownFrame {
    let text = String::from_utf8_lossy(packets);
    let mut listed: Vec<(f64, bool)> = Vec::new();
    let mut has_shown = false;
    let mut shown: f64 = 0.0;

    for raw in text.lines() {
        let mut fields = raw.trim().split(',');
        let Ok(time) = fields.next().unwrap_or("").trim().parse::<f64>() else {
            continue;
        };
        if !time.is_finite() {
            continue;
        }
        let is_key = fields.next().unwrap_or("").starts_with('K');
        listed.push((time, is_key));
        if time <= pts + FRAME_TOLERANCE {
            shown = if has_shown { shown.max(time) } else { time };
            has_shown = true;
        }
    }

    let frame_time = if has_shown { shown } else { pts };
    let mut result = ShownFrame {
        time: frame_time,
        keyframe: -1.0,
        has_keyframe: false,
    };
    for (time, is_key) in listed {
        if is_key && time <= result.time {
            result.keyframe = if result.has_keyframe {
                result.keyframe.max(time)
            } else {
                time
            };
            result.has_keyframe = true;
        }
    }
    result
}

/// `ffmpeg` arguments that extract one upright, square-pixel PNG frame decoding from `keyframe_time`.
pub fn frame_args(path: &Path, frame_time: f64, keyframe_time: f64, png_path: &Path) -> Vec<String> {
    let target = (frame_time - FRAME_TOLERANCE).max(0.0);
    let jump = if keyframe_time >= 0.0 {
        keyframe_time.clamp(0.0, target)
    } else {
        0.0
    };
    vec![
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-ss".into(),
        format!("{jump:.6}"),
        "-i".into(),
        path.to_string_lossy().into_owned(),
        "-ss".into(),
        format!("{:.6}", target - jump),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        "scale=round(iw*sar):ih,setsar=1".into(),
        png_path.to_string_lossy().into_owned(),
    ]
}

fn frame_at(
    ffmpeg: &Path,
    path: &Path,
    time: f64,
    height: u32,
    before: f64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<RgbaImage> {
    let seek = (time - before).max(0.0);
    let mut cmd = command_for(ffmpeg);
    cmd.args(["-loglevel", "error", "-ss", &format!("{seek:.3}")]);
    if before > 0.0 {
        cmd.args(["-t", &format!("{:.3}", before.min(time))]);
    }
    let vf = if before > 0.0 {
        format!("scale=-1:{height},reverse")
    } else {
        format!("scale=-1:{height}")
    };
    cmd.arg("-i")
        .arg(path)
        .args(["-frames:v", "1", "-vf", &vf, "-f", "image2pipe", "-vcodec", "mjpeg", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = cmd.spawn().ok()?;
    let remaining = THUMB_TIMEOUT.saturating_sub(deadline.elapsed());
    let (code, out, _) = wait_with_timeout(&mut child, remaining, cancel).ok()?;
    if code != 0 || out.is_empty() {
        return None;
    }
    image::load_from_memory_with_format(&out, image::ImageFormat::Jpeg)
        .ok()
        .map(|img| img.to_rgba8())
}

/// Extracts a single thumbnail frame at `time` seconds scaled to `height` px.
/// Falls back to the last frame within 1.0 s and 30.0 s before `time` when seeking past EOF.
pub fn thumbnail(
    ffmpeg: &Path,
    path: &Path,
    time: f64,
    height: u32,
    cancel: Option<&AtomicBool>,
) -> Option<RgbaImage> {
    let start = Instant::now();
    let mut img = frame_at(ffmpeg, path, time, height, 0.0, start, cancel);
    for before in [1.0, 30.0] {
        if img.is_some()
            || time <= 0.0
            || start.elapsed() > THUMB_TIMEOUT
            || cancel.is_some_and(|c| c.load(Ordering::Relaxed))
        {
            break;
        }
        img = frame_at(ffmpeg, path, time, height, before, start, cancel);
    }
    img
}

/// Builds the `ffmpeg` argument list that writes `segments` back to back into `dst`.
///
/// Cuts are frame-accurate and re-encoded with `libx264`/`aac`. Segments from different
/// videos are fitted into `width x height`, letterboxed, with silence for any without audio.
/// A non-zero `scale_height` downscales so the shorter side equals `scale_height`.
pub fn trim_args(
    segments: &[Segment],
    dst: &Path,
    width: u32,
    height: u32,
    scale_height: u32,
) -> Vec<String> {
    let Some(first) = segments.first() else {
        return Vec::new();
    };
    let has_audio = segments.iter().any(|s| s.audio);
    let mixed = segments.iter().any(|s| s.path != first.path);

    let mut args = vec![
        "-y".into(),
        "-loglevel".into(),
        "error".into(),
        "-progress".into(),
        "pipe:1".into(),
    ];

    let even_w = (width / 2) * 2;
    let even_h = (height / 2) * 2;
    let mut graph = String::new();
    let mut inputs = String::new();

    for (i, segment) in segments.iter().enumerate() {
        let len = (segment.end - segment.start).max(0.0);
        let len_str = format!("{len:.3}");
        args.push("-ss".into());
        args.push(format!("{:.3}", segment.start));
        args.push("-t".into());
        args.push(len_str.clone());
        args.push("-i".into());
        args.push(segment.path.to_string_lossy().into_owned());

        if !mixed {
            inputs.push_str(&format!("[{i}:V:0]"));
            if has_audio {
                inputs.push_str(&format!("[{i}:a:0]"));
            }
            continue;
        }

        graph.push_str(&format!(
            "[{i}:V:0]scale='trunc(iw*sar/2)*2':ih,setsar=1,\
             scale={even_w}:{even_h}:force_original_aspect_ratio=decrease,\
             pad={even_w}:{even_h}:-1:-1,setsar=1,format=yuv420p[v{i}];"
        ));
        if segment.audio {
            graph.push_str(&format!(
                "[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"
            ));
        } else if has_audio {
            graph.push_str(&format!(
                "anullsrc=r=48000:cl=stereo,atrim=duration={len_str},aformat=sample_fmts=fltp[a{i}];"
            ));
        }
        inputs.push_str(&format!("[v{i}]"));
        if has_audio {
            inputs.push_str(&format!("[a{i}]"));
        }
    }

    graph.push_str(&inputs);
    graph.push_str(&format!(
        "concat=n={}:v=1:a={}",
        segments.len(),
        if has_audio { 1 } else { 0 }
    ));

    if scale_height > 0 {
        graph.push_str(&format!(
            "[joined]{};[joined]scale='if(gt(iw,ih),-2,{scale_height})':'if(gt(iw,ih),{scale_height},-2)'[v]",
            if has_audio { "[a]" } else { "" }
        ));
    } else if !mixed {
        graph.push_str(&format!(
            "[joined]{};[joined]crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0[v]",
            if has_audio { "[a]" } else { "" }
        ));
    } else {
        graph.push_str("[v]");
        if has_audio {
            graph.push_str("[a]");
        }
    }

    args.push("-filter_complex".into());
    args.push(graph);
    args.push("-map".into());
    args.push("[v]".into());
    if has_audio {
        args.push("-map".into());
        args.push("[a]".into());
        args.push("-c:a".into());
        args.push("aac".into());
    }
    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "18".into(),
        "-movflags".into(),
        "+faststart".into(),
        dst.to_string_lossy().into_owned(),
    ]);
    args
}

/// Runs an export atomically via a sibling temp file, reporting percentage `0..=100`
/// and honouring `cancel`. Returns the final `.mp4` path on success.
#[allow(clippy::too_many_arguments)]
pub fn run_export(
    ffmpeg: &Path,
    segments: &[Segment],
    dst: &Path,
    width: u32,
    height: u32,
    scale_height: u32,
    cancel: &AtomicBool,
    on_progress: impl Fn(u8) + Send + Sync + 'static,
) -> Result<PathBuf, String> {
    use sharex_l10n::{tools as tl, tr};

    let clip_len: f64 = segments.iter().map(|s| (s.end - s.start).max(0.0)).sum();
    if segments.is_empty() || clip_len <= 0.0 {
        return Err(tr(tl::VideoEditor_EmptyClip).to_owned());
    }

    let out_path = mp4_path_for(dst);
    if out_path != dst && out_path.exists() {
        let name = out_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("output.mp4");
        return Err(tr(tl::VideoEditor_FileAlreadyExists).replace("{0}", name));
    }

    let tmp_path = out_path.with_file_name(format!(
        "{}.sharex-part.mp4",
        out_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video.mp4")
    ));
    let _ = fs::remove_file(&tmp_path);

    let args = trim_args(segments, &tmp_path, width, height, scale_height);
    let mut child = match command_for(ffmpeg)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(tr(tl::VideoEditor_FfmpegNotInstalled).to_owned());
        }
        Err(e) => {
            let msg = e.to_string();
            return Err(if msg.is_empty() {
                tr(tl::VideoEditor_CouldNotStartFfmpeg).to_owned()
            } else {
                msg
            });
        }
    };

    let on_progress = std::sync::Arc::new(on_progress);
    on_progress(0);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let on_prog_thread = std::sync::Arc::clone(&on_progress);
    let prog_thread = thread::spawn(move || {
        if let Some(out) = stdout {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if let Some(val) = trimmed.strip_prefix("out_time_us=")
                    && let Ok(us) = val.parse::<i64>()
                {
                    let secs = (us.max(0) as f64) / 1_000_000.0;
                    let pct = ((secs / clip_len) * 100.0).round().clamp(0.0, 100.0) as u8;
                    on_prog_thread(pct);
                }
            }
        }
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_end(&mut buf);
        }
        buf
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("cancelled".to_owned());
                }
                thread::sleep(THUMB_POLL);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e.to_string());
            }
        }
    };

    let _ = prog_thread.join();
    let err_bytes = err_thread.join().unwrap_or_default();

    let status = match status {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            return Err(e);
        }
    };

    if !status.success() {
        let _ = fs::remove_file(&tmp_path);
        let stderr_str = String::from_utf8_lossy(&err_bytes).trim().to_owned();
        return Err(if stderr_str.is_empty() {
            tr(tl::VideoEditor_FfmpegTrimFailed).to_owned()
        } else {
            stderr_str
        });
    }

    let renamed = match fs::rename(&tmp_path, &out_path) {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(_) if out_path.exists() => {
            let _ = fs::remove_file(&out_path);
            fs::rename(&tmp_path, &out_path)
        }
        Err(e) => Err(e),
    };
    if renamed.is_err() {
        let _ = fs::remove_file(&tmp_path);
        return Err(tr(tl::VideoEditor_CouldNotWriteExport).to_owned());
    }

    on_progress(100);
    Ok(out_path)
}

/// Extracts the exact displayed frame at `source_time` as a PNG beside `source_path`,
/// writing atomically to a hidden temp file and choosing the first free `<stem>-frame[-N].png`.
pub fn save_frame_png(
    ffprobe: &Path,
    ffmpeg: &Path,
    source_path: &Path,
    start_offset: f64,
    source_time: f64,
) -> Result<PathBuf, String> {
    use sharex_l10n::{tools as tl, tr};

    let pts = start_offset + source_time;
    let probe_args = shown_frame_args(source_path, pts);
    let mut probe_child = command_for(ffprobe)
        .args(&probe_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                tr(tl::VideoEditor_FfmpegNotInstalled).to_owned()
            } else {
                e.to_string()
            }
        })?;

    let (pcode, pout, perr) = wait_with_timeout(&mut probe_child, SAVE_FRAME_TIMEOUT, None)?;
    if pcode != 0 {
        let msg = String::from_utf8_lossy(&perr).trim().to_owned();
        return Err(if msg.is_empty() {
            tr(tl::VideoEditor_FfmpegFailed).to_owned()
        } else {
            msg
        });
    }

    let shown = shown_frame(&pout, pts);
    let frame_time = shown.time - start_offset;
    let keyframe_time = if shown.has_keyframe {
        shown.keyframe - start_offset
    } else {
        -1.0
    };

    let dir = source_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("video");
    let part_path = dir.join(format!(".sharex-frame-{}.png", uuid::Uuid::new_v4()));

    let fargs = frame_args(source_path, frame_time, keyframe_time, &part_path);
    let mut ff_child = command_for(ffmpeg)
        .args(&fargs)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let _ = fs::remove_file(&part_path);
            e.to_string()
        })?;

    let (fcode, _, ferr) = match wait_with_timeout(&mut ff_child, SAVE_FRAME_TIMEOUT, None) {
        Ok(res) => res,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(e);
        }
    };
    if fcode != 0 {
        let _ = fs::remove_file(&part_path);
        let msg = String::from_utf8_lossy(&ferr).trim().to_owned();
        return Err(if msg.is_empty() {
            tr(tl::VideoEditor_FfmpegFailed).to_owned()
        } else {
            msg
        });
    }

    let len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        let _ = fs::remove_file(&part_path);
        return Err(tr(tl::VideoEditor_NoFrameThere).to_owned());
    }

    let mut target = dir.join(format!("{stem}-frame.png"));
    let mut n = 2u32;
    loop {
        if !target.exists() {
            match fs::rename(&part_path, &target) {
                Ok(()) => return Ok(target),
                Err(_) if target.exists() && n <= 1000 => {}
                Err(_) => {
                    let _ = fs::remove_file(&part_path);
                    return Err(tr(tl::VideoEditor_CouldNotWriteFile)
                        .replace("{0}", &target.to_string_lossy()));
                }
            }
        }
        if n > 1000 {
            let _ = fs::remove_file(&part_path);
            return Err(tr(tl::VideoEditor_CouldNotWriteFile)
                .replace("{0}", &target.to_string_lossy()));
        }
        target = dir.join(format!("{stem}-frame-{n}.png"));
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_probe_json_skips_cover_art_rotates_and_applies_sar() {
        let json = br#"{
            "format": { "start_time": "0.500", "duration": "12.5" },
            "streams": [
                {
                    "index": 0,
                    "codec_type": "video",
                    "width": 500,
                    "height": 500,
                    "disposition": { "attached_pic": 1 }
                },
                {
                    "index": 1,
                    "codec_type": "video",
                    "width": 720,
                    "height": 576,
                    "sample_aspect_ratio": "16:15",
                    "side_data_list": [{ "rotation": -90 }]
                },
                {
                    "index": 2,
                    "codec_type": "audio"
                }
            ]
        }"#;
        let (info, idx) = parse_probe_json(Path::new("/tmp/a.mp4"), json).unwrap();
        assert_eq!(idx, Some(1));
        assert!(info.ok);
        assert!(info.audio);
        assert!((info.start - 0.5).abs() < 1e-9);
        assert!((info.duration - 12.5).abs() < 1e-9);
        // 720 * 16/15 = 768, then swapped by 90 deg rotation -> 576x768.
        assert_eq!((info.width, info.height), (576, 768));
    }

    #[test]
    fn parse_probe_json_handles_na_duration_and_packet_fallback() {
        let json = br#"{
            "format": { "duration": "N/A" },
            "streams": [
                { "index": 0, "codec_type": "video", "width": 1920, "height": 1080, "duration": "N/A" }
            ]
        }"#;
        let (info, idx) = parse_probe_json(Path::new("/tmp/stream.webm"), json).unwrap();
        assert!(!info.ok);
        assert_eq!(idx, Some(0));

        let csv = b"1.000,0.040\n1.040,0.040\n5.960,0.040\n";
        assert!((parse_packet_duration(csv) - 5.0).abs() < 1e-6);
        assert_eq!(parse_packet_duration(b"1.000,0.040\n"), 0.0);
    }

    #[test]
    fn shown_frame_finds_last_packet_and_keyframe() {
        let packets = b"0.000,K__\n0.500,___\n1.000,___\n1.500,K__\n2.000,___\n";
        let f = shown_frame(packets, 1.2);
        assert!((f.time - 1.0).abs() < 1e-6);
        assert!(f.has_keyframe);
        assert!((f.keyframe - 0.0).abs() < 1e-6);

        let f2 = shown_frame(packets, 2.0);
        assert!((f2.time - 2.0).abs() < 1e-6);
        assert!((f2.keyframe - 1.5).abs() < 1e-6);
    }

    #[test]
    fn export_heights_never_upscale() {
        assert_eq!(export_heights(3840, 2160), vec![1080, 720]);
        assert_eq!(export_heights(1920, 1080), vec![720]);
        assert_eq!(export_heights(1080, 1920), vec![720]);
        assert_eq!(export_heights(1280, 720), Vec::<u32>::new());
        assert_eq!(export_heights(640, 480), Vec::<u32>::new());
    }

    #[test]
    fn trim_args_single_source_and_scale() {
        let segs = vec![
            Segment { path: PathBuf::from("/tmp/a.mp4"), start: 1.0, end: 3.0, audio: true },
            Segment { path: PathBuf::from("/tmp/a.mp4"), start: 5.0, end: 8.0, audio: true },
        ];
        let args = trim_args(&segs, Path::new("/tmp/out.mp4"), 1921, 1081, 0);
        let graph = args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1].clone();
        assert!(graph.contains("concat=n=2:v=1:a=1"));
        assert!(graph.contains("crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0[v]"));
        assert!(args.contains(&"+faststart".to_owned()));
        assert!(args.contains(&"yuv420p".to_owned()));

        let scaled = trim_args(&segs, Path::new("/tmp/out.mp4"), 3840, 2160, 1080);
        let sgraph = scaled[scaled.iter().position(|a| a == "-filter_complex").unwrap() + 1].clone();
        assert!(sgraph.contains("scale='if(gt(iw,ih),-2,1080)':'if(gt(iw,ih),1080,-2)'[v]"));
    }

    #[test]
    fn trim_args_mixed_sources_letterboxes_and_adds_silence() {
        let segs = vec![
            Segment { path: PathBuf::from("/tmp/a.mp4"), start: 0.0, end: 2.0, audio: true },
            Segment { path: PathBuf::from("/tmp/b.webm"), start: 1.0, end: 4.0, audio: false },
        ];
        let args = trim_args(&segs, Path::new("/tmp/out.mp4"), 1280, 720, 0);
        let graph = args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1].clone();
        assert!(graph.contains("force_original_aspect_ratio=decrease"));
        assert!(graph.contains("pad=1280:720:-1:-1"));
        assert!(graph.contains("anullsrc=r=48000:cl=stereo,atrim=duration=3.000"));
        assert!(graph.contains("concat=n=2:v=1:a=1[v][a]"));
    }

    #[test]
    fn path_helpers_validate_and_suggest_mp4() {
        assert_eq!(mp4_path_for(Path::new("/tmp/clip.webm")), PathBuf::from("/tmp/clip.mp4"));
        assert_eq!(mp4_path_for(Path::new("/tmp/clip.MP4")), PathBuf::from("/tmp/clip.MP4"));
        assert_eq!(
            suggested_export_path(Path::new("/tmp/demo.mkv")),
            PathBuf::from("/tmp/demo_trimmed.mp4")
        );
        assert!(parse_file_uri("http://example.com/a.mp4").is_none());
        assert!(parse_file_uri("file://evil-host/share/a.mp4").is_none());
        // A Windows path needs a drive to be absolute.
        let (uri, path) = if cfg!(windows) {
            ("file:///C:/tmp/my%20video.mp4", "C:/tmp/my video.mp4")
        } else {
            ("file:///tmp/my%20video.mp4", "/tmp/my video.mp4")
        };
        assert_eq!(parse_file_uri(uri), Some(PathBuf::from(path)));
    }

    #[test]
    fn resolve_step_target_handles_forward_and_backward() {
        let times = vec![0.0, 0.5, 1.0, 1.5, 2.0];
        let clip = Clip::new(0, 0.0, 2.0);
        assert!((resolve_step_target(&times, &clip, 0.5, false, 1) - 1.0).abs() < 1e-9);
        assert!((resolve_step_target(&times, &clip, 1.0, false, -1) - 0.5).abs() < 1e-9);
        assert!((resolve_step_target(&times, &clip, 2.0, true, -1) - 1.5).abs() < 1e-9);
        assert!((resolve_step_target(&times, &clip, 0.0, false, -1) - 0.0).abs() < 1e-9);
        assert!((resolve_step_target(&times, &clip, 2.0, true, 1) - 2.0).abs() < 1e-9);
    }
}
