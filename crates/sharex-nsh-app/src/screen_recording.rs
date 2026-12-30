//! Native Shell Screen Recording module (#2009): Setup bar (`ScreenRecorderBar`), active
//! recording control bar (`ScreenRecordWindow`), tray state (`RecordTrayState`), and session
//! lifecycle (`RecordingManager`) matching GPUI's `crates/sharex-app/src/screen_recording/*`.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use nsh_base::{button, input};
use nsh_core::{
    desktop::{
        Display, WindowAttributes, WindowFrameStyle, WindowKind, WindowLevel, WindowMode,
        WindowPointerEvents, WindowPosition, Workspaces,
    },
    element::desktop::{displays, window as app_window},
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    drawing::DRect,
    enums::{
        CameraCaptureResolution, CameraOverlayPosition, CameraOverlayShape, FFmpegAudioCodec,
        FFmpegVideoCodec, ScreenRecordOutput, ScreenRecordStartMethod,
    },
    settings::{TaskSettings, TaskSettingsCapture},
};
use sharex_icons::app as i;
use sharex_l10n::{main as m, screen_capture as sc, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, icon, section_heading,
    setting_toggle_row,
};
use sharex_record::{PixelRect, RecordingOptions, RecordingTarget};
use sharex_theme::Rgba8;

use crate::{
    capture_service,
    store::AppStore,
    store_settings::{load_app_config, update_app_config},
    tool_screen_tools::mouse_highlighter_settings_panel,
};

const RECORD_BG: Rgba8 = Rgba8::rgb(0xB8323F);
const RECORDING_RED: Rgba8 = Rgba8::rgb(0xE81123);
const GOLDENROD: Rgba8 = Rgba8::rgb(0xDAA520);
const DELAY_PRESETS: [f32; 5] = [1.0, 2.0, 3.0, 4.0, 5.0];

// =============================================================================
// Shared pure helpers & state machines
// =============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceChoice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    SystemAudio,
    Microphone,
    Camera,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::SystemAudio => tr(m::ScreenRecorderBar_SystemAudio),
            Self::Microphone => tr(m::ScreenRecorderBar_Microphone),
            Self::Camera => tr(m::ScreenRecorderBar_Camera),
        }
    }

    pub const fn icon(self) -> &'static str {
        match self {
            Self::SystemAudio => i::VOLUME,
            Self::Microphone => i::MICROPHONE,
            Self::Camera => i::WEBCAM,
        }
    }

    pub const fn off_icon(self) -> &'static str {
        match self {
            Self::SystemAudio => i::MUTE,
            Self::Microphone => i::MICROPHONE_OFF,
            Self::Camera => i::WEBCAM_OFF,
        }
    }

    pub fn default_label(self) -> &'static str {
        match self {
            Self::SystemAudio => tr(m::TaskSettingsWindow_NativeRecorderDefaultSystemAudioDevice),
            Self::Microphone => tr(m::TaskSettingsWindow_NativeRecorderDefaultMicrophone),
            Self::Camera => tr(m::TaskSettingsWindow_NativeRecorderCamera_DefaultDevice),
        }
    }

    pub fn unavailable_label(self) -> &'static str {
        match self {
            Self::SystemAudio => {
                tr(m::TaskSettingsWindow_NativeRecorderUnavailableSystemAudioDevice)
            }
            Self::Microphone => tr(m::TaskSettingsWindow_NativeRecorderUnavailableMicrophone),
            Self::Camera => tr(m::TaskSettingsWindow_NativeRecorderCamera_UnavailableDevice),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceState {
    pub kind: SourceKind,
    pub devices: Vec<DeviceChoice>,
    pub resolved_default: Option<String>,
    pub available: bool,
}

impl SourceState {
    pub fn new(kind: SourceKind) -> Self {
        Self {
            kind,
            devices: Vec::new(),
            resolved_default: None,
            available: false,
        }
    }

    pub fn is_enabled(&self, c: &TaskSettingsCapture) -> bool {
        match self.kind {
            SourceKind::SystemAudio => c.screen_record_system_audio,
            SourceKind::Microphone => c.screen_record_microphone,
            SourceKind::Camera => c.screen_record_camera,
        }
    }

    pub fn set_enabled(&self, c: &mut TaskSettingsCapture, v: bool) {
        match self.kind {
            SourceKind::SystemAudio => c.screen_record_system_audio = v,
            SourceKind::Microphone => c.screen_record_microphone = v,
            SourceKind::Camera => c.screen_record_camera = v,
        }
    }

    pub fn selected_id<'a>(&self, c: &'a TaskSettingsCapture) -> &'a str {
        match self.kind {
            SourceKind::SystemAudio => &c.screen_record_system_audio_device_id,
            SourceKind::Microphone => &c.screen_record_microphone_device_id,
            SourceKind::Camera => &c.screen_record_camera_device_id,
        }
    }

    pub fn set_selected_id(&self, c: &mut TaskSettingsCapture, id: String) {
        match self.kind {
            SourceKind::SystemAudio => c.screen_record_system_audio_device_id = id,
            SourceKind::Microphone => c.screen_record_microphone_device_id = id,
            SourceKind::Camera => c.screen_record_camera_device_id = id,
        }
    }

    pub fn gain(&self, c: &TaskSettingsCapture) -> f32 {
        match self.kind {
            SourceKind::SystemAudio => c.screen_record_system_audio_gain,
            SourceKind::Microphone => c.screen_record_microphone_gain,
            SourceKind::Camera => 1.0,
        }
    }

    pub fn set_gain(&self, c: &mut TaskSettingsCapture, g: f32) {
        let clamped = g.clamp(0.0, 2.0);
        match self.kind {
            SourceKind::SystemAudio => c.screen_record_system_audio_gain = clamped,
            SourceKind::Microphone => c.screen_record_microphone_gain = clamped,
            SourceKind::Camera => {}
        }
    }

    pub fn refresh_from(
        &mut self,
        selected_id: &str,
        mut devices: Vec<DeviceChoice>,
        resolved_default: Option<String>,
    ) {
        devices.sort_by_key(|a| a.name.to_lowercase());
        self.resolved_default =
            resolved_default.or_else(|| devices.first().map(|d| d.name.clone()));
        self.devices = devices;
        self.available = if selected_id.is_empty() {
            self.resolved_default.is_some()
        } else {
            self.devices.iter().any(|d| d.id == selected_id)
        };
    }

    pub fn refresh(&mut self, capture: &TaskSettingsCapture) {
        if crate::store_settings::headless() {
            // Keep fast deterministic device state in headless tests without hitting OS audio/video APIs.
            let selected = self.selected_id(capture).to_string();
            let demo = match self.kind {
                SourceKind::SystemAudio => Some("System Loopback".to_owned()),
                SourceKind::Microphone => Some("Default Microphone".to_owned()),
                SourceKind::Camera => None,
            };
            let devices = demo
                .as_ref()
                .map(|name| {
                    vec![DeviceChoice {
                        id: "default".into(),
                        name: name.clone(),
                    }]
                })
                .unwrap_or_default();
            self.refresh_from(&selected, devices, demo);
            return;
        }
        let selected = self.selected_id(capture).to_string();
        match self.kind {
            SourceKind::SystemAudio => {
                let devices = sharex_record::list_system_audio_devices()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| DeviceChoice {
                        id: d.id,
                        name: d.name,
                    })
                    .collect();
                let default_name = sharex_record::default_system_audio_device()
                    .ok()
                    .flatten()
                    .map(|d| d.name);
                self.refresh_from(&selected, devices, default_name);
            }
            SourceKind::Microphone => {
                let devices = sharex_record::list_microphones()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| DeviceChoice {
                        id: d.id,
                        name: d.name,
                    })
                    .collect();
                let default_name = sharex_record::default_microphone()
                    .ok()
                    .flatten()
                    .map(|d| d.name);
                self.refresh_from(&selected, devices, default_name);
            }
            SourceKind::Camera => {
                let devices = sharex_record::list_cameras()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| DeviceChoice {
                        id: d.id,
                        name: d.name,
                    })
                    .collect();
                self.refresh_from(&selected, devices, None);
            }
        }
    }

    pub fn choices(&self, selected_id: &str) -> Vec<DeviceChoice> {
        let default_name = match &self.resolved_default {
            None if self.kind == SourceKind::Camera => {
                tr(m::TaskSettingsWindow_NativeRecorderCamera_NoDevices).to_string()
            }
            None => format!(
                "{} ({})",
                self.kind.default_label(),
                self.kind.unavailable_label()
            ),
            Some(name) => format!("{} ({name})", self.kind.default_label()),
        };
        let mut list = Vec::with_capacity(self.devices.len() + 2);
        list.push(DeviceChoice {
            id: String::new(),
            name: default_name,
        });
        list.extend(self.devices.iter().cloned());
        if !selected_id.is_empty() && !list.iter().any(|d| d.id == selected_id) {
            list.push(DeviceChoice {
                id: selected_id.to_string(),
                name: self.kind.unavailable_label().to_string(),
            });
        }
        list
    }
}

pub fn start_delay_label(delay: f32) -> String {
    if (delay - 1.0).abs() < 0.001 {
        tr(m::ScreenRecorderBar_StartDelay_1Second).to_string()
    } else if (delay - 2.0).abs() < 0.001 {
        tr(m::ScreenRecorderBar_StartDelay_2Seconds).to_string()
    } else if (delay - 3.0).abs() < 0.001 {
        tr(m::ScreenRecorderBar_StartDelay_3Seconds).to_string()
    } else if (delay - 4.0).abs() < 0.001 {
        tr(m::ScreenRecorderBar_StartDelay_4Seconds).to_string()
    } else if (delay - 5.0).abs() < 0.001 {
        tr(m::ScreenRecorderBar_StartDelay_5Seconds).to_string()
    } else {
        let trimmed = sharex_core::locale::decimal_up_to(f64::from(delay), 2);
        format!("{trimmed} {}", tr(m::AutoCaptureWindow_Seconds))
    }
}

pub fn validate_ffmpeg_sources(is_gif: bool, capture: &TaskSettingsCapture) -> Option<String> {
    if is_gif || capture.screen_record_use_native {
        return None;
    }
    let ffmpeg = &capture.ffmpeg_options;
    if !ffmpeg.is_video_source_selected() && !ffmpeg.is_audio_source_selected() {
        Some(format!(
            "{}: {}",
            tr(m::FFmpeg_FFmpeg_error),
            tr(m::FFmpeg_FFmpeg_video_and_audio_source_both_can_t_be__None__)
        ))
    } else {
        None
    }
}

pub fn validate_sources(
    sources: &[SourceState],
    capture: &TaskSettingsCapture,
    is_gif: bool,
) -> Option<String> {
    if let Some(err) = validate_ffmpeg_sources(is_gif, capture) {
        return Some(err);
    }
    if !capture.screen_record_use_native || is_gif {
        return None;
    }
    for source in sources {
        if source.is_enabled(capture) && !source.available {
            return Some(format!(
                "{}: {}",
                source.kind.label(),
                source.kind.unavailable_label()
            ));
        }
    }
    None
}

pub fn output_extension(
    use_native: bool,
    is_gif: bool,
    capture: &TaskSettingsCapture,
) -> &'static str {
    if is_gif {
        return "gif";
    }
    if use_native {
        return "mp4";
    }
    if !capture.ffmpeg_options.is_video_source_selected() {
        match capture.ffmpeg_options.audio_codec {
            FFmpegAudioCodec::libmp3lame => "mp3",
            FFmpegAudioCodec::libopus => "opus",
            FFmpegAudioCodec::libvorbis => "ogg",
            _ => "m4a",
        }
    } else {
        match capture.ffmpeg_options.video_codec {
            FFmpegVideoCodec::libvpx | FFmpegVideoCodec::libvpx_vp9 => "webm",
            FFmpegVideoCodec::gif => "gif",
            FFmpegVideoCodec::libwebp => "webp",
            FFmpegVideoCodec::apng => "apng",
            _ => "mp4",
        }
    }
}

pub fn format_timer(duration: Duration) -> String {
    let total_cs = (duration.as_millis() / 10) as u64;
    let cs = total_cs % 100;
    let total_secs = total_cs / 100;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 100;
    format!("{mins:02}:{secs:02}:{cs:02}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPreviewLayout {
    pub screen: (f32, f32, f32, f32),
    pub camera: (f32, f32, f32, f32),
    pub is_circle: bool,
}

impl CameraPreviewLayout {
    pub fn compute(
        capture: &TaskSettingsCapture,
        region: PixelRect,
        container: (f32, f32),
    ) -> Option<Self> {
        if region.width == 0 || region.height == 0 || container.0 <= 0.0 || container.1 <= 0.0 {
            return None;
        }
        let tw = region.width as f64;
        let th = region.height as f64;
        let scale = (container.0 as f64 / tw).min(container.1 as f64 / th);
        let sw = tw * scale;
        let sh = th * scale;
        let sx = (container.0 as f64 - sw) / 2.0;
        let sy = (container.1 as f64 - sh) / 2.0;
        let aspect = match capture.screen_record_camera_resolution {
            CameraCaptureResolution::Size640x480 => 4.0 / 3.0,
            CameraCaptureResolution::Size1280x720 | CameraCaptureResolution::Size1920x1080 => {
                16.0 / 9.0
            }
        };
        let is_circle = capture.screen_record_camera_shape == CameraOverlayShape::Circle;
        let pct = f64::from(capture.screen_record_camera_width_percent.clamp(5, 50)) / 100.0;
        let max_cw = (sw * pct).max(4.0);
        let max_ch = (sh * 0.5).max(4.0);
        let (cw, ch) = if is_circle {
            let side = max_cw.min(max_ch);
            (side, side)
        } else if max_cw / aspect <= max_ch {
            (max_cw, max_cw / aspect)
        } else {
            (max_ch * aspect, max_ch)
        };
        let margin = (f64::from(capture.screen_record_camera_margin.clamp(0, 128)) * scale)
            .clamp(0.0, (sw - cw).min(sh - ch).max(0.0) / 2.0);
        let (cx, cy) = match capture.screen_record_camera_position {
            CameraOverlayPosition::TopLeft => (sx + margin, sy + margin),
            CameraOverlayPosition::TopRight => (sx + sw - cw - margin, sy + margin),
            CameraOverlayPosition::BottomLeft => (sx + margin, sy + sh - ch - margin),
            CameraOverlayPosition::BottomRight => (sx + sw - cw - margin, sy + sh - ch - margin),
        };
        Some(Self {
            screen: (sx as f32, sy as f32, sw as f32, sh as f32),
            camera: (cx as f32, cy as f32, cw as f32, ch as f32),
            is_circle,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenRecordingStatus {
    Idle,
    #[allow(dead_code)]
    Working,
    Waiting,
    Recording,
    Paused,
    Stopped,
    Aborted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordTrayState {
    pub tooltip: String,
    pub start_label: String,
    pub start_enabled: bool,
    pub pause_label: String,
    pub pause_enabled: bool,
    pub restart_label: String,
    pub restart_enabled: bool,
    pub abort_label: String,
    pub abort_enabled: bool,
    pub encoding: bool,
}

impl Default for RecordTrayState {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordTrayState {
    pub fn new() -> Self {
        Self {
            tooltip: tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_start_recording_)
                .to_owned(),
            start_label: tr(sc::ScreenRecordForm_Start).to_owned(),
            start_enabled: true,
            pause_label: tr(sc::Pause).to_owned(),
            pause_enabled: false,
            restart_label: tr(sc::ScreenRecordWindow_Restart).to_owned(),
            restart_enabled: false,
            abort_label: tr(sc::ScreenRecordWindow_Abort).to_owned(),
            abort_enabled: false,
            encoding: false,
        }
    }

    pub fn update(&mut self, status: ScreenRecordingStatus, encoding_progress: Option<u8>) {
        if let Some(pct) = encoding_progress {
            self.encoding = true;
            self.tooltip = format!(
                "{} {pct}%",
                tr(sc::ScreenRecordForm_StartRecording_Encoding___)
            );
            self.start_enabled = false;
            self.pause_enabled = false;
            self.restart_enabled = false;
            self.abort_enabled = true;
            return;
        }
        self.encoding = false;
        match status {
            ScreenRecordingStatus::Waiting => {
                self.tooltip = tr(sc::ScreenRecordForm_StartRecording_Waiting___).to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Start).to_owned();
                self.start_enabled = true;
                self.pause_label = tr(sc::Pause).to_owned();
                self.pause_enabled = false;
                self.restart_enabled = false;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Working => {
                self.tooltip =
                    tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_)
                        .to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_enabled = false;
                self.restart_enabled = false;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Recording => {
                self.tooltip =
                    tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_)
                        .to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_label = tr(sc::Pause).to_owned();
                self.pause_enabled = true;
                self.restart_enabled = true;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Paused => {
                self.tooltip =
                    tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_start_recording_)
                        .to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_label = tr(sc::Resume).to_owned();
                self.pause_enabled = true;
                self.restart_enabled = true;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Idle
            | ScreenRecordingStatus::Stopped
            | ScreenRecordingStatus::Aborted => {
                *self = Self::new();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivePanel {
    SystemAudio,
    Microphone,
    Camera,
    Highlighter,
    Options,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraTab {
    Overlay,
    Capture,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionsTab {
    Recording,
    Bar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupBarState {
    pub open: bool,
    pub is_gif: bool,
    pub region: PixelRect,
    pub capture: TaskSettingsCapture,
    pub task: Option<TaskSettings>,
    pub sources: [SourceState; 3],
    pub active_panel: Option<ActivePanel>,
    pub camera_tab: CameraTab,
    pub options_tab: OptionsTab,
    pub delay_menu_open: bool,
    pub custom_delay_draft: String,
    pub error_message: Option<String>,
    window_bound: bool,
}

impl Default for SetupBarState {
    fn default() -> Self {
        Self::new(
            false,
            PixelRect::new(0, 0, 1280, 720),
            TaskSettingsCapture::default(),
        )
    }
}

impl SetupBarState {
    pub fn new(is_gif: bool, region: PixelRect, mut capture: TaskSettingsCapture) -> Self {
        let mut sources = [
            SourceState::new(SourceKind::SystemAudio),
            SourceState::new(SourceKind::Microphone),
            SourceState::new(SourceKind::Camera),
        ];
        for src in &mut sources {
            src.refresh(&capture);
            if src.is_enabled(&capture) && !src.available {
                src.set_enabled(&mut capture, false);
            }
        }
        let error_message = validate_sources(&sources, &capture, is_gif);
        Self {
            open: false,
            is_gif,
            region,
            custom_delay_draft: sharex_core::locale::decimal_up_to(
                f64::from(capture.screen_record_start_delay),
                2,
            ),
            capture,
            task: None,
            sources,
            active_panel: None,
            camera_tab: CameraTab::Overlay,
            options_tab: OptionsTab::Recording,
            delay_menu_open: false,
            error_message,
            window_bound: false,
        }
    }

    pub fn revalidate(&mut self) {
        self.error_message = validate_sources(&self.sources, &self.capture, self.is_gif);
    }

    pub fn persist_capture(&self) {
        let capture = self.capture.clone();
        update_app_config(move |cfg| {
            cfg.default_task_settings.capture_settings = Some(capture.clone());
        });
    }
}

#[derive(Clone, Debug)]
struct EncodingRun {
    progress: Arc<AtomicU8>,
    abort: Option<sharex_record::AbortHandle>,
}

impl PartialEq for EncodingRun {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.progress, &other.progress)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordWindowState {
    pub open: bool,
    pub is_gif: bool,
    pub region: PixelRect,
    pub status: ScreenRecordingStatus,
    pub show_timer: bool,
    pub show_button_labels: bool,
    pub ask_confirmation_on_abort: bool,
    pub abort_confirmation_visible: bool,
    pub encoding: bool,
    pub encoding_progress: Option<u8>,
    pub restart_requested: bool,
    pub elapsed: Duration,
    pub started_at: Option<Instant>,
    pub output_path: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
    pub capture: TaskSettingsCapture,
    pub session_id: u64,
    pub status_detail: String,
    /// How many Start presses in a row the backend refused; shown next to
    /// the message so a second failure does not look like nothing happened.
    pub start_failures: u32,
    pub tray: RecordTrayState,
    countdown_until: Option<Instant>,
    temporary_output: Option<PathBuf>,
    encoding_run: EncodingRun,
    window_bound: bool,
    region_moved: bool,
    recording_task: Option<TaskSettings>,
}

impl Default for RecordWindowState {
    fn default() -> Self {
        Self::new(
            false,
            PixelRect::new(0, 0, 1280, 720),
            &TaskSettingsCapture::default(),
        )
    }
}

impl RecordWindowState {
    pub fn new(is_gif: bool, region: PixelRect, capture: &TaskSettingsCapture) -> Self {
        Self {
            open: false,
            is_gif,
            region,
            status: ScreenRecordingStatus::Idle,
            show_timer: capture.screen_record_show_timer,
            show_button_labels: capture.screen_record_show_button_labels,
            ask_confirmation_on_abort: capture.screen_record_ask_confirmation_on_abort,
            abort_confirmation_visible: false,
            encoding: false,
            encoding_progress: None,
            restart_requested: false,
            elapsed: Duration::ZERO,
            started_at: None,
            output_path: None,
            output_dir: None,
            capture: capture.clone(),
            session_id: 0,
            status_detail: String::new(),
            start_failures: 0,
            tray: RecordTrayState::new(),
            countdown_until: None,
            temporary_output: None,
            encoding_run: EncodingRun {
                progress: Arc::new(AtomicU8::new(u8::MAX)),
                abort: None,
            },
            window_bound: false,
            region_moved: false,
            recording_task: None,
        }
    }

    /// The red message under the buttons after the backend refused to start.
    /// From the second refusal in a row it ends with the count, so pressing
    /// Start again visibly does something.
    pub fn start_failure_text(&self) -> String {
        if self.status_detail.is_empty() {
            String::new()
        } else if self.start_failures > 1 {
            format!("{} (\u{d7}{})", self.status_detail, self.start_failures)
        } else {
            self.status_detail.clone()
        }
    }

    pub fn displayed_duration(&self) -> Duration {
        match self.started_at {
            Some(t) if self.status == ScreenRecordingStatus::Recording => {
                self.elapsed + t.elapsed()
            }
            _ => self.elapsed,
        }
    }

    fn countdown_remaining(&self) -> Duration {
        self.countdown_until.map_or(Duration::ZERO, |end| {
            end.saturating_duration_since(Instant::now())
        })
    }

    fn timer_text(&self) -> String {
        format_timer(if self.status == ScreenRecordingStatus::Waiting {
            self.countdown_remaining()
        } else {
            self.displayed_duration()
        })
    }

    fn fixed_duration_reached(&self) -> bool {
        let seconds = self.capture.screen_record_duration;
        self.status == ScreenRecordingStatus::Recording
            && self.capture.screen_record_fixed_duration
            && seconds.is_finite()
            && seconds > 0.0
            && self.displayed_duration().as_secs_f64() >= f64::from(seconds)
    }

    fn can_drag_region(&self) -> bool {
        !self.window_bound
            && !self.encoding
            && matches!(
                self.status,
                ScreenRecordingStatus::Waiting | ScreenRecordingStatus::Paused
            )
    }

    fn drag_region_to(&mut self, original: PixelRect, dx: i32, dy: i32, bounds: PixelRect) {
        if !self.can_drag_region() {
            return;
        }
        let x = original.x.saturating_add(dx).clamp(
            bounds.x,
            (bounds.right() - original.width as i32).max(bounds.x),
        );
        let y = original.y.saturating_add(dy).clamp(
            bounds.y,
            (bounds.bottom() - original.height as i32).max(bounds.y),
        );
        let next = PixelRect::new(x, y, original.width, original.height);
        self.region_moved |= next != self.region;
        self.region = next;
    }

    pub fn sync_tray(&mut self) {
        self.tray.update(
            self.status,
            if self.encoding {
                Some(self.encoding_progress.unwrap_or(0))
            } else {
                None
            },
        );
    }

    pub fn request_abort(&mut self) -> bool {
        if self.ask_confirmation_on_abort
            && matches!(
                self.status,
                ScreenRecordingStatus::Recording
                    | ScreenRecordingStatus::Paused
                    | ScreenRecordingStatus::Waiting
            )
        {
            self.abort_confirmation_visible = true;
            false
        } else {
            self.confirm_abort();
            true
        }
    }

    pub fn confirm_abort(&mut self) {
        self.abort_confirmation_visible = false;
        self.status = ScreenRecordingStatus::Aborted;
        self.encoding = false;
        self.encoding_progress = None;
        self.started_at = None;
        self.countdown_until = None;
        self.open = false;
        self.sync_tray();
    }

    pub fn cancel_abort(&mut self) {
        self.abort_confirmation_visible = false;
    }

    pub fn toggle_pause(&mut self) {
        match self.status {
            ScreenRecordingStatus::Recording => {
                if let Some(t) = self.started_at.take() {
                    self.elapsed += t.elapsed();
                }
                self.status = ScreenRecordingStatus::Paused;
            }
            // Waiting has no recorder yet: only Start (or the countdown) may
            // begin a recording, so Resume is a no-op here.
            ScreenRecordingStatus::Paused => {
                self.started_at = Some(Instant::now());
                self.status = ScreenRecordingStatus::Recording;
            }
            _ => {}
        }
        self.sync_tray();
    }

    pub fn restart(&mut self) {
        if !matches!(
            self.status,
            ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused
        ) {
            return;
        }
        self.elapsed = Duration::ZERO;
        self.started_at = Some(Instant::now());
        self.abort_confirmation_visible = false;
        self.restart_requested = true;
        self.session_id = self.session_id.wrapping_add(1);
        self.status_detail.clear();
        self.status = ScreenRecordingStatus::Recording;
        self.sync_tray();
    }
}

pub type RecorderSlot = Stored<RefCell<Option<Box<dyn sharex_record::RecorderBackend>>>>;

pub fn toggle_pause_backend(backend: &RecorderSlot, state: &mut RecordWindowState) {
    let result = backend.with(|cell| {
        let mut backend = cell.borrow_mut();
        let Some(backend) = backend.as_mut() else {
            return Ok(());
        };
        match state.status {
            ScreenRecordingStatus::Recording => backend.pause(),
            ScreenRecordingStatus::Paused => {
                backend.resume(state.region_moved.then_some(state.region))
            }
            _ => Ok(()),
        }
    });
    match result {
        Ok(()) => {
            state.region_moved = false;
            state.status_detail.clear();
            state.toggle_pause();
        }
        Err(error) => state.status_detail = error.to_string(),
    }
}

// =============================================================================
// Recording manager hooks on AppStore
// =============================================================================

fn virtual_screen_bounds() -> PixelRect {
    if !crate::store_settings::headless()
        && let Ok(list) = sharex_capture::monitors()
        && !list.is_empty()
    {
        let mut left = i32::MAX;
        let mut top = i32::MAX;
        let mut right = i32::MIN;
        let mut bottom = i32::MIN;
        for mon in list {
            left = left.min(mon.bounds.x);
            top = top.min(mon.bounds.y);
            right = right.max(mon.bounds.x.saturating_add(mon.bounds.width as i32));
            bottom = bottom.max(mon.bounds.y.saturating_add(mon.bounds.height as i32));
        }
        return PixelRect::new(
            left,
            top,
            (right - left).max(1) as u32,
            (bottom - top).max(1) as u32,
        );
    }
    PixelRect::new(0, 0, 1920, 1080)
}

fn clamp_and_round_region(
    region: PixelRect,
    bounds: PixelRect,
    even_size: bool,
) -> Option<PixelRect> {
    let x = region.x.max(bounds.x);
    let y = region.y.max(bounds.y);
    let right = region.right().min(bounds.right());
    let bottom = region.bottom().min(bounds.bottom());
    let mut w = right.saturating_sub(x).max(0) as u32;
    let mut h = bottom.saturating_sub(y).max(0) as u32;
    if even_size {
        w &= !1;
        h &= !1;
    }
    (w > 0 && h > 0).then_some(PixelRect::new(x, y, w, h))
}

fn open_setup_bar_with_task(
    store: AppStore,
    is_gif: bool,
    region: PixelRect,
    task: TaskSettings,
    window_bound: bool,
) {
    store.active_flyout.set(None);
    let capture = task.capture().clone();
    let even = !is_gif
        && (capture.screen_record_use_native || capture.ffmpeg_options.is_even_size_required());
    let Some(region) = clamp_and_round_region(region, virtual_screen_bounds(), even) else {
        return;
    };
    let mut state = SetupBarState::new(is_gif, region, capture.clone());
    state.task = Some(task.clone());
    state.window_bound = window_bound;
    if !capture.screen_record_show_bar && state.error_message.is_none() {
        begin_recording_session(store, is_gif, region, capture, Some(task), window_bound);
        return;
    }
    state.open = true;
    store.screen_record_setup.set(state);
    store
        .status_line
        .set(tr(m::MainMenuBuilder_ScreenRecording).to_owned());
}

pub fn start_screen_recording_flow(store: AppStore, is_gif: bool) {
    let output = if is_gif {
        ScreenRecordOutput::GIF
    } else {
        ScreenRecordOutput::FFmpeg
    };
    start_screen_recording_with_task(
        store,
        output,
        ScreenRecordStartMethod::Region,
        store.default_task_settings(),
    );
}

pub fn start_screen_recording_with_task(
    store: AppStore,
    output: ScreenRecordOutput,
    start_method: ScreenRecordStartMethod,
    task: TaskSettings,
) {
    let is_gif = output == ScreenRecordOutput::GIF;
    if store.screen_record_window.with_untracked(|w| w.encoding) {
        return;
    }
    if store.screen_record_window.with_untracked(|w| {
        w.open
            && matches!(
                w.status,
                ScreenRecordingStatus::Recording
                    | ScreenRecordingStatus::Paused
                    | ScreenRecordingStatus::Waiting
            )
    }) {
        stop_active_recording(store);
        return;
    }
    match start_method {
        ScreenRecordStartMethod::Region => {
            store.start_select_region(move |rect| {
                let p = PixelRect::new(rect.x, rect.y, rect.width, rect.height);
                update_app_config(move |cfg| {
                    cfg.screen_record_region = DRect {
                        x: p.x,
                        y: p.y,
                        width: p.width as i32,
                        height: p.height as i32,
                    };
                });
                open_setup_bar_with_task(store, is_gif, p, task, false);
            });
        }
        ScreenRecordStartMethod::ActiveWindow => {
            // Never substitute a previous region or the whole desktop for a missing window.
            if crate::store_settings::headless() {
                return;
            }
            let Some((window, client)) = sharex_capture::active_window() else {
                return;
            };
            let region = if task.capture().capture_client_area {
                client
            } else {
                window.bounds
            };
            let region = PixelRect::new(region.x, region.y, region.width, region.height);
            open_setup_bar_with_task(store, is_gif, region, task, true);
        }
        ScreenRecordStartMethod::CustomRegion => {
            let region = PixelRect::from(task.capture().capture_custom_region);
            open_setup_bar_with_task(store, is_gif, region, task, false);
        }
        ScreenRecordStartMethod::LastRegion => {
            let region = PixelRect::from(load_app_config().screen_record_region);
            open_setup_bar_with_task(store, is_gif, region, task, false);
        }
    }
}

pub fn resolve_recording_output_dir(
    config: &sharex_core::settings::ApplicationConfig,
    task: &sharex_core::settings::TaskSettings,
) -> PathBuf {
    let custom_task =
        task.override_screenshots_folder && !task.screenshots_folder.trim().is_empty();
    let custom_app = config.use_custom_screenshots_path
        && (!config.custom_screenshots_path.trim().is_empty()
            || config
                .custom_screenshots_path2
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty()));
    if custom_task || custom_app {
        let personal_folder = crate::store_settings::config_dir().unwrap_or_else(|| {
            sharex_core::paths::personal_folder_preview(
                &sharex_core::paths::read_personal_path_config(
                    &sharex_core::paths::personal_path_config_file(),
                ),
                false,
            )
        });
        let paths = sharex_core::paths::AppPaths {
            personal_folder,
            portable: false,
            sandbox: false,
        };
        return sharex_core::task_helpers::get_screenshots_folder(
            &paths,
            config,
            task,
            &sharex_core::task_helpers::TaskMetadata::default(),
        );
    }
    capture_service::screenshots_dir()
}

pub fn next_recording_output_path(
    dir: &Path,
    is_gif: bool,
    capture: &TaskSettingsCapture,
    avoid: Option<&Path>,
) -> PathBuf {
    let ext = output_extension(capture.screen_record_use_native, is_gif, capture);
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S_%3f");
    let prefix = if is_gif {
        "ScreenRecordingGif"
    } else {
        "ScreenRecording"
    };
    let candidate = dir.join(format!("ShareX_{prefix}_{stamp}.{ext}"));
    if avoid.is_some_and(|p| p == candidate) || candidate.exists() {
        for idx in 1..1000u32 {
            let alt = dir.join(format!("ShareX_{prefix}_{stamp}_{idx}.{ext}"));
            if avoid.is_none_or(|p| p != alt) && !alt.exists() {
                return alt;
            }
        }
    }
    candidate
}

pub fn start_delay_duration(capture: &TaskSettingsCapture) -> Option<Duration> {
    if capture.screen_record_start_delay_enabled
        && capture.screen_record_start_delay.is_finite()
        && capture.screen_record_start_delay > 0.0
    {
        Duration::try_from_secs_f32(capture.screen_record_start_delay).ok()
    } else {
        None
    }
}

fn recording_ffmpeg_options(
    capture: &TaskSettingsCapture,
    is_gif: bool,
) -> sharex_core::settings::task::FFmpegOptions {
    let mut options = capture.ffmpeg_options.clone();
    if is_gif {
        options.video_codec = FFmpegVideoCodec::gif;
    }
    options
}

fn create_real_backend(
    is_gif: bool,
    region: PixelRect,
    capture: &TaskSettingsCapture,
    out_path: &Path,
    progress: Arc<AtomicU8>,
) -> Result<Box<dyn sharex_record::RecorderBackend>, String> {
    if let Some(parent) = out_path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return Err(e.to_string());
    }
    let mut opts =
        RecordingOptions::from_task_settings(capture, out_path, RecordingTarget::Region(region));
    opts.capture_system_audio = capture.screen_record_system_audio;
    opts.capture_microphone = capture.screen_record_microphone;
    opts.capture_camera = capture.screen_record_camera;
    let callbacks = sharex_record::RecorderCallbacks {
        on_encoding_progress: Some(Arc::new(move |percent| {
            progress.store(percent, Ordering::Relaxed)
        })),
        ..Default::default()
    };
    let noted = opts.clone();
    let res = if capture.screen_record_use_native && !is_gif {
        sharex_record::create_native_recorder(opts, callbacks)
    } else {
        let ffmpeg = recording_ffmpeg_options(capture, is_gif);
        let two_pass = capture.screen_record_two_pass_encoding || ffmpeg.is_animated_image();
        sharex_record::ffmpeg::create_ffmpeg_recorder_with_two_pass(
            opts, ffmpeg, two_pass, callbacks,
        )
    };
    res.map(|recorder| crate::pointer_log::wrap(recorder, &noted, crate::pointer_log::folder()))
        .map_err(|e| e.to_string())
}

pub fn launch_backend_with<F>(
    rec: &mut RecordWindowState,
    slot: &RefCell<Option<Box<dyn sharex_record::RecorderBackend>>>,
    make_backend: F,
) -> bool
where
    F: FnOnce(&Path) -> Result<Box<dyn sharex_record::RecorderBackend>, String>,
{
    let Some(out_path) = rec.output_path.clone() else {
        rec.status = ScreenRecordingStatus::Idle;
        rec.started_at = None;
        rec.sync_tray();
        return false;
    };
    match make_backend(&out_path) {
        Ok(mut b) => {
            if let Err(e) = b.prepare().and_then(|()| b.start()) {
                rec.status = ScreenRecordingStatus::Idle;
                rec.started_at = None;
                rec.status_detail = e.to_string();
                rec.start_failures += 1;
                *slot.borrow_mut() = None;
                rec.sync_tray();
                false
            } else {
                rec.status = ScreenRecordingStatus::Recording;
                rec.started_at = Some(Instant::now());
                rec.status_detail.clear();
                rec.start_failures = 0;
                *slot.borrow_mut() = Some(b);
                rec.sync_tray();
                true
            }
        }
        Err(e) => {
            rec.status = ScreenRecordingStatus::Idle;
            rec.started_at = None;
            rec.status_detail = e;
            rec.start_failures += 1;
            *slot.borrow_mut() = None;
            rec.sync_tray();
            false
        }
    }
}

#[allow(dead_code)]
pub fn restart_recording_with<F>(
    rec: &mut RecordWindowState,
    slot: &RefCell<Option<Box<dyn sharex_record::RecorderBackend>>>,
    out_dir: &Path,
    headless: bool,
    make_backend: F,
) -> bool
where
    F: FnOnce(&Path) -> Result<Box<dyn sharex_record::RecorderBackend>, String>,
{
    if !matches!(
        rec.status,
        ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused
    ) {
        return false;
    }
    if let Some(mut old) = slot.borrow_mut().take() {
        old.request_abort();
        let _ = old.wait();
    }
    let fresh = next_recording_output_path(
        out_dir,
        rec.is_gif,
        &rec.capture,
        rec.output_path.as_deref(),
    );
    rec.output_path = Some(fresh);
    rec.restart();
    if headless {
        return true;
    }
    launch_backend_with(rec, slot, make_backend)
}

fn temp_recording_path(final_path: &Path) -> PathBuf {
    static NONCE: AtomicU64 = AtomicU64::new(0);
    let nonce = NONCE.fetch_add(1, Ordering::Relaxed);
    let stem = final_path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = final_path.extension().unwrap_or_default().to_string_lossy();
    final_path.with_file_name(format!(
        ".{stem}-recording-{}-{nonce}.{ext}",
        std::process::id()
    ))
}

fn discard_temp_output(path: Option<PathBuf>) {
    if let Some(path) = path
        && let Err(error) = std::fs::remove_file(&path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!(
            "Could not remove incomplete recording {}: {error}",
            path.display()
        );
    }
}

fn commit_temp_output(temporary: &Path, destination: &Path) -> std::io::Result<()> {
    sharex_core::sys::rename_no_replace(temporary, destination)
}

/// Renames `path` in-place when `custom_file_name` specifies a different non-empty stem
/// (matching GPUI's `maybe_rename_recording`).
#[allow(dead_code)]
pub fn maybe_rename_recording(path: PathBuf, custom_file_name: &str) -> PathBuf {
    let trimmed = custom_file_name.trim();
    if trimmed.is_empty() {
        return path;
    }
    let current_stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if current_stem.eq_ignore_ascii_case(trimmed) {
        return path;
    }
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let target = path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(format!("{trimmed}{ext}"));
    match sharex_core::sys::rename_no_replace(&path, &target) {
        Ok(()) => target,
        Err(error) => {
            log::warn!(
                "renaming recording {} to {} failed: {error}",
                path.display(),
                target.display()
            );
            path
        }
    }
}

static HIGHLIGHTER_STOP: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn stop_recording_highlighter() {
    if let Ok(mut guard) = HIGHLIGHTER_STOP.lock()
        && let Some(flag) = guard.take()
    {
        flag.store(true, Ordering::Release);
    }
}

fn start_recording_highlighter(capture: &TaskSettingsCapture, task: Option<&TaskSettings>) {
    stop_recording_highlighter();
    if !capture.screen_record_mouse_highlighter
        || !sharex_tools::mouse_highlighter::AVAILABLE
        || crate::store_settings::headless()
    {
        return;
    }
    let opts = task
        .map(|t| t.tools().mouse_highlighter_options)
        .unwrap_or_default();
    let c = |color: &sharex_core::drawing::DColor| [color.0.r, color.0.g, color.0.b, color.0.a];
    let mh_opts = sharex_tools::mouse_highlighter::Options {
        mode: match opts.mode {
            sharex_core::settings::MouseHighlightMode::Circle => {
                sharex_tools::mouse_highlighter::Mode::Circle
            }
            sharex_core::settings::MouseHighlightMode::Ripple => {
                sharex_tools::mouse_highlighter::Mode::Ripple
            }
        },
        highlight_primary_clicks: opts.highlight_primary_clicks,
        primary_color: c(&opts.primary_color),
        show_primary_release_crosshairs: opts.show_primary_release_crosshairs,
        highlight_secondary_clicks: opts.highlight_secondary_clicks,
        secondary_color: c(&opts.secondary_color),
        show_secondary_release_crosshairs: opts.show_secondary_release_crosshairs,
        highlight_middle_clicks: opts.highlight_middle_clicks,
        middle_color: c(&opts.middle_color),
        show_middle_release_crosshairs: opts.show_middle_release_crosshairs,
        always_color: c(&opts.always_color),
        radius: opts.radius,
        fade_delay: opts.fade_delay,
        fade_duration: opts.fade_duration,
        ripple_size: opts.ripple_size,
        ripple_intensity: opts.ripple_intensity,
        ripple_duration: opts.ripple_duration,
        follow_cursor_while_held: opts.follow_cursor_while_held,
    };
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = HIGHLIGHTER_STOP.lock() {
        *guard = Some(Arc::clone(&stop));
    }
    let _ = std::thread::Builder::new()
        .name("sharex-rec-highlighter".to_owned())
        .spawn(move || {
            let input = match sharex_tools::mouse_highlighter::MouseInput::start() {
                Ok(input) => input,
                Err(error) => {
                    log::warn!("recording mouse highlighter unavailable: {error}");
                    return;
                }
            };
            let monitors: Vec<sharex_tools::mouse_highlighter::Rect> =
                match sharex_capture::monitors() {
                    Ok(list) => list
                        .into_iter()
                        .map(|m| {
                            sharex_tools::mouse_highlighter::Rect::new(
                                m.bounds.x,
                                m.bounds.y,
                                m.bounds.width as i32,
                                m.bounds.height as i32,
                            )
                        })
                        .collect(),
                    Err(error) => {
                        log::warn!("recording mouse highlighter monitors unavailable: {error}");
                        return;
                    }
                };
            let mut overlays: Vec<sharex_tools::mouse_highlighter::Overlay> = match monitors
                .iter()
                .map(|r| sharex_tools::mouse_highlighter::Overlay::new(*r))
                .collect()
            {
                Ok(list) => list,
                Err(error) => {
                    log::warn!("recording mouse highlighter overlay failed: {error}");
                    return;
                }
            };
            let mut highlighter =
                sharex_tools::mouse_highlighter::Highlighter::new(mh_opts, input.position());
            let started = Instant::now();
            while !stop.load(Ordering::Acquire) {
                if let Some(failure) = input.failure() {
                    log::warn!("recording mouse highlighter stopped: {failure}");
                    break;
                }
                let now = started.elapsed().as_secs_f64() * 1000.0;
                let (overflow, events) = input.drain();
                if overflow {
                    highlighter.reset(input.position(), input.pressed(), now);
                } else {
                    for event in events {
                        let time =
                            event.at.saturating_duration_since(started).as_secs_f64() * 1000.0;
                        highlighter.input(sharex_tools::mouse_highlighter::ButtonEvent {
                            button: event.button,
                            pressed: event.pressed,
                            position: event.position,
                            time,
                        });
                    }
                }
                highlighter.move_cursor(input.position());
                highlighter.tick(now);
                for overlay in &mut overlays {
                    let frame = highlighter
                        .effect_bounds(overlay.screen())
                        .and_then(|b| highlighter.render(b, now).map(|p| (b, p)));
                    if let Err(error) = overlay.show(frame.as_ref().map(|(b, p)| (*b, p))) {
                        log::warn!("recording mouse highlighter draw failed: {error}");
                        return;
                    }
                }
                std::thread::sleep(Duration::from_micros(16_667));
            }
        });
}

fn start_backend_now(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open
        || rec.encoding
        || !matches!(
            rec.status,
            ScreenRecordingStatus::Idle | ScreenRecordingStatus::Waiting
        )
    {
        return;
    }
    rec.countdown_until = None;
    rec.region_moved = false;
    rec.encoding_run = EncodingRun {
        progress: Arc::new(AtomicU8::new(u8::MAX)),
        abort: None,
    };
    let hl_capture = rec.capture.clone();
    let hl_task = rec.recording_task.clone();
    let ok = if crate::store_settings::headless() {
        rec.status = ScreenRecordingStatus::Recording;
        rec.started_at = Some(Instant::now());
        rec.status_detail.clear();
        rec.sync_tray();
        true
    } else {
        let is_gif = rec.is_gif;
        let region = rec.region;
        let capture = rec.capture.clone();
        let progress = Arc::clone(&rec.encoding_run.progress);
        let temporary = rec.output_path.as_deref().map(temp_recording_path);
        let started = store.screen_record_backend.with(|cell| {
            launch_backend_with(&mut rec, cell, |_| {
                create_real_backend(
                    is_gif,
                    region,
                    &capture,
                    temporary.as_deref().expect("output path checked"),
                    progress,
                )
            })
        });
        if started {
            rec.temporary_output = temporary;
        } else {
            discard_temp_output(temporary);
        }
        started
    };
    let detail = rec.status_detail.clone();
    store.screen_record_window.set(rec);
    if ok {
        start_recording_highlighter(&hl_capture, hl_task.as_ref());
        store.status_line.set(
            tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned(),
        );
    } else if !detail.is_empty() {
        store.status_line.set(detail);
    }
}

pub fn restart_active_recording(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open
        || rec.encoding
        || !matches!(
            rec.status,
            ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused
        )
    {
        return;
    }
    let dir = rec.output_dir.clone().unwrap_or_else(|| {
        resolve_recording_output_dir(&load_app_config(), &store.default_task_settings())
    });
    stop_recording_highlighter();
    let backend = store
        .screen_record_backend
        .with(|cell| cell.borrow_mut().take());
    let temporary = rec.temporary_output.take();
    rec.restart();
    rec.started_at = None;
    rec.status = ScreenRecordingStatus::Working;
    rec.sync_tray();
    rec.output_path = Some(next_recording_output_path(
        &dir,
        rec.is_gif,
        &rec.capture,
        rec.output_path.as_deref(),
    ));
    let session = rec.session_id;
    store.screen_record_window.set(rec);
    nsh_core::element::Owner::detached().run(|| {
        spawn(async move {
            let _ = blocking(move || {
                if let Some(mut backend) = backend {
                    backend.request_abort();
                    let _ = backend.wait();
                }
                discard_temp_output(temporary);
            })
            .await;
            if store.screen_record_window.try_get().is_some_and(|w| {
                w.open && w.session_id == session && w.status == ScreenRecordingStatus::Working
            }) {
                store
                    .screen_record_window
                    .update(|w| w.status = ScreenRecordingStatus::Idle);
                start_backend_now(store);
                watch_recording(store, session);
            }
        })
    });
}

fn watch_recording(store: AppStore, session: u64) {
    let state = store.screen_record_window.get_untracked();
    let delay = state.countdown_until;
    let start = state.started_at;
    if delay.is_none() && start.is_none() {
        return;
    }
    nsh_core::element::Owner::detached().run(|| {
        spawn(async move {
            loop {
                let Some(w) = store.screen_record_window.try_get() else {
                    break;
                };
                if !w.open
                    || w.session_id != session
                    || w.encoding
                    || w.countdown_until != delay
                    || w.started_at != start
                {
                    break;
                }
                if w.status == ScreenRecordingStatus::Waiting && w.countdown_remaining().is_zero() {
                    start_backend_now(store);
                    watch_recording(store, session);
                    break;
                }
                if w.fixed_duration_reached() {
                    stop_active_recording(store);
                    break;
                }
                timer(Duration::from_millis(50)).await;
            }
        })
    });
}

#[allow(dead_code)]
pub fn begin_recording(
    store: AppStore,
    is_gif: bool,
    region: PixelRect,
    capture: TaskSettingsCapture,
) {
    begin_recording_with_task(store, is_gif, region, capture, None);
}

pub fn begin_recording_with_task(
    store: AppStore,
    is_gif: bool,
    region: PixelRect,
    capture: TaskSettingsCapture,
    task: Option<TaskSettings>,
) {
    begin_recording_session(store, is_gif, region, capture, task, false);
}

fn begin_recording_session(
    store: AppStore,
    is_gif: bool,
    region: PixelRect,
    capture: TaskSettingsCapture,
    task: Option<TaskSettings>,
    window_bound: bool,
) {
    if store
        .screen_record_window
        .with_untracked(|w| w.open && w.status != ScreenRecordingStatus::Idle)
    {
        return;
    }
    let mut setup = store.screen_record_setup.get_untracked();
    setup.open = false;
    store.screen_record_setup.set(setup);

    let cfg = load_app_config();
    let task = task.unwrap_or_else(|| store.default_task_settings());
    crate::notification::close_before_capture(store, &task.general());
    let out_dir = resolve_recording_output_dir(&cfg, &task);
    let out_path = next_recording_output_path(&out_dir, is_gif, &capture, None);
    let next_session_id = store
        .screen_record_window
        .with_untracked(|w| w.session_id.wrapping_add(1));

    let mut rec = RecordWindowState::new(is_gif, region, &capture);
    rec.open = true;
    rec.output_path = Some(out_path);
    rec.output_dir = Some(out_dir);
    rec.session_id = next_session_id;

    rec.window_bound = window_bound;
    rec.recording_task = Some(task);
    let delay = start_delay_duration(&capture);
    if let Some(delay) = delay {
        rec.status = ScreenRecordingStatus::Waiting;
        rec.countdown_until = Some(Instant::now() + delay);
        store
            .status_line
            .set(tr(sc::ScreenRecordWindow_Start).to_owned());
    }
    rec.sync_tray();
    store.screen_record_window.set(rec);
    if delay.is_none() {
        start_backend_now(store);
    }
    watch_recording(store, next_session_id);
}

pub fn stop_active_recording(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open || rec.encoding {
        return;
    }
    stop_recording_highlighter();
    let backend = store
        .screen_record_backend
        .with(|cell| cell.borrow_mut().take());
    let Some(mut backend) = backend else {
        rec.status = ScreenRecordingStatus::Stopped;
        rec.started_at = None;
        rec.countdown_until = None;
        rec.open = false;
        rec.sync_tray();
        store.screen_record_window.set(rec);
        return;
    };
    rec.elapsed = rec.displayed_duration();
    rec.started_at = None;
    rec.status = ScreenRecordingStatus::Stopped;
    rec.encoding = true;
    rec.encoding_run.abort = backend.abort_handle();
    let session = rec.session_id;
    let is_gif = rec.is_gif;
    let task = rec.recording_task.clone();
    let general = task
        .clone()
        .unwrap_or_else(|| store.default_task_settings())
        .general();
    let temporary = rec.temporary_output.take();
    let destination = rec.output_path.clone();
    let progress = Arc::clone(&rec.encoding_run.progress);
    rec.sync_tray();
    store.screen_record_window.set(rec);
    nsh_core::element::Owner::detached().run(|| {
        spawn(async move {
            let result = blocking(move || {
                backend.request_stop();
                backend.wait()
            })
            .await;
            let Some(mut w) = store.screen_record_window.try_get() else {
                discard_temp_output(temporary);
                return;
            };
            if w.session_id != session || !w.encoding || !w.open {
                discard_temp_output(temporary);
                return;
            }
            w.open = false;
            w.encoding = false;
            w.encoding_progress = None;
            w.encoding_run.abort = None;
            w.sync_tray();
            store.screen_record_window.set(w);
            match (result, temporary, destination) {
                (Ok(_), Some(temp), Some(path)) => {
                    if let Err(error) = commit_temp_output(&temp, &path) {
                        discard_temp_output(Some(temp));
                        store.status_line.set(error.to_string());
                        return;
                    }
                    let file_name = path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    store.import_history(vec![sharex_history::HistoryItem {
                        file_name,
                        file_path: path.display().to_string(),
                        date_time: Some(chrono::Local::now().fixed_offset()),
                        kind: if is_gif {
                            "Image".to_owned()
                        } else {
                            "File".to_owned()
                        },
                        ..Default::default()
                    }]);
                    store.status_line.set(format!(
                        "{}: {}",
                        tr(m::MainMenuBuilder_ScreenRecording),
                        path.display()
                    ));
                    if let Some(task) = task
                        && task.after_capture_job.contains(
                            sharex_core::enums::AfterCaptureTasks::CopyFilePathToClipboard,
                        )
                        && !crate::store_settings::headless()
                    {
                        let _ = sharex_core::clipboard::copy_text(&path.display().to_string());
                    }
                    crate::notification::show_file_completed_toast(
                        store,
                        &general,
                        tr(m::MainMenuBuilder_ScreenRecording),
                        path,
                    );
                }
                (result, temporary, _) => {
                    discard_temp_output(temporary);
                    if let Err(error) = result {
                        store.status_line.set(error.to_string());
                    }
                }
            }
        })
    });
    nsh_core::element::Owner::detached().run(|| {
        spawn(async move {
            loop {
                timer(Duration::from_millis(50)).await;
                let Some(w) = store.screen_record_window.try_get() else {
                    break;
                };
                if !w.open || !w.encoding || w.session_id != session {
                    break;
                }
                let percent = progress.load(Ordering::Relaxed);
                let value = (percent <= 100).then_some(percent);
                if w.encoding_progress != value {
                    store.screen_record_window.update(|w| {
                        w.encoding_progress = value;
                        w.sync_tray();
                    });
                }
            }
        })
    });
}

pub fn abort_active_recording(store: AppStore, force: bool) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open {
        return;
    }
    if force {
        rec.confirm_abort();
    } else if !rec.request_abort() {
        store.screen_record_window.set(rec);
        return;
    }
    if let Some(abort) = rec.encoding_run.abort.take() {
        abort.abort();
    }
    stop_recording_highlighter();
    let backend = store
        .screen_record_backend
        .with(|cell| cell.borrow_mut().take());
    let temporary = rec.temporary_output.take();
    if let Some(mut backend) = backend {
        backend.request_abort();
        nsh_core::element::Owner::detached().run(|| {
            spawn(async move {
                let _ = blocking(move || {
                    let _ = backend.wait();
                    discard_temp_output(temporary);
                })
                .await;
            })
        });
    } else {
        discard_temp_output(temporary);
    }
    store.screen_record_window.set(rec);
    store
        .status_line
        .set(tr(sc::ScreenRecordWindow_Abort).to_owned());
}

// =============================================================================
// UI Windows
// =============================================================================

const BORDER_PIXELS: f32 = 1.0;
const DASH_LENGTH: f32 = 5.0;
const BACKDROP_COLOR: Rgba8 = Rgba8::argb(0xDC14_1414);
const SETUP_REGION_GAP_LOGICAL: f32 = 8.0;
const TOOLBAR_GAP_PIXELS: f32 = 3.0;
const TIMER_WIDTH: f32 = 112.0;
const ACTION_BUTTON_WIDTH: f32 = 86.0;
const COMPACT_ACTION_BUTTON_WIDTH: f32 = 40.0;
const TOOLBAR_WIDTH: f32 = 461.0;
const TOOLBAR_HEIGHT: f32 = 42.0;

/// Positions the setup bar centered above `region` (or just inside the top edge when above would
/// leave `work`), then clamps to `work` (matching GPUI's `setup_bar::position_near_region`).
pub fn position_near_region(
    region: PixelRect,
    bar_logical_size: (f32, f32),
    work: PixelRect,
    scale: f32,
) -> (i32, i32) {
    let scale = scale.max(0.5);
    let height = (bar_logical_size.1 * scale).ceil() as i32;
    let gap = (SETUP_REGION_GAP_LOGICAL * scale).ceil() as i32;

    let mut top = region.y - height - gap;
    if top < work.y {
        top = region.y.max(work.y) + gap;
    }
    let mut left = region.x.max(work.x);
    let mut right = region.right().min(work.right());
    if right <= left {
        left = work.x;
        right = work.right();
    }
    let width = (bar_logical_size.0 * scale).ceil() as i32;
    let x = left + (right - left - width) / 2;
    clamp_to_work_area((x, top), bar_logical_size, work, scale)
}

/// Clamps a bar window's top-left pixel origin to `work` (matching GPUI's `setup_bar::clamp_to_work_area`).
pub fn clamp_to_work_area(
    origin: (i32, i32),
    bar_logical_size: (f32, f32),
    work: PixelRect,
    scale: f32,
) -> (i32, i32) {
    let scale = scale.max(0.5);
    let width = (bar_logical_size.0 * scale).ceil() as i32;
    let height = (bar_logical_size.1 * scale).ceil() as i32;
    let max_x = work.x.max(work.right() - width);
    let max_y = work.y.max(work.bottom() - height);
    (origin.0.clamp(work.x, max_x), origin.1.clamp(work.y, max_y))
}

fn setup_bar_geometry(
    surface: &RecordingSurface,
    region: PixelRect,
    width: f32,
) -> RecordWindowGeometry {
    let scale = surface.scale.max(0.5);
    let clamped_w = width.min(surface.work.2.max(1.0));
    let work_px = PixelRect::new(
        surface.pixels.x + (surface.work.0 * scale).round() as i32,
        surface.pixels.y + (surface.work.1 * scale).round() as i32,
        (surface.work.2 * scale).round().max(1.0) as u32,
        (surface.work.3 * scale).round().max(1.0) as u32,
    );
    let (ox, oy) = position_near_region(region, (clamped_w, TOOLBAR_HEIGHT), work_px, scale);
    RecordWindowGeometry {
        left: (ox - surface.pixels.x) as f32 / scale,
        top: (oy - surface.pixels.y) as f32 / scale,
        width: clamped_w,
    }
}

/// The display of a captured monitor: by name, else the one nearest in place and size.
pub(crate) fn display_of_monitor(
    monitor: &sharex_capture::MonitorInfo,
    displays: &[Display],
) -> Option<Display> {
    displays
        .iter()
        .find(|d| !d.name.is_empty() && d.name == monitor.name)
        .or_else(|| {
            displays.iter().min_by(|a, b| {
                let distance = |d: &Display| {
                    (d.bounds.origin.x.0 - monitor.logical.0).abs()
                        + (d.bounds.origin.y.0 - monitor.logical.1).abs()
                        + (d.bounds.size.width.0 - monitor.logical.2).abs()
                        + (d.bounds.size.height.0 - monitor.logical.3).abs()
                };
                distance(a).total_cmp(&distance(b))
            })
        })
        .cloned()
}

#[derive(Clone)]
struct RecordingSurface {
    display: Option<Display>,
    pixels: PixelRect,
    scale: f32,
    work: (f32, f32, f32, f32),
}

impl RecordingSurface {
    fn for_region(region: PixelRect) -> Self {
        let bounds = PixelRect::new(0, 0, 1920, 1080);
        let fallback = Self {
            display: None,
            pixels: bounds,
            scale: 1.0,
            work: (0.0, 0.0, 1920.0, 1080.0),
        };
        if crate::store_settings::headless() {
            return fallback;
        }
        let monitors = sharex_capture::monitors().unwrap_or_default();
        let displays = displays();
        let Some(monitor) = monitors.iter().max_by_key(|monitor| {
            let b = monitor.bounds;
            let width = (b.right().min(region.right()) - b.x.max(region.x)).max(0);
            let height = (b.bottom().min(region.bottom()) - b.y.max(region.y)).max(0);
            (i64::from(width) * i64::from(height), monitor.primary)
        }) else {
            return fallback;
        };
        let display = display_of_monitor(monitor, &displays);
        let scale = monitor.pixels_per_point();
        let work = display.as_ref().map_or(
            (
                0.0,
                0.0,
                monitor.bounds.width as f32 / scale,
                monitor.bounds.height as f32 / scale,
            ),
            |d| {
                (
                    d.visible_bounds.origin.x.0 - d.bounds.origin.x.0,
                    d.visible_bounds.origin.y.0 - d.bounds.origin.y.0,
                    d.visible_bounds.size.width.0,
                    d.visible_bounds.size.height.0,
                )
            },
        );
        let b = monitor.bounds;
        Self {
            display,
            pixels: PixelRect::new(b.x, b.y, b.width, b.height),
            scale,
            work,
        }
    }

    fn logical_region(&self, region: PixelRect) -> (f32, f32, f32, f32) {
        (
            (region.x - self.pixels.x) as f32 / self.scale,
            (region.y - self.pixels.y) as f32 / self.scale,
            region.width as f32 / self.scale,
            region.height as f32 / self.scale,
        )
    }
}

#[derive(Debug, PartialEq)]
struct RecordWindowGeometry {
    left: f32,
    top: f32,
    width: f32,
}

impl RecordWindowGeometry {
    fn compute(surface: &RecordingSurface, region: PixelRect, width: f32) -> Self {
        let (x, y, w, h) = surface.logical_region(region);
        let (wx, wy, ww, wh) = surface.work;
        let gap = TOOLBAR_GAP_PIXELS / surface.scale;
        let width = width.min(ww);
        let below = y + h + gap;
        let above = y - gap - TOOLBAR_HEIGHT;
        let top = if below + TOOLBAR_HEIGHT <= wy + wh {
            below
        } else if above >= wy {
            above
        } else {
            y + h - TOOLBAR_HEIGHT - gap
        };
        Self {
            left: (x + (w - width) / 2.0).clamp(wx, wx + (ww - width).max(0.0)),
            top: top.clamp(wy, wy + (wh - TOOLBAR_HEIGHT).max(0.0)),
            width,
        }
    }
}

fn current_toolbar_width(show_timer: bool, show_labels: bool) -> f32 {
    let buttons = if show_labels {
        ACTION_BUTTON_WIDTH
    } else {
        COMPACT_ACTION_BUTTON_WIDTH
    };
    5.0 + buttons * 4.0 + if show_timer { TIMER_WIDTH } else { 0.0 }
}

fn displayed_toolbar_width(w: &RecordWindowState) -> f32 {
    if w.encoding || w.abort_confirmation_visible {
        TOOLBAR_WIDTH
    } else {
        current_toolbar_width(w.show_timer, w.show_button_labels)
    }
}

fn overlay_attributes(setup: bool) -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.frame = Some(WindowFrameStyle::None);
    attrs.transparent = Some(true);
    attrs.shadow = Some(false);
    attrs.taskbar = Some(false);
    attrs.resizable = Some(false);
    attrs.movable = Some(false);
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.workspaces = Some(Workspaces::All);
    attrs.pointer_events = Some(WindowPointerEvents::BoxNone);
    attrs.focusable = Some(setup);
    attrs.activate = Some(setup);
    attrs.close_on_escape = Some(setup);
    attrs
}

fn overlay_window(
    id: &'static str,
    surface: &RecordingSurface,
    setup: bool,
) -> nsh_core::element::desktop::Window {
    let mode = if cfg!(target_os = "macos") {
        WindowMode::Normal
    } else {
        WindowMode::FullScreen
    };
    let mut window = app_window()
        .id(id)
        .kind(WindowKind::Overlay)
        .default_mode(mode)
        .attributes(overlay_attributes(setup))
        .default_size(size(
            px(surface.pixels.width as f32 / surface.scale),
            px(surface.pixels.height as f32 / surface.scale),
        ))
        .open(true);
    if let Some(display) = &surface.display {
        window = window
            .display(display.id)
            .default_position(WindowPosition::At(display.bounds.origin));
    }
    window
}

fn dash_segments(length: f32) -> Vec<(f32, f32)> {
    if !length.is_finite() || length <= 0.0 {
        return Vec::new();
    }
    (0..(length / DASH_LENGTH).ceil() as usize)
        .step_by(2)
        .map(|index| {
            let start = index as f32 * DASH_LENGTH;
            (start, DASH_LENGTH.min(length - start))
        })
        .collect()
}

fn border_accent(status: ScreenRecordingStatus) -> Rgba8 {
    if status == ScreenRecordingStatus::Recording {
        RECORDING_RED
    } else {
        GOLDENROD
    }
}

fn region_border(
    surface: RecordingSurface,
    read: impl Fn() -> (PixelRect, ScreenRecordingStatus) + 'static,
) -> impl IntoElement {
    canvas(move || {
        let (region, status) = read();
        let (x, y, w, h) = surface.logical_region(region);
        let pixel = BORDER_PIXELS / surface.scale;
        let mut painter = Painter::new()
            .fill_color(BACKDROP_COLOR.to_hsla())
            .fill_rect(x - pixel, y - pixel, w + 2.0 * pixel, pixel)
            .fill_rect(x - pixel, y + h, w + 2.0 * pixel, pixel)
            .fill_rect(x - pixel, y, pixel, h)
            .fill_rect(x + w, y, pixel, h)
            .fill_color(border_accent(status).to_hsla());
        for (offset, length) in dash_segments(region.width as f32 + 2.0) {
            let left = x - pixel + offset / surface.scale;
            painter = painter
                .fill_rect(left, y - pixel, length / surface.scale, pixel)
                .fill_rect(left, y + h, length / surface.scale, pixel);
        }
        for (offset, length) in dash_segments(region.height as f32) {
            let top = y + offset / surface.scale;
            painter = painter
                .fill_rect(x - pixel, top, pixel, length / surface.scale)
                .fill_rect(x + w, top, pixel, length / surface.scale);
        }
        painter
    })
    .absolute()
    .left(px(0.0))
    .top(px(0.0))
    .w_full()
    .h_full()
    .pointer_events(PointerEvents::None)
}

fn overlay_root() -> View {
    view()
        .w_full()
        .h_full()
        .pointer_events(PointerEvents::BoxNone)
}

fn floating_pill(t: ShareXTheme, g: &RecordWindowGeometry) -> View {
    view()
        .absolute()
        .left(px(g.left))
        .top(px(g.top))
        .w(px(g.width))
        .pointer_events(PointerEvents::Auto)
        .rounded(px(8.0))
        .bg(move || t.bg_toolbar())
        .border_1()
        .border_color(move || t.border())
}

pub fn screen_recorder_bar_window(store: AppStore) -> impl IntoElement {
    when(
        move || store.screen_record_setup.with(|s| s.open),
        move || {
            let surface = RecordingSurface::for_region(
                store.screen_record_setup.with_untracked(|s| s.region),
            );
            overlay_window("screen-recorder-bar", &surface, true)
                .title(tr(m::MainMenuBuilder_ScreenRecording))
                .on_open_change(move |change| {
                    if !change.open {
                        store.screen_record_setup.update(|s| s.open = false);
                    }
                })
                .content(move || render_setup_bar(store.theme, store, surface.clone()))
        },
    )
}

fn bar_toggle(
    t: ShareXTheme,
    icon_key: &'static str,
    off_icon_key: &'static str,
    label: &'static str,
    on: bool,
    interactive: bool,
    show_labels: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut b = button()
        .accessibility_label(label)
        .tooltip(text(label))
        .disabled(move || !interactive)
        .on_press(move || {
            if interactive {
                on_press();
            }
        })
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(34.0))
        .px_3()
        .rounded(px(5.0))
        .border_1()
        .border_color(move || if on { t.accent() } else { t.control_border() })
        .bg(move || if on { t.accent() } else { t.control_bg() })
        .child(icon(if on { icon_key } else { off_icon_key }, 15.0));
    if show_labels {
        b = b.child(text(label).text_size(px(12.0)).text_color(move || {
            if !interactive {
                t.palette().text_disabled.to_hsla()
            } else {
                t.text()
            }
        }));
    }
    b
}

fn split_arrow(
    t: ShareXTheme,
    active: bool,
    a11y_label: String,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(a11y_label.clone())
        .tooltip(text(a11y_label))
        .on_press(on_press)
        .w(px(22.0))
        .h(px(34.0))
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(move || {
            if active {
                t.accent()
            } else {
                t.control_border()
            }
        })
        .bg(move || {
            if active {
                t.control_bg_hover()
            } else {
                t.control_bg()
            }
        })
        .child(icon(i::CHEVRON_DOWN, 12.0))
}

fn render_setup_bar(
    t: ShareXTheme,
    store: AppStore,
    surface: RecordingSurface,
) -> impl IntoElement {
    let measured_bar_h = signal(TOOLBAR_HEIGHT);
    overlay_root()
        .child(region_border(surface.clone(), move || {
            (
                store.screen_record_setup.with(|s| s.region),
                ScreenRecordingStatus::Waiting,
            )
        }))
        .child(dynamic(move || {
            let s = store.screen_record_setup.get();
            let show_labels = s.capture.screen_record_show_button_labels;
            let can_record = s.error_message.is_none();
            let delay_on = s.capture.screen_record_start_delay_enabled;
            let delay_text = start_delay_label(s.capture.screen_record_start_delay);
            let mut toolbar = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_1()
                .px_1()
                .min_h(px(TOOLBAR_HEIGHT));

            // Red Record button
            let mut rec_btn = button()
                .accessibility_label(tr(m::ScreenRecorderBar_Record))
                .tooltip(text(tr(m::ScreenRecorderBar_Record)))
                .disabled(move || !can_record)
                .on_press(move || {
                    let st = store.screen_record_setup.get_untracked();
                    if st.error_message.is_none() {
                        st.persist_capture();
                        begin_recording_session(
                            store,
                            st.is_gif,
                            st.region,
                            st.capture,
                            st.task,
                            st.window_bound,
                        );
                    }
                })
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(34.0))
                .px_3()
                .rounded(px(5.0))
                .bg(|| RECORD_BG.to_hsla())
                .opacity(move || if can_record { 1.0_f32 } else { 0.4_f32 })
                .child(icon(i::CIRCLE, 15.0));
            if show_labels {
                rec_btn = rec_btn.child(
                    text(tr(m::ScreenRecorderBar_Record))
                        .text_size(px(12.0))
                        .text_color(|| Rgba8::WHITE.to_hsla()),
                );
            }
            toolbar = toolbar.child(rec_btn);

            // Start delay split button
            toolbar = toolbar.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(bar_toggle(
                        t,
                        i::TIMER,
                        i::TIMER_OFF,
                        tr(m::ScreenRecorderBar_StartDelay),
                        delay_on,
                        true,
                        show_labels,
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_start_delay_enabled =
                                    !st.capture.screen_record_start_delay_enabled;
                                st.persist_capture();
                            });
                        },
                    ))
                    .child(split_arrow(
                        t,
                        s.delay_menu_open,
                        format!("{} ({delay_text})", tr(m::ScreenRecorderBar_StartDelay)),
                        move || {
                            store
                                .screen_record_setup
                                .update(|st| st.delay_menu_open = !st.delay_menu_open);
                        },
                    )),
            );

            // Capture sources (SystemAudio, Microphone, Camera)
            for (idx, src) in s.sources.iter().enumerate() {
                let panel = match src.kind {
                    SourceKind::SystemAudio => ActivePanel::SystemAudio,
                    SourceKind::Microphone => ActivePanel::Microphone,
                    SourceKind::Camera => ActivePanel::Camera,
                };
                let enabled = src.is_enabled(&s.capture);
                let interactive = enabled || src.available;
                let active_panel = s.active_panel == Some(panel);
                let tip = tr(m::ScreenRecorderBar_SourceOptions).replace("{0}", src.kind.label());
                toolbar = toolbar.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(bar_toggle(
                            t,
                            src.kind.icon(),
                            src.kind.off_icon(),
                            src.kind.label(),
                            enabled,
                            interactive,
                            show_labels,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    if let Some(source) = st.sources.get_mut(idx) {
                                        source.refresh(&st.capture);
                                        let next = !source.is_enabled(&st.capture);
                                        source
                                            .set_enabled(&mut st.capture, next && source.available);
                                    }
                                    st.revalidate();
                                    st.persist_capture();
                                });
                            },
                        ))
                        .child(split_arrow(t, active_panel, tip, move || {
                            store.screen_record_setup.update(|st| {
                                st.active_panel = if st.active_panel == Some(panel) {
                                    None
                                } else {
                                    Some(panel)
                                };
                            });
                        })),
                );
            }

            // Cursor toggle
            let cursor_on = s.capture.screen_record_show_cursor;
            toolbar = toolbar.child(bar_toggle(
                t,
                i::POINTER,
                i::POINTER,
                tr(m::ScreenRecorderBar_Cursor),
                cursor_on,
                true,
                show_labels,
                move || {
                    store.screen_record_setup.update(|st| {
                        st.capture.screen_record_show_cursor =
                            !st.capture.screen_record_show_cursor;
                        st.persist_capture();
                    });
                },
            ));

            // Mouse highlighter toggle + settings arrow
            if sharex_tools::mouse_highlighter::AVAILABLE {
                let hl_on = s.capture.screen_record_mouse_highlighter;
                let hl_panel = s.active_panel == Some(ActivePanel::Highlighter);
                toolbar = toolbar.child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(bar_toggle(
                            t,
                            i::POINTER_CLICK,
                            i::POINTER_CLICK,
                            tr(m::MouseHighlighter),
                            hl_on,
                            true,
                            show_labels,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_mouse_highlighter =
                                        !st.capture.screen_record_mouse_highlighter;
                                    st.persist_capture();
                                });
                            },
                        ))
                        .child(split_arrow(
                            t,
                            hl_panel,
                            tr(m::ScreenRecorderBar_SourceOptions)
                                .replace("{0}", tr(m::MouseHighlighter)),
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.active_panel =
                                        if st.active_panel == Some(ActivePanel::Highlighter) {
                                            None
                                        } else {
                                            Some(ActivePanel::Highlighter)
                                        };
                                });
                            },
                        )),
                );
            }

            // Options + Cancel
            let opt_open = s.active_panel == Some(ActivePanel::Options);
            toolbar = toolbar
                .child(bar_toggle(
                    t,
                    i::SETTINGS,
                    i::SETTINGS,
                    tr(m::ScreenRecorderBar_Options),
                    opt_open,
                    true,
                    show_labels,
                    move || {
                        store.screen_record_setup.update(|st| {
                            st.active_panel = if st.active_panel == Some(ActivePanel::Options) {
                                None
                            } else {
                                Some(ActivePanel::Options)
                            };
                        });
                    },
                ))
                .child(recorder_button(
                    t,
                    tr(m::TaskSettingsWindow_Cancel),
                    i::CLOSE,
                    show_labels,
                    true,
                    move || {
                        store.screen_record_setup.update(|st| st.open = false);
                    },
                ));

            let geometry =
                setup_bar_geometry(&surface, s.region, if show_labels { 1040.0 } else { 520.0 });
            let root = overlay_root().child(
                floating_pill(t, &geometry)
                    .on_layout(
                        move |b: &nsh_core::geometry::Bounds<nsh_core::geometry::Points>| {
                            let h = b.size.height.0.max(TOOLBAR_HEIGHT);
                            if (measured_bar_h.get_untracked() - h).abs() > 0.5 {
                                measured_bar_h.set(h);
                            }
                        },
                    )
                    .child(toolbar),
            );
            let mut panel_content = view().gap_2();
            if let Some(err) = &s.error_message {
                panel_content = panel_content.child(
                    text(err.clone())
                        .text_size(px(13.0))
                        .text_color(move || RECORDING_RED.to_hsla()),
                );
            }

            // Delay picker strip when open
            if s.delay_menu_open {
                let mut presets = view().flex_row().flex_wrap().gap_2();
                for &sec in &DELAY_PRESETS {
                    let active = s.capture.screen_record_start_delay_enabled
                        && (s.capture.screen_record_start_delay - sec).abs() < 0.001;
                    presets = presets.child(choice_chip(
                        t,
                        start_delay_label(sec),
                        move || active,
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_start_delay = sec;
                                st.capture.screen_record_start_delay_enabled = true;
                                st.custom_delay_draft =
                                    sharex_core::locale::decimal_up_to(f64::from(sec), 2);
                                st.delay_menu_open = false;
                                st.persist_capture();
                            });
                        },
                    ));
                }
                presets = presets
                    .child(
                        input()
                            .w(px(72.0))
                            .h(px(30.0))
                            .px_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .text_color(move || t.text())
                            .value(move || {
                                store
                                    .screen_record_setup
                                    .with(|st| st.custom_delay_draft.clone())
                            })
                            .on_change(move |v: &str| {
                                store.screen_record_setup.update(|st| {
                                    st.custom_delay_draft = v.to_owned();
                                    if let Ok(n) = v.trim().parse::<f32>()
                                        && n >= 0.0
                                    {
                                        st.capture.screen_record_start_delay = n.clamp(0.0, 60.0);
                                        st.capture.screen_record_start_delay_enabled = true;
                                        st.persist_capture();
                                    }
                                });
                            }),
                    )
                    .child(
                        text(tr(m::AutoCaptureWindow_Seconds))
                            .text_size(px(12.0))
                            .text_color(move || t.palette().text_secondary.to_hsla()),
                    );
                panel_content = panel_content
                    .child(section_heading(t, tr(m::ScreenRecorderBar_StartDelay)))
                    .child(presets);
            }

            // Expanded panel
            if let Some(panel) = s.active_panel {
                let title = match panel {
                    ActivePanel::SystemAudio => tr(m::ScreenRecorderBar_SystemAudio),
                    ActivePanel::Microphone => tr(m::ScreenRecorderBar_Microphone),
                    ActivePanel::Camera => tr(m::ScreenRecorderBar_Camera),
                    ActivePanel::Highlighter => tr(m::MouseHighlighter),
                    ActivePanel::Options => tr(m::ScreenRecorderBar_Options),
                };
                let header = view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_heading(t, title))
                    .child(action_button(
                        t,
                        tr(m::ActionsToolbarWindow_Close),
                        ActionVariant::Ghost,
                        move || {
                            store
                                .screen_record_setup
                                .update(|st| st.active_panel = None);
                        },
                    ));

                let panel_body: View = match panel {
                    ActivePanel::SystemAudio => render_source_panel(t, store, 0, &s),
                    ActivePanel::Microphone => render_source_panel(t, store, 1, &s),
                    ActivePanel::Camera => render_camera_panel(t, store, 2, &s),
                    ActivePanel::Highlighter => {
                        view().child(mouse_highlighter_settings_panel(store))
                    }
                    ActivePanel::Options => render_options_panel(t, store, &s),
                };

                panel_content = panel_content.child(header).child(panel_body);
            }

            if s.delay_menu_open || s.active_panel.is_some() || s.error_message.is_some() {
                let (_, wy, _, wh) = surface.work;
                let bar_h = measured_bar_h.get();
                let below = geometry.top + bar_h + 4.0;
                let after = (wy + wh - below).max(0.0);
                let before = (geometry.top - wy - 4.0).max(0.0);
                let desired = if s.active_panel.is_some() {
                    330.0
                } else {
                    106.0
                };
                let use_below = after >= desired || after >= before;
                let height = desired.min(if use_below { after } else { before });
                let top = if use_below {
                    below
                } else {
                    geometry.top - height - 4.0
                };
                root.child(
                    floating_pill(t, &RecordWindowGeometry { top, ..geometry })
                        .h(px(height))
                        .child(scroll().flex_1().child(panel_content.p_2())),
                )
            } else {
                root
            }
        }))
}

fn render_source_panel(t: ShareXTheme, store: AppStore, idx: usize, s: &SetupBarState) -> View {
    let Some(src) = s.sources.get(idx) else {
        return view();
    };
    let selected = src.selected_id(&s.capture).to_string();
    let choices = src.choices(&selected);
    let mut list_col = view().gap_1();
    for ch in choices {
        let is_sel = ch.id == selected;
        let id = ch.id.clone();
        list_col = list_col.child(choice_chip(
            t,
            ch.name,
            move || is_sel,
            move || {
                let id_c = id.clone();
                store.screen_record_setup.update(|st| {
                    if let Some(source) = st.sources.get_mut(idx) {
                        source.set_selected_id(&mut st.capture, id_c.clone());
                        source.refresh(&st.capture);
                        if !source.available {
                            source.set_enabled(&mut st.capture, false);
                        }
                    }
                    st.revalidate();
                    st.persist_capture();
                });
            },
        ));
    }
    let gain_pct = (src.gain(&s.capture) * 100.0).round() as i32;
    let mut col = view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .justify_between()
                .items_center()
                .child(
                    text(src.kind.label())
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
                .child(action_button(
                    t,
                    tr(m::ScreenRecorderBar_RefreshDevices),
                    ActionVariant::Secondary,
                    move || {
                        store.screen_record_setup.update(|st| {
                            if let Some(source) = st.sources.get_mut(idx) {
                                source.refresh(&st.capture);
                            }
                            st.revalidate();
                        });
                    },
                )),
        )
        .child(list_col);

    if src.kind != SourceKind::Camera {
        col = col.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text(format!("{}: {gain_pct}%", tr(m::ScreenRecorderBar_Volume)))
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
                .child(action_button(t, "-", ActionVariant::Secondary, move || {
                    store.screen_record_setup.update(|st| {
                        if let Some(source) = st.sources.get(idx) {
                            let cur = source.gain(&st.capture);
                            source.set_gain(&mut st.capture, cur - 0.1);
                            st.persist_capture();
                        }
                    });
                }))
                .child(action_button(t, "+", ActionVariant::Secondary, move || {
                    store.screen_record_setup.update(|st| {
                        if let Some(source) = st.sources.get(idx) {
                            let cur = source.gain(&st.capture);
                            source.set_gain(&mut st.capture, cur + 0.1);
                            st.persist_capture();
                        }
                    });
                })),
        );
    }
    col
}

fn render_camera_panel(t: ShareXTheme, store: AppStore, idx: usize, s: &SetupBarState) -> View {
    let cam_tab = s.camera_tab;
    let shape = s.capture.screen_record_camera_shape;
    let pos = s.capture.screen_record_camera_position;
    let res = s.capture.screen_record_camera_resolution;
    let cam_width_pct = s.capture.screen_record_camera_width_percent;
    let cam_margin = s.capture.screen_record_camera_margin;
    let cam_fps = s.capture.screen_record_camera_fps;
    let cam_capture = s.capture.clone();
    let cam_region = s.region;

    let tab_bar = view()
        .flex_row()
        .gap_2()
        .child(choice_chip(
            t,
            tr(m::ScreenRecorderBar_Overlay),
            move || cam_tab == CameraTab::Overlay,
            move || {
                store
                    .screen_record_setup
                    .update(|st| st.camera_tab = CameraTab::Overlay)
            },
        ))
        .child(choice_chip(
            t,
            tr(m::ScreenRecorderBar_Capture),
            move || cam_tab == CameraTab::Capture,
            move || {
                store
                    .screen_record_setup
                    .update(|st| st.camera_tab = CameraTab::Capture)
            },
        ));

    let body = match cam_tab {
        CameraTab::Overlay => {
            let preview_w = 240.0_f32;
            let preview_h = 136.0_f32;
            let preview_box = if let Some(layout) =
                CameraPreviewLayout::compute(&cam_capture, cam_region, (preview_w, preview_h))
            {
                view()
                    .w(px(preview_w))
                    .h(px(preview_h))
                    .relative()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.accent())
                    .child(
                        view()
                            .absolute()
                            .left(px(layout.screen.0))
                            .top(px(layout.screen.1))
                            .w(px(layout.screen.2))
                            .h(px(layout.screen.3))
                            .border_1()
                            .border_color(move || t.accent()),
                    )
                    .child(
                        view()
                            .absolute()
                            .left(px(layout.camera.0))
                            .top(px(layout.camera.1))
                            .w(px(layout.camera.2))
                            .h(px(layout.camera.3))
                            .rounded(px(if layout.is_circle {
                                layout.camera.2.min(layout.camera.3) / 2.0
                            } else {
                                3.0
                            }))
                            .bg(move || t.palette().accent_start.to_hsla())
                            .border_1()
                            .border_color(move || t.accent()),
                    )
            } else {
                view()
                    .w(px(preview_w))
                    .h(px(preview_h))
                    .bg(move || t.control_bg())
            };

            view()
                .gap_2()
                .child(render_source_panel(t, store, idx, s))
                .child(
                    text(tr(m::ScreenRecorderBar_LayoutPreview))
                        .text_size(px(12.0))
                        .text_color(move || t.palette().text_secondary.to_hsla()),
                )
                .child(preview_box)
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            text(tr(m::TaskSettingsWindow_NativeRecorderCamera_Shape))
                                .text_size(px(12.0))
                                .text_color(move || t.text()),
                        )
                        .child(choice_chip(
                            t,
                            tr(m::TaskSettingsWindow_NativeRecorderCamera_Rectangle),
                            move || shape == CameraOverlayShape::Rectangle,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_shape =
                                        CameraOverlayShape::Rectangle;
                                    st.persist_capture();
                                })
                            },
                        ))
                        .child(choice_chip(
                            t,
                            tr(m::TaskSettingsWindow_NativeRecorderCamera_Circle),
                            move || shape == CameraOverlayShape::Circle,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_shape =
                                        CameraOverlayShape::Circle;
                                    st.persist_capture();
                                })
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            text(tr(m::TaskSettingsWindow_Placement))
                                .text_size(px(12.0))
                                .text_color(move || t.text()),
                        )
                        .child(choice_chip(
                            t,
                            tr(m::ApplicationSettingsWindow_TopLeft),
                            move || pos == CameraOverlayPosition::TopLeft,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_position =
                                        CameraOverlayPosition::TopLeft;
                                    st.persist_capture();
                                })
                            },
                        ))
                        .child(choice_chip(
                            t,
                            tr(m::ApplicationSettingsWindow_TopRight),
                            move || pos == CameraOverlayPosition::TopRight,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_position =
                                        CameraOverlayPosition::TopRight;
                                    st.persist_capture();
                                })
                            },
                        ))
                        .child(choice_chip(
                            t,
                            tr(m::ApplicationSettingsWindow_BottomLeft),
                            move || pos == CameraOverlayPosition::BottomLeft,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_position =
                                        CameraOverlayPosition::BottomLeft;
                                    st.persist_capture();
                                })
                            },
                        ))
                        .child(choice_chip(
                            t,
                            tr(m::ApplicationSettingsWindow_BottomRight),
                            move || pos == CameraOverlayPosition::BottomRight,
                            move || {
                                store.screen_record_setup.update(|st| {
                                    st.capture.screen_record_camera_position =
                                        CameraOverlayPosition::BottomRight;
                                    st.persist_capture();
                                })
                            },
                        )),
                )
                .child(int_option_row(
                    t,
                    tr(m::TaskSettingsWindow_NativeRecorderCamera_Width),
                    cam_width_pct,
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_camera_width_percent = v.clamp(5, 50);
                            st.persist_capture();
                        });
                    },
                ))
                .child(int_option_row(
                    t,
                    tr(m::TaskSettingsWindow_NativeRecorderCamera_Margin),
                    cam_margin,
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_camera_margin = v.clamp(0, 128);
                            st.persist_capture();
                        });
                    },
                ))
        }
        CameraTab::Capture => view()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        text(tr(m::TaskSettingsWindow_NativeRecorderCamera_Resolution))
                            .text_size(px(12.0))
                            .text_color(move || t.text()),
                    )
                    .child(choice_chip(
                        t,
                        "640 × 480",
                        move || res == CameraCaptureResolution::Size640x480,
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_camera_resolution =
                                    CameraCaptureResolution::Size640x480;
                                st.persist_capture();
                            })
                        },
                    ))
                    .child(choice_chip(
                        t,
                        "1280 × 720",
                        move || res == CameraCaptureResolution::Size1280x720,
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_camera_resolution =
                                    CameraCaptureResolution::Size1280x720;
                                st.persist_capture();
                            })
                        },
                    ))
                    .child(choice_chip(
                        t,
                        "1920 × 1080",
                        move || res == CameraCaptureResolution::Size1920x1080,
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_camera_resolution =
                                    CameraCaptureResolution::Size1920x1080;
                                st.persist_capture();
                            })
                        },
                    )),
            )
            .child(int_option_row(
                t,
                tr(m::TaskSettingsWindow_NativeRecorderCamera_FPS),
                cam_fps,
                move |v| {
                    store.screen_record_setup.update(|st| {
                        st.capture.screen_record_camera_fps = v.clamp(1, 120);
                        st.persist_capture();
                    });
                },
            )),
    };

    view().gap_2().child(tab_bar).child(body)
}

fn int_option_row(
    t: ShareXTheme,
    label: &'static str,
    value: i32,
    on_change: impl Fn(i32) + Clone + 'static,
) -> View {
    let on_text = on_change.clone();
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
        .child(
            input()
                .w(px(90.0))
                .h(px(30.0))
                .px_2()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .text_color(move || t.text())
                .value(move || value.to_string())
                .on_change(move |v: &str| {
                    if let Ok(parsed) = v.trim().parse::<i32>() {
                        on_text(parsed);
                    }
                }),
        )
}

fn render_options_panel(t: ShareXTheme, store: AppStore, s: &SetupBarState) -> View {
    let opt_tab = s.options_tab;
    let tabs = view()
        .flex_row()
        .gap_2()
        .child(choice_chip(
            t,
            tr(m::TaskSettingsWindow_Recording),
            move || opt_tab == OptionsTab::Recording,
            move || {
                store
                    .screen_record_setup
                    .update(|st| st.options_tab = OptionsTab::Recording)
            },
        ))
        .child(choice_chip(
            t,
            tr(m::ScreenRecorderBar_Bar),
            move || opt_tab == OptionsTab::Bar,
            move || {
                store
                    .screen_record_setup
                    .update(|st| st.options_tab = OptionsTab::Bar)
            },
        ));

    let body = match opt_tab {
        OptionsTab::Recording => {
            let mut col = view().gap_2();
            if s.is_gif {
                col = col.child(int_option_row(
                    t,
                    tr(m::TaskSettingsWindow_GIFFPS),
                    s.capture.gif_fps,
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.gif_fps = v.clamp(1, 60);
                            st.persist_capture();
                        });
                    },
                ));
            } else {
                col = col.child(int_option_row(
                    t,
                    tr(m::TaskSettingsWindow_ScreenRecordingFPS),
                    s.capture.screen_record_fps,
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_fps = v.clamp(1, 120);
                            st.persist_capture();
                        });
                    },
                ));
                if s.capture.screen_record_use_native {
                    col = col.child(int_option_row(
                        t,
                        tr(m::TaskSettingsWindow_NativeRecorderBitrate),
                        s.capture.screen_record_video_bitrate,
                        move |v| {
                            store.screen_record_setup.update(|st| {
                                st.capture.screen_record_video_bitrate = v.clamp(100, 100_000);
                                st.persist_capture();
                            });
                        },
                    ));
                }
            }
            col = col
                .child(setting_toggle_row(
                    t,
                    tr(m::TaskSettingsWindow_UseFixedDuration),
                    move || {
                        store
                            .screen_record_setup
                            .with(|st| st.capture.screen_record_fixed_duration)
                    },
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_fixed_duration = v;
                            st.persist_capture();
                        })
                    },
                ))
                .child(int_option_row(
                    t,
                    tr(m::TaskSettingsWindow_DurationSeconds),
                    s.capture.screen_record_duration.round() as i32,
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_duration = (v.max(0)) as f32;
                            st.persist_capture();
                        });
                    },
                ))
                .child(setting_toggle_row(
                    t,
                    tr(m::TaskSettingsWindow_NativeRecorder),
                    move || {
                        store
                            .screen_record_setup
                            .with(|st| st.capture.screen_record_use_native)
                    },
                    move |v| {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_use_native = v;
                            st.revalidate();
                            st.persist_capture();
                        });
                    },
                ));
            col
        }
        OptionsTab::Bar => view()
            .gap_2()
            .child(setting_toggle_row(
                t,
                tr(m::ScreenRecorderBar_ShowBeforeRecording),
                move || {
                    store
                        .screen_record_setup
                        .with(|st| st.capture.screen_record_show_bar)
                },
                move |v| {
                    store.screen_record_setup.update(|st| {
                        st.capture.screen_record_show_bar = v;
                        st.persist_capture();
                    })
                },
            ))
            .child(setting_toggle_row(
                t,
                tr(m::TaskSettingsWindow_ShowRecordingTimer),
                move || {
                    store
                        .screen_record_setup
                        .with(|st| st.capture.screen_record_show_timer)
                },
                move |v| {
                    store.screen_record_setup.update(|st| {
                        st.capture.screen_record_show_timer = v;
                        st.persist_capture();
                    })
                },
            ))
            .child(setting_toggle_row(
                t,
                tr(m::TaskSettingsWindow_ShowRecordingButtonLabels),
                move || {
                    store
                        .screen_record_setup
                        .with(|st| st.capture.screen_record_show_button_labels)
                },
                move |v| {
                    store.screen_record_setup.update(|st| {
                        st.capture.screen_record_show_button_labels = v;
                        st.persist_capture();
                    })
                },
            )),
    };

    view().gap_2().child(tabs).child(body)
}

fn recorder_button(
    t: ShareXTheme,
    label: &'static str,
    glyph: &'static str,
    labels: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut control = button()
        .accessibility_label(label)
        .tooltip(text(label))
        .disabled(!enabled)
        .on_press(on_press)
        .w(px(if labels {
            ACTION_BUTTON_WIDTH
        } else {
            COMPACT_ACTION_BUTTON_WIDTH
        }))
        .h(px(32.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap_1()
        .rounded(px(5.0))
        .bg(move || t.control_bg());
    control = if labels {
        control.child(text(label).text_size(px(12.0)).text_color(move || {
            if enabled {
                t.text()
            } else {
                t.palette().text_disabled.to_hsla()
            }
        }))
    } else {
        control.child(icon(glyph, 16.0))
    };
    control
}

pub fn screen_record_window(store: AppStore) -> impl IntoElement {
    when(
        move || store.screen_record_window.with(|w| w.open),
        move || {
            let surface = RecordingSurface::for_region(
                store.screen_record_window.with_untracked(|w| w.region),
            );
            overlay_window("screen-record-window", &surface, false)
                .title(tr(sc::ScreenRecordWindow_Title))
                .on_open_change(move |change| {
                    if !change.open && store.screen_record_window.with_untracked(|w| w.open) {
                        abort_active_recording(store, true);
                    }
                })
                .content(move || render_record_bar(store, surface.clone()))
        },
    )
}

fn render_record_bar(store: AppStore, surface: RecordingSurface) -> impl IntoElement {
    let t = store.theme;
    let drag = signal(None::<(PixelRect, f32, f32)>);
    let timer_generation = computed(move || {
        store.screen_record_window.with(|w| {
            (
                w.open && w.show_timer && !w.encoding,
                w.session_id,
                w.started_at,
                w.countdown_until,
            )
        })
    });
    let clock = signal(0u64);
    effect(move || {
        let stamp = timer_generation.get();
        if stamp.0 && (stamp.2.is_some() || stamp.3.is_some()) {
            spawn(async move {
                while timer_generation.get_untracked() == stamp {
                    timer(Duration::from_millis(50)).await;
                    if timer_generation.get_untracked() == stamp {
                        clock.update(|tick| *tick = tick.wrapping_add(1));
                    }
                }
            });
        }
    });
    let bounds = surface.pixels;
    let scale = surface.scale;
    overlay_root()
        .on_mouse_move(move |event: &MouseEvent| {
            if event.pressed_button.is_none() {
                drag.set(None);
            } else if let Some((original, x, y)) = drag.get_untracked() {
                store.screen_record_window.update(|w| {
                    w.drag_region_to(
                        original,
                        ((event.page_position.x.0 - x) * scale).round() as i32,
                        ((event.page_position.y.0 - y) * scale).round() as i32,
                        bounds,
                    )
                });
            }
        })
        .on_mouse_up(move |_: &MouseEvent| drag.set(None))
        .child(region_border(surface.clone(), move || {
            store.screen_record_window.with(|w| (w.region, w.status))
        }))
        .child(dynamic(move || {
            let w = store.screen_record_window.get();
            let geometry =
                RecordWindowGeometry::compute(&surface, w.region, displayed_toolbar_width(&w));
            let pill = floating_pill(t, &geometry)
                .min_h(px(TOOLBAR_HEIGHT))
                .justify_center();
            if w.encoding {
                let label = tr(sc::ScreenRecordForm_StartRecording_Encoding___);
                let row = view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .child(
                        text(
                            w.encoding_progress
                                .map_or_else(|| label.to_owned(), |pct| format!("{label} {pct}%")),
                        )
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                    )
                    .child(action_button(
                        t,
                        tr(sc::ScreenRecordWindow_Abort),
                        ActionVariant::Secondary,
                        move || abort_active_recording(store, true),
                    ));
                let mut pill = pill.child(row);
                if let Some(pct) = w.encoding_progress {
                    pill = pill.child(
                        view()
                            .h(px(2.0))
                            .w(px(geometry.width * f32::from(pct) / 100.0))
                            .bg(move || t.accent()),
                    );
                }
                return pill;
            }

            if w.abort_confirmation_visible {
                return pill.child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .child(
                            text(tr(sc::ScreenRecordWindow_Abort_this_recording))
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        )
                        .child(action_button(
                            t,
                            tr(sc::ScreenRecordWindow_Cancel),
                            ActionVariant::Secondary,
                            move || store.screen_record_window.update(|st| st.cancel_abort()),
                        ))
                        .child(action_button(
                            t,
                            tr(sc::ScreenRecordWindow_Abort),
                            ActionVariant::Primary,
                            move || abort_active_recording(store, true),
                        )),
                );
            }

            let running = matches!(
                w.status,
                ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused
            );
            let paused = w.status == ScreenRecordingStatus::Paused;
            let working = w.status == ScreenRecordingStatus::Working;
            let labels = w.show_button_labels;
            let status = w.status;
            let mut row = view().flex_row().items_center().gap(px(1.0));
            if w.show_timer {
                let dot = border_accent(status);
                row = row.child(
                    view()
                        .w(px(TIMER_WIDTH))
                        .h(px(32.0))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .on_press_down(move |e: &PressEvent| {
                            let w = store.screen_record_window.get_untracked();
                            if w.can_drag_region() {
                                drag.set(Some((
                                    w.region,
                                    e.page_position.x.0,
                                    e.page_position.y.0,
                                )));
                            }
                        })
                        .child(
                            view()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded(px(4.0))
                                .bg(move || dot.to_hsla()),
                        )
                        .child(
                            text(move || {
                                let _ = clock.get();
                                store.screen_record_window.with(|w| w.timer_text())
                            })
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                        ),
                );
            }

            let row = row
                .child(recorder_button(
                    t,
                    if running {
                        tr(sc::ScreenRecordForm_Stop)
                    } else {
                        tr(sc::ScreenRecordWindow_Start)
                    },
                    if running { i::STOP } else { i::PLAY },
                    labels,
                    !working,
                    move || {
                        if running {
                            stop_active_recording(store);
                        } else {
                            start_backend_now(store);
                            let session =
                                store.screen_record_window.with_untracked(|w| w.session_id);
                            watch_recording(store, session);
                        }
                    },
                ))
                .child(recorder_button(
                    t,
                    if paused {
                        tr(sc::Resume)
                    } else {
                        tr(sc::ScreenRecordWindow_Pause)
                    },
                    if paused { i::PLAY } else { i::PAUSE },
                    labels,
                    running,
                    move || {
                        store
                            .screen_record_window
                            .update(|w| toggle_pause_backend(&store.screen_record_backend, w));
                        let w = store.screen_record_window.get_untracked();
                        if paused && w.status == ScreenRecordingStatus::Recording {
                            watch_recording(store, w.session_id);
                        }
                    },
                ))
                .child(recorder_button(
                    t,
                    tr(sc::ScreenRecordWindow_Restart),
                    i::REFRESH,
                    labels,
                    running,
                    move || restart_active_recording(store),
                ))
                .child(recorder_button(
                    t,
                    tr(sc::ScreenRecordWindow_Abort),
                    i::CLOSE,
                    labels,
                    true,
                    move || abort_active_recording(store, false),
                ));

            let root = overlay_root().child(pill.child(row));
            if w.status_detail.is_empty() {
                root
            } else {
                root.child(
                    floating_pill(
                        t,
                        &RecordWindowGeometry {
                            top: if geometry.top + TOOLBAR_HEIGHT + 35.0
                                <= surface.work.1 + surface.work.3
                            {
                                geometry.top + TOOLBAR_HEIGHT + 3.0
                            } else {
                                (geometry.top - 35.0).max(surface.work.1)
                            },
                            ..geometry
                        },
                    )
                    .p_1()
                    .child(
                        text(w.start_failure_text())
                            .text_size(px(12.0))
                            .text_color(|| RECORDING_RED.to_hsla()),
                    ),
                )
            }
        }))
}

pub fn screen_recorder_launcher_card(t: ShareXTheme, store: AppStore) -> impl IntoElement {
    let capture = store.default_task_settings().capture().clone();
    let ffmpeg_hint = validate_ffmpeg_sources(false, &capture);
    card(t)
        .gap_2()
        .child(section_heading(t, tr(m::MainMenuBuilder_ScreenRecording)))
        .child(
            text(tr(m::TaskSettingsWindow_ScreenRecorder))
                .text_size(px(13.0))
                .text_color(move || t.text()),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::MainMenuBuilder_ScreenRecording),
                    ActionVariant::Primary,
                    move || {
                        start_screen_recording_flow(store, false);
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::MainMenuBuilder_ScreenRecordingGif),
                    ActionVariant::Secondary,
                    move || {
                        start_screen_recording_flow(store, true);
                    },
                )),
        )
        .when_some(ffmpeg_hint, |v, msg| {
            v.child(
                text(msg)
                    .text_size(px(12.0))
                    .text_color(|| RECORDING_RED.to_hsla()),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_recording_targets_are_rejected() {
        let bounds = PixelRect::new(0, 0, 1920, 1080);
        for rect in [
            PixelRect::new(0, 0, 0, 0),
            PixelRect::new(-100, 0, 50, 50),
            PixelRect::new(1919, 0, 50, 50),
        ] {
            assert!(clamp_and_round_region(rect, bounds, true).is_none());
        }
    }

    #[test]
    fn gif_recording_preserves_normal_video_codec() {
        let mut capture = TaskSettingsCapture::default();
        capture.ffmpeg_options.video_codec = FFmpegVideoCodec::libx264;
        assert_eq!(
            recording_ffmpeg_options(&capture, true).video_codec,
            FFmpegVideoCodec::gif
        );
        assert_eq!(
            recording_ffmpeg_options(&capture, false).video_codec,
            FFmpegVideoCodec::libx264
        );
    }

    #[test]
    fn delay_label_matches_presets_and_custom() {
        assert_eq!(
            start_delay_label(1.0),
            tr(m::ScreenRecorderBar_StartDelay_1Second)
        );
        assert_eq!(
            start_delay_label(5.0),
            tr(m::ScreenRecorderBar_StartDelay_5Seconds)
        );
        assert_eq!(
            start_delay_label(2.5),
            format!("2.5 {}", tr(m::AutoCaptureWindow_Seconds))
        );
    }

    #[test]
    fn validate_ffmpeg_rejects_both_sources_none() {
        let mut cap = TaskSettingsCapture::default();
        cap.screen_record_use_native = false;
        cap.ffmpeg_options.video_source = String::new();
        cap.ffmpeg_options.audio_source = String::new();
        let err = validate_ffmpeg_sources(false, &cap).expect("error");
        assert!(err.contains(tr(m::FFmpeg_FFmpeg_error)));
        assert!(err.contains(tr(
            m::FFmpeg_FFmpeg_video_and_audio_source_both_can_t_be__None__
        )));
    }

    #[test]
    fn timer_formats_centiseconds_and_camera_layout_fits_corners() {
        assert_eq!(format_timer(Duration::from_millis(62_340)), "01:02:34");
        let cap = TaskSettingsCapture::default();
        let layout =
            CameraPreviewLayout::compute(&cap, PixelRect::new(0, 0, 1920, 1080), (240.0, 135.0))
                .unwrap();
        assert!(layout.camera.2 > 0.0 && layout.camera.3 > 0.0);
        assert!(layout.camera.0 >= layout.screen.0 && layout.camera.1 >= layout.screen.1);
    }

    #[test]
    fn record_window_and_tray_state_transitions() {
        let cap = TaskSettingsCapture {
            screen_record_ask_confirmation_on_abort: true,
            ..Default::default()
        };
        let mut w = RecordWindowState::new(false, PixelRect::new(0, 0, 1280, 720), &cap);
        w.open = true;
        w.status = ScreenRecordingStatus::Recording;
        w.sync_tray();
        assert_eq!(w.tray.start_label, tr(sc::ScreenRecordForm_Stop));
        assert_eq!(
            w.tray.tooltip,
            tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_)
        );

        w.toggle_pause();
        assert_eq!(w.status, ScreenRecordingStatus::Paused);
        assert_eq!(w.tray.pause_label, tr(sc::Resume));

        w.toggle_pause();
        assert_eq!(w.status, ScreenRecordingStatus::Recording);
        assert_eq!(w.tray.pause_label, tr(sc::Pause));

        assert!(!w.request_abort());
        assert!(w.abort_confirmation_visible);
        w.confirm_abort();
        assert_eq!(w.status, ScreenRecordingStatus::Aborted);
        assert!(!w.open);
    }

    struct MockRecorder {
        aborts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        starts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        fail_start: bool,
    }

    impl sharex_record::RecorderBackend for MockRecorder {
        fn prepare(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
        fn start(&mut self) -> anyhow::Result<()> {
            if self.fail_start {
                anyhow::bail!("simulated start failure");
            }
            self.starts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
        fn pause(&mut self) -> anyhow::Result<()> {
            Ok(())
        }
        fn resume(&mut self, _: Option<PixelRect>) -> anyhow::Result<()> {
            Ok(())
        }
        fn request_stop(&self) {}
        fn request_abort(&self) {
            self.aborts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn wait(&mut self) -> anyhow::Result<sharex_record::RecordingResult> {
            Ok(sharex_record::RecordingResult {
                output_path: PathBuf::from("mock.mp4"),
                duration: Duration::ZERO,
                video_frames: 0,
                dropped_video_frames: 0,
                audio_discontinuities: 0,
                encoder: sharex_record::VideoEncoderInfo {
                    name: "mock".to_owned(),
                    is_hardware_accelerated: false,
                    is_gpu_surface_aware: false,
                },
            })
        }
        fn is_recording(&self) -> bool {
            true
        }
        fn is_paused(&self) -> bool {
            false
        }
        fn elapsed(&self) -> Duration {
            Duration::ZERO
        }
    }

    #[test]
    fn start_delay_enters_waiting_and_defers_backend() {
        let mut cap = TaskSettingsCapture::default();
        assert!(start_delay_duration(&cap).is_none());

        cap.screen_record_start_delay_enabled = true;
        cap.screen_record_start_delay = 2.5;
        assert_eq!(
            start_delay_duration(&cap),
            Some(Duration::from_secs_f32(2.5))
        );

        let mut rec = RecordWindowState::new(false, PixelRect::new(0, 0, 1280, 720), &cap);
        rec.open = true;
        rec.status = ScreenRecordingStatus::Waiting;

        // Resume during the countdown must not leave Waiting: the delayed
        // start only fires while the state is still Waiting, so a Resume here
        // used to start the clock with no recorder and save nothing.
        rec.toggle_pause();
        assert_eq!(rec.status, ScreenRecordingStatus::Waiting);
        assert!(rec.started_at.is_none());
    }

    #[test]
    fn backend_start_failure_does_not_show_recording() {
        let cap = TaskSettingsCapture::default();
        let slot: RefCell<Option<Box<dyn sharex_record::RecorderBackend>>> = RefCell::new(None);
        let mut rec = RecordWindowState::new(false, PixelRect::new(0, 0, 1280, 720), &cap);
        rec.open = true;
        rec.output_path = Some(PathBuf::from("/tmp/fail-create.mp4"));

        let ok = launch_backend_with(&mut rec, &slot, |_| Err("ffmpeg missing".to_owned()));
        assert!(!ok);
        assert_ne!(rec.status, ScreenRecordingStatus::Recording);
        assert_eq!(rec.status, ScreenRecordingStatus::Idle);
        assert!(rec.started_at.is_none());
        assert_eq!(rec.status_detail, "ffmpeg missing");
        assert!(slot.borrow().is_none());

        let aborts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ok2 = launch_backend_with(&mut rec, &slot, |_| {
            Ok(Box::new(MockRecorder {
                aborts: aborts.clone(),
                starts: starts.clone(),
                fail_start: true,
            }))
        });
        assert!(!ok2);
        assert_ne!(rec.status, ScreenRecordingStatus::Recording);
        assert!(rec.status_detail.contains("simulated start failure"));
    }

    #[test]
    fn pressing_start_again_after_a_failure_changes_the_message() {
        let cap = TaskSettingsCapture::default();
        let slot: RefCell<Option<Box<dyn sharex_record::RecorderBackend>>> = RefCell::new(None);
        let mut rec = RecordWindowState::new(false, PixelRect::new(0, 0, 1280, 720), &cap);
        rec.open = true;
        rec.output_path = Some(PathBuf::from("/tmp/fail-retry.mp4"));
        assert_eq!(rec.start_failure_text(), "");

        assert!(!launch_backend_with(&mut rec, &slot, |_| Err(
            "no capture backend".to_owned()
        )));
        let first = rec.start_failure_text();
        assert_eq!(first, "no capture backend");

        assert!(!launch_backend_with(&mut rec, &slot, |_| Err(
            "no capture backend".to_owned()
        )));
        let second = rec.start_failure_text();
        assert_eq!(second, "no capture backend (\u{d7}2)");
        assert_ne!(first, second);

        let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let aborts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        assert!(launch_backend_with(&mut rec, &slot, |_| {
            Ok(Box::new(MockRecorder {
                aborts,
                starts,
                fail_start: false,
            }))
        }));
        assert_eq!(rec.start_failure_text(), "");
        assert_eq!(rec.start_failures, 0);
    }

    #[test]
    fn restart_aborts_backend_and_starts_fresh_file() {
        let cap = TaskSettingsCapture::default();
        let slot: RefCell<Option<Box<dyn sharex_record::RecorderBackend>>> = RefCell::new(None);
        let aborts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));

        let mut rec = RecordWindowState::new(false, PixelRect::new(0, 0, 1280, 720), &cap);
        rec.open = true;
        let out_dir = std::env::temp_dir().join("sharex_nsh_rec_restart_test");
        let first_path = next_recording_output_path(&out_dir, false, &cap, None);
        rec.output_path = Some(first_path.clone());

        assert!(launch_backend_with(&mut rec, &slot, |_| {
            Ok(Box::new(MockRecorder {
                aborts: aborts.clone(),
                starts: starts.clone(),
                fail_start: false,
            }))
        }));
        assert_eq!(rec.status, ScreenRecordingStatus::Recording);
        assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 1);

        assert!(restart_recording_with(
            &mut rec,
            &slot,
            &out_dir,
            false,
            |_| {
                Ok(Box::new(MockRecorder {
                    aborts: aborts.clone(),
                    starts: starts.clone(),
                    fail_start: false,
                }))
            }
        ));
        assert_eq!(aborts.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(rec.status, ScreenRecordingStatus::Recording);
        assert!(rec.restart_requested);
        assert_ne!(rec.output_path.as_deref(), Some(first_path.as_path()));
    }

    #[test]
    fn custom_output_folder_is_honoured_for_recordings() {
        let custom_dir = std::env::temp_dir().join("custom-sharex-recordings");
        let override_expected = std::env::temp_dir().join("task-override-recordings");

        let mut cfg = sharex_core::settings::ApplicationConfig::default();
        cfg.use_custom_screenshots_path = true;
        cfg.custom_screenshots_path = custom_dir.to_string_lossy().into_owned();
        cfg.save_image_sub_folder_pattern = String::new();
        let task = sharex_core::settings::TaskSettings::default();
        let dir = resolve_recording_output_dir(&cfg, &task);
        assert_eq!(dir, custom_dir);

        let mut override_task = sharex_core::settings::TaskSettings::default();
        override_task.override_screenshots_folder = true;
        override_task.screenshots_folder = override_expected.to_string_lossy().into_owned();
        let override_dir = resolve_recording_output_dir(&cfg, &override_task);
        assert_eq!(override_dir, override_expected);
    }

    #[test]
    fn record_window_geometry_places_below_above_inside_and_scales() {
        let surface_1x = RecordingSurface {
            display: None,
            pixels: PixelRect::new(0, 0, 1920, 1080),
            scale: 1.0,
            work: (0.0, 0.0, 1920.0, 1080.0),
        };
        let width = current_toolbar_width(true, true);
        assert_eq!(width, TOOLBAR_WIDTH);

        // Fits below region.
        let below =
            RecordWindowGeometry::compute(&surface_1x, PixelRect::new(500, 200, 400, 300), width);
        assert_eq!(below.top, 200.0 + 300.0 + TOOLBAR_GAP_PIXELS);
        assert!((below.left - (500.0 + (400.0 - width) / 2.0)).abs() < 0.01);

        // Near bottom edge -> placed above region.
        let above =
            RecordWindowGeometry::compute(&surface_1x, PixelRect::new(500, 760, 400, 300), width);
        assert_eq!(above.top, 760.0 - TOOLBAR_GAP_PIXELS - TOOLBAR_HEIGHT);

        // Fullscreen region -> inset inside bottom.
        let inside =
            RecordWindowGeometry::compute(&surface_1x, PixelRect::new(0, 0, 1920, 1080), width);
        assert_eq!(inside.top, 1080.0 - TOOLBAR_HEIGHT - TOOLBAR_GAP_PIXELS);

        // 2x HiDPI scaling converts region pixels into logical coordinates.
        let surface_2x = RecordingSurface {
            display: None,
            pixels: PixelRect::new(0, 0, 3840, 2160),
            scale: 2.0,
            work: (0.0, 0.0, 1920.0, 1080.0),
        };
        let hidpi =
            RecordWindowGeometry::compute(&surface_2x, PixelRect::new(1000, 400, 800, 600), width);
        assert_eq!(hidpi.top, 200.0 + 300.0 + TOOLBAR_GAP_PIXELS / 2.0);
        assert!((hidpi.left - (500.0 + (400.0 - width) / 2.0)).abs() < 0.01);
    }

    #[test]
    fn toolbar_width_matches_gpui_constants() {
        assert_eq!(current_toolbar_width(true, true), 461.0);
        assert_eq!(current_toolbar_width(false, true), 349.0);
        assert_eq!(current_toolbar_width(true, false), 277.0);
        assert_eq!(current_toolbar_width(false, false), 165.0);

        let mut w = RecordWindowState::new(
            false,
            PixelRect::new(0, 0, 640, 480),
            &TaskSettingsCapture {
                screen_record_show_timer: false,
                screen_record_show_button_labels: false,
                ..Default::default()
            },
        );
        assert_eq!(displayed_toolbar_width(&w), 165.0);
        w.abort_confirmation_visible = true;
        assert_eq!(displayed_toolbar_width(&w), TOOLBAR_WIDTH);
        w.abort_confirmation_visible = false;
        w.encoding = true;
        assert_eq!(displayed_toolbar_width(&w), TOOLBAR_WIDTH);
    }

    #[test]
    fn dash_segments_and_border_accent_match_gpui() {
        assert_eq!(dash_segments(0.0), Vec::<(f32, f32)>::new());
        assert_eq!(dash_segments(f32::NAN), Vec::<(f32, f32)>::new());
        assert_eq!(dash_segments(12.0), vec![(0.0, 5.0), (10.0, 2.0)]);
        assert_eq!(dash_segments(20.0), vec![(0.0, 5.0), (10.0, 5.0)]);

        assert_eq!(border_accent(ScreenRecordingStatus::Idle), GOLDENROD);
        assert_eq!(border_accent(ScreenRecordingStatus::Waiting), GOLDENROD);
        assert_eq!(border_accent(ScreenRecordingStatus::Paused), GOLDENROD);
        assert_eq!(
            border_accent(ScreenRecordingStatus::Recording),
            RECORDING_RED
        );
    }

    #[test]
    fn position_near_region_places_above_or_inside_top_and_clamps() {
        let work = PixelRect::new(0, 0, 1920, 1080);
        // Fits centered above region.
        let (x, y) =
            position_near_region(PixelRect::new(600, 200, 400, 300), (480.0, 42.0), work, 1.0);
        assert_eq!(x, 560);
        assert_eq!(y, 200 - 42 - 8);

        // Near top edge -> inside top edge, clamped horizontally.
        let (x2, y2) =
            position_near_region(PixelRect::new(10, 10, 200, 200), (480.0, 42.0), work, 1.0);
        assert_eq!(x2, 0);
        assert_eq!(y2, 18);

        // Right edge clamped inside work area at 2x scale.
        let clamped = clamp_to_work_area((1800, 1050), (480.0, 42.0), work, 2.0);
        assert_eq!(clamped, (1920 - 960, 1080 - 84));
    }

    #[test]
    fn countdown_fixed_duration_and_region_drag_clamping() {
        let cap = TaskSettingsCapture {
            screen_record_fixed_duration: true,
            screen_record_duration: 5.0,
            ..Default::default()
        };
        let mut w = RecordWindowState::new(false, PixelRect::new(100, 100, 400, 300), &cap);
        w.open = true;
        w.status = ScreenRecordingStatus::Waiting;
        w.countdown_until = Some(Instant::now() + Duration::from_millis(2500));
        assert!(w.countdown_remaining() > Duration::from_millis(2000));
        assert!(w.timer_text().starts_with("00:02:"));
        assert!(w.can_drag_region());

        // Drag clamps within bounds and marks region_moved.
        let bounds = PixelRect::new(0, 0, 800, 600);
        w.drag_region_to(w.region, 900, 900, bounds);
        assert_eq!(w.region, PixelRect::new(400, 300, 400, 300));
        assert!(w.region_moved);

        // Drag allowed in Paused, forbidden in Recording or window_bound.
        w.status = ScreenRecordingStatus::Paused;
        assert!(w.can_drag_region());
        w.status = ScreenRecordingStatus::Recording;
        assert!(!w.can_drag_region());
        w.elapsed = Duration::from_secs(4);
        assert!(!w.fixed_duration_reached());
        w.elapsed = Duration::from_secs(5);
        assert!(w.fixed_duration_reached());

        // Paused time does not trigger fixed-duration stop.
        w.status = ScreenRecordingStatus::Paused;
        assert!(!w.fixed_duration_reached());
        w.window_bound = true;
        assert!(!w.can_drag_region());
    }

    #[test]
    fn overlay_attributes_keep_active_bar_non_focusable_and_box_none() {
        let active = overlay_attributes(false);
        assert_eq!(active.frame, Some(WindowFrameStyle::None));
        assert_eq!(active.transparent, Some(true));
        assert_eq!(active.shadow, Some(false));
        assert_eq!(active.taskbar, Some(false));
        assert_eq!(active.resizable, Some(false));
        assert_eq!(active.movable, Some(false));
        assert_eq!(active.level, Some(WindowLevel::AboveDock));
        assert_eq!(active.workspaces, Some(Workspaces::All));
        assert_eq!(active.pointer_events, Some(WindowPointerEvents::BoxNone));
        assert_eq!(active.focusable, Some(false));
        assert_eq!(active.activate, Some(false));
        assert_eq!(active.close_on_escape, Some(false));

        let setup = overlay_attributes(true);
        assert_eq!(setup.pointer_events, Some(WindowPointerEvents::BoxNone));
        assert_eq!(setup.level, Some(WindowLevel::AboveDock));
        assert_eq!(setup.focusable, Some(true));
        assert_eq!(setup.activate, Some(true));
        assert_eq!(setup.close_on_escape, Some(true));
    }

    #[test]
    fn temp_output_commit_discard_and_rename_helpers() {
        let dir =
            std::env::temp_dir().join(format!("sharex_nsh_rec_temp_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let dest = dir.join("clip.mp4");
        let temp = temp_recording_path(&dest);
        assert_ne!(temp, dest);
        assert!(temp.file_name().unwrap().to_string_lossy().starts_with('.'));
        std::fs::write(&temp, b"video").unwrap();

        commit_temp_output(&temp, &dest).unwrap();
        assert!(!temp.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"video");

        // Same stem (case-insensitive) and blank keep original path.
        assert_eq!(maybe_rename_recording(dest.clone(), ""), dest);
        assert_eq!(maybe_rename_recording(dest.clone(), "CLIP"), dest);

        // New stem renames in place.
        let renamed = maybe_rename_recording(dest.clone(), "final_clip");
        assert_eq!(renamed, dir.join("final_clip.mp4"));
        assert!(renamed.exists());
        assert!(!dest.exists());

        // Discard deletes temp file cleanly and ignores missing files.
        discard_temp_output(Some(renamed.clone()));
        assert!(!renamed.exists());
        discard_temp_output(Some(renamed));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
