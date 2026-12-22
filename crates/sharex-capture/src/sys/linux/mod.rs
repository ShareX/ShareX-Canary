//! Linux. The monitor list comes from xcap, which uses X11 on X11 sessions and the XDG desktop portal on Wayland
//! for the pixels too; on compositors with wlr-screencopy [`wayland::wlr_screencopy`] grabs the pixels directly
//! instead ([`direct_capture`]). The modules below are where the native backends of R002 P3's capability ladder go,
//! one file per rung. Only `wlr_screencopy`, `hyprland_ipc` and `xdg_output` work today; the others are placeholders
//! that say "Not implemented yet". `sharex-session` plans the order for the running session (`sharex --diagnose`
//! prints it), but this crate doesn't read that plan yet: it tries wlr-screencopy and falls back to xcap.
//!
//! [`geometry`] corrects where xcap puts the monitors.
//!
//! | Module | Rung | Sessions |
//! |---|---|---|
//! | [`x11`] | `xshm` (plus the EWMH window list), `xgetimage` | X11 |
//! | [`wayland::ext_copy`] | `ext-image-copy-capture-v1` | any compositor that offers it |
//! | [`wayland::wlr_screencopy`] | `wlr-screencopy-unstable-v1` | Sway, Hyprland, river, labwc, Wayfire |
//! | [`wayland::hyprland_ipc`] | Hyprland's IPC socket, for the pointer position and the window list | Hyprland |
//! | [`wayland::kwin`] | `org.kde.KWin.ScreenShot2` | KDE Plasma, outside a sandbox |
//! | [`wayland::xdg_output`] | the registry check that keeps xcap's libwayshot from panicking | Wayland |
//! | [`wayland::portal`] | xdg-desktop-portal ScreenCast and Screenshot | every desktop, the universal fallback |
//!
//! Rule: a module is named after a protocol or an interface, never after a distribution. A compositor gets its own
//! module only when it has an interface nobody else has, as KDE does.
//!
//! `wallpaper.rs` here, the desktop wallpaper for the editor's background, is declared in `sys/mod.rs` instead, so its
//! parsers are built and tested on every system.

pub(crate) mod process_name;
pub(crate) mod geometry;
pub(crate) mod wayland;
pub(crate) mod x11;

use crate::{DirectCapture, MonitorInfo, PixelRect, WindowInfo, WindowKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// Why xcap's monitor calls would panic in this session ([`wayland::xdg_output`]), or `None` when they are safe.
pub(crate) fn xcap_unsupported() -> Option<String> {
    wayland::xdg_output::xcap_unsupported()
}

/// [`wayland::xdg_output::fallback_monitors`]: `wl_output` monitor info when xcap would panic, `None` otherwise.
pub(crate) fn fallback_monitors() -> Option<anyhow::Result<Vec<MonitorInfo>>> {
    wayland::xdg_output::fallback_monitors()
}

/// Replaces xcap's monitor geometry with the real one ([`geometry`]).
pub(crate) fn correct_monitors(monitors: &mut [MonitorInfo]) {
    if wayland::xdg_output::session_uses_wayland() {
        if let Some(outputs) = geometry::wayland_outputs() {
            geometry::apply_wayland(monitors, &outputs);
        }
    } else if let Some(x) = geometry::x_monitors() {
        geometry::apply_x11(monitors, &x);
    }
}

/// xcap's window rectangles as desktop pixels: in a Wayland session they are Xwayland's coordinates.
pub(crate) fn window_rects(rects: &mut [&mut PixelRect]) {
    if rects.is_empty() || !wayland::xdg_output::session_uses_wayland() {
        return;
    }
    let (Some(x), Ok(monitors)) = (geometry::x_monitors(), crate::monitors()) else { return };
    for rect in rects {
        **rect = geometry::from_xwayland(**rect, &x, &monitors);
    }
}

/// The monitors' pixels without xcap (wlr-screencopy), with the pointer read from Hyprland meanwhile. `None` when
/// this session cannot (not Wayland, no screencopy, the outputs do not fit xcap's monitors, or
/// `SHAREX_CAPTURE_DIRECT=0`), for the caller to capture through xcap. With `include_cursor` the compositor draws the
/// cursor into the frames (#1594).
pub(crate) fn direct_capture(monitors: &[MonitorInfo], include_cursor: bool) -> Option<DirectCapture> {
    match try_direct_capture(monitors, include_cursor, GRAB_DEADLINE) {
        Ok(direct) => Some(direct),
        Err(e) => {
            log::debug!("direct Wayland capture unavailable, using xcap: {e:#}");
            None
        }
    }
}

/// [`direct_capture`] for a session where xcap can't list the monitors (no X server, #1423), so there is no xcap to fall
/// back to: the same grab, with a longer deadline, and the reason it can't be done as the error.
pub(crate) fn direct_capture_required(monitors: &[MonitorInfo], include_cursor: bool) -> anyhow::Result<DirectCapture> {
    try_direct_capture(monitors, include_cursor, NO_XCAP_GRAB_DEADLINE)
        .map_err(|e| e.context("xcap can't list the monitors without an X server, and the compositor can't be captured directly either"))
}

fn try_direct_capture(monitors: &[MonitorInfo], include_cursor: bool, deadline: Duration) -> anyhow::Result<DirectCapture> {
    // The same test that chose the Wayland outputs as the monitors, so a session with only `WAYLAND_SOCKET` is not
    // told it is not a Wayland session.
    if !wayland_display() {
        anyhow::bail!("this is not a Wayland session (no WAYLAND_DISPLAY or WAYLAND_SOCKET)");
    }
    if std::env::var("SHAREX_CAPTURE_DIRECT").is_ok_and(|v| v == "0") {
        anyhow::bail!("direct capture is turned off by SHAREX_CAPTURE_DIRECT=0");
    }
    let pointer = std::thread::Builder::new().name("hyprland-cursorpos".into()).spawn(wayland::hyprland_ipc::cursor_position).ok();
    let owned = monitors.to_vec();
    let frames = match with_deadline(&GRAB_RUNNING, deadline, move || wayland::wlr_screencopy::capture(&owned, include_cursor)) {
        Deadline::Done(Ok(frames)) => frames,
        Deadline::Done(Err(e)) => return Err(e),
        Deadline::TimedOut => {
            log::warn!("direct Wayland capture took longer than {deadline:?}");
            anyhow::bail!("the compositor did not answer the screencopy request within {deadline:?}");
        }
        Deadline::Busy => {
            log::warn!("an earlier direct Wayland capture has not finished");
            anyhow::bail!("an earlier direct Wayland capture has not finished");
        }
    };
    // A frame within rounding of its bounds is what the desktop will hold; a lower-scale one is resized to them.
    let bounds: Vec<(i32, i32, u32, u32)> = monitors
        .iter()
        .zip(&frames.images)
        .map(|(m, i)| {
            let near = i.width().abs_diff(m.bounds.width) <= 2 && i.height().abs_diff(m.bounds.height) <= 2;
            let (w, h) = if near { i.dimensions() } else { (m.bounds.width, m.bounds.height) };
            (m.bounds.x, m.bounds.y, w, h)
        })
        .collect();
    let pointer = pointer.and_then(|h| h.join().ok()).flatten().and_then(|p| wayland::hyprland_ipc::logical_to_desktop(p, &frames.logical, &bounds));
    Ok(DirectCapture { images: frames.images, pointer })
}

/// Whether a Wayland compositor can be reached from here (`WAYLAND_DISPLAY` or `WAYLAND_SOCKET`).
pub(crate) fn wayland_display() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("WAYLAND_SOCKET").is_some()
}

/// The monitors as the compositor lists its outputs, for a session where xcap can't list them (no X server, #1423).
pub(crate) fn wayland_monitors() -> anyhow::Result<Vec<MonitorInfo>> {
    wayland::xdg_output::outputs_without_xcap()
}

/// Monitors matching Hyprland's output names: `crate::monitors()` when its names cover the windows, else the
/// compositor's own Wayland outputs (for example when `$DISPLAY` points at a virtual X server or Xwayland names
/// multiple monitors differently from Hyprland).
fn hyprland_monitors(windows: &[wayland::hyprland_ipc::Window]) -> Option<Vec<MonitorInfo>> {
    if let Ok(monitors) = crate::monitors()
        && monitors_match_windows(&monitors, windows)
    {
        return Some(monitors);
    }
    let mut monitors = wayland_monitors().ok()?;
    correct_monitors(&mut monitors);
    crate::close_monitor_gaps(&mut monitors);
    Some(monitors)
}

fn monitors_match_windows(monitors: &[MonitorInfo], windows: &[wayland::hyprland_ipc::Window]) -> bool {
    windows.is_empty() || windows.iter().any(|w| monitors.iter().any(|m| m.name == w.monitor))
}

/// The focused window from Hyprland: `Some(None)` when there is none, `None` outside Hyprland or when it does not
/// answer, for the caller to ask xcap.
pub(crate) fn compositor_active_window() -> Option<Option<WindowInfo>> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let Some(window) = wayland::hyprland_ipc::active_window()? else { return Some(None) };
    let monitors = hyprland_monitors(std::slice::from_ref(&window))?;
    Some(Some(window_info(window, &monitors)?))
}

/// Every window from Hyprland, including ShareX's own (matching Windows `visible_windows`). `None` outside Hyprland
/// or when it does not answer, for the caller to ask xcap.
pub(crate) fn compositor_all_windows() -> Option<Vec<WindowInfo>> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let windows = wayland::hyprland_ipc::all_windows()?;
    let monitors = hyprland_monitors(&windows)?;
    Some(windows.into_iter().filter_map(|w| window_info(w, &monitors)).collect())
}

/// Focuses a Hyprland window unless it already is. `None` outside Hyprland, else whether it already was focused.
pub(crate) fn compositor_activate(handle: u64) -> Option<bool> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let active = wayland::hyprland_ipc::active_window()?;
    if active.is_some_and(|w| w.handle == handle) {
        return Some(true);
    }
    wayland::hyprland_ipc::focus(handle).then_some(false)
}

/// `window` in the desktop pixels of `monitors`; `None` when its monitor is not among them.
fn window_info(w: wayland::hyprland_ipc::Window, monitors: &[MonitorInfo]) -> Option<WindowInfo> {
    let m = monitors.iter().find(|m| m.name == w.monitor)?.bounds;
    let (x, y, width, height) = wayland::hyprland_ipc::to_desktop(&w, (m.x, m.y, m.width, m.height));
    Some(WindowInfo { title: w.title, app_name: w.class, pid: w.pid, bounds: PixelRect { x, y, width, height }, handle: w.handle, kind: WindowKind::Window })
}

/// Hyprland's window list, read on a thread so it overlaps the grab. `None` outside Hyprland.
pub(crate) fn spawn_window_list() -> Option<WindowList> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let thread = std::thread::Builder::new().name("hyprland-clients".into()).spawn(wayland::hyprland_ipc::windows).ok()?;
    Some(WindowList(thread))
}

pub(crate) struct WindowList(std::thread::JoinHandle<Option<Vec<wayland::hyprland_ipc::Window>>>);

impl WindowList {
    /// The windows in the desktop pixels of `monitors`, including ShareX's own (the Region Capture overlay is not open
    /// yet when the list is captured, matching Windows `window_list` and XerahS). `None` when Hyprland did not answer.
    pub(crate) fn collect(self, monitors: &[MonitorInfo]) -> Option<Vec<WindowInfo>> {
        let windows = self.0.join().ok()??;
        collect_hyprland_windows(windows, monitors)
    }
}

fn collect_hyprland_windows(windows: Vec<wayland::hyprland_ipc::Window>, monitors: &[MonitorInfo]) -> Option<Vec<WindowInfo>> {
    if windows.is_empty() {
        return Some(Vec::new());
    }
    if monitors_match_windows(monitors, &windows) {
        return Some(windows.into_iter().filter_map(|w| window_info(w, monitors)).collect());
    }
    if let Some(fallback) = hyprland_monitors(&windows)
        && monitors_match_windows(&fallback, &windows)
    {
        return Some(windows.into_iter().filter_map(|w| window_info(w, &fallback)).collect());
    }
    // Single-monitor desktop where Xwayland named the output differently (e.g. "screen" vs "eDP-1").
    if let [only] = monitors {
        return Some(
            windows
                .into_iter()
                .map(|w| {
                    let (x, y, width, height) = wayland::hyprland_ipc::to_desktop(&w, (only.bounds.x, only.bounds.y, only.bounds.width, only.bounds.height));
                    WindowInfo { title: w.title, app_name: w.class, pid: w.pid, bounds: PixelRect { x, y, width, height }, handle: w.handle, kind: WindowKind::Window }
                })
                .collect(),
        );
    }
    log::warn!("Hyprland's monitor names match none of the monitors; its window list is not used");
    None
}

/// How long the direct grab may take before xcap is used instead. libwayshot waits for the compositor without a
/// timeout, and a frame that fails before it is described (an output turned off between listing and capture) would
/// wait forever, on the UI thread.
const GRAB_DEADLINE: Duration = Duration::from_millis(750);

/// The same where there is no xcap to use instead ([`direct_capture_required`]): a slow compositor gets its time, as a
/// failed capture is all there is otherwise.
const NO_XCAP_GRAB_DEADLINE: Duration = Duration::from_secs(5);

/// Set while a direct grab runs, so one that never returns keeps later captures on xcap instead of piling up threads.
static GRAB_RUNNING: AtomicBool = AtomicBool::new(false);

/// What [`with_deadline`] got.
#[derive(Debug, PartialEq)]
enum Deadline<T> {
    Done(T),
    /// `f` is still running on its thread; its result will be dropped.
    TimedOut,
    /// An earlier `f` is still running, so this one was not started.
    Busy,
}

/// Runs `f` on its own thread and waits for it up to `deadline`. `running` is set from the start until `f` returns
/// (or panics), and while it is set no other `f` starts. A thread left behind owns everything it uses and only drops
/// its result.
fn with_deadline<T: Send + 'static>(running: &'static AtomicBool, deadline: Duration, f: impl FnOnce() -> T + Send + 'static) -> Deadline<T> {
    if running.swap(true, Ordering::AcqRel) {
        return Deadline::Busy;
    }
    struct Clear(&'static AtomicBool);
    impl Drop for Clear {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    let (send, receive) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("wayland-grab".into()).spawn(move || {
        let _clear = Clear(running);
        let _ = send.send(f());
    });
    if spawned.is_err() {
        running.store(false, Ordering::Release);
        return Deadline::TimedOut;
    }
    match receive.recv_timeout(deadline) {
        Ok(v) => Deadline::Done(v),
        // Timeout, or the thread panicked (the sender dropped without a value).
        Err(_) => Deadline::TimedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_grab_falls_back_and_blocks_new_ones_until_it_ends() {
        static RUNNING: AtomicBool = AtomicBool::new(false);
        let (release, wait) = mpsc::channel::<()>();
        let slow = with_deadline(&RUNNING, Duration::from_millis(20), move || {
            let _ = wait.recv();
            1
        });
        assert_eq!(slow, Deadline::TimedOut);
        // The stuck grab still runs, so the next capture does not start another one.
        assert_eq!(with_deadline(&RUNNING, Duration::from_secs(1), || 2), Deadline::Busy);
        release.send(()).unwrap();
        let start = std::time::Instant::now();
        while RUNNING.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        assert_eq!(with_deadline(&RUNNING, Duration::from_secs(1), || 3), Deadline::Done(3));
    }

    #[test]
    fn a_panicking_grab_falls_back_and_frees_the_slot() {
        static RUNNING: AtomicBool = AtomicBool::new(false);
        assert_eq!(with_deadline(&RUNNING, Duration::from_secs(1), || -> i32 { panic!("grab failed") }), Deadline::TimedOut);
        let start = std::time::Instant::now();
        while RUNNING.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        assert_eq!(with_deadline(&RUNNING, Duration::from_secs(1), || 4), Deadline::Done(4));
    }

    #[test]
    fn monitors_match_windows_detects_mismatched_x11_monitor_names() {
        let win = wayland::hyprland_ipc::Window {
            title: "Terminal".into(),
            class: "foot".into(),
            pid: 42,
            handle: 0x10,
            monitor: "eDP-1".into(),
            rect: (10.0, 20.0, 400.0, 300.0),
            monitor_size: (3072.0, 1728.0),
        };
        let x11_screen = [MonitorInfo {
            id: 1,
            name: "screen".into(),
            primary: true,
            bounds: PixelRect { x: 0, y: 0, width: 3840, height: 2160 },
            scale_factor: 1.25,
            logical: (0.0, 0.0, 3072.0, 1728.0),
        }];
        let wayland_screen = [MonitorInfo { name: "eDP-1".into(), ..x11_screen[0].clone() }];
        assert!(!monitors_match_windows(&x11_screen, std::slice::from_ref(&win)));
        assert!(monitors_match_windows(&wayland_screen, std::slice::from_ref(&win)));
        assert!(monitors_match_windows(&x11_screen, &[]));
        let mapped = window_info(win, &wayland_screen).expect("window should map onto matching Wayland monitor");
        assert_eq!(mapped.title, "Terminal");
        assert_eq!(mapped.bounds, PixelRect { x: 13, y: 25, width: 500, height: 375 });
    }

    #[test]
    fn collect_hyprland_windows_keeps_own_process_windows_and_maps_single_monitor_fallback() {
        let own_pid = std::process::id();
        let own_win = wayland::hyprland_ipc::Window {
            title: "ShareX Canary (NSH)".into(),
            class: "com.getsharex.ShareX.Canary".into(),
            pid: own_pid,
            handle: 0x20,
            monitor: "eDP-1".into(),
            rect: (212.0, 38.0, 2848.0, 1678.0),
            monitor_size: (3072.0, 1728.0),
        };
        let other_win = wayland::hyprland_ipc::Window {
            title: "Terminal".into(),
            class: "foot".into(),
            pid: own_pid.wrapping_add(1),
            handle: 0x21,
            monitor: "eDP-1".into(),
            rect: (10.0, 20.0, 400.0, 300.0),
            monitor_size: (3072.0, 1728.0),
        };
        let screen = [MonitorInfo {
            id: 1,
            name: "eDP-1".into(),
            primary: true,
            bounds: PixelRect { x: 0, y: 0, width: 3840, height: 2160 },
            scale_factor: 1.25,
            logical: (0.0, 0.0, 3072.0, 1728.0),
        }];
        let collected = collect_hyprland_windows(vec![own_win.clone(), other_win], &screen)
            .expect("should keep ShareX's own windows alongside other windows");
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].pid, own_pid);
        assert_eq!(collected[0].title, "ShareX Canary (NSH)");
        assert_eq!(collected[0].bounds, PixelRect { x: 265, y: 48, width: 3560, height: 2097 });

        // Single-monitor mismatch ("screen" vs "eDP-1") still maps instead of dropping windows.
        let mismatched = [MonitorInfo { name: "screen".into(), ..screen[0].clone() }];
        let mapped = collect_hyprland_windows(vec![own_win], &mismatched)
            .expect("single-monitor mismatch should still map Hyprland windows");
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].pid, own_pid);
    }
}
