//! Compatibility adapter for sessions created by the application.
use image::RgbaImage;
use nsh_core::element::ImageSrc;
use sharex_photo_editor::{LayerId, blend::LayerBlendMode, compositor, document::PhotoDocument, layer_ops, vector::FillType};
use sharex_theme::Rgba8;
use tiny_skia::PathBuilder;
/// Active interactive painting tool in the Photo Editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoTool {
    Brush,
    Eraser,
}

/// Active Photo Editor session owning a layered `sharex_photo_editor::PhotoDocument`.
pub struct PhotoSession {
    pub doc: PhotoDocument,
    pub pixel_mode: bool,
}

impl PhotoSession {
    /// Ask the editor to select the one-pixel pencil when it consumes this session.
    pub fn with_pixel_mode(mut self) -> Self {
        self.pixel_mode = true;
        self
    }
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            pixel_mode: false,
            doc: PhotoDocument::new(width.max(1), height.max(1)),
        }
    }

    pub fn from_rgba(img: &RgbaImage, title: Option<&str>) -> Self {
        let w = img.width().max(1);
        let h = img.height().max(1);
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap_or_else(|| tiny_skia::Pixmap::new(1, 1).expect("1x1 pixmap"));
        for (dst, src) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
            *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
        }
        Self {
            pixel_mode: false,
            doc: sharex_photo_editor::image_io::from_bitmap(pm, title),
        }
    }

    pub fn flatten_rgba(&self) -> RgbaImage {
        let pm = compositor::flatten(&self.doc);
        let w = pm.width();
        let h = pm.height();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for px in pm.pixels() {
            let c = px.demultiply();
            out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        RgbaImage::from_raw(w, h, out).unwrap_or_else(|| RgbaImage::new(w, h))
    }

    pub fn render_src(&self) -> (ImageSrc, u32, u32) {
        let img = self.flatten_rgba();
        let w = img.width();
        let h = img.height();
        (ImageSrc::rgba(w, h, img.into_raw()), w, h)
    }

    pub fn layer_names(&self) -> Vec<(String, bool)> {
        self.doc.all_layers().into_iter().map(|l| (l.name.clone(), l.visible)).collect()
    }

    /// Toggles visibility of the `index`-th layer in `all_layers()`.
    pub fn toggle_layer_visibility(&mut self, index: usize) {
        let id: Option<LayerId> = self.doc.all_layers().get(index).map(|l| l.id());
        if let Some(id) = id
            && let Some(layer) = self.doc.find_layer_mut(id)
        {
            layer.visible = !layer.visible;
        }
    }

    /// Paints a circular brush dab at `(x, y)` onto the active raster layer.
    pub fn paint_dab(&mut self, x: f32, y: f32, radius: f32, color: Rgba8) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| self.doc.all_layers().into_iter().find(|l| l.is_raster()).map(|l| l.id()));
        let Some(layer_id) = target_id else { return };
        if let Some(path) = PathBuilder::from_circle(x, y, radius.max(1.0)) {
            let premul = ((color.a as u32) << 24) | ((color.b as u32) << 16) | ((color.g as u32) << 8) | (color.r as u32);
            layer_ops::composite_path_solid(
                &mut self.doc,
                layer_id,
                Some(&path),
                FillType::Winding,
                true,
                premul,
                1.0,
                LayerBlendMode::Normal,
            );
        }
    }

    /// Fills the entire active raster layer with a solid color.
    pub fn fill_active_layer(&mut self, color: Rgba8) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| self.doc.all_layers().into_iter().find(|l| l.is_raster()).map(|l| l.id()));
        let Some(layer_id) = target_id else { return };
        let w = self.doc.width() as f32;
        let h = self.doc.height() as f32;
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w.max(1.0), h.max(1.0)) {
            let path = PathBuilder::from_rect(rect);
            let premul = ((color.a as u32) << 24) | ((color.b as u32) << 16) | ((color.g as u32) << 8) | (color.r as u32);
            layer_ops::composite_path_solid(
                &mut self.doc,
                layer_id,
                Some(&path),
                FillType::Winding,
                false,
                premul,
                1.0,
                LayerBlendMode::Normal,
            );
        }
    }

    /// Clears the active raster layer to transparent using `layer_ops::erase_masked`.
    pub fn clear_active_layer(&mut self) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| self.doc.all_layers().into_iter().find(|l| l.is_raster()).map(|l| l.id()));
        if let Some(layer_id) = target_id {
            layer_ops::erase_masked(&mut self.doc, layer_id, None, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_session_paints_fills_clears_toggles_visibility_and_flattens() {
        let mut session = PhotoSession::new(320, 180);
        session.doc.new_layer();
        session.fill_active_layer(sharex_theme::DEFAULT_ACCENT);
        session.paint_dab(100.0, 90.0, 12.0, Rgba8::rgb(0xE81123));
        session.clear_active_layer();
        session.toggle_layer_visibility(0);
        let img = session.flatten_rgba();
        assert_eq!(img.dimensions(), (320, 180));
    }

    #[test]
    fn photo_session_from_rgba_preserves_dimensions_and_pixels() {
        let src = RgbaImage::from_pixel(137, 89, image::Rgba([22, 144, 211, 255]));
        let session = PhotoSession::from_rgba(&src, Some("Captured.png"));
        assert_eq!(session.doc.width(), 137);
        assert_eq!(session.doc.height(), 89);
        assert_eq!(session.doc.title, "Captured.png");
        let flat = session.flatten_rgba();
        assert_eq!(flat.dimensions(), (137, 89));
        assert_eq!(flat.get_pixel(10, 10).0, [22, 144, 211, 255]);
    }
}
