//! Native macOS recording backend (SR-04, #591: ScreenCaptureKit, AVAssetWriter/VideoToolbox,
//! CoreAudio HAL, and AVCapture camera PiP).

pub mod config;

#[cfg(target_os = "macos")]
mod audio;
#[cfg(target_os = "macos")]
mod camera;
#[cfg(target_os = "macos")]
mod permission;
#[cfg(target_os = "macos")]
mod recorder;
#[cfg(target_os = "macos")]
mod sck;
#[cfg(target_os = "macos")]
mod writer;

pub use config::{
    ExcludedWindowGuard, excluded_window_ids, register_excluded_window, unregister_excluded_window,
};

#[cfg(target_os = "macos")]
use crate::sound::SoundStreams;
#[cfg(target_os = "macos")]
use crate::{AudioDevice, AudioMixer, CameraDevice, RecorderBackend, RecorderCallbacks, RecordingOptions};
#[cfg(target_os = "macos")]
use anyhow::Result;
#[cfg(target_os = "macos")]
use std::sync::Arc;

#[cfg(target_os = "macos")]
impl SoundStreams for audio::AvCaptureMicSession {}

/// Records the microphone into `mixer`.
#[cfg(target_os = "macos")]
pub(crate) fn start_sound_streams(options: &RecordingOptions, mixer: Arc<AudioMixer>) -> Result<Box<dyn SoundStreams>> {
    let mut session = audio::AvCaptureMicSession::new(options.microphone_device_id.as_deref(), options.microphone_gain, mixer)?;
    session.start()?;
    Ok(Box::new(session))
}

#[cfg(target_os = "macos")]
pub(crate) fn create_native_recorder(
    options: RecordingOptions,
    callbacks: RecorderCallbacks,
) -> Result<Box<dyn RecorderBackend>> {
    Ok(Box::new(recorder::MacRecorder::new(options, callbacks)?))
}

#[cfg(target_os = "macos")]
pub(crate) fn list_system_audio_devices() -> Result<Vec<AudioDevice>> {
    audio::list_system_audio_devices()
}

#[cfg(target_os = "macos")]
pub(crate) fn list_microphones() -> Result<Vec<AudioDevice>> {
    audio::list_microphones()
}

#[cfg(target_os = "macos")]
pub(crate) fn default_system_audio_device() -> Result<Option<AudioDevice>> {
    audio::default_system_audio_device()
}

#[cfg(target_os = "macos")]
pub(crate) fn default_microphone() -> Result<Option<AudioDevice>> {
    audio::default_microphone()
}

#[cfg(target_os = "macos")]
pub(crate) fn list_cameras() -> Result<Vec<CameraDevice>> {
    camera::list_cameras()
}
