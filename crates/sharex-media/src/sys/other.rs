//! No playback backend on systems other than Windows, Linux and macOS.

use crate::{Frame, Status};
use anyhow::{Result, bail};
use std::path::Path;

pub const SUPPORTED: bool = false;

pub struct Player;

impl Player {
    pub fn open(_path: &Path, _ffmpeg: &Path) -> Result<Player> {
        bail!("video playback is not available on this system yet")
    }

    pub fn status(&self) -> Status {
        Status::Failed("video playback is not available on this system yet".into())
    }

    pub fn play(&self) {}
    pub fn pause(&self) {}

    pub fn is_playing(&self) -> bool {
        false
    }

    pub fn is_ended(&self) -> bool {
        false
    }

    pub fn position(&self) -> f64 {
        0.0
    }

    pub fn seek(&self, _seconds: f64) {}
    pub fn step(&self, _forward: bool) {}
    pub fn set_volume(&self, _volume: f64) {}
    pub fn set_muted(&self, _muted: bool) {}

    pub fn take_frame(&self) -> Option<Frame> {
        None
    }

    pub fn version(&self) -> u64 {
        0
    }
}

pub fn thumbnails(
    _path: &Path,
    _ffmpeg: &Path,
    _duration: f64,
    _count: usize,
    _max: (u32, u32),
    _cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<Frame>> {
    bail!("video thumbnails are not available on this system yet")
}
