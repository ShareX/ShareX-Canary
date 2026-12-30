//! The desktop's icons (`DesktopIconManager`): the `SysListView32` "FolderView" of the shell's `SHELLDLL_DefView`,
//! under `Progman`, or under a `WorkerW` once a wallpaper slideshow or animation has moved it there.

use super::wide;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, IsWindowVisible, SW_HIDE, SW_SHOW, ShowWindow,
};

/// `GetDesktopListViewHandle`, or none when the shell has no desktop (another shell, or Explorer not running).
fn list_view() -> Option<HWND> {
    let (progman, def_view, worker_w, list_view, folder_view) = (
        wide("Progman"),
        wide("SHELLDLL_DefView"),
        wide("WorkerW"),
        wide("SysListView32"),
        wide("FolderView"),
    );
    let null = std::ptr::null_mut();
    // SAFETY: plain window lookups by class and title; every string is NUL-terminated and outlives the call.
    unsafe {
        let progman = FindWindowW(progman.as_ptr(), std::ptr::null());
        let mut view = if progman.is_null() {
            null
        } else {
            FindWindowExW(progman, null, def_view.as_ptr(), std::ptr::null())
        };
        if view.is_null() {
            let mut worker = FindWindowExW(null, null, worker_w.as_ptr(), std::ptr::null());
            while !worker.is_null() {
                view = FindWindowExW(worker, null, def_view.as_ptr(), std::ptr::null());
                if !view.is_null() {
                    break;
                }
                worker = FindWindowExW(null, worker, worker_w.as_ptr(), std::ptr::null());
            }
        }
        if view.is_null() {
            return None;
        }
        let icons = FindWindowExW(view, null, list_view.as_ptr(), folder_view.as_ptr());
        (!icons.is_null()).then_some(icons)
    }
}

/// `AreDesktopIconsVisible`.
pub(crate) fn visible() -> bool {
    // SAFETY: `IsWindowVisible` only reads the state of the window found.
    list_view().is_some_and(|h| unsafe { IsWindowVisible(h) } != 0)
}

/// `SetDesktopIconsVisibility`: whether there was a desktop to show or hide.
pub(crate) fn set_visible(show: bool) -> bool {
    let Some(h) = list_view() else { return false };
    // SAFETY: shows or hides the desktop's list view, as the user's "Show desktop icons" does.
    unsafe { ShowWindow(h, if show { SW_SHOW } else { SW_HIDE }) };
    true
}

#[cfg(test)]
mod tests {
    /// Needs Explorer's desktop, which a build machine may not have: `cargo test -- --ignored` on a desktop.
    #[test]
    #[ignore]
    fn finds_the_desktop_icons() {
        assert!(super::list_view().is_some(), "no desktop list view");
    }
}
