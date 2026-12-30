//! Reusable layered annotation renderer for the Image Editor and Region Capture canvases.
//!
//! Mirrors `ShareX-GPUI`'s `annotation_layers.rs` and `annotation_canvas.rs` using NSH's
//! `Painter::draw_image_src` and `Painter::draw_image_part_src` (no NSH fork patches required).
//!
//! - At rest, all annotations collapse into one cached `below` layer over the cached `base`
//!   image (`ImageSrc` keyed by `ImageKey`, uploaded once).
//! - While an annotation is dragged, resized, or a text is typed, `below` and `above` stay frozen
//!   (0 CPU redraw, 0 GPU re-upload) and only the active annotation's tight bounding box is drawn.
//! - Non-effect annotations that are only translated move their cached layer without re-rasterizing.
//! - Rectangular Blur, Pixelate, Highlight, and Spotlight holes use bounded, deduplicated
//!   whole-image `EffectTextures` prepared on a background thread and sampled via
//!   `Painter::draw_image_part_src`. Stale completions from a replaced image are discarded.

use image::RgbaImage;
use nsh_core::element::{ImageSrc, Painter};
use nsh_core::geometry::{Bounds, Points, ScaledPixels, bounds, point, px, size};
use sharex_annotate::{Annotation, Editor, EditorTool, Kind, Point as ImagePoint, Rect, Rgba8};
use sharex_nsh_ui::Rgba8Ext;
use sharex_render::{EffectKey, ImageKey, Renderer, View};
use std::sync::Arc;
use uuid::Uuid;

/// Maximum number of whole-image effect textures retained in memory.
pub const MAX_EFFECT_TEXTURES: usize = 3;

/// Whole-pixel rectangle inside a raster pixmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Premultiplied RGBA8 pixel layer ready for direct `wgpu::Queue::write_texture` upload
/// without demultiplying on the CPU (SCIP001).
#[derive(Clone, Debug)]
pub struct PremulLayer {
    pub rect: PixelRect,
    /// Placement in target raster pixels (updated when translated without re-rasterizing).
    pub target_rect: Rect,
    /// Tightly packed premultiplied RGBA8 bytes (`rect.width * rect.height * 4`).
    pub pixels: Arc<[u8]>,
}

/// Tight bounding box of pixels with non-zero alpha inside `pixmap`.
pub fn content_rect(pixmap: &tiny_skia::Pixmap) -> Option<PixelRect> {
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    let data = pixmap.data();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    let mut found = false;
    for y in 0..h {
        let row = &data[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            if row[x * 4 + 3] != 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    found.then(|| PixelRect {
        x: min_x as u32,
        y: min_y as u32,
        width: (max_x - min_x + 1) as u32,
        height: (max_y - min_y + 1) as u32,
    })
}

/// Extracts tightly packed premultiplied RGBA8 bytes from `rect` inside `pixmap` with zero
/// demultiplication, ready for direct `wgpu::Queue::write_texture` upload.
pub fn pixmap_region_premul(pixmap: &tiny_skia::Pixmap, rect: PixelRect) -> Arc<[u8]> {
    let pw = pixmap.width() as usize;
    let ph = pixmap.height() as usize;
    let x0 = (rect.x as usize).min(pw);
    let y0 = (rect.y as usize).min(ph);
    let rw = (rect.width as usize).min(pw - x0);
    let rh = (rect.height as usize).min(ph - y0);
    let row_bytes = rw * 4;
    let total = row_bytes * rh;
    if total == 0 {
        return Arc::from([]);
    }
    let src = pixmap.data();
    if x0 == 0 && y0 == 0 && rw == pw && rh == ph {
        return Arc::from(src);
    }
    let mut out = Vec::with_capacity(total);
    for dy in 0..rh {
        let start = (y0 + dy) * pw * 4 + x0 * 4;
        out.extend_from_slice(&src[start..start + row_bytes]);
    }
    Arc::from(out)
}

/// Extracts straight (unpremultiplied) RGBA bytes from `rect` inside a premultiplied `pixmap`.
pub fn pixmap_region_rgba(pixmap: &tiny_skia::Pixmap, rect: PixelRect) -> Vec<u8> {
    let pw = pixmap.width() as usize;
    let pixels = pixmap.pixels();
    let rw = rect.width as usize;
    let rh = rect.height as usize;
    let mut out = vec![0u8; rw * rh * 4];
    for dy in 0..rh {
        let sy = rect.y as usize + dy;
        let src_row = &pixels[sy * pw + rect.x as usize..sy * pw + rect.x as usize + rw];
        let dst_row = &mut out[dy * rw * 4..(dy + 1) * rw * 4];
        for (dst, src) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row) {
            let c = src.demultiply();
            *dst = [c.red(), c.green(), c.blue(), c.alpha()];
        }
    }
    out
}

/// Converts `rect` inside `pixmap` into an NSH `ImageSrc` and returns its straight RGBA bytes too.
fn pixmap_region_src(pixmap: &tiny_skia::Pixmap, rect: PixelRect) -> ImageSrc {
    let rgba = pixmap_region_rgba(pixmap, rect);
    ImageSrc::rgba(rect.width, rect.height, rgba)
}

/// Target coordinate mapping for rasterizing and painting annotation layers.
#[derive(Clone, Copy, Debug)]
pub struct LayerTarget {
    /// Target raster width in pixels.
    pub width: u32,
    /// Target raster height in pixels.
    pub height: u32,
    /// Transform mapping image pixels to target raster pixels.
    pub view: View,
    /// Where target pixel `(0, 0)` lands in canvas painter points.
    pub origin: (f32, f32),
    /// Target raster pixels per canvas painter point.
    pub scale: f32,
}

impl LayerTarget {
    /// Image-space 1:1 raster target displayed at `zoom` points per image pixel.
    pub fn for_image(width: u32, height: u32, zoom: f32) -> Self {
        let z = zoom.max(0.001);
        Self {
            width,
            height,
            view: View::identity(),
            origin: (0.0, 0.0),
            scale: 1.0 / z,
        }
    }

    /// Viewport-clipped raster target sized strictly to `viewport_px` device pixels.
    ///
    /// Image pixel `(ix, iy)` maps to viewport device pixel
    /// `(image_origin_px.0 + ix * zoom_px, image_origin_px.1 + iy * zoom_px)`.
    pub fn for_viewport(
        viewport_px: (u32, u32),
        image_origin_px: (f32, f32),
        zoom_px: f32,
        dpi_scale: f32,
    ) -> Self {
        let z = zoom_px.max(0.001);
        let s = dpi_scale.max(0.001);
        Self {
            width: viewport_px.0.max(1),
            height: viewport_px.1.max(1),
            view: View {
                transform: tiny_skia::Transform::from_row(
                    z,
                    0.0,
                    0.0,
                    z,
                    image_origin_px.0,
                    image_origin_px.1,
                ),
                scale: z,
            },
            origin: (0.0, 0.0),
            scale: s,
        }
    }

    /// Maps a target pixel rectangle to canvas painter `Bounds<Points>`.
    pub fn dest_bounds(&self, r: PixelRect) -> Bounds<Points> {
        let inv = 1.0 / self.scale.max(0.001);
        bounds(
            point(
                px(self.origin.0 + r.x as f32 * inv),
                px(self.origin.1 + r.y as f32 * inv),
            ),
            size(px(r.width as f32 * inv), px(r.height as f32 * inv)),
        )
    }

    /// Maps a target-raster-pixel `Rect` to canvas painter `Bounds<Points>`.
    pub fn target_rect_to_dest(&self, r: Rect) -> Bounds<Points> {
        let inv = 1.0 / self.scale.max(0.001);
        bounds(
            point(
                px(self.origin.0 + r.left * inv),
                px(self.origin.1 + r.top * inv),
            ),
            size(px(r.width().max(0.0) * inv), px(r.height().max(0.0) * inv)),
        )
    }

    /// Maps an image-space `Rect` to canvas painter `Bounds<Points>`.
    pub fn image_rect_to_dest(&self, r: Rect) -> Bounds<Points> {
        let t = self.view.transform;
        let inv = 1.0 / self.scale.max(0.001);
        let x0 = r.left * t.sx + t.tx;
        let y0 = r.top * t.sy + t.ty;
        let x1 = r.right * t.sx + t.tx;
        let y1 = r.bottom * t.sy + t.ty;
        bounds(
            point(px(self.origin.0 + x0 * inv), px(self.origin.1 + y0 * inv)),
            size(px((x1 - x0) * inv), px((y1 - y0) * inv)),
        )
    }
}

/// One cached rasterized layer with its destination rectangle in target raster pixels and points.
#[derive(Clone)]
pub struct Layer {
    pub src: ImageSrc,
    pub rect: PixelRect,
    /// Placement in target raster pixels (updated when translated without re-rasterizing).
    pub target_rect: Rect,
    pub dest: Bounds<Points>,
}

/// A whole-image effect copy prepared on a background thread.
struct PendingTexture {
    key: (ImageKey, EffectKey),
    source: Arc<tiny_skia::Pixmap>,
    job: std::thread::JoinHandle<(Arc<tiny_skia::Pixmap>, ImageSrc)>,
}

fn make_effect_texture(
    source: &tiny_skia::Pixmap,
    key: EffectKey,
    blurred: Option<&tiny_skia::Pixmap>,
) -> (Arc<tiny_skia::Pixmap>, ImageSrc) {
    let copy = sharex_render::effect_copy(source, key, blurred);
    let (w, h) = (copy.width(), copy.height());
    let rgba = pixmap_region_rgba(
        &copy,
        PixelRect {
            x: 0,
            y: 0,
            width: w,
            height: h,
        },
    );
    let src = ImageSrc::rgba(w, h, rgba);
    (Arc::new(copy), src)
}

/// Bounded, deduplicated cache of whole-image effect textures keyed by `(ImageKey, EffectKey)`.
#[derive(Default)]
pub struct EffectTextures {
    entries: Vec<((ImageKey, EffectKey), ImageSrc)>,
    pending: Vec<PendingTexture>,
    /// Number of completed textures discarded because the source image changed in flight.
    pub discarded_stale: u64,
    /// Number of textures inserted into the cache.
    pub prepared_count: u64,
    blocking: bool,
}

impl EffectTextures {
    /// Forces synchronous texture creation (for deterministic tests).
    pub fn set_blocking_for_tests(&mut self, blocking: bool) {
        self.blocking = blocking;
    }

    fn key(editor: &Editor, key: EffectKey) -> (ImageKey, EffectKey) {
        (ImageKey::of(&editor.document.image), key)
    }

    /// True if any background effect texture jobs are still running or awaiting collection.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Number of textures currently cached (at most `MAX_EFFECT_TEXTURES`).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Starts making the copy and texture for `key` off the UI thread, unless ready or pending.
    /// Returns `true` if a new background job was started.
    pub fn prepare(&mut self, renderer: &mut Renderer, editor: &Editor, key: EffectKey) -> bool {
        let k = Self::key(editor, key);
        if self.entries.iter().any(|(e, _)| *e == k) || self.pending.iter().any(|p| p.key == k) {
            return false;
        }
        let source = renderer.source(&editor.document.image);
        let blurred = match key {
            EffectKey::SpotlightOutside { blur, .. } if blur > 0 => {
                renderer.cached_spotlight_blur(blur)
            }
            _ => None,
        };
        if self.blocking {
            let (copy, src) = make_effect_texture(&source, key, blurred.as_deref());
            renderer.add_effect_copy(&source, key, copy);
            self.insert(k, src);
            return false;
        }
        let image = source.clone();
        let job = std::thread::Builder::new()
            .name("effect-texture".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || make_effect_texture(&image, key, blurred.as_deref()));
        if let Ok(job) = job {
            self.pending.push(PendingTexture {
                key: k,
                source,
                job,
            });
            return true;
        }
        false
    }

    /// Collects completed background textures, handing valid ones to `renderer` and discarding
    /// stale ones whose `ImageKey` no longer matches `editor.document.image`.
    /// Returns `true` if at least one matching texture became ready.
    pub fn collect(&mut self, renderer: &mut Renderer, editor: &Editor) -> bool {
        let image = ImageKey::of(&editor.document.image);
        let (done, pending): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| p.job.is_finished());
        self.pending = pending;
        let mut newly_ready = false;
        for p in done {
            let Ok((copy, src)) = p.job.join() else {
                continue;
            };
            if p.key.0 == image {
                renderer.add_effect_copy(&p.source, p.key.1, copy);
                self.insert(p.key, src);
                newly_ready = true;
            } else {
                self.discarded_stale += 1;
            }
        }
        newly_ready
    }

    /// Waits for all pending background jobs to finish (used by deterministic tests).
    pub fn finish_pending(&mut self) {
        while self.pending.iter().any(|p| !p.job.is_finished()) {
            std::thread::yield_now();
        }
    }

    /// Returns the cached texture for `key`, promoting it to MRU.
    pub fn ready(&mut self, editor: &Editor, key: EffectKey) -> Option<ImageSrc> {
        let k = Self::key(editor, key);
        let i = self.entries.iter().position(|(e, _)| *e == k)?;
        let entry = self.entries.remove(i);
        let src = entry.1.clone();
        self.entries.push(entry);
        Some(src)
    }

    fn insert(&mut self, key: (ImageKey, EffectKey), src: ImageSrc) {
        if let Some(i) = self.entries.iter().position(|(e, _)| *e == key) {
            self.entries.remove(i);
        } else if self.entries.len() >= MAX_EFFECT_TEXTURES {
            self.entries.remove(0);
        }
        self.entries.push((key, src));
        self.prepared_count += 1;
    }

    /// Clears all cached textures (pending jobs will be discarded on collect if image changed).
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// GPU-sampled paint state for the active effect annotation or spotlight set.
#[derive(Clone)]
enum GpuPaint {
    Effect {
        src: ImageSrc,
        clip: Rect,
    },
    Spotlight {
        src: ImageSrc,
        holes: Vec<Rect>,
        patches: Vec<SpotlightPatch>,
    },
}

/// CPU-rendered patch for an ellipse or rotated spotlight that cannot be represented as a plain
/// rectangular hole cut out of the darkened spotlight texture.
#[derive(Clone)]
struct SpotlightPatch {
    image_rect: Rect,
    layer: Option<Layer>,
}

#[derive(Clone, PartialEq)]
struct PatchKey {
    area: [u32; 4],
    transform: [u32; 6],
    image: ImageKey,
    spots: Vec<Annotation>,
}

enum Plan {
    Effect {
        key: EffectKey,
        clip: Rect,
    },
    Spotlight {
        key: EffectKey,
        holes: Vec<Rect>,
        patches: Vec<Rect>,
    },
}

#[derive(Clone, PartialEq)]
struct StaticKey {
    id: Uuid,
    edits: u64,
    image: ImageKey,
    editing: Option<Uuid>,
    transform: [u32; 6],
    size: (u32, u32),
}

fn static_key(editor: &Editor, id: Uuid, target: &LayerTarget) -> StaticKey {
    let t = target.view.transform;
    StaticKey {
        id,
        edits: editor.edit_count(),
        image: ImageKey::of(&editor.document.image),
        editing: editor.editing_text(),
        transform: [t.sx, t.kx, t.ky, t.sy, t.tx, t.ty].map(f32::to_bits),
        size: (target.width, target.height),
    }
}

struct RestSource {
    annotations: Vec<Annotation>,
    image: ImageKey,
    editing: Option<Uuid>,
    linear: [u32; 5],
    origin: (f32, f32),
    target_rect: Rect,
    dest: Bounds<Points>,
}

fn linear_key(target: &LayerTarget) -> [u32; 5] {
    let t = target.view.transform;
    [t.sx, t.kx, t.ky, t.sy, target.scale].map(f32::to_bits)
}

fn effective_origin(target: &LayerTarget) -> (f32, f32) {
    let t = target.view.transform;
    (
        target.origin.0 * target.scale + t.tx,
        target.origin.1 * target.scale + t.ty,
    )
}

struct ActiveSource {
    annotation: Annotation,
    key: StaticKey,
    target_rect: Rect,
    dest: Bounds<Points>,
}

/// Metrics recorded by `AnnotationLayers` for performance verification and unit tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerStats {
    pub base_uploads: u64,
    pub below_renders: u64,
    pub above_renders: u64,
    pub active_renders: u64,
    pub active_moves: u64,
    pub active_uploads: u64,
}

/// Reusable layered annotation cache for a single canvas view.
#[derive(Default)]
pub struct AnnotationLayers {
    base: Option<(ImageKey, ImageSrc, u32, u32)>,
    below: Option<Layer>,
    active: Option<Layer>,
    above: Option<Layer>,
    below_premul: Option<PremulLayer>,
    active_premul: Option<PremulLayer>,
    above_premul: Option<PremulLayer>,
    /// Monotonic generation counters bumped when the corresponding premultiplied layer's pixels
    /// change (re-rendered or cleared), NOT on translation-only fast-path moves.
    pub below_gen: u64,
    pub active_gen: u64,
    pub above_gen: u64,
    last_premul_only: bool,
    gpu: Option<GpuPaint>,
    static_key: Option<StaticKey>,
    active_source: Option<ActiveSource>,
    rest_source: Option<RestSource>,
    patches: Vec<(PatchKey, SpotlightPatch)>,
    pub stats: LayerStats,
}

/// Snapshot of premultiplied annotation layers for direct GPU upload (no CPU demultiply).
#[derive(Clone, Default)]
pub struct PremulLayersFrame {
    pub below: Option<PremulLayer>,
    pub active: Option<PremulLayer>,
    pub above: Option<PremulLayer>,
}

fn rotated_bounds(rect: Rect, degrees: f32) -> Rect {
    if degrees == 0.0 {
        return rect;
    }
    let c = rect.center();
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (hw, hh) = (rect.width() / 2.0, rect.height() / 2.0);
    let ex = (hw * cos).abs() + (hh * sin).abs();
    let ey = (hw * sin).abs() + (hh * cos).abs();
    Rect::new(c.x - ex, c.y - ey, c.x + ex, c.y + ey)
}

fn clamp_rect_to_image(r: Rect, img_w: u32, img_h: u32) -> Option<PixelRect> {
    let x0 = r.left.floor().max(0.0).min(img_w as f32) as u32;
    let y0 = r.top.floor().max(0.0).min(img_h as f32) as u32;
    let x1 = r.right.ceil().max(0.0).min(img_w as f32) as u32;
    let y1 = r.bottom.ceil().max(0.0).min(img_h as f32) as u32;
    (x1 > x0 && y1 > y0).then_some(PixelRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Tight clipped image-pixel source bounds read by an active Blur, Pixelate, Magnify, or Spotlight
/// annotation plus filter radius padding (modeled on `omasnap`'s `spotlightSampleBounds`).
///
/// Returns `None` if `id` is missing, is not one of those effect kinds, or clips empty against
/// the document image dimensions.
pub fn effect_sample_bounds(editor: &Editor, id: Uuid) -> Option<PixelRect> {
    let a = editor.document.find(id)?;
    let (img_w, img_h) = (editor.document.width(), editor.document.height());
    let rect = a.rect();
    match a.kind {
        Kind::Blur { amount, .. } => {
            let reach = sharex_render::effects::blur_reach(amount.max(0.0)) as f32;
            let area = rotated_bounds(rect, a.rotation).inflate(reach, reach);
            clamp_rect_to_image(area, img_w, img_h)
        }
        Kind::Pixelate { amount, .. } => {
            let int_r = rotated_bounds(rect, a.rotation).round_out();
            let pb = sharex_render::effects::pixelate_bounds(int_r, amount);
            let area = Rect::from_xywh(pb.x as f32, pb.y as f32, pb.width as f32, pb.height as f32);
            clamp_rect_to_image(area, img_w, img_h)
        }
        Kind::Magnify { zoom, .. } => {
            let z = zoom.max(1.0);
            let rb = rotated_bounds(rect, a.rotation);
            let c = rb.center();
            let hw = (rb.width() * 0.5) / z + 2.0;
            let hh = (rb.height() * 0.5) / z + 2.0;
            clamp_rect_to_image(
                Rect::new(c.x - hw, c.y - hh, c.x + hw, c.y + hh),
                img_w,
                img_h,
            )
        }
        Kind::Spotlight { blur, .. } => {
            let reach = sharex_render::effects::blur_reach(blur.max(0.0)) as f32;
            let area = rotated_bounds(rect, a.rotation).inflate(reach, reach);
            clamp_rect_to_image(area, img_w, img_h)
        }
        _ => None,
    }
}

/// Image area that `annotations` can paint (including strokes, shadows, tails, and rotation).
pub fn layer_area(editor: &Editor, annotations: &[&Annotation]) -> Option<Rect> {
    let image_rect = editor.document.image_rect();
    annotations
        .iter()
        .map(|a| {
            if matches!(a.kind, Kind::Spotlight { .. }) {
                return image_rect;
            }
            let b = editor.bounds_of(a);
            let pad = a.stroke_width * 3.0
                + a.shadow.map_or(0.0, |s| {
                    s.blur_radius * 3.0 + s.offset_x.abs().max(s.offset_y.abs())
                })
                + 4.0;
            let r = b.inflate(pad, pad);
            let mut r = if a.rotation != 0.0 {
                let d = (r.width().powi(2) + r.height().powi(2)).sqrt() / 2.0;
                let c = r.center();
                Rect::new(c.x - d, c.y - d, c.x + d, c.y + d)
            } else {
                r
            };
            let tail = match &a.kind {
                Kind::Step {
                    tail: Some(t),
                    tail_enabled: true,
                    ..
                } => Some(*t),
                Kind::SpeechBalloon {
                    tail_enabled: true, ..
                } => Some(a.balloon_world_tail()),
                _ => None,
            };
            if let Some(t) = tail {
                r = r.union(&Rect::from_points(t, t).inflate(pad, pad));
            }
            r
        })
        .reduce(|a, b| a.union(&b))
}

/// Target pixel bounding box `[left, top, right, bottom]` before clipping to the target.
pub fn layer_device_area(
    editor: &Editor,
    annotations: &[&Annotation],
    view: View,
) -> Option<[f32; 4]> {
    let area = layer_area(editor, annotations)?;
    let t = view.transform;
    Some([
        (area.left * t.sx + t.tx).floor(),
        (area.top * t.sy + t.ty).floor(),
        (area.right * t.sx + t.tx).ceil(),
        (area.bottom * t.sy + t.ty).ceil(),
    ])
}

fn render_annotations_with_mode(
    renderer: &mut Renderer,
    editor: &Editor,
    annotations: &[&Annotation],
    bounds_wh: (u32, u32),
    view: View,
    area: [f32; 4],
    premul_only: bool,
) -> Option<(Option<ImageSrc>, PremulLayer)> {
    let (width, height) = bounds_wh;
    let [x0, y0, x1, y1] = area;
    let x0 = x0.max(0.0);
    let y0 = y0.max(0.0);
    let x1 = x1.min(width as f32);
    let y1 = y1.min(height as f32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let rw = (x1 - x0) as u32;
    let rh = (y1 - y0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(rw, rh)?;
    let sub_view = View {
        transform: view.transform.post_translate(-x0, -y0),
        scale: view.scale,
    };
    renderer.draw(
        &mut pixmap,
        &editor.document,
        annotations.iter().copied(),
        sub_view,
        &|a| editor.step_radius(a),
    );
    let r = content_rect(&pixmap)?;
    let pixels = pixmap_region_premul(&pixmap, r);
    let src = (!premul_only).then(|| pixmap_region_src(&pixmap, r));
    let rect = PixelRect {
        x: r.x + x0 as u32,
        y: r.y + y0 as u32,
        width: r.width,
        height: r.height,
    };
    let target_rect = Rect::from_xywh(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    );
    Some((
        src,
        PremulLayer {
            rect,
            target_rect,
            pixels,
        },
    ))
}

fn render_annotations_in(
    renderer: &mut Renderer,
    editor: &Editor,
    annotations: &[&Annotation],
    width: u32,
    height: u32,
    view: View,
    area: [f32; 4],
) -> Option<(ImageSrc, PixelRect)> {
    let (src, premul) = render_annotations_with_mode(
        renderer,
        editor,
        annotations,
        (width, height),
        view,
        area,
        false,
    )?;
    Some((src?, premul.rect))
}

fn movable(a: &Annotation) -> bool {
    !matches!(
        a.kind,
        Kind::Blur { .. }
            | Kind::Pixelate { .. }
            | Kind::Highlight
            | Kind::Magnify { .. }
            | Kind::Spotlight { .. }
    )
}

fn moved_by(before: &Annotation, now: &Annotation) -> Option<ImagePoint> {
    let d = ImagePoint::new(now.start.x - before.start.x, now.start.y - before.start.y);
    let snapped = |a: &Annotation| {
        let mut a = a.clone();
        a.transform_points(|p| ImagePoint::new((p.x * 64.0).round(), (p.y * 64.0).round()));
        if let Some(c) = a.curve_mut().filter(|c| !c.activated) {
            c.point = ImagePoint::default();
        }
        a
    };
    let mut moved = before.clone();
    moved.translate(d.x, d.y);
    (snapped(&moved) == snapped(now)).then_some(d)
}

#[derive(Clone, Copy)]
enum Part {
    All,
    Below(Uuid),
    Only(Uuid),
    Above(Uuid),
}

fn is_spotlight(a: &Annotation) -> bool {
    matches!(a.kind, Kind::Spotlight { .. })
}

fn part_of(editor: &Editor, part: Part) -> Vec<&Annotation> {
    let all = &editor.document.annotations;
    let (Part::Below(id) | Part::Only(id) | Part::Above(id)) = part else {
        return all.iter().collect();
    };
    let Some(index) = all.iter().position(|a| a.id == id) else {
        return Vec::new();
    };
    let spotlight = is_spotlight(&all[index]);
    all.iter()
        .enumerate()
        .filter(|(i, a)| match (part, spotlight) {
            (Part::Below(_), true) => false,
            (Part::Only(_), true) => is_spotlight(a),
            (Part::Above(_), true) => !is_spotlight(a),
            (Part::Below(_), false) => is_spotlight(a) || *i < index,
            (Part::Only(_), false) => *i == index,
            (Part::Above(_), false) => !is_spotlight(a) && *i > index,
            (Part::All, _) => true,
        })
        .map(|(_, a)| a)
        .collect()
}

fn effect_key(editor: &Editor, id: Uuid) -> Option<EffectKey> {
    let a = editor.document.find(id)?;
    if !is_spotlight(a) {
        return EffectKey::of(a);
    }
    let (mut blur, mut darken) = (0.0f32, 0u8);
    for s in &editor.document.annotations {
        if let Kind::Spotlight {
            darken_opacity,
            blur: b,
            ..
        } = s.kind
        {
            blur = blur.max(b);
            darken = darken.max(darken_opacity);
        }
    }
    Some(EffectKey::SpotlightOutside {
        blur: (blur.max(0.0) * 100.0) as u32,
        darken,
    })
}

fn spotlight_box(s: &Annotation) -> Rect {
    let r = s.rect();
    if s.rotation == 0.0 {
        return r;
    }
    let (c, d) = (
        r.center(),
        (r.width().powi(2) + r.height().powi(2)).sqrt() / 2.0,
    );
    Rect::new(c.x - d, c.y - d, c.x + d, c.y + d)
}

fn target_box(r: Rect, target: &LayerTarget) -> Option<[u32; 4]> {
    let t = target.view.transform;
    let x0 = ((r.left * t.sx + t.tx).floor() - 1.0).max(0.0);
    let y0 = ((r.top * t.sy + t.ty).floor() - 1.0).max(0.0);
    let x1 = ((r.right * t.sx + t.tx).ceil() + 1.0).min(target.width as f32);
    let y1 = ((r.bottom * t.sy + t.ty).ceil() + 1.0).min(target.height as f32);
    (x1 > x0 && y1 > y0).then(|| [x0, y0, x1, y1].map(|v| v as u32))
}

fn gpu_plan(editor: &Editor, id: Uuid) -> Option<Plan> {
    let a = editor.document.find(id)?;
    if is_spotlight(a) {
        let (mut holes, mut patches) = (Vec::new(), Vec::new());
        for s in editor
            .document
            .annotations
            .iter()
            .filter(|a| is_spotlight(a))
        {
            let Kind::Spotlight { ellipse, .. } = s.kind else {
                continue;
            };
            if ellipse || s.rotation != 0.0 {
                patches.push(spotlight_box(s));
            } else {
                holes.push(s.rect());
            }
        }
        return Some(Plan::Spotlight {
            key: effect_key(editor, id)?,
            holes,
            patches,
        });
    }
    let ellipse = matches!(
        a.kind,
        Kind::Blur { ellipse: true, .. } | Kind::Pixelate { ellipse: true, .. }
    );
    if ellipse || a.rotation != 0.0 {
        return None;
    }
    Some(Plan::Effect {
        key: EffectKey::of(a)?,
        clip: a.rect(),
    })
}

impl AnnotationLayers {
    /// Cached base `ImageSrc` matching `editor.document.image` (created once per `ImageKey`).
    pub fn ensure_base(&mut self, image: &Arc<RgbaImage>) -> &ImageSrc {
        let key = ImageKey::of(image);
        let matches = self.base.as_ref().is_some_and(|(k, _, _, _)| *k == key);
        if !matches {
            let (w, h) = (image.width(), image.height());
            let src = ImageSrc::rgba(w, h, image.as_raw().clone());
            self.base = Some((key, src, w, h));
            self.stats.base_uploads += 1;
        }
        &self.base.as_ref().expect("base set").1
    }

    /// Returns the cached base `ImageSrc`, if present.
    pub fn base_src(&self) -> Option<&ImageSrc> {
        self.base.as_ref().map(|(_, s, _, _)| s)
    }

    /// Returns `true` if there is currently an active drag or text edit splitting layers.
    pub fn is_split(&self) -> bool {
        self.static_key.is_some()
    }

    /// Updates cached layers for the editor's current state using `ImageSrc` + `PremulLayer`.
    /// Returns `true` if a new background `EffectTextures` job was started or became ready.
    pub fn update(
        &mut self,
        renderer: &mut Renderer,
        editor: &Editor,
        textures: &mut EffectTextures,
        target: &LayerTarget,
    ) -> bool {
        self.update_with_mode(renderer, editor, textures, target, false, false)
    }

    /// Updates cached layers with explicit control over `ImageSrc` allocation and active-layer
    /// suppression.
    ///
    /// - When `premul_only` is `true`, only premultiplied `PremulLayer` byte buffers are produced
    ///   (skipping `ensure_base`, `demultiply()`, and `ImageSrc::rgba` minting for `gpu_view()`).
    /// - When `suppress_active` is `true`, `below` and `above` remain frozen while the active
    ///   annotation is skipped completely (0 `active_renders`, 0 `active_uploads`), so
    ///   `viewport_overlay.rs` can paint live vector previews without double-drawing or churn.
    pub fn update_with_mode(
        &mut self,
        renderer: &mut Renderer,
        editor: &Editor,
        textures: &mut EffectTextures,
        target: &LayerTarget,
        premul_only: bool,
        suppress_active: bool,
    ) -> bool {
        if self.last_premul_only != premul_only {
            self.last_premul_only = premul_only;
            self.static_key = None;
            self.rest_source = None;
            self.active_source = None;
        }
        if !premul_only {
            self.ensure_base(&editor.document.image);
        }
        let mut old_patches = std::mem::take(&mut self.patches);
        let mut texture_event = textures.collect(renderer, editor);

        if !suppress_active
            && !premul_only
            && let Some(key) = editor
                .interacting_id()
                .and_then(|id| effect_key(editor, id))
            && textures.prepare(renderer, editor, key)
        {
            texture_event = true;
        }

        let moved = if suppress_active {
            None
        } else {
            self.moved_active(editor, target)
        };
        if moved.is_none() {
            let had_active = self.active_premul.is_some() || self.active.is_some();
            self.active = None;
            self.active_premul = None;
            self.active_source = None;
            if had_active {
                self.active_gen += 1;
            }
        }
        self.gpu = None;

        let render_part =
            |renderer: &mut Renderer, part: Part| -> Option<(Option<Layer>, PremulLayer)> {
                let annotations = part_of(editor, part);
                if annotations.is_empty() {
                    return None;
                }
                let area = layer_device_area(editor, &annotations, target.view)?;
                let (src, premul) = render_annotations_with_mode(
                    renderer,
                    editor,
                    &annotations,
                    (target.width, target.height),
                    target.view,
                    area,
                    premul_only,
                )?;
                let layer = src.map(|src| Layer {
                    src,
                    rect: premul.rect,
                    target_rect: premul.target_rect,
                    dest: target.dest_bounds(premul.rect),
                });
                Some((layer, premul))
            };

        let dragged = editor
            .interacting_id()
            .filter(|id| editor.document.find(*id).is_some() && editor.interaction_changed());
        let Some(id) = dragged.or_else(|| {
            editor
                .editing_text()
                .filter(|id| editor.document.find(*id).is_some())
        }) else {
            self.static_key = None;
            if self.above_premul.is_some() || self.above.is_some() {
                self.above = None;
                self.above_premul = None;
                self.above_gen += 1;
            }
            if let Some((target_rect, dest)) = self.scrolled_rest(editor, target) {
                if let Some(layer) = self.below.as_mut() {
                    layer.target_rect = target_rect;
                    layer.dest = dest;
                }
                if let Some(premul) = self.below_premul.as_mut() {
                    premul.target_rect = target_rect;
                }
                if let Some(rest) = self.rest_source.as_mut() {
                    rest.origin = effective_origin(target);
                    rest.target_rect = target_rect;
                    rest.dest = dest;
                }
                return texture_event;
            }
            let had_below = self.below_premul.is_some() || self.below.is_some();
            match render_part(renderer, Part::All) {
                Some((layer, premul)) => {
                    self.below = layer;
                    self.below_premul = Some(premul);
                    self.below_gen += 1;
                    self.stats.below_renders += 1;
                }
                None => {
                    self.below = None;
                    self.below_premul = None;
                    if had_below {
                        self.below_gen += 1;
                    }
                }
            }
            self.rest_source = self.below_premul.as_ref().and_then(|premul| {
                let all: Vec<&Annotation> = editor.document.annotations.iter().collect();
                let [x0, y0, x1, y1] = layer_device_area(editor, &all, target.view)?;
                let inside = x0 >= 0.0
                    && y0 >= 0.0
                    && x1 <= target.width as f32
                    && y1 <= target.height as f32;
                inside.then(|| RestSource {
                    annotations: editor.document.annotations.clone(),
                    image: ImageKey::of(&editor.document.image),
                    editing: editor.editing_text(),
                    linear: linear_key(target),
                    origin: effective_origin(target),
                    target_rect: premul.target_rect,
                    dest: target.dest_bounds(premul.rect),
                })
            });
            return texture_event;
        };

        self.rest_source = None;
        let key = static_key(editor, id, target);
        if self.static_key.as_ref() != Some(&key) {
            let had_below = self.below_premul.is_some() || self.below.is_some();
            match render_part(renderer, Part::Below(id)) {
                Some((layer, premul)) => {
                    self.below = layer;
                    self.below_premul = Some(premul);
                    self.below_gen += 1;
                    self.stats.below_renders += 1;
                }
                None => {
                    self.below = None;
                    self.below_premul = None;
                    if had_below {
                        self.below_gen += 1;
                    }
                }
            }
            let had_above = self.above_premul.is_some() || self.above.is_some();
            match render_part(renderer, Part::Above(id)) {
                Some((layer, premul)) => {
                    self.above = layer;
                    self.above_premul = Some(premul);
                    self.above_gen += 1;
                    self.stats.above_renders += 1;
                }
                None => {
                    self.above = None;
                    self.above_premul = None;
                    if had_above {
                        self.above_gen += 1;
                    }
                }
            }
            self.static_key = Some(key.clone());
        }

        if suppress_active {
            return texture_event;
        }

        let plan = if premul_only {
            None
        } else {
            gpu_plan(editor, id)
        };
        let copy = match &plan {
            Some(Plan::Effect { key, .. } | Plan::Spotlight { key, .. }) => {
                textures.ready(editor, *key)
            }
            None => None,
        };

        if plan.is_some() && copy.is_none() {
            if let Some((layer, premul)) = render_part(renderer, Part::Only(id)) {
                self.active = layer;
                self.active_premul = Some(premul);
                self.active_gen += 1;
                self.stats.active_renders += 1;
                self.stats.active_uploads += 1;
            }
            return texture_event;
        }

        match plan {
            Some(Plan::Effect { clip, .. }) => {
                let src = copy.expect("checked above");
                self.gpu = Some(GpuPaint::Effect { src, clip });
            }
            Some(Plan::Spotlight { holes, patches, .. }) => {
                let src = copy.expect("checked above");
                let spots = part_of(editor, Part::Only(id));
                for area in patches {
                    if let Some(patch) =
                        Self::patch(renderer, editor, &spots, area, target, &mut old_patches)
                    {
                        self.patches.push(patch);
                    }
                }
                self.gpu = Some(GpuPaint::Spotlight {
                    src,
                    holes,
                    patches: self.patches.iter().map(|(_, p)| p.clone()).collect(),
                });
            }
            None => {
                if let Some((target_rect, dest)) = moved
                    && self.active_premul.is_some()
                {
                    if let Some(layer) = self.active.as_mut() {
                        layer.target_rect = target_rect;
                        layer.dest = dest;
                    }
                    if let Some(premul) = self.active_premul.as_mut() {
                        premul.target_rect = target_rect;
                    }
                    self.stats.active_moves += 1;
                    return texture_event;
                }
                let from_copy = effect_key(editor, id).is_none_or(|k| renderer.has_effect_copy(k));
                renderer.set_interacting(from_copy.then_some(id));
                let rendered = render_part(renderer, Part::Only(id));
                renderer.set_interacting(None);
                if let Some((layer, premul)) = rendered {
                    self.active = layer;
                    self.active_premul = Some(premul);
                    self.active_gen += 1;
                    self.stats.active_renders += 1;
                    self.stats.active_uploads += 1;
                }
                self.active_source = self.active_premul.as_ref().and_then(|premul| {
                    let a = editor.document.find(id)?;
                    let [x0, y0, x1, y1] = layer_device_area(editor, &[a], target.view)?;
                    let inside = x0 >= 0.0
                        && y0 >= 0.0
                        && x1 <= target.width as f32
                        && y1 <= target.height as f32;
                    (inside && movable(a) && editor.drawing_id().is_none()).then(|| ActiveSource {
                        annotation: a.clone(),
                        key,
                        target_rect: premul.target_rect,
                        dest: target.dest_bounds(premul.rect),
                    })
                });
            }
        }
        texture_event
    }

    fn patch(
        renderer: &mut Renderer,
        editor: &Editor,
        spots: &[&Annotation],
        area: Rect,
        target: &LayerTarget,
        old: &mut Vec<(PatchKey, SpotlightPatch)>,
    ) -> Option<(PatchKey, SpotlightPatch)> {
        let [x0, y0, x1, y1] = target_box(area, target)?;
        let reaches = |s: &Annotation| {
            target_box(spotlight_box(s), target)
                .is_some_and(|[a0, b0, a1, b1]| a0 < x1 && x0 < a1 && b0 < y1 && y0 < b1)
        };
        let t = target.view.transform;
        let key = PatchKey {
            area: [x0, y0, x1, y1],
            transform: [t.sx, t.kx, t.ky, t.sy, t.tx, t.ty].map(f32::to_bits),
            image: ImageKey::of(&editor.document.image),
            spots: spots
                .iter()
                .filter(|s| reaches(s))
                .map(|s| (*s).clone())
                .collect(),
        };
        if let Some(i) = old.iter().position(|(k, _)| *k == key) {
            return Some(old.swap_remove(i));
        }
        let layer = render_annotations_in(
            renderer,
            editor,
            spots,
            target.width,
            target.height,
            target.view,
            [x0, y0, x1, y1].map(|v| v as f32),
        )
        .map(|(src, r)| Layer {
            src,
            rect: r,
            target_rect: Rect::from_xywh(r.x as f32, r.y as f32, r.width as f32, r.height as f32),
            dest: target.dest_bounds(r),
        });
        Some((
            key,
            SpotlightPatch {
                image_rect: Rect::from_xywh(
                    x0 as f32,
                    y0 as f32,
                    (x1 - x0) as f32,
                    (y1 - y0) as f32,
                ),
                layer,
            },
        ))
    }

    fn moved_active(
        &self,
        editor: &Editor,
        target: &LayerTarget,
    ) -> Option<(Rect, Bounds<Points>)> {
        let source = self.active_source.as_ref()?;
        if !editor.interaction_changed() {
            return None;
        }
        let now = editor.document.find(editor.interacting_id()?)?;
        if static_key(editor, now.id, target) != source.key || gpu_plan(editor, now.id).is_some() {
            return None;
        }
        let d = moved_by(&source.annotation, now)?;
        let t = target.view.transform;
        let rdx = d.x * t.sx;
        let rdy = d.y * t.sy;
        let next_tr = Rect::from_xywh(
            source.target_rect.left + rdx,
            source.target_rect.top + rdy,
            source.target_rect.width(),
            source.target_rect.height(),
        );
        let inv = 1.0 / target.scale.max(0.001);
        let dest = bounds(
            point(
                px(source.dest.origin.x.0 + rdx * inv),
                px(source.dest.origin.y.0 + rdy * inv),
            ),
            source.dest.size,
        );
        Some((next_tr, dest))
    }

    fn scrolled_rest(
        &self,
        editor: &Editor,
        target: &LayerTarget,
    ) -> Option<(Rect, Bounds<Points>)> {
        let rest = self.rest_source.as_ref()?;
        let same = rest.image == ImageKey::of(&editor.document.image)
            && rest.editing == editor.editing_text()
            && rest.linear == linear_key(target)
            && rest.annotations == editor.document.annotations;
        if !same {
            return None;
        }
        let (x, y) = effective_origin(target);
        let (dx, dy) = (x - rest.origin.0, y - rest.origin.1);
        let next_tr = Rect::from_xywh(
            rest.target_rect.left + dx,
            rest.target_rect.top + dy,
            rest.target_rect.width(),
            rest.target_rect.height(),
        );
        let inv = 1.0 / target.scale.max(0.001);
        let dest = bounds(
            point(
                px(rest.dest.origin.x.0 + dx * inv),
                px(rest.dest.origin.y.0 + dy * inv),
            ),
            rest.dest.size,
        );
        Some((next_tr, dest))
    }

    /// Clears all cached annotation layers (retains base if image unchanged).
    pub fn clear(&mut self) {
        if self.below_premul.take().is_some() | self.below.take().is_some() {
            self.below_gen += 1;
        }
        if self.active_premul.take().is_some() | self.active.take().is_some() {
            self.active_gen += 1;
        }
        if self.above_premul.take().is_some() | self.above.take().is_some() {
            self.above_gen += 1;
        }
        self.gpu = None;
        self.static_key = None;
        self.active_source = None;
        self.rest_source = None;
        self.patches.clear();
    }

    /// Clears everything including the cached base image.
    pub fn clear_all(&mut self) {
        self.base = None;
        self.clear();
    }

    /// Captures a lightweight, cloneable snapshot for painting without borrowing `EditorSession`.
    pub fn frame(&self) -> LayersFrame {
        LayersFrame {
            base: self.base.as_ref().map(|(_, s, w, h)| (s.clone(), *w, *h)),
            below: self.below.clone(),
            active: self.active.clone(),
            above: self.above.clone(),
            gpu: self.gpu.clone(),
        }
    }

    /// Captures premultiplied annotation layers for direct `EditorGpuRenderer` upload.
    pub fn premul_frame(&self) -> PremulLayersFrame {
        PremulLayersFrame {
            below: self.below_premul.clone(),
            active: self.active_premul.clone(),
            above: self.above_premul.clone(),
        }
    }

    /// Composites the current layered state onto an `RgbaImage` (for exact pixel parity tests).
    #[cfg(test)]
    pub(crate) fn composite_for_test(&self, editor: &Editor) -> RgbaImage {
        let (w, h) = (editor.document.width(), editor.document.height());
        let mut out = (*editor.document.image).clone();
        let blend_layer = |dst: &mut RgbaImage, layer: &Layer| {
            let src = layer.src.clone();
            let img = extract_rgba(&src, layer.rect.width, layer.rect.height);
            let ox = layer.rect.x as i32;
            let oy = layer.rect.y as i32;
            for y in 0..layer.rect.height as i32 {
                let dy = oy + y;
                if dy < 0 || dy >= h as i32 {
                    continue;
                }
                for x in 0..layer.rect.width as i32 {
                    let dx = ox + x;
                    if dx < 0 || dx >= w as i32 {
                        continue;
                    }
                    let s = img.get_pixel(x as u32, y as u32).0;
                    let d = dst.get_pixel_mut(dx as u32, dy as u32);
                    *d = image::Rgba(porter_duff_over(s, d.0));
                }
            }
        };
        if let Some(below) = &self.below {
            blend_layer(&mut out, below);
        }
        if let Some(gpu) = &self.gpu {
            match gpu {
                GpuPaint::Effect { src, clip } => {
                    let img = extract_rgba(src, w, h);
                    let x0 = clip.left.round().clamp(0.0, w as f32) as u32;
                    let y0 = clip.top.round().clamp(0.0, h as f32) as u32;
                    let x1 = clip.right.round().clamp(0.0, w as f32) as u32;
                    let y1 = clip.bottom.round().clamp(0.0, h as f32) as u32;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            out.put_pixel(x, y, *img.get_pixel(x, y));
                        }
                    }
                }
                GpuPaint::Spotlight {
                    src,
                    holes,
                    patches,
                } => {
                    let darkened = extract_rgba(src, w, h);
                    out = darkened;
                    for hole in holes {
                        let x0 = hole.left.round().clamp(0.0, w as f32) as u32;
                        let y0 = hole.top.round().clamp(0.0, h as f32) as u32;
                        let x1 = hole.right.round().clamp(0.0, w as f32) as u32;
                        let y1 = hole.bottom.round().clamp(0.0, h as f32) as u32;
                        for y in y0..y1 {
                            for x in x0..x1 {
                                out.put_pixel(x, y, *editor.document.image.get_pixel(x, y));
                            }
                        }
                    }
                    for patch in patches {
                        let x0 = patch.image_rect.left.round().clamp(0.0, w as f32) as u32;
                        let y0 = patch.image_rect.top.round().clamp(0.0, h as f32) as u32;
                        let x1 = patch.image_rect.right.round().clamp(0.0, w as f32) as u32;
                        let y1 = patch.image_rect.bottom.round().clamp(0.0, h as f32) as u32;
                        for y in y0..y1 {
                            for x in x0..x1 {
                                out.put_pixel(x, y, *editor.document.image.get_pixel(x, y));
                            }
                        }
                        if let Some(layer) = &patch.layer {
                            blend_layer(&mut out, layer);
                        }
                    }
                }
            }
        }
        if let Some(active) = &self.active {
            blend_layer(&mut out, active);
        }
        if let Some(above) = &self.above {
            blend_layer(&mut out, above);
        }
        out
    }
}

#[cfg(test)]
fn porter_duff_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let sa = src[3] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let mix = |sc: u8, dc: u8| {
        (((sc as f32 * sa) + (dc as f32 * da * (1.0 - sa))) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

#[cfg(test)]
fn extract_rgba(src: &ImageSrc, w: u32, h: u32) -> RgbaImage {
    let dest = bounds(point(px(0.0), px(0.0)), size(px(w as f32), px(h as f32)));
    let drawn = Painter::new().draw_image_src(src, dest).finish();
    let img = drawn.images().next().expect("image recorded");
    let data = img.data.as_ref().expect("rgba data");
    let (dw, dh, bytes) = data.rgba().expect("raw rgba");
    RgbaImage::from_raw(dw, dh, bytes.to_vec()).expect("valid rgba image")
}

/// Snapshot of layers ready to paint inside an NSH `canvas(...)` closure.
#[derive(Clone, Default)]
pub struct LayersFrame {
    base: Option<(ImageSrc, u32, u32)>,
    below: Option<Layer>,
    active: Option<Layer>,
    above: Option<Layer>,
    gpu: Option<GpuPaint>,
}

impl LayersFrame {
    /// Returns the cached base `ImageSrc` and dimensions, if available.
    pub fn base(&self) -> Option<(&ImageSrc, u32, u32)> {
        self.base.as_ref().map(|(s, w, h)| (s, *w, *h))
    }

    /// True if a `below`, `active`, `above`, or `gpu` annotation layer is present.
    pub fn has_annotations(&self) -> bool {
        self.below.is_some() || self.active.is_some() || self.above.is_some() || self.gpu.is_some()
    }

    /// Paints base image + annotations in order (`base -> below -> gpu -> active -> above`).
    pub fn paint(&self, mut painter: Painter, target: &LayerTarget) -> Painter {
        if let Some((base_src, bw, bh)) = &self.base {
            let full = target.image_rect_to_dest(Rect::from_xywh(0.0, 0.0, *bw as f32, *bh as f32));
            painter = painter.draw_image_src(base_src, full);
            painter = self.paint_annotations_over(painter, target, base_src);
        } else {
            painter = self.paint_annotations_over_opt(painter, target, None);
        }
        painter
    }

    /// Paints ONLY annotation layers over an externally supplied `backdrop_src` (used by Region
    /// Capture, which draws its own multi-monitor backdrop). Spotlight holes sample `backdrop_src`.
    pub fn paint_annotations_over(
        &self,
        painter: Painter,
        target: &LayerTarget,
        backdrop_src: &ImageSrc,
    ) -> Painter {
        self.paint_annotations_over_opt(painter, target, Some(backdrop_src))
    }

    fn paint_annotations_over_opt(
        &self,
        mut painter: Painter,
        target: &LayerTarget,
        backdrop_src: Option<&ImageSrc>,
    ) -> Painter {
        let to_src_bounds = |r: Rect| {
            bounds(
                point(ScaledPixels(r.left), ScaledPixels(r.top)),
                size(
                    ScaledPixels(r.width().max(0.0)),
                    ScaledPixels(r.height().max(0.0)),
                ),
            )
        };
        let layer_dest = |l: &Layer| target.target_rect_to_dest(l.target_rect);
        if let Some(below) = &self.below {
            painter = painter.draw_image_src(&below.src, layer_dest(below));
        }
        if let Some(gpu) = &self.gpu {
            match gpu {
                GpuPaint::Effect { src, clip } => {
                    let src_b = to_src_bounds(*clip);
                    let dst_b = target.image_rect_to_dest(*clip);
                    painter = painter.draw_image_part_src(src, Some(src_b), dst_b);
                }
                GpuPaint::Spotlight {
                    src,
                    holes,
                    patches,
                } => {
                    let full_rect = match &self.base {
                        Some((_, bw, bh)) => Rect::from_xywh(0.0, 0.0, *bw as f32, *bh as f32),
                        None => {
                            Rect::from_xywh(0.0, 0.0, target.width as f32, target.height as f32)
                        }
                    };
                    painter = painter.draw_image_src(src, target.image_rect_to_dest(full_rect));
                    if let Some(bg) = backdrop_src {
                        for hole in holes {
                            painter = painter.draw_image_part_src(
                                bg,
                                Some(to_src_bounds(*hole)),
                                target.image_rect_to_dest(*hole),
                            );
                        }
                        for patch in patches {
                            painter = painter.draw_image_part_src(
                                bg,
                                Some(to_src_bounds(patch.image_rect)),
                                target.image_rect_to_dest(patch.image_rect),
                            );
                            if let Some(layer) = &patch.layer {
                                painter = painter.draw_image_src(&layer.src, layer_dest(layer));
                            }
                        }
                    }
                }
            }
        }
        if let Some(active) = &self.active {
            painter = painter.draw_image_src(&active.src, layer_dest(active));
        }
        if let Some(above) = &self.above {
            painter = painter.draw_image_src(&above.src, layer_dest(above));
        }
        painter
    }
}

/// Paints the dashed preview rectangle for the Clone or Cut Out tool (`EditorInputController`).
/// Clone: `#280078D7` fill with dashed DodgerBlue border; Cut Out: `#96000000` fill with dashed
/// white border.
pub fn paint_tool_region(
    painter: Painter,
    tool: EditorTool,
    dest: Bounds<Points>,
    border_width: f32,
) -> Painter {
    let (bg, edge) = match tool {
        EditorTool::Clone => (Rgba8::argb(0x280078D7), Rgba8::rgb(0x1E90FF)),
        _ => (Rgba8::argb(0x96000000), Rgba8::WHITE),
    };
    painter
        .save()
        .fill_color(bg.to_hsla())
        .fill_rect(
            dest.origin.x.0,
            dest.origin.y.0,
            dest.size.width.0,
            dest.size.height.0,
        )
        .stroke_color(edge.to_hsla())
        .line_width(border_width)
        .line_dash(&[px(4.0), px(4.0)])
        .stroke_rect(dest)
        .restore()
}

/// Paints selection handles (matching GPUI's clean handle circles/squares).
pub fn paint_handles(
    painter: Painter,
    handles: &[(sharex_annotate::Handle, ImagePoint)],
    zoom: f32,
) -> Painter {
    let mut p = painter;
    for (_, hp) in handles {
        let hx = hp.x * zoom - 4.0;
        let hy = hp.y * zoom - 4.0;
        let hb = bounds(point(px(hx), px(hy)), size(px(8.0), px(8.0)));
        p = p
            .fill_color(Rgba8::WHITE.to_hsla())
            .fill_rect(hx, hy, 8.0, 8.0)
            .stroke_color(Rgba8::rgb(0x09AAFF).to_hsla())
            .line_width(1.5)
            .stroke_rect(hb);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_annotate::{EditorOptions, Modifiers, Point as P};

    fn draw_shape(e: &mut Editor, tool: EditorTool, a: P, b: P) -> Uuid {
        e.set_tool(tool);
        e.press(a, Modifiers::default());
        e.drag(b, Modifiers::default());
        e.release(b, Modifiers::default());
        e.document.annotations.last().unwrap().id
    }

    fn base_image(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([
                ((x * 3) % 256) as u8,
                ((y * 5) % 256) as u8,
                (((x + y) * 2) % 256) as u8,
                255,
            ])
        })
    }

    #[test]
    fn moved_shape_keeps_below_above_and_active_layer_frozen() {
        let mut e = Editor::new(base_image(400, 300), EditorOptions::default());
        draw_shape(
            &mut e,
            EditorTool::Rectangle,
            P::new(10.0, 10.0),
            P::new(80.0, 80.0),
        );
        let arrow = draw_shape(
            &mut e,
            EditorTool::Arrow,
            P::new(120.0, 120.0),
            P::new(220.0, 180.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Ellipse,
            P::new(260.0, 200.0),
            P::new(340.0, 260.0),
        );

        let mut layers = AnnotationLayers::default();
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        let target = LayerTarget::for_image(400, 300, 1.0);

        layers.update(&mut renderer, &e, &mut textures, &target);
        assert_eq!(layers.stats.base_uploads, 1);

        e.set_tool(EditorTool::Select);
        e.select(Some(arrow));
        e.press(P::new(170.0, 150.0), Modifiers::default());
        e.drag(P::new(174.0, 152.0), Modifiers::default());
        layers.update(&mut renderer, &e, &mut textures, &target);
        let snap = layers.stats;

        for i in 1..=10 {
            e.drag(
                P::new(174.0 + i as f32 * 5.0, 152.0 + i as f32 * 2.0),
                Modifiers::default(),
            );
            layers.update(&mut renderer, &e, &mut textures, &target);
        }
        assert_eq!(layers.stats.base_uploads, snap.base_uploads);
        assert_eq!(layers.stats.below_renders, snap.below_renders);
        assert_eq!(layers.stats.above_renders, snap.above_renders);
        assert_eq!(layers.stats.active_renders, snap.active_renders);
        assert_eq!(layers.stats.active_uploads, snap.active_uploads);
        assert_eq!(layers.stats.active_moves, snap.active_moves + 10);
    }

    #[test]
    fn stale_background_effect_texture_is_discarded_when_image_changes() {
        let mut e = Editor::new(base_image(200, 150), EditorOptions::default());
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        let key = EffectKey::Blur(800);

        assert!(textures.prepare(&mut renderer, &e, key));
        // Replace document image before collecting the completed background job.
        let replacement = base_image(120, 90);
        e = Editor::new(replacement, EditorOptions::default());
        textures.finish_pending();
        let ready = textures.collect(&mut renderer, &e);
        assert!(!ready);
        assert_eq!(textures.discarded_stale, 1);
        assert!(textures.is_empty());
        assert!(!renderer.has_effect_copy(key));
    }

    #[test]
    fn effect_texture_cache_is_bounded_and_deduplicated() {
        let e = Editor::new(base_image(100, 80), EditorOptions::default());
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        textures.set_blocking_for_tests(true);

        let k1 = EffectKey::Blur(400);
        let k2 = EffectKey::Blur(800);
        let k3 = EffectKey::Pixelate(800);
        let k4 = EffectKey::Highlight(Rgba8::rgb(0xFFFF00));
        textures.prepare(&mut renderer, &e, k1);
        textures.prepare(&mut renderer, &e, k1); // duplicate ignored
        assert_eq!(textures.prepared_count, 1);
        textures.prepare(&mut renderer, &e, k2);
        textures.prepare(&mut renderer, &e, k3);
        textures.prepare(&mut renderer, &e, k4);
        assert_eq!(textures.len(), MAX_EFFECT_TEXTURES);
        assert!(textures.ready(&e, k1).is_none());
        assert!(textures.ready(&e, k4).is_some());
    }

    #[test]
    fn layered_output_matches_flatten_for_overlapping_shapes_and_effects() {
        let mut e = Editor::new(base_image(300, 220), EditorOptions::default());
        e.options.shadow = false;
        draw_shape(
            &mut e,
            EditorTool::Rectangle,
            P::new(20.0, 20.0),
            P::new(140.0, 120.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Highlight,
            P::new(60.0, 40.0),
            P::new(180.0, 140.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Blur,
            P::new(80.0, 60.0),
            P::new(200.0, 160.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Pixelate,
            P::new(120.0, 80.0),
            P::new(240.0, 180.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Spotlight,
            P::new(30.0, 30.0),
            P::new(120.0, 110.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Spotlight,
            P::new(180.0, 120.0),
            P::new(270.0, 190.0),
        );
        draw_shape(
            &mut e,
            EditorTool::Arrow,
            P::new(10.0, 180.0),
            P::new(260.0, 40.0),
        );

        let mut layers = AnnotationLayers::default();
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        let target = LayerTarget::for_image(300, 220, 1.0);
        layers.update(&mut renderer, &e, &mut textures, &target);

        let layered = layers.composite_for_test(&e);
        let flat = renderer.flatten(&e.document, &|a| e.step_radius(a));
        assert_eq!(layered.dimensions(), flat.dimensions());

        let mut max_diff = 0u8;
        for (lp, fp) in layered.pixels().zip(flat.pixels()) {
            for c in 0..4 {
                max_diff = max_diff.max(lp[c].abs_diff(fp[c]));
            }
        }
        assert!(
            max_diff <= 2,
            "layered vs flatten max channel diff = {max_diff}"
        );
    }

    #[test]
    fn pixmap_region_premul_preserves_exact_premultiplied_bytes() {
        let mut pixmap = tiny_skia::Pixmap::new(4, 3).unwrap();
        let px_val = tiny_skia::PremultipliedColorU8::from_rgba(64, 32, 16, 128).unwrap();
        pixmap.pixels_mut()[4 + 2] = px_val;
        let rect = PixelRect {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        };
        let bytes = pixmap_region_premul(&pixmap, rect);
        assert_eq!(bytes.len(), 2 * 2 * 4);
        // (2, 1) inside pixmap maps to (1, 0) inside extracted rect.
        let offset = 4;
        assert_eq!(&bytes[offset..offset + 4], &[64, 32, 16, 128]);
        // Confirm straight demultiplied output differs (proves zero demultiply in premul path).
        let straight = pixmap_region_rgba(&pixmap, rect);
        assert_ne!(&straight[offset..offset + 4], &bytes[offset..offset + 4]);
    }

    #[test]
    fn layer_target_for_viewport_clips_4k_at_400_percent_zoom() {
        let mut e = Editor::new(base_image(3840, 2160), EditorOptions::default());
        draw_shape(
            &mut e,
            EditorTool::Rectangle,
            P::new(100.0, 100.0),
            P::new(3700.0, 2000.0),
        );
        let mut layers = AnnotationLayers::default();
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        let target = LayerTarget::for_viewport((1280, 720), (-800.0, -400.0), 4.0, 2.0);
        layers.update_with_mode(&mut renderer, &e, &mut textures, &target, true, false);

        let premul = layers.premul_frame();
        let below = premul.below.expect("visible clipped layer");
        assert!(below.rect.width <= 1280, "width = {}", below.rect.width);
        assert!(below.rect.height <= 720, "height = {}", below.rect.height);
        assert!(
            layers.frame().base().is_none(),
            "premul_only skips base ImageSrc"
        );
        assert_eq!(layers.stats.base_uploads, 0);
        assert_eq!(layers.below_gen, 1);

        // Verify dest_bounds divides viewport device pixels by dpi_scale (2.0).
        let dest = target.dest_bounds(PixelRect {
            x: 200,
            y: 100,
            width: 400,
            height: 300,
        });
        assert_eq!(dest.origin.x.0, 100.0);
        assert_eq!(dest.origin.y.0, 50.0);
        assert_eq!(dest.size.width.0, 200.0);
        assert_eq!(dest.size.height.0, 150.0);
    }

    #[test]
    fn suppress_active_skips_active_render_and_preserves_below_above_for_freehand_drag() {
        let mut e = Editor::new(base_image(400, 300), EditorOptions::default());
        e.options.shadow = false;
        draw_shape(
            &mut e,
            EditorTool::Rectangle,
            P::new(10.0, 10.0),
            P::new(120.0, 100.0),
        );
        e.set_tool(EditorTool::Freehand);
        e.press(P::new(50.0, 50.0), Modifiers::default());
        e.drag(P::new(90.0, 70.0), Modifiers::default());
        e.release(P::new(130.0, 80.0), Modifiers::default());
        let freehand_id = e.document.annotations.last().unwrap().id;
        draw_shape(
            &mut e,
            EditorTool::Ellipse,
            P::new(160.0, 120.0),
            P::new(260.0, 220.0),
        );

        let mut layers = AnnotationLayers::default();
        let mut renderer = Renderer::new();
        let mut textures = EffectTextures::default();
        let target = LayerTarget::for_image(400, 300, 1.0);

        e.set_tool(EditorTool::Select);
        e.select(Some(freehand_id));
        e.press(P::new(90.0, 70.0), Modifiers::default());
        e.drag(P::new(95.0, 75.0), Modifiers::default());
        layers.update_with_mode(&mut renderer, &e, &mut textures, &target, true, true);
        let below_gen = layers.below_gen;
        let above_gen = layers.above_gen;
        assert!(layers.premul_frame().below.is_some());
        assert!(layers.premul_frame().above.is_some());
        assert!(layers.premul_frame().active.is_none());
        assert_eq!(layers.stats.active_renders, 0);
        assert_eq!(layers.stats.active_uploads, 0);

        for i in 1..=8 {
            e.drag(
                P::new(95.0 + i as f32 * 5.0, 75.0 + i as f32 * 3.0),
                Modifiers::default(),
            );
            layers.update_with_mode(&mut renderer, &e, &mut textures, &target, true, true);
        }
        assert_eq!(layers.stats.active_renders, 0);
        assert_eq!(layers.stats.active_uploads, 0);
        assert_eq!(layers.below_gen, below_gen);
        assert_eq!(layers.above_gen, above_gen);
        assert!(layers.premul_frame().below.is_some());
        assert!(layers.premul_frame().above.is_some());
        assert!(layers.premul_frame().active.is_none());
    }

    #[test]
    fn effect_sample_bounds_is_tight_padded_and_clamped() {
        let mut e = Editor::new(base_image(300, 200), EditorOptions::default());
        e.options.blur_strength = 6.0;
        let blur_id = draw_shape(
            &mut e,
            EditorTool::Blur,
            P::new(50.0, 50.0),
            P::new(100.0, 90.0),
        );
        let blur_reach = sharex_render::effects::blur_reach(6.0);
        let b = effect_sample_bounds(&e, blur_id).expect("blur bounds");
        assert_eq!(b.x, 50 - blur_reach);
        assert_eq!(b.y, 50 - blur_reach);
        assert_eq!(b.width, 50 + blur_reach * 2);
        assert_eq!(b.height, 40 + blur_reach * 2);
        assert!(b.width < 300 && b.height < 200);

        // Edge-clamped blur near (0, 0).
        let edge_blur = draw_shape(
            &mut e,
            EditorTool::Blur,
            P::new(2.0, 2.0),
            P::new(20.0, 20.0),
        );
        let eb = effect_sample_bounds(&e, edge_blur).expect("edge blur bounds");
        assert_eq!(eb.x, 0);
        assert_eq!(eb.y, 0);
        assert!(eb.x + eb.width <= 300 && eb.y + eb.height <= 200);

        // Pixelate snapped to cell grid.
        e.options.pixelate_strength = 10.0;
        let pix_id = draw_shape(
            &mut e,
            EditorTool::Pixelate,
            P::new(23.0, 14.0),
            P::new(67.0, 55.0),
        );
        let pb = effect_sample_bounds(&e, pix_id).expect("pixelate bounds");
        assert_eq!(
            pb,
            PixelRect {
                x: 20,
                y: 10,
                width: 50,
                height: 50
            }
        );

        // Magnify samples smaller centered source patch plus filter padding.
        e.options.magnifier_strength = 2.0;
        let mag_id = draw_shape(
            &mut e,
            EditorTool::Magnify,
            P::new(100.0, 60.0),
            P::new(200.0, 140.0),
        );
        let mb = effect_sample_bounds(&e, mag_id).expect("magnify bounds");
        assert_eq!(
            mb,
            PixelRect {
                x: 123,
                y: 78,
                width: 54,
                height: 44
            }
        );

        // Spotlight returns tight hole + blur reach, not full canvas.
        e.options.spotlight_blur = 4.0;
        let spot_id = draw_shape(
            &mut e,
            EditorTool::Spotlight,
            P::new(80.0, 50.0),
            P::new(140.0, 110.0),
        );
        let spot_reach = sharex_render::effects::blur_reach(4.0);
        let sb = effect_sample_bounds(&e, spot_id).expect("spotlight bounds");
        assert_eq!(sb.x, 80 - spot_reach);
        assert_eq!(sb.y, 50 - spot_reach);
        assert_eq!(sb.width, 60 + spot_reach * 2);
        assert_eq!(sb.height, 60 + spot_reach * 2);
        assert!(sb.width < 300 && sb.height < 200);

        // Non-effect returns None.
        let rect_id = draw_shape(
            &mut e,
            EditorTool::Rectangle,
            P::new(10.0, 10.0),
            P::new(40.0, 40.0),
        );
        assert!(effect_sample_bounds(&e, rect_id).is_none());
    }
}
