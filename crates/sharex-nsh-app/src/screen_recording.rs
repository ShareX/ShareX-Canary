//! Native Shell Screen Recording module (#2009): Setup bar (`ScreenRecorderBar`), active
//! recording control bar (`ScreenRecordWindow`), tray state (`RecordTrayState`), and session
//! lifecycle (`RecordingManager`) matching GPUI's `crates/sharex-app/src/screen_recording/*`.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use nsh_base::{button, input};
use nsh_core::{
    desktop::{WindowAttributes, WindowPosition},
    element::desktop::window as app_window,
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
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, icon,
    section_heading, setting_toggle_row, status_badge,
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
            Self::SystemAudio => tr(m::TaskSettingsWindow_NativeRecorderUnavailableSystemAudioDevice),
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
        Self { kind, devices: Vec::new(), resolved_default: None, available: false }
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
        self.resolved_default = resolved_default.or_else(|| devices.first().map(|d| d.name.clone()));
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
                .map(|name| vec![DeviceChoice { id: "default".into(), name: name.clone() }])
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
                    .map(|d| DeviceChoice { id: d.id, name: d.name })
                    .collect();
                let default_name = sharex_record::default_system_audio_device().ok().flatten().map(|d| d.name);
                self.refresh_from(&selected, devices, default_name);
            }
            SourceKind::Microphone => {
                let devices = sharex_record::list_microphones()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| DeviceChoice { id: d.id, name: d.name })
                    .collect();
                let default_name = sharex_record::default_microphone().ok().flatten().map(|d| d.name);
                self.refresh_from(&selected, devices, default_name);
            }
            SourceKind::Camera => {
                let devices = sharex_record::list_cameras()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|d| DeviceChoice { id: d.id, name: d.name })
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
            None => format!("{} ({})", self.kind.default_label(), self.kind.unavailable_label()),
            Some(name) => format!("{} ({name})", self.kind.default_label()),
        };
        let mut list = Vec::with_capacity(self.devices.len() + 2);
        list.push(DeviceChoice { id: String::new(), name: default_name });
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

pub fn validate_sources(sources: &[SourceState], capture: &TaskSettingsCapture, is_gif: bool) -> Option<String> {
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

pub fn output_extension(use_native: bool, is_gif: bool, capture: &TaskSettingsCapture) -> &'static str {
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
    pub fn compute(capture: &TaskSettingsCapture, region: PixelRect, container: (f32, f32)) -> Option<Self> {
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
            CameraCaptureResolution::Size1280x720 | CameraCaptureResolution::Size1920x1080 => 16.0 / 9.0,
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
        let margin = (f64::from(capture.screen_record_camera_margin.clamp(0, 128)) * scale).clamp(0.0, (sw - cw).min(sh - ch).max(0.0) / 2.0);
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
            tooltip: tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_start_recording_).to_owned(),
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
            self.tooltip = format!("{} {pct}%", tr(sc::ScreenRecordForm_StartRecording_Encoding___));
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
                self.tooltip = tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_enabled = false;
                self.restart_enabled = false;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Recording => {
                self.tooltip = tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_label = tr(sc::Pause).to_owned();
                self.pause_enabled = true;
                self.restart_enabled = true;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Paused => {
                self.tooltip = tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_start_recording_).to_owned();
                self.start_label = tr(sc::ScreenRecordForm_Stop).to_owned();
                self.start_enabled = true;
                self.pause_label = tr(sc::Resume).to_owned();
                self.pause_enabled = true;
                self.restart_enabled = true;
                self.abort_enabled = true;
            }
            ScreenRecordingStatus::Idle | ScreenRecordingStatus::Stopped | ScreenRecordingStatus::Aborted => {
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
}

impl Default for SetupBarState {
    fn default() -> Self {
        Self::new(false, PixelRect::new(0, 0, 1280, 720), TaskSettingsCapture::default())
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
            custom_delay_draft: sharex_core::locale::decimal_up_to(f64::from(capture.screen_record_start_delay), 2),
            capture,
            task: None,
            sources,
            active_panel: None,
            camera_tab: CameraTab::Overlay,
            options_tab: OptionsTab::Recording,
            delay_menu_open: false,
            error_message,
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
}

impl Default for RecordWindowState {
    fn default() -> Self {
        Self::new(false, PixelRect::new(0, 0, 1280, 720), &TaskSettingsCapture::default())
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
            Some(t) if self.status == ScreenRecordingStatus::Recording => self.elapsed + t.elapsed(),
            _ => self.elapsed,
        }
    }

    pub fn sync_tray(&mut self) {
        self.tray.update(self.status, if self.encoding { Some(self.encoding_progress.unwrap_or(0)) } else { None });
    }

    pub fn request_abort(&mut self) -> bool {
        if self.ask_confirmation_on_abort && matches!(self.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused | ScreenRecordingStatus::Waiting) {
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
        if !matches!(self.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused) {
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
    match state.status {
        ScreenRecordingStatus::Recording => {
            backend.with(|cell| {
                if let Some(b) = cell.borrow_mut().as_mut() {
                    let _ = b.pause();
                }
            });
            state.toggle_pause();
        }
        ScreenRecordingStatus::Paused => {
            backend.with(|cell| {
                if let Some(b) = cell.borrow_mut().as_mut() {
                    let _ = b.resume(None);
                }
            });
            state.toggle_pause();
        }
        _ => {}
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
        return PixelRect::new(left, top, (right - left).max(1) as u32, (bottom - top).max(1) as u32);
    }
    PixelRect::new(0, 0, 1920, 1080)
}

fn clamp_and_round_region(region: PixelRect, bounds: PixelRect, even_size: bool) -> Option<PixelRect> {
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

fn open_setup_bar_with_task(store: AppStore, is_gif: bool, region: PixelRect, task: TaskSettings) {
    store.active_flyout.set(None);
    let capture = task.capture().clone();
    let even = !is_gif && (capture.screen_record_use_native || capture.ffmpeg_options.is_even_size_required());
    let Some(region) = clamp_and_round_region(region, virtual_screen_bounds(), even) else {
        return;
    };
    let mut state = SetupBarState::new(is_gif, region, capture.clone());
    state.task = Some(task.clone());
    if !capture.screen_record_show_bar && state.error_message.is_none() {
        begin_recording_with_task(store, is_gif, region, capture, Some(task));
        return;
    }
    state.open = true;
    store.screen_record_setup.set(state);
    store.status_line.set(tr(m::MainMenuBuilder_ScreenRecording).to_owned());
}

pub fn start_screen_recording_flow(store: AppStore, is_gif: bool) {
    let output = if is_gif { ScreenRecordOutput::GIF } else { ScreenRecordOutput::FFmpeg };
    start_screen_recording_with_task(store, output, ScreenRecordStartMethod::Region, store.default_task_settings());
}

pub fn start_screen_recording_with_task(
    store: AppStore,
    output: ScreenRecordOutput,
    start_method: ScreenRecordStartMethod,
    task: TaskSettings,
) {
    let is_gif = output == ScreenRecordOutput::GIF;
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
                open_setup_bar_with_task(store, is_gif, p, task);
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
            let region = if task.capture().capture_client_area { client } else { window.bounds };
            let region = PixelRect::new(region.x, region.y, region.width, region.height);
            open_setup_bar_with_task(store, is_gif, region, task);
        }
        ScreenRecordStartMethod::CustomRegion => {
            let region = PixelRect::from(task.capture().capture_custom_region);
            open_setup_bar_with_task(store, is_gif, region, task);
        }
        ScreenRecordStartMethod::LastRegion => {
            let region = PixelRect::from(load_app_config().screen_record_region);
            open_setup_bar_with_task(store, is_gif, region, task);
        }
    }
}

pub fn resolve_recording_output_dir(
    config: &sharex_core::settings::ApplicationConfig,
    task: &sharex_core::settings::TaskSettings,
) -> PathBuf {
    let custom_task = task.override_screenshots_folder && !task.screenshots_folder.trim().is_empty();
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
    let prefix = if is_gif { "ScreenRecordingGif" } else { "ScreenRecording" };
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

fn recording_ffmpeg_options(capture: &TaskSettingsCapture, is_gif: bool) -> sharex_core::settings::task::FFmpegOptions {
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
) -> Result<Box<dyn sharex_record::RecorderBackend>, String> {
    if let Some(parent) = out_path.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return Err(e.to_string());
    }
    let mut opts = RecordingOptions::from_task_settings(capture, out_path, RecordingTarget::Region(region));
    opts.capture_system_audio = capture.screen_record_system_audio;
    opts.capture_microphone = capture.screen_record_microphone;
    opts.capture_camera = capture.screen_record_camera;
    let res = if capture.screen_record_use_native && !is_gif {
        sharex_record::create_native_recorder(opts, Default::default())
    } else {
        let ffmpeg = recording_ffmpeg_options(capture, is_gif);
        let two_pass = capture.screen_record_two_pass_encoding || ffmpeg.is_animated_image();
        sharex_record::ffmpeg::create_ffmpeg_recorder_with_two_pass(opts, ffmpeg, two_pass, Default::default())
    };
    res.map_err(|e| e.to_string())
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
    if !matches!(rec.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused) {
        return false;
    }
    if let Some(mut old) = slot.borrow_mut().take() {
        old.request_abort();
        let _ = old.wait();
    }
    let fresh = next_recording_output_path(out_dir, rec.is_gif, &rec.capture, rec.output_path.as_deref());
    rec.output_path = Some(fresh);
    rec.restart();
    if headless {
        return true;
    }
    launch_backend_with(rec, slot, make_backend)
}

fn start_backend_now(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open {
        return;
    }
    if crate::store_settings::headless() {
        rec.status = ScreenRecordingStatus::Recording;
        rec.started_at = Some(Instant::now());
        rec.status_detail.clear();
        rec.sync_tray();
        store.screen_record_window.set(rec);
        store.status_line.set(tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned());
        return;
    }
    let ok = store.screen_record_backend.with(|cell| {
        let is_gif = rec.is_gif;
        let region = rec.region;
        let capture = rec.capture.clone();
        launch_backend_with(&mut rec, cell, |path| create_real_backend(is_gif, region, &capture, path))
    });
    let detail = rec.status_detail.clone();
    store.screen_record_window.set(rec);
    if ok {
        store.status_line.set(tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned());
    } else if !detail.is_empty() {
        store.status_line.set(detail);
    }
}

pub fn restart_active_recording(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    let dir = rec
        .output_dir
        .clone()
        .unwrap_or_else(|| resolve_recording_output_dir(&load_app_config(), &store.default_task_settings()));
    let headless = crate::store_settings::headless();
    let is_gif = rec.is_gif;
    let region = rec.region;
    let capture = rec.capture.clone();
    let ok = store.screen_record_backend.with(|cell| {
        restart_recording_with(&mut rec, cell, &dir, headless, |path| {
            create_real_backend(is_gif, region, &capture, path)
        })
    });
    let detail = rec.status_detail.clone();
    store.screen_record_window.set(rec);
    if ok {
        store.status_line.set(tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_).to_owned());
    } else if !detail.is_empty() {
        store.status_line.set(detail);
    }
}

#[allow(dead_code)]
pub fn begin_recording(store: AppStore, is_gif: bool, region: PixelRect, capture: TaskSettingsCapture) {
    begin_recording_with_task(store, is_gif, region, capture, None);
}

pub fn begin_recording_with_task(
    store: AppStore,
    is_gif: bool,
    region: PixelRect,
    capture: TaskSettingsCapture,
    task: Option<TaskSettings>,
) {
    let mut setup = store.screen_record_setup.get_untracked();
    setup.open = false;
    store.screen_record_setup.set(setup);

    let cfg = load_app_config();
    let task = task.unwrap_or_else(|| store.default_task_settings());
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

    if let Some(delay) = start_delay_duration(&capture) {
        rec.status = ScreenRecordingStatus::Waiting;
        rec.started_at = None;
        rec.sync_tray();
        store.screen_record_window.set(rec);
        store.status_line.set(tr(sc::ScreenRecordWindow_Start).to_owned());
        spawn(async move {
            timer(delay).await;
            let should_start = store.screen_record_window.with_untracked(|w| {
                w.open
                    && w.session_id == next_session_id
                    && w.status == ScreenRecordingStatus::Waiting
            });
            if should_start {
                start_backend_now(store);
            }
        });
        return;
    }

    rec.status = ScreenRecordingStatus::Idle;
    rec.sync_tray();
    store.screen_record_window.set(rec);
    start_backend_now(store);
}

pub fn stop_active_recording(store: AppStore) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open {
        return;
    }
    rec.status = ScreenRecordingStatus::Stopped;
    rec.encoding = false;
    let out_path = rec.output_path.take();
    store.screen_record_backend.with(|cell| {
        if let Some(mut b) = cell.borrow_mut().take() {
            b.request_stop();
            let _ = b.wait();
        }
    });
    let is_gif = rec.is_gif;
    rec.open = false;
    rec.sync_tray();
    store.screen_record_window.set(rec);

    if let Some(path) = out_path {
        if path.exists() {
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("recording").to_owned();
            let mut items = vec![sharex_history::HistoryItem {
                id: 0,
                file_name,
                file_path: path.display().to_string(),
                date_time: Some(chrono::Local::now().fixed_offset()),
                kind: if is_gif { "Image".to_owned() } else { "File".to_owned() },
                ..Default::default()
            }];
            capture_service::append_history_items(&mut items);
            match capture_service::load_history_checked(500) {
                Ok(loaded) => {
                    store.history_items.set(loaded);
                    store.history_load_error.set(None);
                }
                Err((db_path, err)) => {
                    store.history_load_error.set(Some(
                        sharex_nsh_history::history_read_error_notice(&db_path, &err),
                    ));
                }
            }
        }
        store.status_line.set(format!("{}: {}", tr(m::MainMenuBuilder_ScreenRecording), path.display()));
    }
}

pub fn abort_active_recording(store: AppStore, force: bool) {
    let mut rec = store.screen_record_window.get_untracked();
    if !rec.open {
        return;
    }
    let aborted = if force {
        store.screen_record_backend.with(|cell| {
            if let Some(b) = cell.borrow_mut().take() {
                b.request_abort();
            }
        });
        rec.confirm_abort();
        true
    } else {
        let ok = rec.request_abort();
        if ok {
            store.screen_record_backend.with(|cell| {
                if let Some(b) = cell.borrow_mut().take() {
                    b.request_abort();
                }
            });
        }
        ok
    };
    store.screen_record_window.set(rec);
    if aborted {
        store.status_line.set(tr(sc::ScreenRecordWindow_Abort).to_owned());
    }
}

// =============================================================================
// UI Windows
// =============================================================================

pub fn screen_recorder_bar_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let open = move || store.screen_record_setup.with(|s| s.open);
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(480.0), px(96.0))));
    app_window()
        .id("screen-recorder-bar")
        .title(move || { let _ = store.theme.language.get(); tr(m::MainMenuBuilder_ScreenRecording) })
        .default_size(size(px(760.0), px(440.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(open)
        .on_close_press(move |_| {
            store.screen_record_setup.update(|s| s.open = false);
        })
        .content(move || render_setup_bar(t, store))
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
        b = b.child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || if !interactive { t.palette().text_disabled.to_hsla() } else { t.text() }),
        );
    }
    b
}

fn split_arrow(t: ShareXTheme, active: bool, a11y_label: String, on_press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .accessibility_label(a11y_label)
        .on_press(on_press)
        .w(px(22.0))
        .h(px(34.0))
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(move || if active { t.accent() } else { t.control_border() })
        .bg(move || if active { t.control_bg_hover() } else { t.control_bg() })
        .child(icon(i::CHEVRON_DOWN, 12.0))
}

fn render_setup_bar(t: ShareXTheme, store: AppStore) -> impl IntoElement {
    view().flex_1().bg(move || t.bg_main()).p_3().gap_2().child(dynamic(move || {
        let s = store.screen_record_setup.get();
        let show_labels = s.capture.screen_record_show_button_labels;
        let can_record = s.error_message.is_none();
        let delay_on = s.capture.screen_record_start_delay_enabled;
        let delay_text = if delay_on {
            start_delay_label(s.capture.screen_record_start_delay)
        } else {
            tr(m::ScreenRecorderBar_Off).to_owned()
        };

        let mut toolbar = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_2()
            .rounded(px(8.0))
            .bg(move || t.bg_toolbar())
            .border_1()
            .border_color(move || t.border());

        // Red Record button
        let mut rec_btn = button()
            .accessibility_label(tr(m::ScreenRecorderBar_Record))
            .disabled(move || !can_record)
            .on_press(move || {
                let st = store.screen_record_setup.get_untracked();
                if st.error_message.is_none() {
                    st.persist_capture();
                    begin_recording_with_task(store, st.is_gif, st.region, st.capture, st.task);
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
            rec_btn = rec_btn.child(text(tr(m::ScreenRecorderBar_Record)).text_size(px(12.0)).text_color(|| Rgba8::WHITE.to_hsla()));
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
                            st.capture.screen_record_start_delay_enabled = !st.capture.screen_record_start_delay_enabled;
                            st.persist_capture();
                        });
                    },
                ))
                .child(split_arrow(
                    t,
                    s.delay_menu_open,
                    format!("{} ({delay_text})", tr(m::ScreenRecorderBar_StartDelay)),
                    move || {
                        store.screen_record_setup.update(|st| st.delay_menu_open = !st.delay_menu_open);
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
                                    source.set_enabled(&mut st.capture, next && source.available);
                                }
                                st.revalidate();
                                st.persist_capture();
                            });
                        },
                    ))
                    .child(split_arrow(t, active_panel, tip, move || {
                        store.screen_record_setup.update(|st| {
                            st.active_panel = if st.active_panel == Some(panel) { None } else { Some(panel) };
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
                    st.capture.screen_record_show_cursor = !st.capture.screen_record_show_cursor;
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
                                st.capture.screen_record_mouse_highlighter = !st.capture.screen_record_mouse_highlighter;
                                st.persist_capture();
                            });
                        },
                    ))
                    .child(split_arrow(
                        t,
                        hl_panel,
                        tr(m::ScreenRecorderBar_SourceOptions).replace("{0}", tr(m::MouseHighlighter)),
                        move || {
                            store.screen_record_setup.update(|st| {
                                st.active_panel = if st.active_panel == Some(ActivePanel::Highlighter) {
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
            .child(action_button(t, tr(m::TaskSettingsWindow_Cancel), ActionVariant::Secondary, move || {
                store.screen_record_setup.update(|st| st.open = false);
            }));

        let mut root = view().flex_1().gap_2().child(toolbar);

        // Status / Delay badge row
        root = root.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(status_badge(t, format!("{}: {delay_text}", tr(m::ScreenRecorderBar_StartDelay))))
                .child(status_badge(t, format!("{}x{} @ {},{}", s.region.width, s.region.height, s.region.x, s.region.y))),
        );

        // Error message (e.g. FFmpeg video+audio both None or unavailable source)
        if let Some(err) = &s.error_message {
            root = root.child(
                card(t).child(text(err.clone()).text_size(px(13.0)).text_color(move || RECORDING_RED.to_hsla())),
            );
        }

        // Delay picker strip when open
        if s.delay_menu_open {
            let mut presets = view().flex_row().flex_wrap().gap_2();
            for &sec in &DELAY_PRESETS {
                let active = s.capture.screen_record_start_delay_enabled && (s.capture.screen_record_start_delay - sec).abs() < 0.001;
                presets = presets.child(choice_chip(
                    t,
                    start_delay_label(sec),
                    move || active,
                    move || {
                        store.screen_record_setup.update(|st| {
                            st.capture.screen_record_start_delay = sec;
                            st.capture.screen_record_start_delay_enabled = true;
                            st.custom_delay_draft = sharex_core::locale::decimal_up_to(f64::from(sec), 2);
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
                        .value(move || store.screen_record_setup.with(|st| st.custom_delay_draft.clone()))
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
                .child(text(tr(m::AutoCaptureWindow_Seconds)).text_size(px(12.0)).text_color(move || t.palette().text_secondary.to_hsla()));
            root = root.child(card(t).gap_2().child(section_heading(t, tr(m::ScreenRecorderBar_StartDelay))).child(presets));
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
                .child(action_button(t, tr(m::ActionsToolbarWindow_Close), ActionVariant::Ghost, move || {
                    store.screen_record_setup.update(|st| st.active_panel = None);
                }));

            let panel_body: View = match panel {
                ActivePanel::SystemAudio => render_source_panel(t, store, 0, &s),
                ActivePanel::Microphone => render_source_panel(t, store, 1, &s),
                ActivePanel::Camera => render_camera_panel(t, store, 2, &s),
                ActivePanel::Highlighter => view().child(mouse_highlighter_settings_panel(store)),
                ActivePanel::Options => render_options_panel(t, store, &s),
            };

            root = root.child(
                card(t)
                    .flex_1()
                    .gap_2()
                    .child(header)
                    .child(scroll().flex_1().child(panel_body)),
            );
        }

        root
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
                .child(text(src.kind.label()).text_size(px(13.0)).text_color(move || t.text()))
                .child(action_button(t, tr(m::ScreenRecorderBar_RefreshDevices), ActionVariant::Secondary, move || {
                    store.screen_record_setup.update(|st| {
                        if let Some(source) = st.sources.get_mut(idx) {
                            source.refresh(&st.capture);
                        }
                        st.revalidate();
                    });
                })),
        )
        .child(list_col);

    if src.kind != SourceKind::Camera {
        col = col.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(format!("{}: {gain_pct}%", tr(m::ScreenRecorderBar_Volume))).text_size(px(13.0)).text_color(move || t.text()))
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
            move || store.screen_record_setup.update(|st| st.camera_tab = CameraTab::Overlay),
        ))
        .child(choice_chip(
            t,
            tr(m::ScreenRecorderBar_Capture),
            move || cam_tab == CameraTab::Capture,
            move || store.screen_record_setup.update(|st| st.camera_tab = CameraTab::Capture),
        ));

    let body = match cam_tab {
        CameraTab::Overlay => {
            let preview_w = 240.0_f32;
            let preview_h = 136.0_f32;
            let preview_box = if let Some(layout) = CameraPreviewLayout::compute(&cam_capture, cam_region, (preview_w, preview_h)) {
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
                            .rounded(px(if layout.is_circle { layout.camera.2.min(layout.camera.3) / 2.0 } else { 3.0 }))
                            .bg(move || t.palette().accent_start.to_hsla())
                            .border_1()
                            .border_color(move || t.accent()),
                    )
            } else {
                view().w(px(preview_w)).h(px(preview_h)).bg(move || t.control_bg())
            };

            view()
                .gap_2()
                .child(render_source_panel(t, store, idx, s))
                .child(text(tr(m::ScreenRecorderBar_LayoutPreview)).text_size(px(12.0)).text_color(move || t.palette().text_secondary.to_hsla()))
                .child(preview_box)
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(text(tr(m::TaskSettingsWindow_NativeRecorderCamera_Shape)).text_size(px(12.0)).text_color(move || t.text()))
                        .child(choice_chip(
                            t,
                            tr(m::TaskSettingsWindow_NativeRecorderCamera_Rectangle),
                            move || shape == CameraOverlayShape::Rectangle,
                            move || store.screen_record_setup.update(|st| {
                                st.capture.screen_record_camera_shape = CameraOverlayShape::Rectangle;
                                st.persist_capture();
                            }),
                        ))
                        .child(choice_chip(
                            t,
                            tr(m::TaskSettingsWindow_NativeRecorderCamera_Circle),
                            move || shape == CameraOverlayShape::Circle,
                            move || store.screen_record_setup.update(|st| {
                                st.capture.screen_record_camera_shape = CameraOverlayShape::Circle;
                                st.persist_capture();
                            }),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(text(tr(m::TaskSettingsWindow_Placement)).text_size(px(12.0)).text_color(move || t.text()))
                        .child(choice_chip(t, tr(m::ApplicationSettingsWindow_TopLeft), move || pos == CameraOverlayPosition::TopLeft, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_position = CameraOverlayPosition::TopLeft; st.persist_capture(); })))
                        .child(choice_chip(t, tr(m::ApplicationSettingsWindow_TopRight), move || pos == CameraOverlayPosition::TopRight, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_position = CameraOverlayPosition::TopRight; st.persist_capture(); })))
                        .child(choice_chip(t, tr(m::ApplicationSettingsWindow_BottomLeft), move || pos == CameraOverlayPosition::BottomLeft, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_position = CameraOverlayPosition::BottomLeft; st.persist_capture(); })))
                        .child(choice_chip(t, tr(m::ApplicationSettingsWindow_BottomRight), move || pos == CameraOverlayPosition::BottomRight, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_position = CameraOverlayPosition::BottomRight; st.persist_capture(); }))),
                )
                .child(int_option_row(t, tr(m::TaskSettingsWindow_NativeRecorderCamera_Width), cam_width_pct, move |v| {
                    store.screen_record_setup.update(|st| { st.capture.screen_record_camera_width_percent = v.clamp(5, 50); st.persist_capture(); });
                }))
                .child(int_option_row(t, tr(m::TaskSettingsWindow_NativeRecorderCamera_Margin), cam_margin, move |v| {
                    store.screen_record_setup.update(|st| { st.capture.screen_record_camera_margin = v.clamp(0, 128); st.persist_capture(); });
                }))
        }
        CameraTab::Capture => view()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(text(tr(m::TaskSettingsWindow_NativeRecorderCamera_Resolution)).text_size(px(12.0)).text_color(move || t.text()))
                    .child(choice_chip(t, "640 × 480", move || res == CameraCaptureResolution::Size640x480, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_resolution = CameraCaptureResolution::Size640x480; st.persist_capture(); })))
                    .child(choice_chip(t, "1280 × 720", move || res == CameraCaptureResolution::Size1280x720, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_resolution = CameraCaptureResolution::Size1280x720; st.persist_capture(); })))
                    .child(choice_chip(t, "1920 × 1080", move || res == CameraCaptureResolution::Size1920x1080, move || store.screen_record_setup.update(|st| { st.capture.screen_record_camera_resolution = CameraCaptureResolution::Size1920x1080; st.persist_capture(); }))),
            )
            .child(int_option_row(t, tr(m::TaskSettingsWindow_NativeRecorderCamera_FPS), cam_fps, move |v| {
                store.screen_record_setup.update(|st| { st.capture.screen_record_camera_fps = v.clamp(1, 120); st.persist_capture(); });
            })),
    };

    view().gap_2().child(tab_bar).child(body)
}

fn int_option_row(t: ShareXTheme, label: &'static str, value: i32, on_change: impl Fn(i32) + Clone + 'static) -> View {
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
            move || store.screen_record_setup.update(|st| st.options_tab = OptionsTab::Recording),
        ))
        .child(choice_chip(
            t,
            tr(m::ScreenRecorderBar_Bar),
            move || opt_tab == OptionsTab::Bar,
            move || store.screen_record_setup.update(|st| st.options_tab = OptionsTab::Bar),
        ));

    let body = match opt_tab {
        OptionsTab::Recording => {
            let mut col = view().gap_2();
            if s.is_gif {
                col = col.child(int_option_row(t, tr(m::TaskSettingsWindow_GIFFPS), s.capture.gif_fps, move |v| {
                    store.screen_record_setup.update(|st| { st.capture.gif_fps = v.clamp(1, 60); st.persist_capture(); });
                }));
            } else {
                col = col.child(int_option_row(t, tr(m::TaskSettingsWindow_ScreenRecordingFPS), s.capture.screen_record_fps, move |v| {
                    store.screen_record_setup.update(|st| { st.capture.screen_record_fps = v.clamp(1, 120); st.persist_capture(); });
                }));
                if s.capture.screen_record_use_native {
                    col = col.child(int_option_row(t, tr(m::TaskSettingsWindow_NativeRecorderBitrate), s.capture.screen_record_video_bitrate, move |v| {
                        store.screen_record_setup.update(|st| { st.capture.screen_record_video_bitrate = v.clamp(100, 100_000); st.persist_capture(); });
                    }));
                }
            }
            col = col
                .child(setting_toggle_row(
                    t,
                    tr(m::TaskSettingsWindow_UseFixedDuration),
                    move || store.screen_record_setup.with(|st| st.capture.screen_record_fixed_duration),
                    move |v| store.screen_record_setup.update(|st| {
                        st.capture.screen_record_fixed_duration = v;
                        st.persist_capture();
                    }),
                ))
                .child(int_option_row(t, tr(m::TaskSettingsWindow_DurationSeconds), s.capture.screen_record_duration.round() as i32, move |v| {
                    store.screen_record_setup.update(|st| { st.capture.screen_record_duration = (v.max(0)) as f32; st.persist_capture(); });
                }))
                .child(setting_toggle_row(
                    t,
                    tr(m::TaskSettingsWindow_NativeRecorder),
                    move || store.screen_record_setup.with(|st| st.capture.screen_record_use_native),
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
                move || store.screen_record_setup.with(|st| st.capture.screen_record_show_bar),
                move |v| store.screen_record_setup.update(|st| {
                    st.capture.screen_record_show_bar = v;
                    st.persist_capture();
                }),
            ))
            .child(setting_toggle_row(
                t,
                tr(m::TaskSettingsWindow_ShowRecordingTimer),
                move || store.screen_record_setup.with(|st| st.capture.screen_record_show_timer),
                move |v| store.screen_record_setup.update(|st| {
                    st.capture.screen_record_show_timer = v;
                    st.persist_capture();
                }),
            ))
            .child(setting_toggle_row(
                t,
                tr(m::TaskSettingsWindow_ShowRecordingButtonLabels),
                move || store.screen_record_setup.with(|st| st.capture.screen_record_show_button_labels),
                move |v| store.screen_record_setup.update(|st| {
                    st.capture.screen_record_show_button_labels = v;
                    st.persist_capture();
                }),
            )),
    };

    view().gap_2().child(tabs).child(body)
}

pub fn screen_record_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let open = move || store.screen_record_window.with(|w| w.open);
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(360.0), px(72.0))));
    app_window()
        .id("screen-record-window")
        .title(move || { let _ = store.theme.language.get(); tr(sc::ScreenRecordWindow_Title) })
        .default_size(size(px(520.0), px(120.0)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(open)
        .on_close_press(move |_| abort_active_recording(store, false))
        .content(move || {
            view().flex_1().bg(move || t.bg_main()).p_3().gap_2().child(dynamic(move || {
                let w = store.screen_record_window.get();
                if w.encoding {
                    let pct = w.encoding_progress.unwrap_or(0);
                    return view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(text(format!("{} {pct}%", tr(sc::ScreenRecordForm_StartRecording_Encoding___))).text_size(px(13.0)).text_color(move || t.text()))
                        .child(action_button(t, tr(sc::ScreenRecordWindow_Abort), ActionVariant::Secondary, move || {
                            abort_active_recording(store, true);
                        }));
                }

                if w.abort_confirmation_visible {
                    return view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(text(tr(sc::ScreenRecordWindow_Abort_this_recording)).text_size(px(13.0)).text_color(move || t.text()))
                        .child(action_button(t, tr(sc::ScreenRecordWindow_Cancel), ActionVariant::Secondary, move || {
                            store.screen_record_window.update(|st| st.cancel_abort());
                        }))
                        .child(action_button(t, tr(sc::ScreenRecordWindow_Abort), ActionVariant::Primary, move || {
                            abort_active_recording(store, true);
                        }));
                }

                let start_label = match w.status {
                    ScreenRecordingStatus::Working | ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused => {
                        tr(sc::ScreenRecordForm_Stop)
                    }
                    _ => tr(sc::ScreenRecordWindow_Start),
                };
                let pause_label = match w.status {
                    ScreenRecordingStatus::Waiting | ScreenRecordingStatus::Paused => tr(sc::Resume),
                    _ => tr(sc::ScreenRecordWindow_Pause),
                };
                let can_pause = matches!(w.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused);
                let can_restart = matches!(w.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused);
                let dot_color = if w.status == ScreenRecordingStatus::Recording { RECORDING_RED } else { GOLDENROD };

                let mut row = view().flex_row().flex_wrap().items_center().gap_2();
                if w.show_timer {
                    row = row.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(move || t.bg_panel())
                            .child(view().w(px(8.0)).h(px(8.0)).rounded(px(4.0)).bg(move || dot_color.to_hsla()))
                            .child(text(format_timer(w.displayed_duration())).text_size(px(13.0)).text_color(move || t.text())),
                    );
                }
                row = row
                    .child(action_button(t, start_label, ActionVariant::Primary, move || {
                        if matches!(w.status, ScreenRecordingStatus::Recording | ScreenRecordingStatus::Paused | ScreenRecordingStatus::Working) {
                            stop_active_recording(store);
                        } else {
                            store.screen_record_window.update(|st| {
                                st.session_id = st.session_id.wrapping_add(1);
                            });
                            start_backend_now(store);
                        }
                    }))
                    .child(
                        button()
                            .disabled(move || !can_pause)
                            .on_press(move || {
                                if can_pause {
                                    store.screen_record_window.update(|st| {
                                        toggle_pause_backend(&store.screen_record_backend, st);
                                    });
                                }
                            })
                            .h(px(32.0))
                            .px_3()
                            .rounded(px(5.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .child(text(pause_label).text_size(px(12.0)).text_color(move || if can_pause { t.text() } else { t.palette().text_disabled.to_hsla() })),
                    )
                    .child(
                        button()
                            .disabled(move || !can_restart)
                            .on_press(move || {
                                if can_restart {
                                    restart_active_recording(store);
                                }
                            })
                            .h(px(32.0))
                            .px_3()
                            .rounded(px(5.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .child(text(tr(sc::ScreenRecordWindow_Restart)).text_size(px(12.0)).text_color(move || if can_restart { t.text() } else { t.palette().text_disabled.to_hsla() })),
                    )
                    .child(action_button(t, tr(sc::ScreenRecordWindow_Abort), ActionVariant::Secondary, move || {
                        abort_active_recording(store, false);
                    }));

                view()
                    .gap_1()
                    .child(row)
                    .child(text(w.tray.tooltip.clone()).text_size(px(12.0)).text_color(move || t.palette().text_secondary.to_hsla()))
                    .when(!w.status_detail.is_empty(), |v| v.child(text(w.start_failure_text()).text_size(px(12.0)).text_color(|| RECORDING_RED.to_hsla())))
            }))
        })
}

pub fn screen_recorder_launcher_card(t: ShareXTheme, store: AppStore) -> impl IntoElement {
    let capture = store.default_task_settings().capture().clone();
    let ffmpeg_hint = validate_ffmpeg_sources(false, &capture);
    card(t)
        .gap_2()
        .child(section_heading(t, tr(m::MainMenuBuilder_ScreenRecording)))
        .child(text(tr(m::TaskSettingsWindow_ScreenRecorder)).text_size(px(13.0)).text_color(move || t.text()))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(t, tr(m::MainMenuBuilder_ScreenRecording), ActionVariant::Primary, move || {
                    start_screen_recording_flow(store, false);
                }))
                .child(action_button(t, tr(m::MainMenuBuilder_ScreenRecordingGif), ActionVariant::Secondary, move || {
                    start_screen_recording_flow(store, true);
                })),
        )
        .when_some(ffmpeg_hint, |v, msg| {
            v.child(text(msg).text_size(px(12.0)).text_color(|| RECORDING_RED.to_hsla()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_recording_targets_are_rejected() {
        let bounds = PixelRect::new(0, 0, 1920, 1080);
        for rect in [PixelRect::new(0, 0, 0, 0), PixelRect::new(-100, 0, 50, 50), PixelRect::new(1919, 0, 50, 50)] {
            assert!(clamp_and_round_region(rect, bounds, true).is_none());
        }
    }

    #[test]
    fn gif_recording_preserves_normal_video_codec() {
        let mut capture = TaskSettingsCapture::default();
        capture.ffmpeg_options.video_codec = FFmpegVideoCodec::libx264;
        assert_eq!(recording_ffmpeg_options(&capture, true).video_codec, FFmpegVideoCodec::gif);
        assert_eq!(recording_ffmpeg_options(&capture, false).video_codec, FFmpegVideoCodec::libx264);
    }

    #[test]
    fn delay_label_matches_presets_and_custom() {
        assert_eq!(start_delay_label(1.0), tr(m::ScreenRecorderBar_StartDelay_1Second));
        assert_eq!(start_delay_label(5.0), tr(m::ScreenRecorderBar_StartDelay_5Seconds));
        assert_eq!(start_delay_label(2.5), format!("2.5 {}", tr(m::AutoCaptureWindow_Seconds)));
    }

    #[test]
    fn validate_ffmpeg_rejects_both_sources_none() {
        let mut cap = TaskSettingsCapture::default();
        cap.screen_record_use_native = false;
        cap.ffmpeg_options.video_source = String::new();
        cap.ffmpeg_options.audio_source = String::new();
        let err = validate_ffmpeg_sources(false, &cap).expect("error");
        assert!(err.contains(tr(m::FFmpeg_FFmpeg_error)));
        assert!(err.contains(tr(m::FFmpeg_FFmpeg_video_and_audio_source_both_can_t_be__None__)));
    }

    #[test]
    fn timer_formats_centiseconds_and_camera_layout_fits_corners() {
        assert_eq!(format_timer(Duration::from_millis(62_340)), "01:02:34");
        let cap = TaskSettingsCapture::default();
        let layout = CameraPreviewLayout::compute(&cap, PixelRect::new(0, 0, 1920, 1080), (240.0, 135.0)).unwrap();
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
        assert_eq!(w.tray.tooltip, tr(sc::ScreenRecordForm_StartRecording_Click_tray_icon_to_stop_recording_));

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
            self.starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
            self.aborts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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
        assert_eq!(start_delay_duration(&cap), Some(Duration::from_secs_f32(2.5)));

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

        assert!(!launch_backend_with(&mut rec, &slot, |_| Err("no capture backend".to_owned())));
        let first = rec.start_failure_text();
        assert_eq!(first, "no capture backend");

        assert!(!launch_backend_with(&mut rec, &slot, |_| Err("no capture backend".to_owned())));
        let second = rec.start_failure_text();
        assert_eq!(second, "no capture backend (\u{d7}2)");
        assert_ne!(first, second);

        let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let aborts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        assert!(launch_backend_with(&mut rec, &slot, |_| {
            Ok(Box::new(MockRecorder { aborts, starts, fail_start: false }))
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

        assert!(restart_recording_with(&mut rec, &slot, &out_dir, false, |_| {
            Ok(Box::new(MockRecorder {
                aborts: aborts.clone(),
                starts: starts.clone(),
                fail_start: false,
            }))
        }));
        assert_eq!(aborts.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(rec.status, ScreenRecordingStatus::Recording);
        assert!(rec.restart_requested);
        assert_ne!(rec.output_path.as_deref(), Some(first_path.as_path()));
    }

    #[test]
    fn custom_output_folder_is_honoured_for_recordings() {
        let mut cfg = sharex_core::settings::ApplicationConfig::default();
        cfg.use_custom_screenshots_path = true;
        cfg.custom_screenshots_path = "/tmp/custom-sharex-recordings".to_owned();
        cfg.save_image_sub_folder_pattern = String::new();
        let task = sharex_core::settings::TaskSettings::default();
        let dir = resolve_recording_output_dir(&cfg, &task);
        assert_eq!(dir, PathBuf::from("/tmp/custom-sharex-recordings"));

        let mut override_task = sharex_core::settings::TaskSettings::default();
        override_task.override_screenshots_folder = true;
        override_task.screenshots_folder = "/tmp/task-override-recordings".to_owned();
        let override_dir = resolve_recording_output_dir(&cfg, &override_task);
        assert_eq!(override_dir, PathBuf::from("/tmp/task-override-recordings"));
    }
}
