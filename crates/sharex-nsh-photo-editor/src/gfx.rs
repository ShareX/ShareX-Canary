//! The pictures the editor draws (document tiles, thumbnails, label images) as NSH image sources. The GPUI port keeps
//! straight BGRA buffers for its `RenderImage`; NSH takes straight RGBA, so the channels are swapped once here.

use std::sync::Arc;

use nsh_core::element::ImageSrc;

/// An image NSH can draw: its source and its size in pixels.
#[derive(Clone, Debug)]
pub struct RenderImage {
    pub src: ImageSrc,
    pub width: u32,
    pub height: u32,
    ident: Arc<()>,
    bytes: Arc<[u8]>,
}

impl RenderImage {
    /// From a buffer of straight BGRA pixels (the layout the display's tiles and thumbnails are built in).
    pub fn from_bgra(buffer: image::RgbaImage) -> Self {
        let (width, height) = buffer.dimensions();
        let mut data = buffer.into_raw();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Self::from_bytes(width, height, data)
    }

    /// From a buffer of straight RGBA pixels.
    pub fn from_rgba(buffer: image::RgbaImage) -> Self {
        let (width, height) = buffer.dimensions();
        Self::from_bytes(width, height, buffer.into_raw())
    }

    fn from_bytes(width: u32, height: u32, data: Vec<u8>) -> Self {
        let bytes: Arc<[u8]> = data.into();
        RenderImage {
            src: ImageSrc::rgba(width, height, bytes.clone()),
            width,
            height,
            ident: Arc::new(()),
            bytes,
        }
    }
}

impl RenderImage {
    /// Whether both are the same picture (a clone of one another), as `Arc::ptr_eq` told for GPUI's.
    pub fn ptr_eq(&self, other: &RenderImage) -> bool {
        Arc::ptr_eq(&self.ident, &other.ident)
    }
}

impl RenderImage {
    /// The straight RGBA pixels.
    pub fn rgba(&self) -> &[u8] {
        &self.bytes
    }

    /// An identity for comparing pictures (`Arc::as_ptr` of GPUI's).
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.ident) as usize
    }
}
