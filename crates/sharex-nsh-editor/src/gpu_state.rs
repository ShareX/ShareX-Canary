//! Lock-minimized shared GPU viewport state, tiling, and aligned WGSL uniforms (SCIP001).
//!
//! Bypasses `GpuRenderer::set_prop` JSON serialization on the 120 Hz pointer path by sharing
//! `Arc<Mutex<ViewportPacket>>` + `OnceLock<GpuWaker>` directly between the UI thread and
//! `EditorGpuRenderer`. Lock hold times are strictly limited to copying small uniform structs and
//! cloning `Arc` handles.

use crate::annotation_layers::{PixelRect, PremulLayer};
use image::RgbaImage;
use nsh_gpu::GpuWaker;
use rayon::prelude::*;
use sharex_annotate::Rect;
use sharex_render::ImageKey;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Maximum edge length of a single uploaded GPU base-image tile.
///
/// 4096 px lets single-monitor 4K captures upload as one texture while staying safely inside
/// GPU `max_texture_dimension_2d` limits on 8K and stitched multi-monitor captures.
pub const TILE_SIZE: u32 = 4096;

/// One straight-RGBA8 tile extracted from the base image.
#[derive(Clone, Debug)]
pub struct TileData {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Tightly packed straight RGBA8 bytes (`width * height * 4`).
    pub pixels: Arc<[u8]>,
}

/// Base image partitioned into GPU-safe tiles keyed by [`ImageKey`].
#[derive(Clone, Debug)]
pub struct TiledBase {
    pub key: ImageKey,
    pub width: u32,
    pub height: u32,
    pub tiles: Arc<[TileData]>,
}

impl TiledBase {
    /// Partitions `image` into tiles of at most [`TILE_SIZE`] px per side.
    ///
    /// Images fitting in one tile take the contiguous single-tile fast path; larger images extract
    /// tiles and row bands in parallel via `rayon` into uninitialized buffers (no pre-zeroing).
    pub fn from_rgba(image: &Arc<RgbaImage>) -> Self {
        Self::from_rgba_with_tile_size(image, TILE_SIZE)
    }

    /// Like [`Self::from_rgba`] with an explicit tile edge size (used by tiling tests).
    pub fn from_rgba_with_tile_size(image: &Arc<RgbaImage>, tile_size: u32) -> Self {
        let key = ImageKey::of(image);
        let width = image.width();
        let height = image.height();
        if width == 0 || height == 0 || tile_size == 0 {
            return Self {
                key,
                width,
                height,
                tiles: Arc::from([]),
            };
        }
        let raw = image.as_raw();
        if width <= tile_size && height <= tile_size {
            let pixels: Arc<[u8]> = Arc::from(raw.as_slice());
            return Self {
                key,
                width,
                height,
                tiles: Arc::from([TileData {
                    x: 0,
                    y: 0,
                    width,
                    height,
                    pixels,
                }]),
            };
        }

        let src_stride = (width as usize)
            .checked_mul(4)
            .expect("source stride overflow");
        let mut coords = Vec::new();
        let mut y = 0u32;
        while y < height {
            let h = tile_size.min(height - y);
            let mut x = 0u32;
            while x < width {
                let w = tile_size.min(width - x);
                coords.push((x, y, w, h));
                x += w;
            }
            y += h;
        }

        let tiles: Vec<TileData> = coords
            .into_par_iter()
            .map(|(tx, ty, tw, th)| {
                let row_bytes = (tw as usize)
                    .checked_mul(4)
                    .expect("tile row bytes overflow");
                let len = row_bytes
                    .checked_mul(th as usize)
                    .expect("tile byte length overflow");
                let mut buf: Vec<u8> = Vec::with_capacity(len);
                if len > 0 {
                    let spare = &mut buf.spare_capacity_mut()[..len];
                    let x_off = (tx as usize)
                        .checked_mul(4)
                        .expect("tile x offset overflow");
                    let copy_row = |(dy, dst_row): (usize, &mut [MaybeUninit<u8>])| {
                        let start = (ty as usize + dy) * src_stride + x_off;
                        let src_row = &raw[start..start + row_bytes];
                        // SAFETY: `dst_row.len() == row_bytes == src_row.len()`, non-overlapping
                        // (fresh allocation vs immutable source slice), and valid for writes.
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                src_row.as_ptr(),
                                dst_row.as_mut_ptr() as *mut u8,
                                row_bytes,
                            );
                        }
                    };
                    if len >= 256 * 1024 {
                        spare
                            .par_chunks_exact_mut(row_bytes)
                            .enumerate()
                            .for_each(copy_row);
                    } else {
                        spare
                            .chunks_exact_mut(row_bytes)
                            .enumerate()
                            .for_each(copy_row);
                    }
                    // SAFETY: `chunks_exact_mut(row_bytes)` covers all `th * row_bytes == len`
                    // bytes with no remainder, and `copy_row` initializes every byte in each row.
                    unsafe { buf.set_len(len) };
                }
                TileData {
                    x: tx,
                    y: ty,
                    width: tw,
                    height: th,
                    pixels: Arc::from(buf),
                }
            })
            .collect();

        Self {
            key,
            width,
            height,
            tiles: Arc::from(tiles),
        }
    }

    /// Extracts a tightly packed straight-RGBA8 patch for `bounds` across one or more tiles.
    ///
    /// Clamps `bounds` to `(self.width, self.height)` and returns `(clamped_rect, rgba_bytes)`.
    pub fn extract_patch_rgba(&self, bounds: PixelRect) -> Option<(PixelRect, Vec<u8>)> {
        let x0 = bounds.x.min(self.width);
        let y0 = bounds.y.min(self.height);
        let x1 = bounds.x.saturating_add(bounds.width).min(self.width);
        let y1 = bounds.y.saturating_add(bounds.height).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let pw = x1 - x0;
        let ph = y1 - y0;
        let dst_stride = (pw as usize).checked_mul(4)?;
        let total = dst_stride.checked_mul(ph as usize)?;
        let mut out = vec![0u8; total];

        for tile in self.tiles.iter() {
            let tx0 = tile.x;
            let ty0 = tile.y;
            let tx1 = tile.x.saturating_add(tile.width);
            let ty1 = tile.y.saturating_add(tile.height);
            let ix0 = x0.max(tx0);
            let iy0 = y0.max(ty0);
            let ix1 = x1.min(tx1);
            let iy1 = y1.min(ty1);
            if ix1 <= ix0 || iy1 <= iy0 {
                continue;
            }
            let copy_bytes = (ix1 - ix0) as usize * 4;
            let tile_stride = tile.width as usize * 4;
            for sy in iy0..iy1 {
                let src_off = (sy - ty0) as usize * tile_stride + (ix0 - tx0) as usize * 4;
                let dst_off = (sy - y0) as usize * dst_stride + (ix0 - x0) as usize * 4;
                out[dst_off..dst_off + copy_bytes]
                    .copy_from_slice(&tile.pixels[src_off..src_off + copy_bytes]);
            }
        }

        Some((
            PixelRect {
                x: x0,
                y: y0,
                width: pw,
                height: ph,
            },
            out,
        ))
    }
}

/// 16-byte-aligned WGSL uniform carrying camera placement and workspace backdrop parameters.
///
/// Layout: 64 bytes (4 x `vec4`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraUniform {
    pub viewport_px: [f32; 2],
    pub image_origin_px: [f32; 2],
    pub effective_zoom_px: f32,
    pub dpi_scale: f32,
    pub image_dims: [f32; 2],
    pub bg_color: [f32; 4],
    pub checker_mode: u32,
    pub checker_size_px: f32,
    pub _pad: [f32; 2],
}

impl Default for CameraUniform {
    fn default() -> Self {
        Self {
            viewport_px: [1.0, 1.0],
            image_origin_px: [0.0, 0.0],
            effective_zoom_px: 1.0,
            dpi_scale: 1.0,
            image_dims: [0.0, 0.0],
            bg_color: [0.12, 0.12, 0.13, 1.0],
            checker_mode: 1,
            checker_size_px: 12.0,
            _pad: [0.0, 0.0],
        }
    }
}

impl CameraUniform {
    pub const BYTE_SIZE: usize = 64;

    /// Pure little-endian WGSL uniform serialization (no `bytemuck`).
    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE] {
        let mut b = [0u8; Self::BYTE_SIZE];
        let mut off = 0;
        for f in [
            self.viewport_px[0],
            self.viewport_px[1],
            self.image_origin_px[0],
            self.image_origin_px[1],
            self.effective_zoom_px,
            self.dpi_scale,
            self.image_dims[0],
            self.image_dims[1],
            self.bg_color[0],
            self.bg_color[1],
            self.bg_color[2],
            self.bg_color[3],
        ] {
            b[off..off + 4].copy_from_slice(&f.to_le_bytes());
            off += 4;
        }
        b[off..off + 4].copy_from_slice(&self.checker_mode.to_le_bytes());
        off += 4;
        b[off..off + 4].copy_from_slice(&self.checker_size_px.to_le_bytes());
        off += 4;
        b[off..off + 4].copy_from_slice(&self._pad[0].to_le_bytes());
        off += 4;
        b[off..off + 4].copy_from_slice(&self._pad[1].to_le_bytes());
        b
    }
}

/// One cutout hole inside a live GPU Spotlight pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotlightHole {
    pub rect: Rect,
    pub ellipse: bool,
    pub rotation: f32,
}

/// Live WGSL effect operation drawn between the `below` and `active` premultiplied layers.
#[derive(Clone, Debug, PartialEq)]
pub enum GpuEffectOp {
    Blur {
        rect: Rect,
        radius: f32,
        ellipse: bool,
        sample_bounds: PixelRect,
    },
    Pixelate {
        rect: Rect,
        pixel_size: f32,
        ellipse: bool,
        sample_bounds: PixelRect,
    },
    Highlight {
        rect: Rect,
        color: [f32; 4],
    },
    Magnify {
        rect: Rect,
        factor: f32,
        ellipse: bool,
        sample_bounds: PixelRect,
    },
    Spotlight {
        holes: Vec<SpotlightHole>,
        darken_alpha: f32,
        blur_radius: f32,
    },
}

/// Fill mode for the Background panel live GPU preview.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackgroundMode {
    #[default]
    Solid = 0,
    Gradient = 1,
    Transparent = 2,
}

/// 16-byte-aligned WGSL uniform for the live Background panel preview.
///
/// Layout: 80 bytes (5 x `vec4`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackgroundPreviewUniform {
    pub enabled: u32,
    pub mode: u32,
    pub margin: f32,
    pub padding: f32,
    pub corner_radius: f32,
    pub shadow_radius: f32,
    pub output_dims: [f32; 2],
    pub shadow_color: [f32; 4],
    pub color1: [f32; 4],
    pub color2: [f32; 4],
}

impl Default for BackgroundPreviewUniform {
    fn default() -> Self {
        Self {
            enabled: 0,
            mode: BackgroundMode::Solid as u32,
            margin: 0.0,
            padding: 0.0,
            corner_radius: 0.0,
            shadow_radius: 0.0,
            output_dims: [0.0, 0.0],
            shadow_color: [0.0, 0.0, 0.0, 0.4],
            color1: [0.16, 0.16, 0.18, 1.0],
            color2: [0.10, 0.12, 0.18, 1.0],
        }
    }
}

impl BackgroundPreviewUniform {
    pub const BYTE_SIZE: usize = 80;

    /// Pure little-endian WGSL uniform serialization (no `bytemuck`).
    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE] {
        let mut b = [0u8; Self::BYTE_SIZE];
        b[0..4].copy_from_slice(&self.enabled.to_le_bytes());
        b[4..8].copy_from_slice(&self.mode.to_le_bytes());
        let mut off = 8;
        for f in [
            self.margin,
            self.padding,
            self.corner_radius,
            self.shadow_radius,
            self.output_dims[0],
            self.output_dims[1],
            self.shadow_color[0],
            self.shadow_color[1],
            self.shadow_color[2],
            self.shadow_color[3],
            self.color1[0],
            self.color1[1],
            self.color1[2],
            self.color1[3],
            self.color2[0],
            self.color2[1],
            self.color2[2],
            self.color2[3],
        ] {
            b[off..off + 4].copy_from_slice(&f.to_le_bytes());
            off += 4;
        }
        b
    }
}

/// 16-byte-aligned WGSL uniform for live Image Effects slider previews.
///
/// Layout: 32 bytes (2 x `vec4`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageEffectPreviewUniform {
    pub enabled: u32,
    pub grayscale: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub gamma: f32,
    pub hue_deg: f32,
    pub saturation: f32,
    pub blur_radius: f32,
}

impl Default for ImageEffectPreviewUniform {
    fn default() -> Self {
        Self {
            enabled: 0,
            grayscale: 0.0,
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            hue_deg: 0.0,
            saturation: 1.0,
            blur_radius: 0.0,
        }
    }
}

impl ImageEffectPreviewUniform {
    pub const BYTE_SIZE: usize = 32;

    /// Pure little-endian WGSL uniform serialization (no `bytemuck`).
    pub fn to_bytes(&self) -> [u8; Self::BYTE_SIZE] {
        let mut b = [0u8; Self::BYTE_SIZE];
        b[0..4].copy_from_slice(&self.enabled.to_le_bytes());
        let mut off = 4;
        for f in [
            self.grayscale,
            self.brightness,
            self.contrast,
            self.gamma,
            self.hue_deg,
            self.saturation,
            self.blur_radius,
        ] {
            b[off..off + 4].copy_from_slice(&f.to_le_bytes());
            off += 4;
        }
        b
    }
}

/// Monotonic generation counters tracking which GPU resources need re-upload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportGenerations {
    pub base_gen: u64,
    pub below_gen: u64,
    pub active_gen: u64,
    pub above_gen: u64,
    pub camera_gen: u64,
    pub effects_gen: u64,
}

/// Snapshot of viewport state exchanged between the UI thread and `EditorGpuRenderer`.
#[derive(Clone, Debug, Default)]
pub struct ViewportPacket {
    pub camera: CameraUniform,
    pub base: Option<TiledBase>,
    pub below: Option<PremulLayer>,
    pub active: Option<PremulLayer>,
    pub above: Option<PremulLayer>,
    pub active_effects: Vec<GpuEffectOp>,
    pub bg_preview: BackgroundPreviewUniform,
    pub image_effect_preview: ImageEffectPreviewUniform,
    pub gens: ViewportGenerations,
}

/// Lock-minimized shared handle connecting the editor UI thread to `EditorGpuRenderer`.
#[derive(Clone, Default)]
pub struct SharedGpuState {
    packet: Arc<Mutex<ViewportPacket>>,
    waker: Arc<Mutex<Option<GpuWaker>>>,
    active_renderer_id: Arc<AtomicU64>,
    gpu_available: Arc<AtomicBool>,
}

impl SharedGpuState {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ViewportPacket> {
        self.packet.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers a live renderer instance and its [`GpuWaker`], replacing any prior waker.
    ///
    /// Returns a unique renderer id to pass to [`Self::release_renderer`] on drop so an older
    /// renderer being torn down never clears a newer renderer's waker or availability flag.
    pub fn register_renderer(&self, waker: GpuWaker) -> u64 {
        static NEXT_RENDERER_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_RENDERER_ID.fetch_add(1, Ordering::Relaxed);
        let mut slot = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(waker);
        self.active_renderer_id.store(id, Ordering::Release);
        self.gpu_available.store(true, Ordering::Release);
        id
    }

    /// Clears the waker and `gpu_available` only if `id` is still the active renderer instance.
    pub fn release_renderer(&self, id: u64) {
        if id == 0 {
            return;
        }
        let mut slot = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        if self.active_renderer_id.load(Ordering::Acquire) == id {
            *slot = None;
            self.active_renderer_id.store(0, Ordering::Release);
            self.gpu_available.store(false, Ordering::Release);
        }
    }

    /// Replaces the stored [`GpuWaker`] (safe across close/reopen remounts).
    pub fn register_waker(&self, waker: GpuWaker) {
        let mut slot = self.waker.lock().unwrap_or_else(PoisonError::into_inner);
        *slot = Some(waker);
    }

    /// Wakes the GPU render thread to present a new frame (no-op before `prepare()`).
    pub fn wake(&self) {
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Marks whether a hardware/software GPU renderer has successfully prepared.
    pub fn set_gpu_available(&self, available: bool) {
        self.gpu_available.store(available, Ordering::Release);
    }

    /// True once `EditorGpuRenderer::prepare` has run on a live GPU device.
    pub fn is_gpu_available(&self) -> bool {
        self.gpu_available.load(Ordering::Acquire)
    }

    /// Updates camera uniforms and wakes the renderer only if values changed.
    pub fn set_camera(&self, camera: CameraUniform) {
        let changed = {
            let mut pkt = self.lock();
            if pkt.camera == camera {
                false
            } else {
                pkt.camera = camera;
                pkt.gens.camera_gen = pkt.gens.camera_gen.wrapping_add(1);
                true
            }
        };
        if changed {
            self.wake();
        }
    }

    /// Replaces the tiled base image and wakes the renderer.
    pub fn set_base(&self, base: TiledBase) {
        {
            let mut pkt = self.lock();
            pkt.base = Some(base);
            pkt.gens.base_gen = pkt.gens.base_gen.wrapping_add(1);
        }
        self.wake();
    }

    /// Clears the tiled base image and wakes the renderer.
    pub fn clear_base(&self) {
        {
            let mut pkt = self.lock();
            pkt.base = None;
            pkt.gens.base_gen = pkt.gens.base_gen.wrapping_add(1);
        }
        self.wake();
    }

    /// Updates premultiplied `below`, `active`, and `above` layers, advancing all three counters.
    pub fn set_layers(
        &self,
        below: Option<PremulLayer>,
        active: Option<PremulLayer>,
        above: Option<PremulLayer>,
    ) {
        self.set_layers_selective(below, active, above, true, true, true);
    }

    /// Updates premultiplied layers, advancing only the generation counters flagged as changed
    /// (lets frozen `below`/`above` layers skip uploads during active drag/translation).
    /// Also wakes the renderer when a translation-only move changes any layer's `target_rect`.
    pub fn set_layers_selective(
        &self,
        below: Option<PremulLayer>,
        active: Option<PremulLayer>,
        above: Option<PremulLayer>,
        below_changed: bool,
        active_changed: bool,
        above_changed: bool,
    ) {
        let any_changed = {
            let mut pkt = self.lock();
            let rect_of = |l: &Option<PremulLayer>| l.as_ref().map(|x| x.target_rect);
            let moved = rect_of(&pkt.below) != rect_of(&below)
                || rect_of(&pkt.active) != rect_of(&active)
                || rect_of(&pkt.above) != rect_of(&above);
            pkt.below = below;
            pkt.active = active;
            pkt.above = above;
            if below_changed {
                pkt.gens.below_gen = pkt.gens.below_gen.wrapping_add(1);
            }
            if active_changed {
                pkt.gens.active_gen = pkt.gens.active_gen.wrapping_add(1);
            }
            if above_changed {
                pkt.gens.above_gen = pkt.gens.above_gen.wrapping_add(1);
            }
            if moved && !(below_changed || active_changed || above_changed) {
                pkt.gens.camera_gen = pkt.gens.camera_gen.wrapping_add(1);
            }
            below_changed || active_changed || above_changed || moved
        };
        if any_changed {
            self.wake();
        }
    }

    /// Updates live WGSL effect operations for the active annotation.
    pub fn set_active_effects(&self, effects: Vec<GpuEffectOp>) {
        let changed = {
            let mut pkt = self.lock();
            if pkt.active_effects == effects {
                false
            } else {
                pkt.active_effects = effects;
                pkt.gens.effects_gen = pkt.gens.effects_gen.wrapping_add(1);
                true
            }
        };
        if changed {
            self.wake();
        }
    }

    /// Updates the Background panel live GPU preview uniform.
    pub fn set_bg_preview(&self, bg_preview: BackgroundPreviewUniform) {
        let changed = {
            let mut pkt = self.lock();
            if pkt.bg_preview == bg_preview {
                false
            } else {
                pkt.bg_preview = bg_preview;
                pkt.gens.camera_gen = pkt.gens.camera_gen.wrapping_add(1);
                true
            }
        };
        if changed {
            self.wake();
        }
    }

    /// Updates the Image Effects slider live GPU preview uniform.
    pub fn set_image_effect_preview(&self, preview: ImageEffectPreviewUniform) {
        let changed = {
            let mut pkt = self.lock();
            if pkt.image_effect_preview == preview {
                false
            } else {
                pkt.image_effect_preview = preview;
                pkt.gens.effects_gen = pkt.gens.effects_gen.wrapping_add(1);
                true
            }
        };
        if changed {
            self.wake();
        }
    }

    /// Returns the current monotonic generation counters.
    pub fn generations(&self) -> ViewportGenerations {
        self.lock().gens
    }

    /// Returns a cloned snapshot only when at least one generation counter differs from `last`.
    pub fn snapshot_if_changed(&self, last: &ViewportGenerations) -> Option<ViewportPacket> {
        let pkt = self.lock();
        if pkt.gens == *last {
            return None;
        }
        Some(pkt.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_rgba(w: u32, h: u32) -> Arc<RgbaImage> {
        Arc::new(RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([
                (x % 256) as u8,
                (y % 256) as u8,
                ((x.wrapping_mul(3) ^ y) % 256) as u8,
                255,
            ])
        }))
    }

    #[test]
    fn tiled_base_single_tile_fast_path_and_multi_tile_grid() {
        let small = synthetic_rgba(320, 240);
        let tiled = TiledBase::from_rgba(&small);
        assert_eq!(tiled.tiles.len(), 1);
        assert_eq!(tiled.tiles[0].x, 0);
        assert_eq!(tiled.tiles[0].y, 0);
        assert_eq!(tiled.tiles[0].width, 320);
        assert_eq!(tiled.tiles[0].height, 240);
        assert_eq!(tiled.tiles[0].pixels.as_ref(), small.as_raw().as_slice());

        // Multi-tile extraction using smaller tile size to exercise parallel tile + row path.
        let big = synthetic_rgba(300, 220);
        let grid = TiledBase::from_rgba_with_tile_size(&big, 128);
        assert_eq!(grid.tiles.len(), 6); // 3 cols x 2 rows

        // Cross-tile patch extraction matches source image bit-for-bit.
        let patch_rect = PixelRect {
            x: 110,
            y: 100,
            width: 50,
            height: 60,
        };
        let (clamped, pixels) = grid.extract_patch_rgba(patch_rect).unwrap();
        assert_eq!(clamped, patch_rect);
        for dy in 0..clamped.height {
            for dx in 0..clamped.width {
                let off = (dy as usize * clamped.width as usize + dx as usize) * 4;
                let expected = big.get_pixel(clamped.x + dx, clamped.y + dy).0;
                assert_eq!(&pixels[off..off + 4], &expected);
            }
        }

        // Clamps out-of-bounds patch cleanly.
        let (oob_clamped, oob_px) = grid
            .extract_patch_rgba(PixelRect {
                x: 290,
                y: 210,
                width: 40,
                height: 40,
            })
            .unwrap();
        assert_eq!(
            oob_clamped,
            PixelRect {
                x: 290,
                y: 210,
                width: 10,
                height: 10
            }
        );
        assert_eq!(oob_px.len(), 10 * 10 * 4);
    }

    #[test]
    fn uniforms_are_16_byte_aligned_and_serialize_little_endian() {
        assert_eq!(
            std::mem::size_of::<CameraUniform>(),
            CameraUniform::BYTE_SIZE
        );
        assert_eq!(CameraUniform::BYTE_SIZE % 16, 0);
        assert_eq!(
            std::mem::size_of::<BackgroundPreviewUniform>(),
            BackgroundPreviewUniform::BYTE_SIZE
        );
        assert_eq!(BackgroundPreviewUniform::BYTE_SIZE % 16, 0);
        assert_eq!(
            std::mem::size_of::<ImageEffectPreviewUniform>(),
            ImageEffectPreviewUniform::BYTE_SIZE
        );
        assert_eq!(ImageEffectPreviewUniform::BYTE_SIZE % 16, 0);

        let cam = CameraUniform {
            viewport_px: [1280.0, 720.0],
            image_origin_px: [-40.0, 12.5],
            effective_zoom_px: 2.0,
            dpi_scale: 1.5,
            image_dims: [1920.0, 1080.0],
            bg_color: [0.1, 0.2, 0.3, 1.0],
            checker_mode: 1,
            checker_size_px: 16.0,
            _pad: [0.0, 0.0],
        };
        let bytes = cam.to_bytes();
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1280.0);
        assert_eq!(f32::from_le_bytes(bytes[8..12].try_into().unwrap()), -40.0);
        assert_eq!(f32::from_le_bytes(bytes[16..20].try_into().unwrap()), 2.0);
        assert_eq!(u32::from_le_bytes(bytes[48..52].try_into().unwrap()), 1);
        assert_eq!(f32::from_le_bytes(bytes[52..56].try_into().unwrap()), 16.0);

        let bg = BackgroundPreviewUniform {
            enabled: 1,
            mode: BackgroundMode::Gradient as u32,
            margin: 32.0,
            padding: 16.0,
            corner_radius: 12.0,
            shadow_radius: 24.0,
            output_dims: [1000.0, 800.0],
            shadow_color: [0.0, 0.0, 0.0, 0.5],
            color1: [1.0, 0.0, 0.0, 1.0],
            color2: [0.0, 0.0, 1.0, 1.0],
        };
        let bg_bytes = bg.to_bytes();
        assert_eq!(u32::from_le_bytes(bg_bytes[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(bg_bytes[4..8].try_into().unwrap()), 1);
        assert_eq!(
            f32::from_le_bytes(bg_bytes[8..12].try_into().unwrap()),
            32.0
        );

        let fx = ImageEffectPreviewUniform {
            enabled: 1,
            grayscale: 0.25,
            brightness: 0.1,
            contrast: 1.2,
            gamma: 0.9,
            hue_deg: 45.0,
            saturation: 1.4,
            blur_radius: 3.0,
        };
        let fx_bytes = fx.to_bytes();
        assert_eq!(u32::from_le_bytes(fx_bytes[0..4].try_into().unwrap()), 1);
        assert_eq!(f32::from_le_bytes(fx_bytes[4..8].try_into().unwrap()), 0.25);
        assert_eq!(
            f32::from_le_bytes(fx_bytes[28..32].try_into().unwrap()),
            3.0
        );
    }

    #[test]
    fn shared_gpu_state_tracks_generations_and_snapshots_only_on_change() {
        let state = SharedGpuState::new();
        assert!(!state.is_gpu_available());
        state.set_gpu_available(true);
        assert!(state.is_gpu_available());

        let g0 = state.generations();
        assert!(state.snapshot_if_changed(&g0).is_none());

        state.set_camera(CameraUniform {
            effective_zoom_px: 2.0,
            ..Default::default()
        });
        let g1 = state.generations();
        assert_eq!(g1.camera_gen, g0.camera_gen + 1);
        assert_eq!(g1.base_gen, g0.base_gen);
        assert!(state.snapshot_if_changed(&g0).is_some());
        assert!(state.snapshot_if_changed(&g1).is_none());

        // Setting identical camera does not bump generation.
        state.set_camera(CameraUniform {
            effective_zoom_px: 2.0,
            ..Default::default()
        });
        assert_eq!(state.generations().camera_gen, g1.camera_gen);

        let layer = PremulLayer {
            rect: PixelRect {
                x: 0,
                y: 0,
                width: 2,
                height: 2,
            },
            target_rect: Rect::from_xywh(10.0, 20.0, 2.0, 2.0),
            pixels: Arc::from([0u8; 16]),
        };
        state.set_layers_selective(None, Some(layer), None, false, true, false);
        let g2 = state.generations();
        assert_eq!(g2.below_gen, g1.below_gen);
        assert_eq!(g2.active_gen, g1.active_gen + 1);
        assert_eq!(g2.above_gen, g1.above_gen);

        state.set_base(TiledBase::from_rgba(&synthetic_rgba(4, 4)));
        let g3 = state.generations();
        assert_eq!(g3.base_gen, g2.base_gen + 1);

        state.set_active_effects(vec![GpuEffectOp::Highlight {
            rect: Rect::from_xywh(0.0, 0.0, 10.0, 10.0),
            color: [1.0, 1.0, 0.0, 0.5],
        }]);
        let g4 = state.generations();
        assert_eq!(g4.effects_gen, g3.effects_gen + 1);
    }

    #[test]
    fn register_waker_replaces_old_and_stale_release_keeps_newer_renderer_active() {
        use std::sync::atomic::AtomicUsize;

        let state = SharedGpuState::new();
        let w1_hits = Arc::new(AtomicUsize::new(0));
        let w2_hits = Arc::new(AtomicUsize::new(0));
        let w1_c = w1_hits.clone();
        let w2_c = w2_hits.clone();

        let id1 = state.register_renderer(GpuWaker::new(move || {
            w1_c.fetch_add(1, Ordering::Relaxed);
        }));
        assert!(state.is_gpu_available());
        state.wake();
        assert_eq!(w1_hits.load(Ordering::Relaxed), 1);

        // Reopen registers a new renderer and replaces the old waker.
        let id2 = state.register_renderer(GpuWaker::new(move || {
            w2_c.fetch_add(1, Ordering::Relaxed);
        }));
        assert_ne!(id1, id2);
        state.wake();
        assert_eq!(w1_hits.load(Ordering::Relaxed), 1);
        assert_eq!(w2_hits.load(Ordering::Relaxed), 1);

        // Dropping stale renderer `id1` must NOT clear `id2`'s waker or availability.
        state.release_renderer(id1);
        assert!(state.is_gpu_available());
        state.wake();
        assert_eq!(w2_hits.load(Ordering::Relaxed), 2);

        // Explicit `register_waker` also replaces the stored waker.
        let w3_hits = Arc::new(AtomicUsize::new(0));
        let w3_c = w3_hits.clone();
        state.register_waker(GpuWaker::new(move || {
            w3_c.fetch_add(1, Ordering::Relaxed);
        }));
        state.wake();
        assert_eq!(w2_hits.load(Ordering::Relaxed), 2);
        assert_eq!(w3_hits.load(Ordering::Relaxed), 1);

        // Releasing the active renderer clears availability and waker.
        state.release_renderer(id2);
        assert!(!state.is_gpu_available());
        state.wake();
        assert_eq!(w3_hits.load(Ordering::Relaxed), 1);
    }
}
