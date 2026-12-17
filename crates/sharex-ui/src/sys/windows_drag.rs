//! Dragging files out of a window on Windows, as Avalonia's `DoDragDrop` does it for `DataTransferItem.CreateFile`:
//! OLE's drag loop with a drop source that allows the copy effect (copy or move for the toast), and a data object with the files as
//! `CF_HDROP` and nothing else. There is no drag image: the C# app sets none, so only the cursor shows the drag. It also
//! reads the system's pointer settings: the drag rectangle and what the wheel scrolls per notch.

use crate::file_drag::Effects;
use gpui::{App, Window, WindowId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows::core::{implement, Ref, BOOL, HRESULT};
use windows::Win32::Foundation::{
    GlobalFree, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_NOTIMPL, HGLOBAL,
    OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::System::Com::{
    IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, DATADIR_GET, DVASPECT_CONTENT, FORMATETC,
    STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{DoDragDrop, IDropSource, IDropSource_Impl, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc;

thread_local! {
    /// The window a drag is coming from, until its drag loop returns.
    static SOURCE: Cell<Option<WindowId>> = const { Cell::new(None) };
}

/// The system's drag rectangle in pixels (`SM_CXDRAG`, `SM_CYDRAG`), as Avalonia's `GetTapSize` reads it for a mouse.
pub fn drag_rectangle() -> (f32, f32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG, SM_CYDRAG};
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    (if w > 0 { w as f32 } else { 4.0 }, if h > 0 { h as f32 } else { 4.0 })
}

pub fn file_drag_source() -> Option<WindowId> {
    SOURCE.get()
}

/// Starts the drag loop for `files`. It runs from a task, not inside the pointer event that started it: the loop
/// pumps messages until the drop, and GPUI must be free to handle them, as the drop may land on one of ShareX's own
/// windows. One drag runs at a time: returns false when one is still running. `on_end` runs when the loop returns.
pub fn start_file_drag(window: &Window, cx: &mut App, files: Vec<PathBuf>, effects: Effects, on_end: Box<dyn FnOnce(&mut App)>) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return false };
    if !matches!(handle.as_raw(), RawWindowHandle::Win32(_)) || SOURCE.get().is_some() {
        return false;
    }
    SOURCE.set(Some(window.window_handle().window_id()));
    cx.spawn(async move |cx| {
        if let Err(e) = drag_files(&files, allowed_effects(effects)) {
            log::warn!("cannot drag {} file(s) out: {e}", files.len());
        }
        SOURCE.set(None);
        cx.update(on_end);
    })
    .detach();
    true
}

/// The effects the drop target is offered (`DragDropEffects` as Avalonia passes them to `DoDragDrop`).
fn allowed_effects(effects: Effects) -> DROPEFFECT {
    match effects {
        Effects::Copy => DROPEFFECT_COPY,
        Effects::CopyOrMove => DROPEFFECT_COPY | DROPEFFECT_MOVE,
    }
}

/// Avalonia's `OleDragSource`: the drag goes on while the left button is down, drops when it comes up, and Esc
/// cancels it. Windows shows its own cursors.
#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape_pressed: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape_pressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (keys & MK_LBUTTON).0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// The `CF_HDROP` block for `files`: a `DROPFILES` header (20 bytes: the offset of the list, a point and two flags,
/// the last one saying the names are UTF-16), then each path ending in a nul, then one more nul.
fn hdrop_bytes(files: &[PathBuf]) -> Vec<u8> {
    const HEADER: u32 = 20;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&HEADER.to_le_bytes()); // pFiles
    bytes.extend_from_slice(&[0; 8]); // pt
    bytes.extend_from_slice(&0u32.to_le_bytes()); // fNC
    bytes.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for file in files {
        for unit in file.as_os_str().encode_wide().chain(Some(0)) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

fn global(bytes: &[u8]) -> windows::core::Result<HGLOBAL> {
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let target = GlobalLock(handle) as *mut u8;
        if target.is_null() {
            let _ = GlobalFree(Some(handle));
            return Err(windows::core::Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let _ = GlobalUnlock(handle);
        Ok(handle)
    }
}

/// The one format the data object offers.
fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Avalonia's `DataObject` with one file item: it gives the files as `CF_HDROP` and keeps nothing a drop target
/// tries to set on it.
#[implement(IDataObject)]
struct FileData {
    hdrop: Vec<u8>,
}

impl FileData {
    fn offers(format: *const FORMATETC) -> bool {
        let Some(f) = (unsafe { format.as_ref() }) else { return false };
        f.cfFormat == CF_HDROP.0 && f.dwAspect == DVASPECT_CONTENT.0 && f.tymed & TYMED_HGLOBAL.0 as u32 != 0
    }
}

impl IDataObject_Impl for FileData_Impl {
    fn GetData(&self, format: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if !FileData::offers(format) {
            return Err(DV_E_FORMATETC.into());
        }
        // A new copy each time: the receiver frees it (`ReleaseStgMedium`).
        let handle = global(&self.hdrop)?;
        Ok(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: handle }, pUnkForRelease: ManuallyDrop::new(None) })
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, format: *const FORMATETC) -> HRESULT {
        if FileData::offers(format) { S_OK } else { DV_E_FORMATETC }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        // The caller's structure may be uninitialized, so it is written through the pointer, not read.
        if !out.is_null() {
            unsafe { std::ptr::addr_of_mut!((*out).ptd).write(std::ptr::null_mut()) };
        }
        E_NOTIMPL
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        unsafe { SHCreateStdEnumFmtEtc(&[hdrop_format()]) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

fn drag_files(files: &[PathBuf], allowed: DROPEFFECT) -> windows::core::Result<()> {
    let data: IDataObject = FileData { hdrop: hdrop_bytes(files) }.into();
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT::default();
    let result = unsafe { DoDragDrop(&data, &source, allowed, &mut effect) };
    log::debug!("dragged {} file(s) out, allowed {:#x}: {result:?}, effect {:#x}", files.len(), allowed.0, effect.0);
    result.ok()
}

/// The lines and characters GPUI scrolls per wheel notch (vertical, and Shift or horizontal), as it reads them; 3 when
/// a setting can't be read.
pub(crate) fn wheel_amounts() -> (f32, f32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES};
    let setting = |action: u32| {
        let mut value: u32 = 0;
        // SAFETY: both actions write one u32 into `value`.
        let ok = unsafe { SystemParametersInfoW(action, 0, &mut value as *mut u32 as *mut _, 0) } != 0;
        if ok { value as f32 } else { 3.0 }
    };
    (setting(SPI_GETWHEELSCROLLLINES), setting(SPI_GETWHEELSCROLLCHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdrop_lists_wide_paths_after_the_header() {
        let bytes = hdrop_bytes(&[PathBuf::from(r"C:\a\one.png"), PathBuf::from(r"D:\b\two.txt")]);
        assert_eq!(&bytes[0..4], &20u32.to_le_bytes(), "the list starts after the 20-byte header");
        assert_eq!(&bytes[16..20], &1u32.to_le_bytes(), "the names are UTF-16");
        let units: Vec<u16> = bytes[20..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(text, "C:\\a\\one.png\0D:\\b\\two.txt\0\0");
        assert_eq!(std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>(), 20);
    }

    #[test]
    fn effects_are_ole_drop_effects() {
        assert_eq!(allowed_effects(Effects::Copy), DROPEFFECT(1));
        assert_eq!(allowed_effects(Effects::CopyOrMove), DROPEFFECT(3), "copy and move, as the toast offers them");
    }
}
