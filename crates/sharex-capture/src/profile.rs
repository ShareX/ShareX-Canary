//! Startup timing for Region Capture and the other captures (`SHAREX_PROFILE_STARTUP=1`): how many milliseconds
//! after the hotkey each step finished, logged at info level as `startup: <ms> ms <step>`. The clock stops when the
//! capture is on screen ([`expect_frames`] and [`frame_drawn`]) or ends without an overlay ([`finish`]), so a later
//! capture that no hotkey started logs nothing. When the variable is not set, every function only reads a cached
//! flag.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static ENABLED: OnceLock<bool> = OnceLock::new();
static START: Mutex<Option<Instant>> = Mutex::new(None);
/// Overlay windows whose first frame is still to come.
static FRAMES_LEFT: AtomicUsize = AtomicUsize::new(0);
static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static PROCESS_REPORTED: AtomicBool = AtomicBool::new(false);

/// Whether `SHAREX_PROFILE_STARTUP` is set to something other than `0` or empty.
pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var("SHAREX_PROFILE_STARTUP").is_ok_and(|v| !v.is_empty() && v != "0")
    })
}

/// Starts the clock (a hotkey or a forwarded command was received) and logs `step` at 0 ms.
pub fn start(step: &str) {
    if !enabled() {
        return;
    }
    let now = Instant::now();
    if let Ok(mut start) = START.lock() {
        *start = Some(now);
    }
    FRAMES_LEFT.store(0, Ordering::Release);
    // A launch that starts a capture (`sharex -RectangleRegion` with no ShareX running): the process start counts too.
    if let Some(process) = PROCESS_START.get()
        && !PROCESS_REPORTED.swap(true, Ordering::AcqRel)
    {
        log::info!(
            "startup: {:>8.1} ms process started",
            -(now.duration_since(*process).as_secs_f64() * 1000.0)
        );
    }
    log::info!("startup: {:>8.1} ms {step}", 0.0);
}

/// Called first in `main`: the first [`start`] also logs how long before it the process started (as a negative time).
pub fn process_started() {
    let now = Instant::now();
    if enabled() {
        let _ = PROCESS_START.set(now);
    }
}

/// Logs the time since [`start`] with `step`; nothing before the clock started.
pub fn mark(step: &str) {
    if !enabled() {
        return;
    }
    let Some(started) = START.lock().ok().and_then(|s| *s) else {
        return;
    };
    log::info!(
        "startup: {:>8.1} ms {step}",
        started.elapsed().as_secs_f64() * 1000.0
    );
}

/// [`mark`] with a step built only when profiling is on.
pub fn mark_with(step: impl FnOnce() -> String) {
    if enabled() {
        mark(&step());
    }
}

/// Logs `step` and stops the clock: the measured capture ended.
pub fn finish(step: &str) {
    if !enabled() {
        return;
    }
    mark(step);
    if let Ok(mut start) = START.lock() {
        *start = None;
    }
}

/// `count` overlay windows were opened; the clock stops when each has called [`frame_drawn`].
pub fn expect_frames(count: usize) {
    if enabled() {
        FRAMES_LEFT.store(count, Ordering::Release);
    }
}

/// Logs an overlay's first frame; after the last one expected, stops the clock.
pub fn frame_drawn(step: impl FnOnce() -> String) {
    if !enabled() {
        return;
    }
    let step = step();
    let left = FRAMES_LEFT
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
        .map(|n| n - 1);
    match left {
        Ok(0) => finish(&step),
        _ => mark(&step),
    }
}
