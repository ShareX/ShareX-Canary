//! What `ffmpeg -i <file>` prints about a file, read for the FFmpeg backend: the length, the first video stream's
//! size, frame rate and rotation, and whether there is sound. Pure text parsing, so it is tested on every system.

/// The first input of an `ffmpeg -i` run.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Probe {
    /// Seconds; `None` when FFmpeg says `N/A`.
    pub duration: Option<f64>,
    /// When the file's timeline starts (`start:`): frame times FFmpeg keeps with `-copyts` count from here, and `-ss`
    /// counts from it.
    pub start: f64,
    /// Which video stream to play (`-map 0:v:<index>`): the first that is not cover art.
    pub video: Option<usize>,
    /// The picture's size as shown, after the rotation FFmpeg applies itself.
    pub width: u32,
    pub height: u32,
    /// Frames a second; 0 when FFmpeg gives none.
    pub fps: f64,
    pub has_audio: bool,
}

/// Reads `ffmpeg -hide_banner -i <file>`'s standard error. `None` when FFmpeg found no input there (the file could not
/// be opened or read).
pub(crate) fn parse(stderr: &str) -> Option<Probe> {
    let mut lines = stderr.lines().skip_while(|l| !l.starts_with("Input #0"));
    lines.next()?;
    let mut probe = Probe::default();
    let mut video_index = 0;
    // The stream whose side data (a rotation) the next lines describe.
    let mut in_chosen = false;
    for line in lines {
        let text = line.trim();
        if line.starts_with("Input #") || line.starts_with("Output #") || !line.starts_with(' ') {
            break;
        }
        if let Some(rest) = text.strip_prefix("Duration:") {
            let value = rest.split(',').next().unwrap_or("").trim();
            probe.duration = parse_clock(value);
            probe.start = rest
                .split(", ")
                .find_map(|p| p.trim().strip_prefix("start:"))
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
        } else if text.starts_with("Stream #0:") {
            in_chosen = false;
            if let Some(i) = text.find(": Video:") {
                let details = &text[i + ": Video:".len()..];
                let cover = text.contains("(attached pic)");
                if !cover && probe.video.is_none() {
                    probe.video = Some(video_index);
                    if let Some((w, h)) = frame_size(details) {
                        (probe.width, probe.height) = (w, h);
                    }
                    probe.fps = rate(details, " fps")
                        .or_else(|| rate(details, " tbr"))
                        .unwrap_or(0.0);
                    in_chosen = true;
                }
                video_index += 1;
            } else if text.contains(": Audio:") {
                probe.has_audio = true;
            }
        } else if in_chosen && let Some(i) = text.find("rotation of ") {
            let degrees = text[i + "rotation of ".len()..]
                .split_whitespace()
                .next()
                .and_then(|d| d.parse::<f64>().ok());
            if let Some(d) = degrees
                && ((d.abs() / 90.0).round() as i64) % 2 == 1
            {
                (probe.width, probe.height) = (probe.height, probe.width);
            }
        }
    }
    Some(probe)
}

/// `HH:MM:SS.xx`.
fn parse_clock(text: &str) -> Option<f64> {
    let mut parts = text.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let value =
        h.parse::<f64>().ok()? * 3600.0 + m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

/// The `<w>x<h>` token of a video stream's details (`yuv420p(tv), 1280x720 [SAR 1:1 DAR 16:9]`), skipping codec tags
/// such as `0x31637661`.
fn frame_size(details: &str) -> Option<(u32, u32)> {
    details
        .split([' ', ',', '[', ']', '(', ')'])
        .find_map(|token| {
            let (w, h) = token.split_once('x')?;
            let digits = |s: &str| {
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0')
            };
            if !digits(w) || !digits(h) {
                return None;
            }
            let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
            ((1..=32768).contains(&w) && (1..=32768).contains(&h)).then_some((w, h))
        })
}

/// The number before `unit` (`29.97 fps`, `1k tbr`).
fn rate(details: &str, unit: &str) -> Option<f64> {
    details.split(", ").find_map(|part| {
        let number = part.trim().strip_suffix(unit.trim_start())?.trim();
        let (number, scale) = match number.strip_suffix('k') {
            Some(n) => (n, 1000.0),
            None => (number, 1.0),
        };
        let value = number.parse::<f64>().ok()? * scale;
        (value.is_finite() && value > 0.0).then_some(value)
    })
}

/// Reads a `showinfo` filter's lines: each frame's time, exact from its `pts:` and the filter's input time base
/// (`pts_time:` is rounded to six digits), or from `pts_time:` before the time base is known.
#[derive(Default)]
pub(crate) struct ShowInfo {
    time_base: Option<(i64, i64)>,
}

impl ShowInfo {
    /// The frame's time when `line` reports a frame.
    pub(crate) fn line(&mut self, line: &str) -> Option<f64> {
        if !line.contains("Parsed_showinfo") {
            return None;
        }
        if let Some(i) = line.find("config in time_base:") {
            let base = line[i + "config in time_base:".len()..]
                .split([',', ' '])
                .find(|s| !s.is_empty())?;
            let (num, den) = base.split_once('/')?;
            let (num, den) = (num.parse::<i64>().ok()?, den.parse::<i64>().ok()?);
            self.time_base = (num > 0 && den > 0).then_some((num, den));
            return None;
        }
        let time = &line[line.find("pts_time:")? + "pts_time:".len()..];
        let time = time
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|t| t.is_finite())?;
        let pts = line[line.find("pts:")? + "pts:".len()..]
            .split_whitespace()
            .next()
            .and_then(|p| p.parse::<i64>().ok());
        match (pts, self.time_base) {
            (Some(pts), Some((num, den))) => Some(pts as f64 * num as f64 / den as f64),
            _ => Some(time),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MP4: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'h264.mp4':
  Metadata:
    major_brand     : isom
  Duration: 00:00:06.00, start: 0.000000, bitrate: 868 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 640x360 [SAR 1:1 DAR 16:9], 788 kb/s, 30 fps, 30 tbr, 15360 tbn (default)
    Metadata:
      handler_name    : VideoHandler
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, mono, fltp, 69 kb/s (default)
At least one output file must be specified
";

    #[test]
    fn reads_an_mp4() {
        let p = parse(MP4).unwrap();
        assert_eq!(
            p,
            Probe {
                duration: Some(6.0),
                start: 0.0,
                video: Some(0),
                width: 640,
                height: 360,
                fps: 30.0,
                has_audio: true
            }
        );
    }

    #[test]
    fn reads_a_webm_with_a_negative_start_and_no_bracket_after_the_size() {
        let text = "Input #0, matroska,webm, from 'vp9.webm':
  Duration: 00:00:04.01, start: -0.007000, bitrate: 296 kb/s
  Stream #0:0: Video: vp9 (Profile 0), yuv420p(tv, progressive), 320x240, SAR 1:1 DAR 4:3, 25 fps, 25 tbr, 1k tbn
  Stream #0:1: Audio: opus, 48000 Hz, mono, fltp, start -0.007000
";
        let p = parse(text).unwrap();
        assert_eq!(
            (p.duration, p.start, p.width, p.height, p.fps, p.has_audio),
            (Some(4.01), -0.007, 320, 240, 25.0, true)
        );
    }

    #[test]
    fn reads_a_gif_without_sound() {
        let text = "Input #0, gif, from 'anim.gif':
  Duration: 00:00:03.00, start: 0.000000, bitrate: 282 kb/s
  Stream #0:0: Video: gif, bgra, 200x150 [SAR 64:64 DAR 4:3], 10 fps, 10 tbr, 100 tbn
";
        let p = parse(text).unwrap();
        assert_eq!(
            (p.width, p.height, p.fps, p.has_audio, p.video),
            (200, 150, 10.0, false, Some(0))
        );
    }

    #[test]
    fn a_quarter_turn_swaps_the_size() {
        let text = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'rot.mp4':
  Duration: 00:00:03.07, start: 0.000000, bitrate: 883 kb/s
  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 640x360 [SAR 1:1 DAR 16:9], 802 kb/s, 30 fps, 30 tbr, 15360 tbn (default)
    Side data:
      displaymatrix: rotation of -90.00 degrees
  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, mono, fltp, 69 kb/s (default)
";
        let p = parse(text).unwrap();
        assert_eq!((p.width, p.height), (360, 640));
        let half = text.replace("-90.00", "180.00");
        assert_eq!(
            (parse(&half).unwrap().width, parse(&half).unwrap().height),
            (640, 360)
        );
    }

    #[test]
    fn cover_art_is_not_the_video() {
        let text = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'song.m4a':
  Duration: 00:03:10.50, start: 0.000000, bitrate: 128 kb/s
  Stream #0:0[0x1](und): Audio: aac (LC), 44100 Hz, stereo, fltp, 128 kb/s (default)
  Stream #0:1[0x0]: Video: mjpeg (Baseline), yuvj420p(pc), 600x600 [SAR 1:1 DAR 1:1], 90k tbr, 90k tbn (attached pic)
";
        let p = parse(text).unwrap();
        assert_eq!(
            (p.video, p.has_audio, p.duration),
            (None, true, Some(190.5))
        );
        let both = text.replace("(attached pic)\n", "(attached pic)\n  Stream #0:2: Video: h264, yuv420p, 1920x1080, 29.97 fps, 29.97 tbr\n");
        let p = parse(&both).unwrap();
        assert_eq!(
            (p.video, p.width, p.height, p.fps),
            (Some(1), 1920, 1080, 29.97)
        );
    }

    #[test]
    fn no_length_and_no_input() {
        let text = "Input #0, h264, from 'raw.h264':\n  Duration: N/A, bitrate: N/A\n  Stream #0:0: Video: h264, yuv420p, 64x64, 25 tbr, 1200k tbn\n";
        let p = parse(text).unwrap();
        assert_eq!((p.duration, p.fps), (None, 25.0));
        assert_eq!(
            parse("x.mp4: Invalid data found when processing input\n"),
            None
        );
    }

    #[test]
    fn showinfo_lines() {
        let frame = "[Parsed_showinfo_0 @ 0x5581] [info] n:   1 pts:    512 pts_time:0.0333333 duration:    512 duration_time:0.0333333 fmt:yuv420p";
        let mut info = ShowInfo::default();
        // Before the time base, the rounded time.
        assert_eq!(info.line(frame), Some(0.0333333));
        assert_eq!(
            info.line(
                "[Parsed_showinfo_0 @ 0x1] [info] config in time_base: 1/15360, frame_rate: 30/1"
            ),
            None
        );
        assert_eq!(
            info.line(
                "[Parsed_showinfo_0 @ 0x1] [info] config out time_base: 0/0, frame_rate: 0/0"
            ),
            None
        );
        assert_eq!(info.line(frame), Some(512.0 / 15360.0));
        assert_eq!(info.line("frame=  1 fps=0.0 pts_time:1"), None);
        let negative =
            "[Parsed_showinfo_0 @ 0x1] [info] n:   0 pts:     -7 pts_time:-0.007 duration: 40";
        let mut ms = ShowInfo::default();
        ms.line("[Parsed_showinfo_0 @ 0x1] config in time_base: 1/1000, frame_rate: 25/1");
        assert_eq!(ms.line(negative), Some(-0.007));
    }
}
