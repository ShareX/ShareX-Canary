//! The desktop wallpaper's file (`WindowsDesktopWallpaperService`): `SPI_GETDESKWALLPAPER`, or the path in the
//! `TranscodedImageCache` registry value when that gives none.

use super::{from_wide, wide};
use std::path::PathBuf;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SystemParametersInfoW};

pub fn desktop_wallpaper() -> Option<PathBuf> {
    let mut buffer = vec![0u16; i16::MAX as usize];
    // SAFETY: the buffer is as long as the size passed.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            buffer.as_mut_ptr().cast(),
            0,
        )
    } != 0;
    if ok {
        let path = from_wide(&buffer);
        if !path.trim().is_empty() {
            let path = PathBuf::from(path.trim());
            return path.is_file().then_some(path);
        }
    }
    transcoded_image_cache()
        .and_then(|bytes| path_in_transcoded_cache(&bytes))
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

fn transcoded_image_cache() -> Option<Vec<u8>> {
    let (key, value) = (wide("Control Panel\\Desktop"), wide("TranscodedImageCache"));
    let mut size = 0u32;
    // SAFETY: the first call only asks for the size; the second fills a buffer of that size.
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        ) != 0
        {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

/// The wallpaper path inside `TranscodedImageCache` (`TryExtractWallpaperPathFromTranscodedCache`): UTF-16 text from
/// the first drive (`C:\`) or network (`\\`) path to its terminating zero.
pub(crate) fn path_in_transcoded_cache(bytes: &[u8]) -> Option<String> {
    let text: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let chars: Vec<char> = char::decode_utf16(text)
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .collect();
    let start = (0..chars.len().saturating_sub(2)).find(|&i| {
        (chars[i].is_alphabetic() && chars[i + 1] == ':' && chars[i + 2] == '\\')
            || (chars[i] == '\\' && chars[i + 1] == '\\')
    })?;
    let end = chars[start..]
        .iter()
        .position(|&c| c == '\0')
        .map_or(chars.len(), |n| start + n);
    let path: String = chars[start..end].iter().collect();
    let path = path.trim().to_string();
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::path_in_transcoded_cache;

    #[test]
    fn finds_the_path_in_the_cache() {
        let mut bytes = vec![0x7a, 0xc3, 0x01, 0x00, 0x10, 0x00, 0x00, 0x00];
        for c in "C:\\Users\\u\\wall.jpg\0junk".encode_utf16() {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        assert_eq!(
            path_in_transcoded_cache(&bytes).as_deref(),
            Some("C:\\Users\\u\\wall.jpg")
        );
        assert_eq!(path_in_transcoded_cache(&[1, 0, 2, 0]), None);
    }
}
