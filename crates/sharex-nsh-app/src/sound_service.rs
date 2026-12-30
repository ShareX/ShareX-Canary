//! Notification sound playback (`TaskHelpers.PlayNotificationSoundAsync`) for NSH.
//!
//! Plays ShareX's built-in WAV sounds or the task's configured custom WAV file on a
//! background thread, respecting `PlaySoundAfterCapture`, `PlaySoundAfterUpload`,
//! `PlaySoundAfterAction`, and `UseCustom*Sound`.

use sharex_core::NotificationSound;
use sharex_core::settings::TaskSettings;
use sharex_core::settings::task::TaskSettingsGeneral;
use std::path::PathBuf;

static CAPTURE: &[u8] = include_bytes!("../assets/sounds/CaptureSound.wav");
static TASK_COMPLETED: &[u8] = include_bytes!("../assets/sounds/TaskCompletedSound.wav");
static ACTION_COMPLETED: &[u8] = include_bytes!("../assets/sounds/ActionCompletedSound.wav");
static ERROR: &[u8] = include_bytes!("../assets/sounds/ErrorSound.wav");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    Builtin(NotificationSound),
    File(PathBuf),
}

/// Resolves which sound to play for `sound` under `general`, or `None` if disabled.
pub fn choose(sound: NotificationSound, g: &TaskSettingsGeneral) -> Option<Sound> {
    let (enabled, custom, path) = match sound {
        NotificationSound::Capture => (
            g.play_sound_after_capture,
            g.use_custom_capture_sound,
            &g.custom_capture_sound_path,
        ),
        NotificationSound::TaskCompleted => (
            g.play_sound_after_upload,
            g.use_custom_task_completed_sound,
            &g.custom_task_completed_sound_path,
        ),
        NotificationSound::ActionCompleted => (
            g.play_sound_after_action,
            g.use_custom_action_completed_sound,
            &g.custom_action_completed_sound_path,
        ),
        NotificationSound::Error => (
            g.play_sound_after_upload,
            g.use_custom_error_sound,
            &g.custom_error_sound_path,
        ),
    };
    if !enabled {
        return None;
    }
    Some(if custom && !path.is_empty() {
        Sound::File(PathBuf::from(path))
    } else {
        Sound::Builtin(sound)
    })
}

fn builtin_bytes(sound: NotificationSound) -> &'static [u8] {
    match sound {
        NotificationSound::Capture => CAPTURE,
        NotificationSound::TaskCompleted => TASK_COMPLETED,
        NotificationSound::ActionCompleted => ACTION_COMPLETED,
        NotificationSound::Error => ERROR,
    }
}

/// Plays `sound` asynchronously using `task`'s notification settings.
pub fn play(sound: NotificationSound, task: &TaskSettings) {
    play_general(sound, &task.general());
}

/// Plays `sound` asynchronously using `general` settings. No-op in headless/test runs.
pub fn play_general(sound: NotificationSound, general: &TaskSettingsGeneral) {
    if crate::store_settings::headless() {
        return;
    }
    let Some(choice) = choose(sound, general) else {
        return;
    };
    if let Sound::File(ref path) = choice
        && !path.is_file()
    {
        return;
    }
    std::thread::Builder::new()
        .name("sharex-sound".into())
        .spawn(move || play_blocking(&choice))
        .ok();
}

#[cfg(target_os = "linux")]
fn play_blocking(choice: &Sound) {
    let temp_path;
    let file_path = match choice {
        Sound::File(p) => p.as_path(),
        Sound::Builtin(kind) => {
            let name = match kind {
                NotificationSound::Capture => "sharex-capture.wav",
                NotificationSound::TaskCompleted => "sharex-task-completed.wav",
                NotificationSound::ActionCompleted => "sharex-action-completed.wav",
                NotificationSound::Error => "sharex-error.wav",
            };
            temp_path = std::env::temp_dir().join(name);
            if !temp_path.is_file() {
                let _ = std::fs::write(&temp_path, builtin_bytes(*kind));
            }
            temp_path.as_path()
        }
    };
    for (bin, args) in [
        ("pw-play", vec![file_path.as_os_str()]),
        ("paplay", vec![file_path.as_os_str()]),
        (
            "aplay",
            vec![std::ffi::OsStr::new("-q"), file_path.as_os_str()],
        ),
    ] {
        if let Ok(mut child) = std::process::Command::new(bin)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            let _ = child.wait();
            return;
        }
    }
}

#[cfg(target_os = "macos")]
fn play_blocking(choice: &Sound) {
    let temp_path;
    let file_path = match choice {
        Sound::File(p) => p.as_path(),
        Sound::Builtin(kind) => {
            temp_path = std::env::temp_dir().join(format!("sharex-sound-{kind:?}.wav"));
            if !temp_path.is_file() {
                let _ = std::fs::write(&temp_path, builtin_bytes(*kind));
            }
            temp_path.as_path()
        }
    };
    let _ = std::process::Command::new("afplay").arg(file_path).status();
}

#[cfg(target_os = "windows")]
fn play_blocking(choice: &Sound) {
    match choice {
        Sound::Builtin(kind) => {
            sharex_core::sys::play_wav(builtin_bytes(*kind));
        }
        Sound::File(path) => {
            sharex_core::sys::play_wav_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_respects_flags_and_custom_paths() {
        let mut g = TaskSettingsGeneral::default();
        g.play_sound_after_capture = false;
        assert_eq!(choose(NotificationSound::Capture, &g), None);

        g.play_sound_after_capture = true;
        assert_eq!(
            choose(NotificationSound::Capture, &g),
            Some(Sound::Builtin(NotificationSound::Capture))
        );

        g.use_custom_capture_sound = true;
        g.custom_capture_sound_path = "/tmp/custom.wav".to_owned();
        assert_eq!(
            choose(NotificationSound::Capture, &g),
            Some(Sound::File(PathBuf::from("/tmp/custom.wav")))
        );
    }

    #[test]
    fn builtin_sounds_are_valid_wav_buffers() {
        for kind in [
            NotificationSound::Capture,
            NotificationSound::TaskCompleted,
            NotificationSound::ActionCompleted,
            NotificationSound::Error,
        ] {
            let bytes = builtin_bytes(kind);
            assert!(bytes.len() > 12, "{kind:?} sound too short");
            assert_eq!(&bytes[0..4], b"RIFF", "{kind:?} missing RIFF header");
            assert_eq!(&bytes[8..12], b"WAVE", "{kind:?} missing WAVE header");
        }
    }
}
