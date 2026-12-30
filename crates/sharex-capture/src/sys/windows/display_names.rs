//! The monitors' friendly names (`Screen.DisplayName`, "DELL U2720Q"), from the display configuration: each active
//! path's source GDI device name (`\\.\DISPLAY2`) with its target's `monitorFriendlyDeviceName`.

use super::from_wide;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};

/// `(GDI device name, friendly name)` for each active monitor that reports a friendly name; empty when the display
/// configuration can't be read.
pub(crate) fn monitor_display_names() -> Vec<(String, String)> {
    let mut names = Vec::new();
    for path in &active_paths() {
        let Some(gdi_name) = source_gdi_name(path) else {
            continue;
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != 0 {
            continue;
        }
        let friendly = from_wide(&target.monitorFriendlyDeviceName);
        if !friendly.is_empty() {
            names.push((gdi_name, friendly));
        }
    }
    names
}

/// The display configuration's active paths; empty when it can't be read.
pub(crate) fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    let (mut paths_n, mut modes_n) = (0u32, 0u32);
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_n, &mut modes_n) }.0
        != 0
    {
        return Vec::new();
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); paths_n as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); modes_n as usize];
    if unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths_n,
            paths.as_mut_ptr(),
            &mut modes_n,
            modes.as_mut_ptr(),
            None,
        )
    }
    .0 != 0
    {
        return Vec::new();
    }
    paths.truncate(paths_n as usize);
    paths
}

/// The GDI device name (`\\.\DISPLAY2`) of `path`'s source, or none when it can't be read.
pub(crate) fn source_gdi_name(path: &DISPLAYCONFIG_PATH_INFO) -> Option<String> {
    let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        viewGdiDeviceName: [0; 32],
    };
    (unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } == 0)
        .then(|| from_wide(&source.viewGdiDeviceName))
}
