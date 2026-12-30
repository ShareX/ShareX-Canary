//! The Wayland clipboard's image by MIME type, through the data-control protocol (the one arboard's Wayland backend
//! uses). arboard reads only PNG, and GPUI's reader returns only the text of an offer that has UTF-8 text with a
//! JPEG or WebP and no PNG or file list (#883).

use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};

/// The bytes of the offered image of the best format ([`crate::clipboard::pick_image_mime`]), or `None` when the
/// session isn't Wayland, the compositor lacks the protocol, or the offer has no such image.
pub fn read_image_bytes() -> Option<Vec<u8>> {
    std::env::var_os("WAYLAND_DISPLAY").filter(|d| !d.is_empty())?;
    let offered = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    let mime = crate::clipboard::pick_image_mime(&offered)?;
    let (reader, _) = get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        MimeType::Specific(mime),
    )
    .ok()?;
    // A stream over the cap is rejected, not cut short: a clipboard owner that never stops writing can't fill the memory.
    crate::clipboard_read::read_capped(reader, crate::clipboard_read::MAX_BYTES)
        .filter(|bytes| !bytes.is_empty())
}
