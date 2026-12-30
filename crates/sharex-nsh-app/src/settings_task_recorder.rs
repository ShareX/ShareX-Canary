//! Screen recorder tab and FFmpeg options window (`task_settings_screen_recorder.rs` and `ffmpeg_options_window.rs`) (#2009).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;

use nsh_base::input;
use nsh_core::{
    element::desktop::window as app_window,
    file_dialog::FileFilter,
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{
    enums::{
        CameraCaptureResolution, CameraOverlayPosition, CameraOverlayShape, FFmpegAMFQuality,
        FFmpegAMFUsage, FFmpegAudioCodec, FFmpegNVENCPreset, FFmpegNVENCTune,
        FFmpegPaletteGenStatsMode, FFmpegPaletteUseDither, FFmpegPreset, FFmpegQSVPreset,
        FFmpegVideoCodec,
    },
    settings::{FFmpegOptions, TaskSettingsCapture},
};
use sharex_l10n::{Key, main as m, screen_capture as sc, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, section_heading,
    setting_toggle_row,
};
use sharex_record::{
    PixelRect,
    ffmpeg::{
        CapturePlatform, FfmpegCaptureDevice, FfmpegCommandOptions, FfmpegDevices,
        build_ffmpeg_command_preview, build_ffmpeg_custom_template, build_source_lists,
        effective_video_source, list_ffmpeg_devices, resolve_ffmpeg_path,
    },
};

use crate::{
    settings_task::{Ctx, format_number, hint_text, labelled, text_box, text_box_with},
    store_settings::{headless, load_app_config},
};

const RECORDER_DEVICES_URL: &str =
    "https://github.com/ShareX/RecorderDevices/releases/tag/v0.12.10";

const CAMERA_RESOLUTIONS: [CameraCaptureResolution; 3] = [
    CameraCaptureResolution::Size640x480,
    CameraCaptureResolution::Size1280x720,
    CameraCaptureResolution::Size1920x1080,
];

const CAMERA_SHAPES: [CameraOverlayShape; 2] =
    [CameraOverlayShape::Rectangle, CameraOverlayShape::Circle];

const CAMERA_POSITIONS: [CameraOverlayPosition; 4] = [
    CameraOverlayPosition::TopLeft,
    CameraOverlayPosition::TopRight,
    CameraOverlayPosition::BottomLeft,
    CameraOverlayPosition::BottomRight,
];

const AAC_BITRATES: [i32; 9] = [64, 96, 128, 160, 192, 224, 256, 288, 320];
const OPUS_BITRATES: [i32; 16] = [
    32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448, 480, 512,
];
const VORBIS_QUALITIES: [i32; 11] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const MP3_QUALITIES: [i32; 10] = [9, 8, 7, 6, 5, 4, 3, 2, 1, 0];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceKind {
    SystemAudio,
    Microphone,
    Camera,
}

impl DeviceKind {
    fn label_key(self) -> Key {
        match self {
            Self::SystemAudio => m::TaskSettingsWindow_NativeRecorderSystemAudioDevice,
            Self::Microphone => m::TaskSettingsWindow_NativeRecorderMicrophoneDevice,
            Self::Camera => m::TaskSettingsWindow_NativeRecorderCamera_Device,
        }
    }

    fn default_label_key(self) -> Key {
        match self {
            Self::SystemAudio => m::TaskSettingsWindow_NativeRecorderDefaultSystemAudioDevice,
            Self::Microphone => m::TaskSettingsWindow_NativeRecorderDefaultMicrophone,
            Self::Camera => m::TaskSettingsWindow_NativeRecorderCamera_DefaultDevice,
        }
    }

    fn unavailable_label_key(self) -> Key {
        match self {
            Self::SystemAudio => m::TaskSettingsWindow_NativeRecorderUnavailableSystemAudioDevice,
            Self::Microphone => m::TaskSettingsWindow_NativeRecorderUnavailableMicrophone,
            Self::Camera => m::TaskSettingsWindow_NativeRecorderCamera_UnavailableDevice,
        }
    }

    fn empty_label_key(self) -> Option<Key> {
        match self {
            Self::SystemAudio | Self::Microphone => None,
            Self::Camera => Some(m::TaskSettingsWindow_NativeRecorderCamera_NoDevices),
        }
    }

    fn saved_id(self, c: &TaskSettingsCapture) -> &str {
        match self {
            Self::SystemAudio => &c.screen_record_system_audio_device_id,
            Self::Microphone => &c.screen_record_microphone_device_id,
            Self::Camera => &c.screen_record_camera_device_id,
        }
    }

    fn set_saved_id(self, c: &mut TaskSettingsCapture, id: String) {
        match self {
            Self::SystemAudio => c.screen_record_system_audio_device_id = id,
            Self::Microphone => c.screen_record_microphone_device_id = id,
            Self::Camera => c.screen_record_camera_device_id = id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceChoice {
    pub id: String,
    pub label: String,
}

pub(crate) fn build_device_choices(
    available: Result<&[(String, String)], &str>,
    saved_id: &str,
    default_label: &str,
    unavailable_label: &str,
    empty_label: Option<&str>,
) -> Vec<DeviceChoice> {
    let mut items = vec![DeviceChoice {
        id: String::new(),
        label: default_label.to_owned(),
    }];
    if let Ok(devices) = available {
        let mut sorted: Vec<&(String, String)> = devices.iter().collect();
        sorted.sort_by(|a, b| {
            a.1.to_lowercase()
                .cmp(&b.1.to_lowercase())
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        for (id, name) in &sorted {
            items.push(DeviceChoice {
                id: id.clone(),
                label: name.clone(),
            });
        }
        if sorted.is_empty()
            && let Some(empty) = empty_label
        {
            items[0].label = empty.to_owned();
        }
    }
    if !items.iter().any(|item| item.id == saved_id) {
        items.push(DeviceChoice {
            id: saved_id.to_owned(),
            label: unavailable_label.to_owned(),
        });
    }
    items
}

fn query_devices(kind: DeviceKind) -> Result<Vec<(String, String)>, String> {
    if headless() {
        return Ok(Vec::new());
    }
    let res = match kind {
        DeviceKind::SystemAudio => sharex_record::list_system_audio_devices()
            .map(|v| v.into_iter().map(|d| (d.id, d.name)).collect()),
        DeviceKind::Microphone => sharex_record::list_microphones()
            .map(|v| v.into_iter().map(|d| (d.id, d.name)).collect()),
        DeviceKind::Camera => {
            sharex_record::list_cameras().map(|v| v.into_iter().map(|d| (d.id, d.name)).collect())
        }
    };
    res.map_err(|e| e.to_string())
}

fn camera_resolution_label(r: CameraCaptureResolution) -> &'static str {
    match r {
        CameraCaptureResolution::Size640x480 => "640 \u{00D7} 480",
        CameraCaptureResolution::Size1280x720 => "1280 \u{00D7} 720",
        CameraCaptureResolution::Size1920x1080 => "1920 \u{00D7} 1080",
    }
}

fn camera_shape_label(s: CameraOverlayShape) -> &'static str {
    match s {
        CameraOverlayShape::Circle => tr(m::TaskSettingsWindow_NativeRecorderCamera_Circle),
        CameraOverlayShape::Rectangle => tr(m::TaskSettingsWindow_NativeRecorderCamera_Rectangle),
    }
}

fn camera_position_label(p: CameraOverlayPosition) -> &'static str {
    match p {
        CameraOverlayPosition::TopLeft => tr(m::ApplicationSettingsWindow_TopLeft),
        CameraOverlayPosition::TopRight => tr(m::ApplicationSettingsWindow_TopRight),
        CameraOverlayPosition::BottomLeft => tr(m::ApplicationSettingsWindow_BottomLeft),
        CameraOverlayPosition::BottomRight => tr(m::ApplicationSettingsWindow_BottomRight),
    }
}

fn read_capture(ts: Ctx) -> TaskSettingsCapture {
    let v = ts.get("CaptureSettings");
    serde_json::from_value(v).unwrap_or_default()
}

fn update_capture_field(
    ts: Ctx,
    cap_sig: Signal<TaskSettingsCapture>,
    edit: impl FnOnce(&mut TaskSettingsCapture),
) {
    let mut updated = None;
    cap_sig.update(|c| {
        edit(c);
        updated = Some(c.clone());
    });
    if let Some(next) = updated {
        ts.edit_task(move |task, defaults| {
            task.ensure_section("CaptureSettings", defaults);
            task.capture_settings = Some(next.clone());
        });
    }
}

#[derive(Clone, Copy)]
struct Enablement {
    native_toggle: bool,
    native_controls: bool,
    system_audio_device: bool,
    microphone_device: bool,
    camera_toggle: bool,
    camera_controls: bool,
    recording_controls: bool,
    start_delay_seconds: bool,
    duration_seconds: bool,
    two_pass_encoding: bool,
    ask_confirmation_on_abort: bool,
    ffmpeg_options: bool,
}

impl Enablement {
    fn from_capture(override_on: bool, c: &TaskSettingsCapture) -> Self {
        let native = override_on && c.screen_record_use_native;
        let ffmpeg = override_on && !c.screen_record_use_native;
        Self {
            native_toggle: override_on,
            native_controls: native,
            system_audio_device: native && c.screen_record_system_audio,
            microphone_device: native && c.screen_record_microphone,
            camera_toggle: native,
            camera_controls: native && c.screen_record_camera,
            recording_controls: override_on,
            start_delay_seconds: override_on && c.screen_record_start_delay_enabled,
            duration_seconds: override_on && c.screen_record_fixed_duration,
            two_pass_encoding: ffmpeg,
            ask_confirmation_on_abort: override_on,
            ffmpeg_options: ffmpeg,
        }
    }
}

/// Screen recorder tab view, plus the FFmpeg options window opened by `Screen recording options...`.
pub(crate) fn screen_recorder_view(
    t: ShareXTheme,
    ts: Ctx,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    let cap = signal(read_capture(ts));
    let ffmpeg_open = signal(false);
    let en = move || Enablement::from_capture(ok(), &cap.get());

    let sys_audio_devs = signal(query_devices(DeviceKind::SystemAudio));
    let mic_devs = signal(query_devices(DeviceKind::Microphone));
    let cam_devs = signal(query_devices(DeviceKind::Camera));

    let cap_check = move |label: Key,
                          get: fn(&TaskSettingsCapture) -> bool,
                          set: fn(&mut TaskSettingsCapture, bool),
                          gate: fn(Enablement) -> bool| {
        view()
            .opacity(move || if gate(en()) { 1.0_f32 } else { 0.45_f32 })
            .child(setting_toggle_row(
                t,
                tr(label),
                move || get(&cap.get()),
                move |v| {
                    if gate(en()) {
                        update_capture_field(ts, cap, move |c| set(c, v));
                    }
                },
            ))
    };

    let cap_int = move |label: Key,
                        min: i64,
                        max: i64,
                        get: fn(&TaskSettingsCapture) -> i32,
                        set: fn(&mut TaskSettingsCapture, i32),
                        gate: fn(Enablement) -> bool| {
        let draft = signal(get(&cap.get_untracked()).to_string());
        let control = text_box(
            t,
            Some(120.0),
            move || draft.get(),
            move |v| {
                draft.set(v.clone());
                if gate(en())
                    && let Ok(n) = v.trim().parse::<f64>()
                {
                    let clamped = (n.trunc() as i64).clamp(min, max) as i32;
                    update_capture_field(ts, cap, move |c| set(c, clamped));
                }
            },
        );
        view()
            .opacity(move || if gate(en()) { 1.0_f32 } else { 0.45_f32 })
            .child(labelled(t, Some(label), control))
    };

    let cap_float = move |label: Key,
                          min: f64,
                          max: f64,
                          get: fn(&TaskSettingsCapture) -> f32,
                          set: fn(&mut TaskSettingsCapture, f32),
                          gate: fn(Enablement) -> bool| {
        let draft = signal(format_number(get(&cap.get_untracked()) as f64));
        let control = text_box(
            t,
            Some(120.0),
            move || draft.get(),
            move |v| {
                draft.set(v.clone());
                if gate(en())
                    && let Ok(n) = v.trim().parse::<f64>()
                    && n.is_finite()
                {
                    let clamped = n.clamp(min, max) as f32;
                    update_capture_field(ts, cap, move |c| set(c, clamped));
                }
            },
        );
        view()
            .opacity(move || if gate(en()) { 1.0_f32 } else { 0.45_f32 })
            .child(labelled(t, Some(label), control))
    };

    let device_combo = move |kind: DeviceKind,
                             devs: Signal<Result<Vec<(String, String)>, String>>,
                             gate: fn(Enablement) -> bool| {
        let choices = move || {
            let list = devs.get();
            let avail = list.as_deref().map_err(String::as_str);
            let saved = cap.with(|c| kind.saved_id(c).to_owned());
            build_device_choices(
                avail,
                &saved,
                tr(kind.default_label_key()),
                tr(kind.unavailable_label_key()),
                kind.empty_label_key().map(tr),
            )
        };
        let group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end()
            .child(each(
                choices,
                |d| format!("{}:{}", d.id, d.label),
                move |item, _| {
                    let label = item.get_untracked().label;
                    choice_chip(
                        t,
                        label,
                        move || cap.with(|c| item.with(|d| kind.saved_id(c) == d.id)),
                        move || {
                            if gate(en()) {
                                let id = item.with(|d| d.id.clone());
                                update_capture_field(ts, cap, move |c| kind.set_saved_id(c, id));
                            }
                        },
                    )
                },
            ));
        view()
            .opacity(move || if gate(en()) { 1.0_f32 } else { 0.45_f32 })
            .child(labelled(t, Some(kind.label_key()), group))
    };

    let native_card = card(t)
        .child(section_heading(t, tr(m::TaskSettingsWindow_NativeRecorder)))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderEnabled,
            |c| c.screen_record_use_native,
            |c, v| c.screen_record_use_native = v,
            |e| e.native_toggle,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderSystemAudio,
            |c| c.screen_record_system_audio,
            |c, v| c.screen_record_system_audio = v,
            |e| e.native_controls,
        ))
        .child(device_combo(DeviceKind::SystemAudio, sys_audio_devs, |e| {
            e.system_audio_device
        }))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderMicrophone,
            |c| c.screen_record_microphone,
            |c, v| c.screen_record_microphone = v,
            |e| e.native_controls,
        ))
        .child(device_combo(DeviceKind::Microphone, mic_devs, |e| {
            e.microphone_device
        }))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderHardware,
            |c| c.screen_record_require_hardware_encoder,
            |c, v| c.screen_record_require_hardware_encoder = v,
            |e| e.native_controls,
        ))
        .child(cap_int(
            m::TaskSettingsWindow_NativeRecorderBitrate,
            100,
            200_000,
            |c| c.screen_record_video_bitrate,
            |c, v| c.screen_record_video_bitrate = v,
            |e| e.native_controls,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderHDRToneMapping,
            |c| c.screen_record_hdr_tone_mapping,
            |c, v| c.screen_record_hdr_tone_mapping = v,
            |e| e.native_controls,
        ));

    let res_chips = {
        let mut group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for res in CAMERA_RESOLUTIONS {
            group = group.child(choice_chip(
                t,
                camera_resolution_label(res),
                move || cap.with(|c| c.screen_record_camera_resolution == res),
                move || {
                    if en().camera_controls {
                        update_capture_field(ts, cap, move |c| {
                            c.screen_record_camera_resolution = res
                        });
                    }
                },
            ));
        }
        view()
            .opacity(move || {
                if en().camera_controls {
                    1.0_f32
                } else {
                    0.45_f32
                }
            })
            .child(labelled(
                t,
                Some(m::TaskSettingsWindow_NativeRecorderCamera_Resolution),
                group,
            ))
    };

    let shape_chips = {
        let mut group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for shape in CAMERA_SHAPES {
            group = group.child(choice_chip(
                t,
                camera_shape_label(shape),
                move || cap.with(|c| c.screen_record_camera_shape == shape),
                move || {
                    if en().camera_controls {
                        update_capture_field(ts, cap, move |c| {
                            c.screen_record_camera_shape = shape
                        });
                    }
                },
            ));
        }
        view()
            .opacity(move || {
                if en().camera_controls {
                    1.0_f32
                } else {
                    0.45_f32
                }
            })
            .child(labelled(
                t,
                Some(m::TaskSettingsWindow_NativeRecorderCamera_Shape),
                group,
            ))
    };

    let pos_chips = {
        let mut group = view()
            .flex_1()
            .min_w_0()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .justify_end();
        for pos in CAMERA_POSITIONS {
            group = group.child(choice_chip(
                t,
                camera_position_label(pos),
                move || cap.with(|c| c.screen_record_camera_position == pos),
                move || {
                    if en().camera_controls {
                        update_capture_field(ts, cap, move |c| {
                            c.screen_record_camera_position = pos
                        });
                    }
                },
            ));
        }
        view()
            .opacity(move || {
                if en().camera_controls {
                    1.0_f32
                } else {
                    0.45_f32
                }
            })
            .child(labelled(t, Some(m::TaskSettingsWindow_Placement), group))
    };

    let camera_card = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_NativeRecorderCamera),
        ))
        .child(cap_check(
            m::TaskSettingsWindow_NativeRecorderCamera_Enabled,
            |c| c.screen_record_camera,
            |c, v| c.screen_record_camera = v,
            |e| e.camera_toggle,
        ))
        .child(device_combo(DeviceKind::Camera, cam_devs, |e| {
            e.camera_controls
        }))
        .child(res_chips)
        .child(cap_int(
            m::TaskSettingsWindow_NativeRecorderCamera_FPS,
            1,
            60,
            |c| c.screen_record_camera_fps,
            |c, v| c.screen_record_camera_fps = v,
            |e| e.camera_controls,
        ))
        .child(shape_chips)
        .child(pos_chips)
        .child(cap_int(
            m::TaskSettingsWindow_NativeRecorderCamera_Width,
            5,
            50,
            |c| c.screen_record_camera_width_percent,
            |c, v| c.screen_record_camera_width_percent = v,
            |e| e.camera_controls,
        ))
        .child(cap_int(
            m::TaskSettingsWindow_NativeRecorderCamera_Margin,
            0,
            1000,
            |c| c.screen_record_camera_margin,
            |c, v| c.screen_record_camera_margin = v,
            |e| e.camera_controls,
        ));

    let gif_max = if load_app_config().dev_mode { 60 } else { 30 };
    let mut recording_card = card(t)
        .child(section_heading(t, tr(m::TaskSettingsWindow_Recording)))
        .child(cap_check(
            m::ScreenRecorderBar_ShowBeforeRecording,
            |c| c.screen_record_show_bar,
            |c, v| c.screen_record_show_bar = v,
            |e| e.recording_controls,
        ))
        .child(cap_int(
            m::TaskSettingsWindow_ScreenRecordingFPS,
            1,
            120,
            |c| c.screen_record_fps,
            |c, v| c.screen_record_fps = v,
            |e| e.recording_controls,
        ))
        .child(cap_int(
            m::TaskSettingsWindow_GIFFPS,
            1,
            gif_max,
            |c| c.gif_fps,
            |c, v| c.gif_fps = v,
            |e| e.recording_controls,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_ShowCursorInRecording,
            |c| c.screen_record_show_cursor,
            |c, v| c.screen_record_show_cursor = v,
            |e| e.recording_controls,
        ));

    if sharex_tools::mouse_highlighter::AVAILABLE {
        recording_card = recording_card
            .child(cap_check(
                m::TaskSettingsWindow_HighlightMouseWhileRecording,
                |c| c.screen_record_mouse_highlighter,
                |c, v| c.screen_record_mouse_highlighter = v,
                |e| e.recording_controls,
            ))
            .child(view().flex_row().py_1().child(action_button(
                t,
                tr(m::TaskSettingsWindow_MouseHighlighterOptions),
                ActionVariant::Secondary,
                move || {
                    ts.store
                        .open_tool(crate::tools_views::ActiveTool::MouseHighlighter)
                },
            )));
    }

    recording_card = recording_card
        .child(cap_check(
            m::TaskSettingsWindow_ShowRecordingTimer,
            |c| c.screen_record_show_timer,
            |c, v| c.screen_record_show_timer = v,
            |e| e.recording_controls,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_ShowRecordingButtonLabels,
            |c| c.screen_record_show_button_labels,
            |c, v| c.screen_record_show_button_labels = v,
            |e| e.recording_controls,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_UseStartDelay,
            |c| c.screen_record_start_delay_enabled,
            |c, v| c.screen_record_start_delay_enabled = v,
            |e| e.recording_controls,
        ))
        .child(cap_float(
            m::TaskSettingsWindow_StartDelaySeconds,
            0.0,
            3600.0,
            |c| c.screen_record_start_delay,
            |c, v| c.screen_record_start_delay = v,
            |e| e.start_delay_seconds,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_UseFixedDuration,
            |c| c.screen_record_fixed_duration,
            |c, v| c.screen_record_fixed_duration = v,
            |e| e.recording_controls,
        ))
        .child(cap_float(
            m::TaskSettingsWindow_DurationSeconds,
            0.0,
            86400.0,
            |c| c.screen_record_duration,
            |c, v| c.screen_record_duration = v,
            |e| e.duration_seconds,
        ));

    let encoding_card = card(t)
        .child(section_heading(
            t,
            tr(m::TaskSettingsWindow_EncodingAndCapture),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .opacity(move || {
                    if en().ffmpeg_options {
                        1.0_f32
                    } else {
                        0.45_f32
                    }
                })
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_ScreenRecordingOptionsWithEllipsis),
                    ActionVariant::Secondary,
                    move || {
                        if en().ffmpeg_options {
                            ffmpeg_open.set(true);
                        }
                    },
                ))
                .child(when(
                    move || cap.with(|c| c.screen_record_use_native),
                    move || {
                        hint_text(t, || {
                            tr(m::TaskSettingsWindow_FFmpegRecorderOnly).to_owned()
                        })
                    },
                )),
        )
        .child(cap_check(
            m::TaskSettingsWindow_RecordLosslesslyFirstThenApplyEncodingOptions,
            |c| c.screen_record_two_pass_encoding,
            |c, v| c.screen_record_two_pass_encoding = v,
            |e| e.two_pass_encoding,
        ))
        .child(cap_check(
            m::TaskSettingsWindow_AskForConfirmationWhenAborting,
            |c| c.screen_record_ask_confirmation_on_abort,
            |c, v| c.screen_record_ask_confirmation_on_abort = v,
            |e| e.ask_confirmation_on_abort,
        ));

    view()
        .gap_4()
        .child(native_card)
        .child(camera_card)
        .child(recording_card)
        .child(encoding_card)
        .child(ffmpeg_options_window(t, ts, cap, ffmpeg_open))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FfmpegTab {
    Sources,
    Video,
    Audio,
    Advanced,
}

impl FfmpegTab {
    const ALL: [Self; 4] = [Self::Sources, Self::Video, Self::Audio, Self::Advanced];

    fn label(self) -> &'static str {
        tr(match self {
            Self::Sources => sc::FFmpegOptionsWindow_Sources,
            Self::Video => sc::FFmpegOptionsWindow_Video,
            Self::Audio => sc::FFmpegOptionsWindow_Audio,
            Self::Advanced => sc::FFmpegOptionsWindow_Advanced,
        })
    }
}

pub(crate) fn video_codec_label(codec: FFmpegVideoCodec) -> &'static str {
    match codec {
        FFmpegVideoCodec::libx264 => "H.264 / x264",
        FFmpegVideoCodec::libx265 => "H.265 / x265",
        FFmpegVideoCodec::libvpx => "VP8",
        FFmpegVideoCodec::libvpx_vp9 => "VP9",
        FFmpegVideoCodec::libxvid => "MPEG-4 / Xvid",
        FFmpegVideoCodec::h264_nvenc => "H.264 / NVENC",
        FFmpegVideoCodec::hevc_nvenc => "HEVC / NVENC",
        FFmpegVideoCodec::h264_amf => "H.264 / AMF",
        FFmpegVideoCodec::hevc_amf => "HEVC / AMF",
        FFmpegVideoCodec::h264_qsv => "H.264 / Quick Sync",
        FFmpegVideoCodec::hevc_qsv => "HEVC / Quick Sync",
        FFmpegVideoCodec::gif => "GIF",
        FFmpegVideoCodec::libwebp => "WebP",
        FFmpegVideoCodec::apng => "APNG",
    }
}

pub(crate) fn video_codec_description(codec: FFmpegVideoCodec) -> (&'static str, &'static str) {
    match codec {
        FFmpegVideoCodec::libx264 => (
            tr(sc::FFmpegOptionsWindow_Codec_H264_software),
            tr(sc::FFmpegOptionsWindow_Codec_H264_software_hint),
        ),
        FFmpegVideoCodec::libx265 => (
            tr(sc::FFmpegOptionsWindow_Codec_H265_software),
            tr(sc::FFmpegOptionsWindow_Codec_H265_software_hint),
        ),
        FFmpegVideoCodec::libvpx => (
            tr(sc::FFmpegOptionsWindow_Codec_VP8_software),
            tr(sc::FFmpegOptionsWindow_Codec_VP8_software_hint),
        ),
        FFmpegVideoCodec::libvpx_vp9 => (
            tr(sc::FFmpegOptionsWindow_Codec_VP9_software),
            tr(sc::FFmpegOptionsWindow_Codec_VP9_software_hint),
        ),
        FFmpegVideoCodec::libxvid => (
            tr(sc::FFmpegOptionsWindow_Codec_MPEG4_Xvid),
            tr(sc::FFmpegOptionsWindow_Codec_MPEG4_Xvid_hint),
        ),
        FFmpegVideoCodec::h264_nvenc => (
            tr(sc::FFmpegOptionsWindow_Codec_H264_NVIDIA),
            tr(sc::FFmpegOptionsWindow_Codec_H264_NVIDIA_hint),
        ),
        FFmpegVideoCodec::hevc_nvenc => (
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_NVIDIA),
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_NVIDIA_hint),
        ),
        FFmpegVideoCodec::h264_amf => (
            tr(sc::FFmpegOptionsWindow_Codec_H264_AMD),
            tr(sc::FFmpegOptionsWindow_Codec_H264_AMD_hint),
        ),
        FFmpegVideoCodec::hevc_amf => (
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_AMD),
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_AMD_hint),
        ),
        FFmpegVideoCodec::h264_qsv => (
            tr(sc::FFmpegOptionsWindow_Codec_H264_Intel_Quick_Sync),
            tr(sc::FFmpegOptionsWindow_Codec_H264_Intel_Quick_Sync_hint),
        ),
        FFmpegVideoCodec::hevc_qsv => (
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_Intel_Quick_Sync),
            tr(sc::FFmpegOptionsWindow_Codec_HEVC_Intel_Quick_Sync_hint),
        ),
        FFmpegVideoCodec::gif => (
            tr(sc::FFmpegOptionsWindow_Codec_animated_GIF),
            tr(sc::FFmpegOptionsWindow_Codec_animated_GIF_hint),
        ),
        FFmpegVideoCodec::libwebp => (
            tr(sc::FFmpegOptionsWindow_Codec_animated_WebP),
            tr(sc::FFmpegOptionsWindow_Codec_animated_WebP_hint),
        ),
        FFmpegVideoCodec::apng => (
            tr(sc::FFmpegOptionsWindow_Codec_animated_PNG),
            tr(sc::FFmpegOptionsWindow_Codec_animated_PNG_hint),
        ),
    }
}

fn audio_codec_label(codec: FFmpegAudioCodec) -> &'static str {
    match codec {
        FFmpegAudioCodec::libvoaacenc => "AAC",
        FFmpegAudioCodec::libopus => "Opus",
        FFmpegAudioCodec::libvorbis => "Vorbis",
        FFmpegAudioCodec::libmp3lame => "MP3",
    }
}

fn x264_preset_label(preset: FFmpegPreset) -> &'static str {
    tr(match preset {
        FFmpegPreset::ultrafast => sc::FFmpegOptionsWindow_Preset_ultra_fast,
        FFmpegPreset::superfast => sc::FFmpegOptionsWindow_Preset_super_fast,
        FFmpegPreset::veryfast => sc::FFmpegOptionsWindow_Preset_very_fast,
        FFmpegPreset::faster => sc::FFmpegOptionsWindow_Preset_faster,
        FFmpegPreset::fast => sc::FFmpegOptionsWindow_Preset_fast,
        FFmpegPreset::medium => sc::FFmpegOptionsWindow_Preset_medium,
        FFmpegPreset::slow => sc::FFmpegOptionsWindow_Preset_slow,
        FFmpegPreset::slower => sc::FFmpegOptionsWindow_Preset_slower,
        FFmpegPreset::veryslow => sc::FFmpegOptionsWindow_Preset_very_slow,
        FFmpegPreset::placebo => sc::FFmpegOptionsWindow_Preset_placebo,
    })
}

fn nvenc_preset_label(preset: FFmpegNVENCPreset) -> &'static str {
    tr(match preset {
        FFmpegNVENCPreset::p1 => sc::FFmpegOptionsWindow_NVENC_fastest_lowest_quality,
        FFmpegNVENCPreset::p2 => sc::FFmpegOptionsWindow_NVENC_faster_lower_quality,
        FFmpegNVENCPreset::p3 => sc::FFmpegOptionsWindow_NVENC_fast_low_quality,
        FFmpegNVENCPreset::p4 => sc::FFmpegOptionsWindow_NVENC_medium_medium_quality,
        FFmpegNVENCPreset::p5 => sc::FFmpegOptionsWindow_NVENC_slow_good_quality,
        FFmpegNVENCPreset::p6 => sc::FFmpegOptionsWindow_NVENC_slower_better_quality,
        FFmpegNVENCPreset::p7 => sc::FFmpegOptionsWindow_NVENC_slowest_best_quality,
    })
}

fn nvenc_tune_label(tune: FFmpegNVENCTune) -> &'static str {
    tr(match tune {
        FFmpegNVENCTune::hq => sc::FFmpegOptionsWindow_NVENC_high_quality,
        FFmpegNVENCTune::ll => sc::FFmpegOptionsWindow_NVENC_low_latency,
        FFmpegNVENCTune::ull => sc::FFmpegOptionsWindow_NVENC_ultra_low_latency,
        FFmpegNVENCTune::lossless => sc::FFmpegOptionsWindow_NVENC_lossless,
    })
}

fn gif_stats_mode_label(mode: FFmpegPaletteGenStatsMode) -> &'static str {
    tr(match mode {
        FFmpegPaletteGenStatsMode::full => sc::FFmpegOptionsWindow_Palette_full,
        FFmpegPaletteGenStatsMode::diff => sc::FFmpegOptionsWindow_Palette_diff,
        FFmpegPaletteGenStatsMode::single => sc::FFmpegOptionsWindow_Palette_single,
    })
}

fn gif_dither_label(dither: FFmpegPaletteUseDither) -> &'static str {
    match dither {
        FFmpegPaletteUseDither::none => tr(sc::FFmpegOptionsWindow_None),
        other => other.name(),
    }
}

fn amf_usage_label(usage: FFmpegAMFUsage) -> &'static str {
    tr(match usage {
        FFmpegAMFUsage::transcoding => sc::FFmpegOptionsWindow_AMF_generic_transcoding,
        FFmpegAMFUsage::ultralowlatency => {
            sc::FFmpegOptionsWindow_AMF_ultra_low_latency_transcoding
        }
        FFmpegAMFUsage::lowlatency => sc::FFmpegOptionsWindow_AMF_low_latency_transcoding,
        FFmpegAMFUsage::webcam => sc::FFmpegOptionsWindow_AMF_webcam,
        FFmpegAMFUsage::high_quality => sc::FFmpegOptionsWindow_AMF_high_quality_transcoding,
        FFmpegAMFUsage::lowlatency_high_quality => {
            sc::FFmpegOptionsWindow_AMF_low_latency_high_quality_transcoding
        }
    })
}

fn amf_quality_label(q: FFmpegAMFQuality) -> &'static str {
    tr(match q {
        FFmpegAMFQuality::speed => sc::FFmpegOptionsWindow_AMF_prefer_speed,
        FFmpegAMFQuality::balanced => sc::FFmpegOptionsWindow_AMF_balanced,
        FFmpegAMFQuality::quality => sc::FFmpegOptionsWindow_AMF_prefer_quality,
    })
}

fn qsv_preset_label(preset: FFmpegQSVPreset) -> &'static str {
    tr(match preset {
        FFmpegQSVPreset::veryfast => sc::FFmpegOptionsWindow_Preset_very_fast,
        FFmpegQSVPreset::faster => sc::FFmpegOptionsWindow_Preset_faster,
        FFmpegQSVPreset::fast => sc::FFmpegOptionsWindow_Preset_fast,
        FFmpegQSVPreset::medium => sc::FFmpegOptionsWindow_Preset_medium,
        FFmpegQSVPreset::slow => sc::FFmpegOptionsWindow_Preset_slow,
        FFmpegQSVPreset::slower => sc::FFmpegOptionsWindow_Preset_slower,
        FFmpegQSVPreset::veryslow => sc::FFmpegOptionsWindow_Preset_very_slow,
    })
}

fn ffmpeg_text(platform: CapturePlatform, windows: Key, unix: Key) -> &'static str {
    tr(if platform == CapturePlatform::Windows {
        windows
    } else {
        unix
    })
}

pub(crate) fn command_preview_for(
    opts: &FFmpegOptions,
    cap: &TaskSettingsCapture,
    platform: CapturePlatform,
) -> String {
    let duration = if cap.screen_record_fixed_duration {
        cap.screen_record_duration.max(0.0)
    } else {
        0.0
    };
    let cmd = FfmpegCommandOptions {
        is_recording: true,
        is_lossless: false,
        input_path: None,
        output_path: PathBuf::from("output.mp4"),
        fps: cap.screen_record_fps.max(1) as u32,
        capture_area: PixelRect::new(0, 0, 1920, 1080),
        duration_secs: duration,
        draw_cursor: cap.screen_record_show_cursor,
        platform,
        monitor_index: 0,
        screens: Vec::new(),
        x11_display: Some(":0.0".into()),
        rawvideo_pixel_format: "bgra".into(),
        ffmpeg: opts.clone(),
    };
    build_ffmpeg_command_preview(&cmd)
}

fn custom_template_for(
    opts: &FFmpegOptions,
    cap: &TaskSettingsCapture,
    platform: CapturePlatform,
) -> String {
    let duration = if cap.screen_record_fixed_duration {
        cap.screen_record_duration.max(0.0)
    } else {
        0.0
    };
    let cmd = FfmpegCommandOptions {
        is_recording: true,
        is_lossless: false,
        input_path: None,
        output_path: PathBuf::from("output.mp4"),
        fps: cap.screen_record_fps.max(1) as u32,
        capture_area: PixelRect::new(0, 0, 1920, 1080),
        duration_secs: duration,
        draw_cursor: cap.screen_record_show_cursor,
        platform,
        monitor_index: 0,
        screens: Vec::new(),
        x11_display: Some(":0.0".into()),
        rawvideo_pixel_format: "bgra".into(),
        ffmpeg: opts.clone(),
    };
    build_ffmpeg_custom_template(&cmd)
}

/// Real NSH window for `FFmpegOptionsWindow` (`ffmpeg_options_window.rs`).
pub(crate) fn ffmpeg_options_window(
    t: ShareXTheme,
    ts: Ctx,
    cap_sig: Signal<TaskSettingsCapture>,
    open: Signal<bool>,
) -> impl IntoElement {
    app_window()
        .id("ffmpeg-options")
        .default_size(size(px(940.0), px(720.0)))
        .title(tr(sc::FFmpegOptionsWindow_Title))
        .open(move || open.get())
        .on_open_change(move |c| {
            if !c.open {
                open.set(false);
            }
        })
        .content(move || ffmpeg_options_content(t, ts, cap_sig, open))
}

fn ffmpeg_options_content(
    t: ShareXTheme,
    ts: Ctx,
    cap_sig: Signal<TaskSettingsCapture>,
    open: Signal<bool>,
) -> impl IntoElement {
    let platform = CapturePlatform::current();
    let initial_opts = {
        let mut o = cap_sig.get_untracked().ffmpeg_options;
        o.fix_sources();
        o
    };
    let opts = signal(initial_opts);
    let tab = signal(FfmpegTab::Sources);
    let reset_confirm = signal(false);

    let (init_v, init_a) = build_source_lists(
        platform,
        tr(sc::FFmpegOptionsWindow_None),
        tr(sc::FFmpegOptionsWindow_Source_GDI),
        tr(sc::FFmpegOptionsWindow_Source_DDA),
        &FfmpegDevices::default(),
    );
    let video_sources: Signal<Vec<FfmpegCaptureDevice>> = signal(init_v);
    let audio_sources: Signal<Vec<FfmpegCaptureDevice>> = signal(init_a);
    let device_status = signal(tr(sc::FFmpegOptionsWindow_Looking_for_devices).to_owned());

    let save_opts = move |edit: Box<dyn FnOnce(&mut FFmpegOptions)>| {
        let mut next = opts.get_untracked();
        edit(&mut next);
        opts.set(next.clone());
        update_capture_field(ts, cap_sig, move |c| c.ffmpeg_options = next);
    };

    let refresh_devices = move || {
        if headless() {
            return;
        }
        let o = opts.get_untracked();
        let personal = crate::store_settings::config_dir()
            .unwrap_or_else(sharex_core::paths::default_personal_folder);
        let app = sharex_core::paths::application_folder();
        let ffmpeg_path = resolve_ffmpeg_path(&o, Some(&personal), Some(&app));
        let result = list_ffmpeg_devices(&ffmpeg_path, platform);
        let windows = platform == CapturePlatform::Windows;
        match result {
            Ok(devices) => {
                let extra = devices.video_devices.len() + devices.audio_devices.len();
                let (vs, aus) = build_source_lists(
                    platform,
                    tr(sc::FFmpegOptionsWindow_None),
                    tr(sc::FFmpegOptionsWindow_Source_GDI),
                    tr(sc::FFmpegOptionsWindow_Source_DDA),
                    &devices,
                );
                video_sources.set(vs);
                audio_sources.set(aus);
                let msg = match extra {
                    0 if windows => tr(sc::FFmpegOptionsWindow_No_devices_found).to_owned(),
                    0 => tr(sc::FFmpegOptionsWindow_No_devices_found_Unix).to_owned(),
                    1 if windows => {
                        tr(sc::FFmpegOptionsWindow_One_device_found).replace("{0}", "1")
                    }
                    1 => tr(sc::FFmpegOptionsWindow_One_device_found_Unix).replace("{0}", "1"),
                    n if windows => tr(sc::FFmpegOptionsWindow_Multiple_devices_found)
                        .replace("{0}", &n.to_string()),
                    n => tr(sc::FFmpegOptionsWindow_Multiple_devices_found_Unix)
                        .replace("{0}", &n.to_string()),
                };
                device_status.set(msg);
            }
            Err(err) => {
                if !ffmpeg_path.is_file() {
                    device_status.set(
                        tr(sc::FFmpegOptionsWindow_FFmpeg_not_found)
                            .replace("{0}", &ffmpeg_path.display().to_string()),
                    );
                } else {
                    let failed = ffmpeg_text(
                        platform,
                        sc::FFmpegOptionsWindow_Device_enumeration_failed,
                        sc::FFmpegOptionsWindow_Device_enumeration_failed_Unix,
                    );
                    device_status.set(format!("{failed} ({err})"));
                }
            }
        }
    };

    let header = card(t)
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            view()
                .gap_1()
                .child(section_heading(
                    t,
                    tr(sc::FFmpegOptionsWindow_Screen_recording),
                ))
                .child(hint_text(t, || {
                    tr(sc::FFmpegOptionsWindow_Description).to_owned()
                })),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(sc::FFmpegOptionsWindow_Reset_options),
                    ActionVariant::Secondary,
                    move || {
                        reset_confirm.set(true);
                    },
                ))
                .child(action_button(
                    t,
                    tr(m::HotkeySettingsWindow_Close),
                    ActionVariant::Primary,
                    move || {
                        open.set(false);
                    },
                )),
        );

    let confirm_bar = move || {
        card(t)
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                view()
                    .gap_1()
                    .child(section_heading(
                        t,
                        tr(sc::FFmpegOptionsWindow_Reset_all_options),
                    ))
                    .child(hint_text(t, || {
                        tr(sc::FFmpegOptionsWindow_Reset_encoding_options).to_owned()
                    })),
            )
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action_button(
                        t,
                        tr(sc::FFmpegOptionsWindow_Cancel),
                        ActionVariant::Secondary,
                        move || {
                            reset_confirm.set(false);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(sc::FFmpegOptionsWindow_Reset),
                        ActionVariant::Primary,
                        move || {
                            let cur = opts.get_untracked();
                            let reset = FFmpegOptions {
                                override_cli_path: cur.override_cli_path,
                                cli_path: cur.cli_path,
                                ..FFmpegOptions::default()
                            };
                            opts.set(reset.clone());
                            update_capture_field(ts, cap_sig, move |c| c.ffmpeg_options = reset);
                            reset_confirm.set(false);
                        },
                    )),
            )
    };

    let mut tab_bar = view().flex_row().gap_1();
    for item in FfmpegTab::ALL {
        tab_bar = tab_bar.child(choice_chip(
            t,
            item.label(),
            move || tab.get() == item,
            move || tab.set(item),
        ));
    }

    let sources_tab = move || {
        let cli_draft = signal(opts.get_untracked().cli_path);
        let path_label = ffmpeg_text(
            platform,
            sc::FFmpegOptionsWindow_Path_to_ffmpeg,
            sc::FFmpegOptionsWindow_Path_to_ffmpeg_Unix,
        );
        let browse_tip = ffmpeg_text(
            platform,
            sc::FFmpegOptionsWindow_Browse_for_ffmpeg,
            sc::FFmpegOptionsWindow_Browse_for_ffmpeg_Unix,
        );

        let path_card = card(t)
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_FFmpeg_executable),
            ))
            .child(setting_toggle_row(
                t,
                tr(sc::FFmpegOptionsWindow_Use_custom_path),
                move || opts.with(|o| o.override_cli_path),
                move |v| save_opts(Box::new(move |o| o.override_cli_path = v)),
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .opacity(move || {
                        if opts.with(|o| o.override_cli_path) {
                            1.0_f32
                        } else {
                            0.45_f32
                        }
                    })
                    .child(text_box_with(
                        t,
                        None,
                        path_label,
                        move || cli_draft.get(),
                        move |v| {
                            cli_draft.set(v.clone());
                            if opts.with_untracked(|o| o.override_cli_path) {
                                save_opts(Box::new(move |o| o.cli_path = v));
                            }
                        },
                    ))
                    .child(action_button(
                        t,
                        browse_tip,
                        ActionVariant::Secondary,
                        move || {
                            if !opts.with_untracked(|o| o.override_cli_path) || headless() {
                                return;
                            }
                            let picked = pick_paths(
                                OpenDialog::files()
                                    .title(browse_tip)
                                    .filter(FileFilter::new("FFmpeg", ["exe", "*"])),
                            );
                            spawn(async move {
                                if let Ok(Some(paths)) = picked.await
                                    && let Some(p) = paths.into_iter().next()
                                {
                                    let s = p.display().to_string();
                                    cli_draft.set(s.clone());
                                    save_opts(Box::new(move |o| o.cli_path = s));
                                }
                            });
                        },
                    )),
            );

        let v_chips = view()
            .tooltip(sharex_nsh_ui::styled_tooltip(
                t,
                tr(sc::FFmpegOptionsWindow_Choose_video_source),
            ))
            .flex_row()
            .flex_wrap()
            .gap_1()
            .child(each(
                move || video_sources.get(),
                |d| format!("{}:{}", d.value, d.title),
                move |item, _| {
                    let title = item.get_untracked().title;
                    choice_chip(
                        t,
                        title,
                        move || {
                            opts.with(|o| {
                                item.with(|d| {
                                    effective_video_source(platform, &o.video_source)
                                        .eq_ignore_ascii_case(&d.value)
                                })
                            })
                        },
                        move || {
                            let v = item.with(|d| d.value.clone());
                            save_opts(Box::new(move |o| o.video_source = v));
                        },
                    )
                },
            ));

        let a_chips = view()
            .tooltip(sharex_nsh_ui::styled_tooltip(
                t,
                tr(sc::FFmpegOptionsWindow_Choose_audio_source),
            ))
            .flex_row()
            .flex_wrap()
            .gap_1()
            .child(each(
                move || audio_sources.get(),
                |d| format!("{}:{}", d.value, d.title),
                move |item, _| {
                    let title = item.get_untracked().title;
                    choice_chip(
                        t,
                        title,
                        move || {
                            opts.with(|o| {
                                item.with(|d| o.audio_source.eq_ignore_ascii_case(&d.value))
                            })
                        },
                        move || {
                            let v = item.with(|d| d.value.clone());
                            save_opts(Box::new(move |o| o.audio_source = v));
                        },
                    )
                },
            ));

        let mut sources_card = card(t)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        t,
                        tr(sc::FFmpegOptionsWindow_Capture_sources),
                    ))
                    .child(action_button(
                        t,
                        tr(sc::FFmpegOptionsWindow_Refresh_devices),
                        ActionVariant::Secondary,
                        refresh_devices,
                    )),
            )
            .child(
                text(tr(sc::FFmpegOptionsWindow_Video_source))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(v_chips)
            .child(
                text(tr(sc::FFmpegOptionsWindow_Audio_source))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(a_chips)
            .child(hint_text(t, move || device_status.get()));

        if platform == CapturePlatform::Windows {
            sources_card = sources_card.child(action_button(
                t,
                tr(sc::FFmpegOptionsWindow_Get_recorder_devices),
                ActionVariant::Secondary,
                || {
                    sharex_core::shell::open_url(RECORDER_DEVICES_URL);
                },
            ));
        }

        view().gap_3().child(path_card).child(sources_card)
    };

    let num_field = move |label: Key,
                          min: i32,
                          max: i32,
                          get: fn(&FFmpegOptions) -> i32,
                          set: fn(&mut FFmpegOptions, i32)| {
        let draft = signal(get(&opts.get_untracked()).to_string());
        let box_el = text_box(
            t,
            Some(140.0),
            move || draft.get(),
            move |v| {
                draft.set(v.clone());
                if let Ok(n) = v.trim().parse::<f64>()
                    && n.is_finite()
                {
                    let clamped = (n.round() as i64).clamp(min as i64, max as i64) as i32;
                    save_opts(Box::new(move |o| set(o, clamped)));
                }
            },
        );
        labelled(t, Some(label), box_el)
    };

    let video_tab = move || {
        let mut codec_chips = view().flex_row().flex_wrap().gap_1();
        for &c in FFmpegVideoCodec::ALL {
            codec_chips = codec_chips.child(choice_chip(
                t,
                video_codec_label(c),
                move || opts.with(|o| o.video_codec == c),
                move || save_opts(Box::new(move |o| o.video_codec = c)),
            ));
        }
        let codec_card = card(t)
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_Video_encoder),
            ))
            .child(codec_chips)
            .child(
                text(move || video_codec_description(opts.with(|o| o.video_codec)).0)
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            )
            .child(hint_text(t, move || {
                video_codec_description(opts.with(|o| o.video_codec))
                    .1
                    .to_owned()
            }));

        let encoder_card = card(t)
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_Encoder_settings),
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::libx264 | FFmpegVideoCodec::libx265
                    )
                },
                move || {
                    let mut preset_chips = view().flex_row().flex_wrap().gap_1();
                    for &p in FFmpegPreset::ALL {
                        preset_chips = preset_chips.child(choice_chip(
                            t,
                            x264_preset_label(p),
                            move || opts.with(|o| o.x264_preset == p),
                            move || save_opts(Box::new(move |o| o.x264_preset = p)),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(labelled(
                            t,
                            Some(sc::FFmpegOptionsWindow_Preset),
                            preset_chips,
                        ))
                        .child(when(
                            move || {
                                opts.with(|o| o.x264_preset.index() < FFmpegPreset::fast.index())
                            },
                            move || {
                                hint_text(t, || {
                                    tr(sc::FFmpegOptionsWindow_Faster_presets_hint).to_owned()
                                })
                            },
                        ))
                        .child(when(
                            move || {
                                opts.with(|o| o.x264_preset.index() > FFmpegPreset::fast.index())
                            },
                            move || {
                                hint_text(t, || {
                                    tr(sc::FFmpegOptionsWindow_Slow_presets_warning).to_owned()
                                })
                            },
                        ))
                        .child(setting_toggle_row(
                            t,
                            tr(sc::FFmpegOptionsWindow_Use_target_bitrate),
                            move || opts.with(|o| o.x264_use_bitrate),
                            move |v| save_opts(Box::new(move |o| o.x264_use_bitrate = v)),
                        ))
                        .child(when(
                            move || opts.with(|o| o.x264_use_bitrate),
                            move || {
                                num_field(
                                    sc::FFmpegOptionsWindow_Target_bitrate,
                                    100,
                                    100_000,
                                    |o| o.x264_bitrate,
                                    |o, v| o.x264_bitrate = v,
                                )
                            },
                        ))
                        .child(when(
                            move || opts.with(|o| !o.x264_use_bitrate),
                            move || {
                                view()
                                    .gap_1()
                                    .child(num_field(
                                        sc::FFmpegOptionsWindow_Constant_rate_factor,
                                        0,
                                        51,
                                        |o| o.x264_crf,
                                        |o, v| o.x264_crf = v,
                                    ))
                                    .child(hint_text(t, || {
                                        tr(sc::FFmpegOptionsWindow_CRF_hint).to_owned()
                                    }))
                            },
                        ))
                },
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::libvpx | FFmpegVideoCodec::libvpx_vp9
                    )
                },
                move || {
                    num_field(
                        sc::FFmpegOptionsWindow_Target_bitrate,
                        100,
                        100_000,
                        |o| o.vpx_bitrate,
                        |o, v| o.vpx_bitrate = v,
                    )
                },
            ))
            .child(when(
                move || opts.with(|o| o.video_codec == FFmpegVideoCodec::libxvid),
                move || {
                    view()
                        .gap_1()
                        .child(num_field(
                            sc::FFmpegOptionsWindow_Variable_bitrate_quality,
                            1,
                            31,
                            |o| o.xvid_qscale,
                            |o, v| o.xvid_qscale = v,
                        ))
                        .child(hint_text(t, || {
                            tr(sc::FFmpegOptionsWindow_Variable_bitrate_hint).to_owned()
                        }))
                },
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::h264_nvenc | FFmpegVideoCodec::hevc_nvenc
                    )
                },
                move || {
                    let mut p_chips = view().flex_row().flex_wrap().gap_1();
                    for &p in FFmpegNVENCPreset::ALL {
                        p_chips = p_chips.child(choice_chip(
                            t,
                            nvenc_preset_label(p),
                            move || opts.with(|o| o.nvenc_preset == p),
                            move || save_opts(Box::new(move |o| o.nvenc_preset = p)),
                        ));
                    }
                    let mut t_chips = view().flex_row().flex_wrap().gap_1();
                    for &tune in FFmpegNVENCTune::ALL {
                        t_chips = t_chips.child(choice_chip(
                            t,
                            nvenc_tune_label(tune),
                            move || opts.with(|o| o.nvenc_tune == tune),
                            move || save_opts(Box::new(move |o| o.nvenc_tune = tune)),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(labelled(t, Some(sc::FFmpegOptionsWindow_Preset), p_chips))
                        .child(labelled(t, Some(sc::FFmpegOptionsWindow_Tune), t_chips))
                        .child(num_field(
                            sc::FFmpegOptionsWindow_Target_bitrate,
                            100,
                            100_000,
                            |o| o.nvenc_bitrate,
                            |o, v| o.nvenc_bitrate = v,
                        ))
                },
            ))
            .child(when(
                move || opts.with(|o| o.video_codec == FFmpegVideoCodec::gif),
                move || {
                    let mut s_chips = view().flex_row().flex_wrap().gap_1();
                    for &mode in FFmpegPaletteGenStatsMode::ALL {
                        s_chips = s_chips.child(choice_chip(
                            t,
                            gif_stats_mode_label(mode),
                            move || opts.with(|o| o.gif_stats_mode == mode),
                            move || save_opts(Box::new(move |o| o.gif_stats_mode = mode)),
                        ));
                    }
                    let mut d_chips = view().flex_row().flex_wrap().gap_1();
                    for &dither in FFmpegPaletteUseDither::ALL {
                        d_chips = d_chips.child(choice_chip(
                            t,
                            gif_dither_label(dither),
                            move || opts.with(|o| o.gif_dither == dither),
                            move || save_opts(Box::new(move |o| o.gif_dither = dither)),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(labelled(
                            t,
                            Some(sc::FFmpegOptionsWindow_Palette_mode),
                            s_chips,
                        ))
                        .child(labelled(
                            t,
                            Some(sc::FFmpegOptionsWindow_Dithering_mode),
                            d_chips,
                        ))
                        .child(when(
                            move || opts.with(|o| o.gif_dither == FFmpegPaletteUseDither::bayer),
                            move || {
                                view()
                                    .gap_1()
                                    .child(num_field(
                                        sc::FFmpegOptionsWindow_Bayer_scale,
                                        0,
                                        5,
                                        |o| o.gif_bayer_scale,
                                        |o, v| o.gif_bayer_scale = v,
                                    ))
                                    .child(hint_text(t, || {
                                        tr(sc::FFmpegOptionsWindow_Bayer_scale_hint).to_owned()
                                    }))
                            },
                        ))
                },
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::h264_amf | FFmpegVideoCodec::hevc_amf
                    )
                },
                move || {
                    let mut u_chips = view().flex_row().flex_wrap().gap_1();
                    for &u in FFmpegAMFUsage::ALL {
                        u_chips = u_chips.child(choice_chip(
                            t,
                            amf_usage_label(u),
                            move || opts.with(|o| o.amf_usage == u),
                            move || save_opts(Box::new(move |o| o.amf_usage = u)),
                        ));
                    }
                    let mut q_chips = view().flex_row().flex_wrap().gap_1();
                    for &q in FFmpegAMFQuality::ALL {
                        q_chips = q_chips.child(choice_chip(
                            t,
                            amf_quality_label(q),
                            move || opts.with(|o| o.amf_quality == q),
                            move || save_opts(Box::new(move |o| o.amf_quality = q)),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(labelled(t, Some(sc::FFmpegOptionsWindow_Usage), u_chips))
                        .child(labelled(t, Some(sc::FFmpegOptionsWindow_Quality), q_chips))
                        .child(num_field(
                            sc::FFmpegOptionsWindow_Target_bitrate,
                            100,
                            100_000,
                            |o| o.amf_bitrate,
                            |o, v| o.amf_bitrate = v,
                        ))
                },
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::h264_qsv | FFmpegVideoCodec::hevc_qsv
                    )
                },
                move || {
                    let mut q_chips = view().flex_row().flex_wrap().gap_1();
                    for &p in FFmpegQSVPreset::ALL {
                        q_chips = q_chips.child(choice_chip(
                            t,
                            qsv_preset_label(p),
                            move || opts.with(|o| o.qsv_preset == p),
                            move || save_opts(Box::new(move |o| o.qsv_preset = p)),
                        ));
                    }
                    view()
                        .gap_2()
                        .child(labelled(t, Some(sc::FFmpegOptionsWindow_Preset), q_chips))
                        .child(num_field(
                            sc::FFmpegOptionsWindow_Target_bitrate,
                            100,
                            100_000,
                            |o| o.qsv_bitrate,
                            |o, v| o.qsv_bitrate = v,
                        ))
                },
            ))
            .child(when(
                move || {
                    matches!(
                        opts.with(|o| o.video_codec),
                        FFmpegVideoCodec::libwebp | FFmpegVideoCodec::apng
                    )
                },
                move || {
                    hint_text(t, || {
                        tr(sc::FFmpegOptionsWindow_No_additional_settings).to_owned()
                    })
                },
            ));

        view().gap_3().child(codec_card).child(encoder_card)
    };

    let audio_tab = move || {
        let enabled = move || opts.with(|o| !o.is_animated_image());
        let mut a_chips = view().flex_row().flex_wrap().gap_1();
        for &c in FFmpegAudioCodec::ALL {
            a_chips = a_chips.child(choice_chip(
                t,
                audio_codec_label(c),
                move || opts.with(|o| o.audio_codec == c),
                move || {
                    if enabled() {
                        save_opts(Box::new(move |o| o.audio_codec = c));
                    }
                },
            ));
        }

        let codec_card = card(t)
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_Audio_encoder),
            ))
            .child(
                view()
                    .opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 })
                    .child(a_chips),
            )
            .child(when(
                move || !enabled(),
                move || {
                    hint_text(t, || {
                        tr(sc::FFmpegOptionsWindow_Animated_formats_no_audio).to_owned()
                    })
                },
            ));

        let pick_num_chips = move |label: Key,
                                   values: &'static [i32],
                                   get: fn(&FFmpegOptions) -> i32,
                                   set: fn(&mut FFmpegOptions, i32)| {
            let mut row = view().flex_row().flex_wrap().gap_1();
            for &v in values {
                row = row.child(choice_chip(
                    t,
                    v.to_string(),
                    move || opts.with(|o| get(o) == v),
                    move || {
                        if enabled() {
                            save_opts(Box::new(move |o| set(o, v)));
                        }
                    },
                ));
            }
            labelled(t, Some(label), row)
        };

        let settings_card = card(t)
            .opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 })
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_Encoder_settings),
            ))
            .child(when(
                move || opts.with(|o| o.audio_codec == FFmpegAudioCodec::libvoaacenc),
                move || {
                    pick_num_chips(
                        sc::FFmpegOptionsWindow_Bitrate,
                        &AAC_BITRATES,
                        |o| o.aac_bitrate,
                        |o, v| o.aac_bitrate = v,
                    )
                },
            ))
            .child(when(
                move || opts.with(|o| o.audio_codec == FFmpegAudioCodec::libopus),
                move || {
                    pick_num_chips(
                        sc::FFmpegOptionsWindow_Bitrate,
                        &OPUS_BITRATES,
                        |o| o.opus_bitrate,
                        |o, v| o.opus_bitrate = v,
                    )
                },
            ))
            .child(when(
                move || opts.with(|o| o.audio_codec == FFmpegAudioCodec::libvorbis),
                move || {
                    pick_num_chips(
                        sc::FFmpegOptionsWindow_Quality,
                        &VORBIS_QUALITIES,
                        |o| o.vorbis_qscale,
                        |o, v| o.vorbis_qscale = v,
                    )
                },
            ))
            .child(when(
                move || opts.with(|o| o.audio_codec == FFmpegAudioCodec::libmp3lame),
                move || {
                    view()
                        .gap_1()
                        .child(pick_num_chips(
                            sc::FFmpegOptionsWindow_Quality,
                            &MP3_QUALITIES,
                            |o| o.mp3_qscale,
                            |o, v| o.mp3_qscale = v,
                        ))
                        .child(hint_text(t, || {
                            tr(sc::FFmpegOptionsWindow_Lower_values_higher_quality).to_owned()
                        }))
                },
            ));

        view().gap_3().child(codec_card).child(settings_card)
    };

    let advanced_tab = move || {
        let user_args_draft = signal(opts.get_untracked().user_args);
        let cmd_draft = signal({
            let o = opts.get_untracked();
            if o.use_custom_commands {
                o.custom_commands
            } else {
                command_preview_for(&o, &cap_sig.get_untracked(), platform)
            }
        });

        let args_card = card(t)
            .child(section_heading(
                t,
                tr(sc::FFmpegOptionsWindow_Additional_arguments),
            ))
            .child(text_box_with(
                t,
                None,
                tr(sc::FFmpegOptionsWindow_Arguments_example),
                move || user_args_draft.get(),
                move |v| {
                    user_args_draft.set(v.clone());
                    save_opts(Box::new(move |o| o.user_args = v));
                    let next = opts.get_untracked();
                    if !next.use_custom_commands {
                        cmd_draft.set(command_preview_for(
                            &next,
                            &cap_sig.get_untracked(),
                            platform,
                        ));
                    }
                },
            ));

        let cmd_card = card(t)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(section_heading(
                        t,
                        tr(sc::FFmpegOptionsWindow_FFmpeg_command),
                    ))
                    .child(setting_toggle_row(
                        t,
                        tr(sc::FFmpegOptionsWindow_Use_custom_commands),
                        move || opts.with(|o| o.use_custom_commands),
                        move |enabled| {
                            save_opts(Box::new(move |o| {
                                o.use_custom_commands = enabled;
                                if enabled && o.custom_commands.trim().is_empty() {
                                    o.custom_commands =
                                        custom_template_for(o, &cap_sig.get_untracked(), platform);
                                }
                            }));
                            let o = opts.get_untracked();
                            cmd_draft.set(if o.use_custom_commands {
                                o.custom_commands
                            } else {
                                command_preview_for(&o, &cap_sig.get_untracked(), platform)
                            });
                        },
                    )),
            )
            .child(hint_text(t, || {
                tr(sc::FFmpegOptionsWindow_Custom_command_placeholders).to_owned()
            }))
            .child(
                input()
                    .multiline(true)
                    .value(move || {
                        if opts.with(|o| o.use_custom_commands) {
                            cmd_draft.get()
                        } else {
                            command_preview_for(&opts.get(), &cap_sig.get(), platform)
                        }
                    })
                    .on_change(move |v: &str| {
                        if opts.with_untracked(|o| o.use_custom_commands) {
                            let s = v.to_owned();
                            cmd_draft.set(s.clone());
                            save_opts(Box::new(move |o| o.custom_commands = s));
                        }
                    })
                    .w_full()
                    .h(px(180.0))
                    .p_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text()),
            );

        view().gap_3().child(args_card).child(cmd_card)
    };

    scroll().flex_1().child(
        view()
            .p_4()
            .gap_3()
            .bg(move || t.bg_main())
            .child(header)
            .child(when(move || reset_confirm.get(), confirm_bar))
            .child(tab_bar)
            .child(when(move || tab.get() == FfmpegTab::Sources, sources_tab))
            .child(when(move || tab.get() == FfmpegTab::Video, video_tab))
            .child(when(move || tab.get() == FfmpegTab::Audio, audio_tab))
            .child(when(move || tab.get() == FfmpegTab::Advanced, advanced_tab)),
    )
}

#[cfg(test)]
mod tests {
    use super::{Enablement, command_preview_for, custom_template_for};
    use sharex_core::enums::FFmpegVideoCodec;
    use sharex_core::settings::{FFmpegOptions, TaskSettingsCapture};
    use sharex_record::ffmpeg::CapturePlatform;

    #[test]
    fn screen_recorder_enablement_follows_native_and_override_gates() {
        let mut cap = TaskSettingsCapture::default();
        cap.screen_record_use_native = true;
        cap.screen_record_camera = true;
        cap.screen_record_start_delay_enabled = true;
        cap.screen_record_fixed_duration = true;

        let native_on = Enablement::from_capture(true, &cap);
        assert!(native_on.native_controls);
        assert!(native_on.camera_controls);
        assert!(!native_on.ffmpeg_options);
        assert!(native_on.start_delay_seconds);
        assert!(native_on.duration_seconds);

        cap.screen_record_use_native = false;
        let ffmpeg_on = Enablement::from_capture(true, &cap);
        assert!(!ffmpeg_on.native_controls);
        assert!(!ffmpeg_on.camera_controls);
        assert!(ffmpeg_on.ffmpeg_options);
        assert!(ffmpeg_on.two_pass_encoding);

        let blocked = Enablement::from_capture(false, &cap);
        assert!(!blocked.native_toggle);
        assert!(!blocked.ffmpeg_options);
        assert!(!blocked.recording_controls);
    }

    #[test]
    fn ffmpeg_command_preview_and_template_include_selected_codec() {
        let mut opts = FFmpegOptions::default();
        opts.video_codec = FFmpegVideoCodec::libx265;
        let cap = TaskSettingsCapture::default();
        let preview = command_preview_for(&opts, &cap, CapturePlatform::current());
        assert!(preview.contains("libx265"));
        let template = custom_template_for(&opts, &cap, CapturePlatform::current());
        assert!(template.contains("libx265"));
    }
}
