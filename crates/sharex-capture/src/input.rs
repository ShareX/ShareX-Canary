//! Sending input to other windows (`InputHelpers`, `WindowInfo.Activate`), for Scrolling capture.
//!
//! Windows sends input with `SendInput` and `WM_VSCROLL`, as ShareX does (the C# app sends input on Windows only).
//! X11 sessions send it with XTEST and macOS with Quartz events; neither has a scroll bar message. Wayland returns
//! `false`: input to other windows needs the RemoteDesktop portal there.

/// The keys Scrolling capture presses (`VirtualKeyCode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Home,
    Down,
    PageDown,
}

/// The `WM_VSCROLL` commands Scrolling capture sends (`ScrollBarCommands`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollCommand {
    Top,
    LineDown,
}

/// Whether the digit key being handled (`0` to `9`) is the number pad's, not the number row's: GPUI reports both as
/// the same digit, where ShareX's hotkeys tell `NumPad1` from `D1`. `None` where it can't be told (only Windows can).
pub fn number_pad_digit_down(digit: u8) -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        (digit < 10).then(|| crate::sys::windows::input::number_pad_digit_down(digit))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = digit;
        None
    }
}

/// Brings a window to the front (`SetForegroundWindow`; `_NET_ACTIVE_WINDOW` on X11; its app on macOS). Returns
/// whether it worked.
pub fn activate_window(handle: u64) -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::sys::windows::input::activate_window(handle)
    }
    #[cfg(target_os = "linux")]
    {
        // KWin's windows have handles of their own, which the X server does not know.
        crate::sys::compositor_activate(handle).is_some()
            || crate::sys::linux::x11::input::activate_window(handle)
    }
    #[cfg(target_os = "macos")]
    {
        crate::window_by_handle(handle)
            .is_some_and(|(w, _)| crate::sys::macos::input::activate_app(w.pid))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = handle;
        false
    }
}

/// Presses and releases a key in the focused window.
pub fn send_key_press(key: Key) -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::sys::windows::input::send_key_press(key)
    }
    #[cfg(target_os = "linux")]
    {
        crate::sys::linux::x11::input::send_key_press(key)
    }
    #[cfg(target_os = "macos")]
    {
        crate::sys::macos::input::send_key_press(key)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = key;
        false
    }
}

/// Turns the mouse wheel under the pointer by `delta` (120 per notch, negative scrolls down).
pub fn send_mouse_wheel(delta: i32) -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::sys::windows::input::send_mouse_wheel(delta)
    }
    #[cfg(target_os = "linux")]
    {
        crate::sys::linux::x11::input::send_mouse_wheel(delta)
    }
    #[cfg(target_os = "macos")]
    {
        crate::sys::macos::input::send_mouse_wheel(delta)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = delta;
        false
    }
}

/// Sends a vertical scroll bar command to a window (`WM_VSCROLL`). Windows only: `false` elsewhere.
pub fn send_scroll_message(handle: u64, command: ScrollCommand) -> bool {
    #[cfg(target_os = "windows")]
    {
        crate::sys::windows::input::send_scroll_message(handle, command)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, command);
        false
    }
}

/// Whether this platform can send input to other windows, which Scrolling capture needs: Windows, macOS once ShareX
/// has the Accessibility permission (`AXIsProcessTrusted`), and X11 sessions.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::sys::linux::x11::input::available()
    }
    #[cfg(target_os = "macos")]
    {
        crate::sys::macos::input::trusted()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        cfg!(target_os = "windows")
    }
}
