//! Debug builds only: `SHAREX_DEBUG_SCALE_FACTOR=1.25` (or `1.5`, `1.75`, `2`) makes this process see every display
//! at that scale, so its windows can be compared with the C# app's at 125% or 150% on a machine whose displays are at
//! 100%, without touching the system's display settings.
//!
//! GPUI's Windows platform has no scale override: it takes the scale from `GetDpiForWindow` and `GetDpiForMonitor`.
//! This rewrites the start of those two functions, in this process only, to answer the asked DPI, and points
//! `AdjustWindowRectExForDpi` at `AdjustWindowRectEx` so a frame is sized at the DPI Windows really draws it at
//! (GPUI measures its frames, Avalonia computes them).
//!
//! What that gives is a 125% client area: every length, font and image GPUI lays out is scaled and rounded as on a
//! real 125% display. What stays at the real scale: the frame Windows draws round a window (title bar, borders), the
//! system's own windows (file dialogs, the tray menu) and the mouse cursor's size. Screen capture sees the wrong scale
//! too, so don't capture with it.
//!
//! x86-64 only; elsewhere, and in release builds, the variable is ignored.

/// The DPI asked for in `SHAREX_DEBUG_SCALE_FACTOR`, from 1x to 4x.
#[cfg_attr(not(all(debug_assertions, target_arch = "x86_64")), allow(dead_code))]
fn asked_dpi(value: Option<&str>) -> Option<u32> {
    let scale: f64 = value?.trim().parse().ok()?;
    (1.0..=4.0).contains(&scale).then(|| (scale * 96.0).round() as u32)
}

/// Installs the override when `SHAREX_DEBUG_SCALE_FACTOR` asks for one. Call before GPUI's platform starts.
pub(crate) fn install_from_env() {
    #[cfg(all(debug_assertions, target_arch = "x86_64"))]
    {
        let value = std::env::var("SHAREX_DEBUG_SCALE_FACTOR").ok();
        if let Some(dpi) = asked_dpi(value.as_deref()) {
            match unsafe { patch::install(dpi) } {
                Ok(()) => log::warn!("SHAREX_DEBUG_SCALE_FACTOR: every display reports {dpi} DPI in this process"),
                Err(name) => log::error!("SHAREX_DEBUG_SCALE_FACTOR: could not patch {name}"),
            }
        }
    }
}

#[cfg(all(debug_assertions, target_arch = "x86_64"))]
mod patch {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Rewrites the three functions. Each function's body is longer than the code written over its start (checked on
    /// Windows 11 26300: 28 bytes or more before the first return).
    pub(super) unsafe fn install(dpi: u32) -> Result<(), &'static str> {
        let d = dpi.to_le_bytes();
        // GetDpiForWindow(hwnd): mov eax, dpi; ret
        let window = [0xB8, d[0], d[1], d[2], d[3], 0xC3];
        // GetDpiForMonitor(monitor, type, *x, *y): mov dword [r8], dpi; mov dword [r9], dpi; xor eax, eax; ret
        let monitor = [
            0x41, 0xC7, 0x00, d[0], d[1], d[2], d[3], 0x41, 0xC7, 0x01, d[0], d[1], d[2], d[3], 0x31, 0xC0, 0xC3,
        ];
        // AdjustWindowRectExForDpi(rect, style, menu, ex_style, dpi): jmp AdjustWindowRectEx, which takes the first
        // four arguments in the same registers and sizes the frame at the DPI the window really has.
        let adjust = unsafe { export("user32.dll", c"AdjustWindowRectEx") }.ok_or("AdjustWindowRectEx")? as u64;
        let a = adjust.to_le_bytes();
        let jump = [0x48, 0xB8, a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], 0xFF, 0xE0];
        unsafe {
            write("user32.dll", c"GetDpiForWindow", &window)?;
            write("shcore.dll", c"GetDpiForMonitor", &monitor)?;
            write("user32.dll", c"AdjustWindowRectExForDpi", &jump)
        }
    }

    unsafe fn export(dll: &str, name: &std::ffi::CStr) -> Option<*mut c_void> {
        let wide: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return None;
        }
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }.map(|f| f as *mut c_void)
    }

    unsafe fn write(dll: &str, name: &'static std::ffi::CStr, code: &[u8]) -> Result<(), &'static str> {
        let label = name.to_str().unwrap_or("?");
        let target = unsafe { export(dll, name) }.ok_or(label)?;
        let mut old = 0;
        if unsafe { VirtualProtect(target, code.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            return Err(label);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), target.cast::<u8>(), code.len());
            VirtualProtect(target, code.len(), old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), target, code.len());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::asked_dpi;

    #[test]
    fn scale_factor_to_dpi() {
        assert_eq!(asked_dpi(Some("1.25")), Some(120));
        assert_eq!(asked_dpi(Some(" 1.5 ")), Some(144));
        assert_eq!(asked_dpi(Some("1.75")), Some(168));
        assert_eq!(asked_dpi(Some("2")), Some(192));
        assert_eq!(asked_dpi(Some("1")), Some(96));
        assert_eq!(asked_dpi(Some("0.5")), None);
        assert_eq!(asked_dpi(Some("5")), None);
        assert_eq!(asked_dpi(Some("big")), None);
        assert_eq!(asked_dpi(None), None);
    }
}
