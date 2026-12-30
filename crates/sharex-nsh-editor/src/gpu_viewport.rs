//! Pure-Rust `nsh_gpu::GpuRenderer` viewport compositor for the Image Editor (SCIP001).
//!
//! Renders the complete editor viewport in a single pass with zero idle wake rate
//! (`animating() == false`):
//! 1. Clear workspace background -> transparency checkerboard -> Background panel backdrop/shadow
//! 2. Tiled base image (with live Image Effects color/blur shader when enabled)
//! 3. `below` premultiplied annotation layer
//! 4. Live WGSL `GpuEffectOp` passes (Blur, Pixelate, Highlight, Magnify, Spotlight)
//! 5. `active` premultiplied annotation layer
//! 6. `above` premultiplied annotation layer
//!
//! # Coordinate Contract
//! - `TiledBase` tiles are straight RGBA8 image pixels, placed at
//!   `camera.image_origin_px + (tile.x, tile.y) * camera.effective_zoom_px`.
//! - `PremulLayer` pixels are premultiplied RGBA8 straight from `tiny-skia::Pixmap::data()` and
//!   are uploaded directly with `queue.write_texture` (zero CPU `demultiply()`).
//!   `PremulLayer::target_rect` is in viewport device pixels; translation-only updates modify only
//!   the quad uniform without re-uploading texture bytes.
//! - `GpuEffectOp` rects and `sample_bounds` are in image pixels.

use crate::annotation_layers::{PixelRect, PremulLayer};
use crate::gpu_state::{
    BackgroundPreviewUniform, CameraUniform, GpuEffectOp, ImageEffectPreviewUniform,
    SharedGpuState, TiledBase, ViewportGenerations, ViewportPacket,
};
use nsh_gpu::wgpu;
use nsh_gpu::{GpuContext, GpuFrame, GpuRenderer};
use sharex_annotate::Rect;
use std::borrow::Cow;
use std::sync::Arc;

/// Maximum spotlight cutout holes supported in a single live WGSL spotlight pass.
pub const MAX_SPOTLIGHT_HOLES: usize = 16;

/// Zoom threshold (in device pixels per image pixel) above which nearest-neighbor sampling is used.
const NEAREST_ZOOM_THRESHOLD: f32 = 2.0;

/// Fullscreen workspace clear + checkerboard + Background panel backdrop/shadow shader.
pub const BG_CHECKER_SHADER: &str = r#"
struct CameraUniform {
    viewport_px: vec2<f32>,
    image_origin_px: vec2<f32>,
    effective_zoom_px: f32,
    dpi_scale: f32,
    image_dims: vec2<f32>,
    bg_color: vec4<f32>,
    checker_mode: u32,
    checker_size_px: f32,
    _pad0: f32,
    _pad1: f32,
};

struct BackgroundPreviewUniform {
    enabled: u32,
    mode: u32,
    margin: f32,
    padding: f32,
    corner_radius: f32,
    shadow_radius: f32,
    output_dims: vec2<f32>,
    shadow_color: vec4<f32>,
    color1: vec4<f32>,
    color2: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var<uniform> bg: BackgroundPreviewUniform;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = f32(i32(vid == 1u) * 4 - 1);
    let y = f32(i32(vid == 2u) * 4 - 1);
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}

fn rounded_box_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = clamp(radius, 0.0, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn blend_over(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    return src + dst * (1.0 - src.a);
}

fn premul(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb * c.a, c.a);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.pos.xy;
    var color = premul(cam.bg_color);

    let img_min = cam.image_origin_px;
    let img_size = cam.image_dims * cam.effective_zoom_px;
    let img_max = img_min + img_size;

    // Optional Background panel backdrop, rounded frame, and soft shadow around the image.
    if bg.enabled != 0u {
        let pad_px = (bg.padding + bg.margin) * cam.effective_zoom_px;
        let frame_min = img_min - vec2<f32>(pad_px, pad_px);
        let frame_max = img_max + vec2<f32>(pad_px, pad_px);
        let frame_size = max(frame_max - frame_min, vec2<f32>(1.0, 1.0));
        let in_frame = p.x >= frame_min.x && p.x < frame_max.x && p.y >= frame_min.y && p.y < frame_max.y;

        if in_frame {
            if bg.mode == 0u {
                color = blend_over(premul(bg.color1), color);
            } else if bg.mode == 1u {
                let uv = clamp((p - frame_min) / frame_size, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
                let g = mix(bg.color1, bg.color2, clamp((uv.x + uv.y) * 0.5, 0.0, 1.0));
                color = blend_over(premul(g), color);
            } else if cam.checker_mode != 0u {
                let cell = max(cam.checker_size_px, 2.0);
                let cx = u32(floor((p.x - frame_min.x) / cell));
                let cy = u32(floor((p.y - frame_min.y) / cell));
                let light = ((cx + cy) & 1u) == 0u;
                let chk = select(vec4<f32>(0.76, 0.76, 0.78, 1.0), vec4<f32>(0.93, 0.93, 0.94, 1.0), light);
                color = blend_over(chk, color);
            }
        }

        // Soft drop shadow beneath the rounded image card.
        let shadow_r = bg.shadow_radius * cam.effective_zoom_px;
        if shadow_r > 0.0 {
            let center = (img_min + img_max) * 0.5;
            let half_sz = img_size * 0.5;
            let d = rounded_box_sdf(p - center, half_sz, bg.corner_radius * cam.effective_zoom_px);
            if d > 0.0 && d < shadow_r * 2.0 {
                let falloff = 1.0 - smoothstep(0.0, shadow_r * 1.5, d);
                let s_alpha = bg.shadow_color.a * falloff * falloff;
                let s_col = vec4<f32>(bg.shadow_color.rgb * s_alpha, s_alpha);
                color = blend_over(s_col, color);
            }
        }
    } else if cam.checker_mode != 0u {
        let in_img = p.x >= img_min.x && p.x < img_max.x && p.y >= img_min.y && p.y < img_max.y;
        if in_img {
            let cell = max(cam.checker_size_px, 2.0);
            let cx = u32(floor((p.x - img_min.x) / cell));
            let cy = u32(floor((p.y - img_min.y) / cell));
            let light = ((cx + cy) & 1u) == 0u;
            let chk = select(vec4<f32>(0.76, 0.76, 0.78, 1.0), vec4<f32>(0.93, 0.93, 0.94, 1.0), light);
            color = blend_over(chk, color);
        }
    }

    return color;
}
"#;

/// Base-image tile shader (straight RGBA8 -> premultiplied sRGB + optional Image Effects preview).
pub const TILE_SHADER: &str = r#"
struct CameraUniform {
    viewport_px: vec2<f32>,
    image_origin_px: vec2<f32>,
    effective_zoom_px: f32,
    dpi_scale: f32,
    image_dims: vec2<f32>,
    bg_color: vec4<f32>,
    checker_mode: u32,
    checker_size_px: f32,
    _pad0: f32,
    _pad1: f32,
};

struct QuadUniform {
    rect_px: vec4<f32>, // x, y, width, height in viewport device pixels
    uv_rect: vec4<f32>, // u0, v0, u1, v1
    clip_px: vec4<f32>, // corner_radius_px, enabled, img_w, img_h
};

struct ImageEffectPreviewUniform {
    enabled: u32,
    grayscale: f32,
    brightness: f32,
    contrast: f32,
    gamma: f32,
    hue_deg: f32,
    saturation: f32,
    blur_radius: f32,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var<uniform> quad: QuadUniform;
@group(0) @binding(2) var<uniform> fx: ImageEffectPreviewUniform;
@group(0) @binding(3) var tex: texture_2d<f32>;
@group(0) @binding(4) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) px: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let p = quad.rect_px.xy + c * quad.rect_px.zw;
    let vp = max(cam.viewport_px, vec2<f32>(1.0, 1.0));
    let ndc = vec2<f32>((p.x / vp.x) * 2.0 - 1.0, 1.0 - (p.y / vp.y) * 2.0);
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(quad.uv_rect.xy, quad.uv_rect.zw, c);
    out.px = p;
    return out;
}

fn rounded_box_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = clamp(radius, 0.0, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn apply_hue_shift(rgb: vec3<f32>, deg: f32) -> vec3<f32> {
    let rad = deg * 0.0174532925;
    let k = vec3<f32>(0.57735, 0.57735, 0.57735);
    let cos_a = cos(rad);
    return rgb * cos_a + cross(k, rgb) * sin(rad) + k * dot(k, rgb) * (1.0 - cos_a);
}

fn apply_image_effects(color: vec4<f32>) -> vec4<f32> {
    var rgb = color.rgb;
    // Brightness (-1..1 offset) and contrast (around 0.5 midpoint).
    rgb = rgb + vec3<f32>(fx.brightness, fx.brightness, fx.brightness);
    rgb = (rgb - vec3<f32>(0.5, 0.5, 0.5)) * fx.contrast + vec3<f32>(0.5, 0.5, 0.5);
    rgb = clamp(rgb, vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(1.0, 1.0, 1.0));
    // Gamma.
    let g = 1.0 / max(fx.gamma, 0.05);
    rgb = pow(rgb, vec3<f32>(g, g, g));
    // Hue shift.
    if abs(fx.hue_deg) > 0.001 {
        rgb = apply_hue_shift(rgb, fx.hue_deg);
    }
    // Saturation & grayscale.
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = mix(vec3<f32>(luma, luma, luma), rgb, fx.saturation);
    rgb = mix(rgb, vec3<f32>(luma, luma, luma), clamp(fx.grayscale, 0.0, 1.0));
    rgb = clamp(rgb, vec3<f32>(0.0, 0.0, 0.0), vec3<f32>(1.0, 1.0, 1.0));
    return vec4<f32>(rgb, color.a);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var sample_col = textureSample(tex, samp, in.uv);

    if fx.enabled != 0u {
        if fx.blur_radius > 0.25 {
            let dims = vec2<f32>(textureDimensions(tex));
            let step_uv = vec2<f32>(fx.blur_radius, fx.blur_radius) / max(dims, vec2<f32>(1.0, 1.0));
            var acc = sample_col * 4.0;
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(step_uv.x, 0.0)) * 2.0;
            acc = acc + textureSample(tex, samp, in.uv - vec2<f32>(step_uv.x, 0.0)) * 2.0;
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(0.0, step_uv.y)) * 2.0;
            acc = acc + textureSample(tex, samp, in.uv - vec2<f32>(0.0, step_uv.y)) * 2.0;
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(step_uv.x, step_uv.y));
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(-step_uv.x, step_uv.y));
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(step_uv.x, -step_uv.y));
            acc = acc + textureSample(tex, samp, in.uv + vec2<f32>(-step_uv.x, -step_uv.y));
            sample_col = acc / 16.0;
        }
        sample_col = apply_image_effects(sample_col);
    }

    var alpha = sample_col.a;
    // Optional rounded corner clip when Background panel preview is active.
    if quad.clip_px.y > 0.5 && quad.clip_px.x > 0.0 {
        let img_min = cam.image_origin_px;
        let img_size = cam.image_dims * cam.effective_zoom_px;
        let center = img_min + img_size * 0.5;
        let d = rounded_box_sdf(in.px - center, img_size * 0.5, quad.clip_px.x);
        let mask = 1.0 - smoothstep(-0.75, 0.75, d);
        alpha = alpha * mask;
    }

    return vec4<f32>(sample_col.rgb * alpha, alpha);
}
"#;

/// Direct premultiplied-alpha quad shader for `below`, `active`, and `above` layers.
pub const LAYER_SHADER: &str = r#"
struct CameraUniform {
    viewport_px: vec2<f32>,
    image_origin_px: vec2<f32>,
    effective_zoom_px: f32,
    dpi_scale: f32,
    image_dims: vec2<f32>,
    bg_color: vec4<f32>,
    checker_mode: u32,
    checker_size_px: f32,
    _pad0: f32,
    _pad1: f32,
};

struct QuadUniform {
    rect_px: vec4<f32>,
    uv_rect: vec4<f32>,
    clip_px: vec4<f32>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var<uniform> quad: QuadUniform;
@group(0) @binding(2) var tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let p = quad.rect_px.xy + c * quad.rect_px.zw;
    let vp = max(cam.viewport_px, vec2<f32>(1.0, 1.0));
    let ndc = vec2<f32>((p.x / vp.x) * 2.0 - 1.0, 1.0 - (p.y / vp.y) * 2.0);
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = mix(quad.uv_rect.xy, quad.uv_rect.zw, c);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Source texture holds premultiplied RGBA8 directly from tiny-skia::Pixmap::data().
    return textureSample(tex, samp, in.uv);
}
"#;

/// Live WGSL effect shader supporting Blur, Pixelate, Highlight (multiply), Magnify, and Spotlight.
///
/// Effect `kind`:
/// - `0`: Blur (Gaussian-weighted 9-tap separable-style radial sampling inside tight patch)
/// - `1`: Pixelate (block-quantized sampling inside tight patch)
/// - `2`: Highlight (multiply blend tint)
/// - `3`: Magnify (centered zoom lens inside tight patch)
/// - `4`: Spotlight (darkened/blurred overlay outside up to `MAX_SPOTLIGHT_HOLES` holes)
pub const EFFECT_SHADER: &str = r#"
struct CameraUniform {
    viewport_px: vec2<f32>,
    image_origin_px: vec2<f32>,
    effective_zoom_px: f32,
    dpi_scale: f32,
    image_dims: vec2<f32>,
    bg_color: vec4<f32>,
    checker_mode: u32,
    checker_size_px: f32,
    _pad0: f32,
    _pad1: f32,
};

struct EffectUniform {
    quad_px: vec4<f32>,        // x, y, w, h in viewport device pixels
    effect_img_rect: vec4<f32>, // x0, y0, x1, y1 in image pixels
    sample_bounds: vec4<f32>,   // x, y, w, h in image pixels (source patch texture bounds)
    params: vec4<f32>,          // radius / pixel_size / factor / darken_alpha, blur_radius, hole_count, pad
    color: vec4<f32>,           // highlight RGBA
    kind: u32,
    ellipse: u32,
    _pad0: u32,
    _pad1: u32,
    // Each hole: hole_rects[i] = (x0, y0, x1, y1) in image px;
    // hole_meta[i] = (ellipse_flag, rotation_rad, 0.0, 0.0).
    hole_rects: array<vec4<f32>, 16>,
    hole_meta: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> cam: CameraUniform;
@group(0) @binding(1) var<uniform> eff: EffectUniform;
@group(0) @binding(2) var tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) img_pt: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let p = eff.quad_px.xy + c * eff.quad_px.zw;
    let vp = max(cam.viewport_px, vec2<f32>(1.0, 1.0));
    let ndc = vec2<f32>((p.x / vp.x) * 2.0 - 1.0, 1.0 - (p.y / vp.y) * 2.0);
    let z = max(cam.effective_zoom_px, 0.0001);
    var out: VsOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.img_pt = (p - cam.image_origin_px) / z;
    return out;
}

fn in_ellipse(pt: vec2<f32>, rect: vec4<f32>, rot: f32) -> bool {
    let center = (rect.xy + rect.zw) * 0.5;
    let half_sz = max((rect.zw - rect.xy) * 0.5, vec2<f32>(0.5, 0.5));
    let d = pt - center;
    let cs = cos(-rot);
    let sn = sin(-rot);
    let local = vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs) / half_sz;
    return dot(local, local) <= 1.0;
}

fn in_rect(pt: vec2<f32>, rect: vec4<f32>, rot: f32) -> bool {
    let center = (rect.xy + rect.zw) * 0.5;
    let half_sz = (rect.zw - rect.xy) * 0.5;
    let d = pt - center;
    let cs = cos(-rot);
    let sn = sin(-rot);
    let local = abs(vec2<f32>(d.x * cs - d.y * sn, d.x * sn + d.y * cs));
    return local.x <= half_sz.x && local.y <= half_sz.y;
}

fn img_to_patch_uv(img_pt: vec2<f32>) -> vec2<f32> {
    let sz = max(eff.sample_bounds.zw, vec2<f32>(1.0, 1.0));
    return clamp((img_pt - eff.sample_bounds.xy) / sz, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0));
}

fn sample_blur(uv: vec2<f32>, radius_img_px: f32) -> vec4<f32> {
    let patch_sz = max(eff.sample_bounds.zw, vec2<f32>(1.0, 1.0));
    let r = max(radius_img_px, 1.0);
    let step1 = vec2<f32>(r * 0.45, r * 0.45) / patch_sz;
    let step2 = vec2<f32>(r * 0.90, r * 0.90) / patch_sz;

    var acc = textureSample(tex, samp, uv) * 0.20;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(step1.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv - vec2<f32>(step1.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(0.0, step1.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv - vec2<f32>(0.0, step1.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(step2.x, step2.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(-step2.x, step2.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(step2.x, -step2.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    acc = acc + textureSample(tex, samp, clamp(uv + vec2<f32>(-step2.x, -step2.y), vec2<f32>(0.0), vec2<f32>(1.0))) * 0.10;
    return acc;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let pt = in.img_pt;

    // Spotlight (kind == 4): punch holes out of darkened/blurred overlay.
    if eff.kind == 4u {
        let count = min(u32(eff.params.z), 16u);
        for (var i = 0u; i < count; i = i + 1u) {
            let hmeta = eff.hole_meta[i];
            let hr = eff.hole_rects[i];
            let hit = select(in_rect(pt, hr, hmeta.y), in_ellipse(pt, hr, hmeta.y), hmeta.x > 0.5);
            if hit {
                discard;
            }
        }
        let darken = clamp(eff.params.x, 0.0, 1.0);
        if eff.params.y > 0.5 {
            let uv = img_to_patch_uv(pt);
            let blurred = sample_blur(uv, eff.params.y);
            let darkened = blurred.rgb * (1.0 - darken);
            return vec4<f32>(darkened * blurred.a, blurred.a);
        }
        return vec4<f32>(0.0, 0.0, 0.0, darken);
    }

    // Shape mask for Blur / Pixelate / Highlight / Magnify.
    if eff.ellipse != 0u {
        if !in_ellipse(pt, eff.effect_img_rect, 0.0) {
            discard;
        }
    }

    if eff.kind == 0u {
        // Blur.
        let c = sample_blur(img_to_patch_uv(pt), eff.params.x);
        return vec4<f32>(c.rgb * c.a, c.a);
    } else if eff.kind == 1u {
        // Pixelate.
        let block = max(eff.params.x, 1.0);
        let qpt = floor(pt / block) * block + vec2<f32>(block * 0.5, block * 0.5);
        let c = textureSample(tex, samp, img_to_patch_uv(qpt));
        return vec4<f32>(c.rgb * c.a, c.a);
    } else if eff.kind == 2u {
        // Highlight (multiply overlay via tinted alpha or base * color).
        let c = eff.color;
        let a = clamp(c.a, 0.0, 1.0);
        // Output premultiplied highlight tint for multiply pipeline or src-over fallback.
        return vec4<f32>(c.rgb * a, a);
    } else {
        // Magnify (kind == 3).
        let factor = max(eff.params.x, 1.0);
        let center = (eff.effect_img_rect.xy + eff.effect_img_rect.zw) * 0.5;
        let src_pt = center + (pt - center) / factor;
        let c = textureSample(tex, samp, img_to_patch_uv(src_pt));
        return vec4<f32>(c.rgb * c.a, c.a);
    }
}
"#;

const QUAD_UNIFORM_BYTES: usize = 48;
const EFFECT_UNIFORM_BYTES: usize = 608; // 96 header bytes + 16 * 16 hole_rects + 16 * 16 hole_meta

fn quad_uniform_bytes(
    rect_px: [f32; 4],
    uv_rect: [f32; 4],
    clip_px: [f32; 4],
) -> [u8; QUAD_UNIFORM_BYTES] {
    let mut b = [0u8; QUAD_UNIFORM_BYTES];
    let mut off = 0;
    for f in rect_px.into_iter().chain(uv_rect).chain(clip_px) {
        b[off..off + 4].copy_from_slice(&f.to_le_bytes());
        off += 4;
    }
    b
}

#[allow(clippy::too_many_arguments)]
fn effect_uniform_bytes(
    quad_px: [f32; 4],
    effect_img_rect: [f32; 4],
    sample_bounds: [f32; 4],
    params: [f32; 4],
    color: [f32; 4],
    kind: u32,
    ellipse: u32,
    holes: &[(Rect, bool, f32)],
) -> [u8; EFFECT_UNIFORM_BYTES] {
    let mut b = [0u8; EFFECT_UNIFORM_BYTES];
    let mut off = 0;
    for f in quad_px
        .into_iter()
        .chain(effect_img_rect)
        .chain(sample_bounds)
        .chain(params)
        .chain(color)
    {
        b[off..off + 4].copy_from_slice(&f.to_le_bytes());
        off += 4;
    }
    b[off..off + 4].copy_from_slice(&kind.to_le_bytes());
    b[off + 4..off + 8].copy_from_slice(&ellipse.to_le_bytes());
    // off+8..off+16 are _pad0, _pad1 (zeroed).
    off += 16;
    // hole_rects[16]
    let rects_base = off;
    for (i, (r, _, _)) in holes.iter().take(MAX_SPOTLIGHT_HOLES).enumerate() {
        let p = rects_base + i * 16;
        b[p..p + 4].copy_from_slice(&r.left.to_le_bytes());
        b[p + 4..p + 8].copy_from_slice(&r.top.to_le_bytes());
        b[p + 8..p + 12].copy_from_slice(&r.right.to_le_bytes());
        b[p + 12..p + 16].copy_from_slice(&r.bottom.to_le_bytes());
    }
    // hole_meta[16]
    let meta_base = rects_base + MAX_SPOTLIGHT_HOLES * 16;
    for (i, (_, is_ellipse, rot)) in holes.iter().take(MAX_SPOTLIGHT_HOLES).enumerate() {
        let p = meta_base + i * 16;
        let e = if *is_ellipse { 1.0f32 } else { 0.0f32 };
        b[p..p + 4].copy_from_slice(&e.to_le_bytes());
        b[p + 4..p + 8].copy_from_slice(&rot.to_le_bytes());
    }
    b
}

struct GpuTile {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

struct GpuLayerSlot {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    uploaded_ptr: *const u8,
    uploaded_len: usize,
    uploaded_rect: PixelRect,
    target_rect: Rect,
}

// SAFETY: `uploaded_ptr` is used strictly as an identity tag for change detection and is never
// dereferenced.
unsafe impl Send for GpuLayerSlot {}

struct EffectSlot {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    uniform_buf: wgpu::Buffer,
    last_bounds: Option<PixelRect>,
    last_base_gen: u64,
}

struct GpuResources {
    linear_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    bg_layout: wgpu::BindGroupLayout,
    tile_layout: wgpu::BindGroupLayout,
    layer_layout: wgpu::BindGroupLayout,
    effect_layout: wgpu::BindGroupLayout,
    camera_buf: wgpu::Buffer,
    bg_buf: wgpu::Buffer,
    fx_buf: wgpu::Buffer,
    fallback_view: wgpu::TextureView,
}

struct Pipelines {
    format: wgpu::TextureFormat,
    bg: wgpu::RenderPipeline,
    tile: wgpu::RenderPipeline,
    layer: wgpu::RenderPipeline,
    effect_over: wgpu::RenderPipeline,
    effect_multiply: wgpu::RenderPipeline,
}

/// Pure-Rust `nsh_gpu::GpuRenderer` implementation for the Image Editor viewport.
pub struct EditorGpuRenderer {
    shared: SharedGpuState,
    renderer_id: u64,
    emitted_ready: bool,
    last_gens: ViewportGenerations,
    packet: ViewportPacket,
    res: Option<GpuResources>,
    pipelines: Option<Pipelines>,
    tiles: Vec<GpuTile>,
    uploaded_base_gen: u64,
    below: Option<GpuLayerSlot>,
    active: Option<GpuLayerSlot>,
    above: Option<GpuLayerSlot>,
    below_buf: Option<wgpu::Buffer>,
    active_buf: Option<wgpu::Buffer>,
    above_buf: Option<wgpu::Buffer>,
    tile_bufs: Vec<wgpu::Buffer>,
    effect_slots: Vec<EffectSlot>,
}

impl EditorGpuRenderer {
    /// Creates a new viewport renderer bound to `shared`.
    pub fn new(shared: SharedGpuState) -> Self {
        Self {
            shared,
            renderer_id: 0,
            emitted_ready: false,
            last_gens: ViewportGenerations::default(),
            packet: ViewportPacket::default(),
            res: None,
            pipelines: None,
            tiles: Vec::new(),
            uploaded_base_gen: 0,
            below: None,
            active: None,
            above: None,
            below_buf: None,
            active_buf: None,
            above_buf: None,
            tile_bufs: Vec::new(),
            effect_slots: Vec::new(),
        }
    }

    fn premul_blend() -> wgpu::BlendState {
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        }
    }

    fn multiply_blend() -> wgpu::BlendState {
        wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        }
    }

    fn build_pipelines(
        device: &wgpu::Device,
        res: &GpuResources,
        format: wgpu::TextureFormat,
    ) -> Pipelines {
        let make_pipeline = |label: &str,
                             wgsl: &str,
                             layout: &wgpu::BindGroupLayout,
                             blend: Option<wgpu::BlendState>| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(wgsl)),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        Pipelines {
            format,
            bg: make_pipeline("sharex-bg-checker", BG_CHECKER_SHADER, &res.bg_layout, None),
            tile: make_pipeline(
                "sharex-base-tile",
                TILE_SHADER,
                &res.tile_layout,
                Some(Self::premul_blend()),
            ),
            layer: make_pipeline(
                "sharex-premul-layer",
                LAYER_SHADER,
                &res.layer_layout,
                Some(Self::premul_blend()),
            ),
            effect_over: make_pipeline(
                "sharex-effect-over",
                EFFECT_SHADER,
                &res.effect_layout,
                Some(Self::premul_blend()),
            ),
            effect_multiply: make_pipeline(
                "sharex-effect-multiply",
                EFFECT_SHADER,
                &res.effect_layout,
                Some(Self::multiply_blend()),
            ),
        }
    }

    fn upload_rgba_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        (texture, view)
    }

    fn write_uniform_buffer(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn sync_base_tiles(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.uploaded_base_gen == self.packet.gens.base_gen {
            return;
        }
        self.tiles.clear();
        self.tile_bufs.clear();
        if let Some(base) = &self.packet.base {
            for tile in base.tiles.iter() {
                if tile.width == 0 || tile.height == 0 {
                    continue;
                }
                let (texture, view) = Self::upload_rgba_texture(
                    device,
                    queue,
                    "sharex-base-tile",
                    tile.width,
                    tile.height,
                    &tile.pixels,
                );
                self.tile_bufs.push(Self::write_uniform_buffer(
                    device,
                    "sharex-tile-quad",
                    QUAD_UNIFORM_BYTES,
                ));
                self.tiles.push(GpuTile {
                    x: tile.x,
                    y: tile.y,
                    width: tile.width,
                    height: tile.height,
                    _texture: texture,
                    view,
                });
            }
        }
        self.uploaded_base_gen = self.packet.gens.base_gen;
    }

    fn sync_layer_slot(
        slot: &mut Option<GpuLayerSlot>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        layer: Option<&PremulLayer>,
    ) {
        let Some(layer) = layer else {
            *slot = None;
            return;
        };
        let (w, h) = (layer.rect.width, layer.rect.height);
        if w == 0 || h == 0 || layer.pixels.len() < (w as usize * h as usize * 4) {
            *slot = None;
            return;
        }
        let ptr = layer.pixels.as_ptr();
        let len = layer.pixels.len();
        if let Some(existing) = slot.as_mut() {
            if existing.uploaded_ptr == ptr
                && existing.uploaded_len == len
                && existing.uploaded_rect == layer.rect
            {
                // Translation-only move: skip texture upload, update placement only.
                existing.target_rect = layer.target_rect;
                return;
            }
            if existing.width == w && existing.height == h {
                queue.write_texture(
                    existing.texture.as_image_copy(),
                    &layer.pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                    existing.texture.size(),
                );
                existing.uploaded_ptr = ptr;
                existing.uploaded_len = len;
                existing.uploaded_rect = layer.rect;
                existing.target_rect = layer.target_rect;
                return;
            }
        }
        let (texture, view) = Self::upload_rgba_texture(device, queue, label, w, h, &layer.pixels);
        *slot = Some(GpuLayerSlot {
            width: w,
            height: h,
            texture,
            view,
            uploaded_ptr: ptr,
            uploaded_len: len,
            uploaded_rect: layer.rect,
            target_rect: layer.target_rect,
        });
    }

    fn ensure_effect_slot(
        slot: &mut Option<&mut EffectSlot>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base: Option<&TiledBase>,
        base_gen: u64,
        bounds: PixelRect,
    ) {
        let Some(slot) = slot else {
            return;
        };
        let Some(base) = base else {
            return;
        };
        if slot.last_bounds == Some(bounds) && slot.last_base_gen == base_gen {
            return;
        }
        let Some((clamped, pixels)) = base.extract_patch_rgba(bounds) else {
            return;
        };
        if slot.width == clamped.width && slot.height == clamped.height {
            queue.write_texture(
                slot.texture.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(clamped.width * 4),
                    rows_per_image: Some(clamped.height),
                },
                slot.texture.size(),
            );
        } else {
            let (texture, view) = Self::upload_rgba_texture(
                device,
                queue,
                "sharex-effect-patch",
                clamped.width,
                clamped.height,
                &pixels,
            );
            slot.width = clamped.width;
            slot.height = clamped.height;
            slot.texture = texture;
            slot.view = view;
        }
        slot.last_bounds = Some(clamped);
        slot.last_base_gen = base_gen;
    }
}

impl GpuRenderer for EditorGpuRenderer {
    fn prepare(&mut self, cx: &GpuContext<'_>) {
        let device = cx.device();
        let queue = cx.queue();

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sharex-linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sharex-nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let uniform_entry =
            |binding: u32, visibility: wgpu::ShaderStages| wgpu::BindGroupLayoutEntry {
                binding,
                visibility,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
        let texture_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };

        let bg_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharex-bg-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
                uniform_entry(1, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let tile_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharex-tile-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                uniform_entry(1, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                uniform_entry(2, wgpu::ShaderStages::FRAGMENT),
                texture_entry(3),
                sampler_entry(4),
            ],
        });
        let layer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharex-layer-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                uniform_entry(1, wgpu::ShaderStages::VERTEX),
                texture_entry(2),
                sampler_entry(3),
            ],
        });
        let effect_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sharex-effect-layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                uniform_entry(1, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                texture_entry(2),
                sampler_entry(3),
            ],
        });

        let camera_buf =
            Self::write_uniform_buffer(device, "sharex-camera", CameraUniform::BYTE_SIZE);
        let bg_buf = Self::write_uniform_buffer(
            device,
            "sharex-bg-preview",
            BackgroundPreviewUniform::BYTE_SIZE,
        );
        let fx_buf = Self::write_uniform_buffer(
            device,
            "sharex-image-fx",
            ImageEffectPreviewUniform::BYTE_SIZE,
        );
        let (_fb_tex, fallback_view) =
            Self::upload_rgba_texture(device, queue, "sharex-fallback", 1, 1, &[0, 0, 0, 0]);

        self.below_buf = Some(Self::write_uniform_buffer(
            device,
            "sharex-below-quad",
            QUAD_UNIFORM_BYTES,
        ));
        self.active_buf = Some(Self::write_uniform_buffer(
            device,
            "sharex-active-quad",
            QUAD_UNIFORM_BYTES,
        ));
        self.above_buf = Some(Self::write_uniform_buffer(
            device,
            "sharex-above-quad",
            QUAD_UNIFORM_BYTES,
        ));

        self.res = Some(GpuResources {
            linear_sampler,
            nearest_sampler,
            bg_layout,
            tile_layout,
            layer_layout,
            effect_layout,
            camera_buf,
            bg_buf,
            fx_buf,
            fallback_view,
        });

        if self.renderer_id != 0 {
            self.shared.release_renderer(self.renderer_id);
        }
        let waker = cx.waker();
        self.renderer_id = self.shared.register_renderer(waker.clone());
        self.emitted_ready = false;
        waker.wake();
    }

    fn animating(&self) -> bool {
        false
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        if self.res.is_none() {
            return;
        }
        let device = frame.device();
        let queue = frame.queue();

        // Pull latest shared state only when a generation counter advanced.
        if let Some(next) = self.shared.snapshot_if_changed(&self.last_gens) {
            self.last_gens = next.gens;
            self.packet = next;
        }

        // Upload base tiles only when base_gen advanced (before borrowing `self.res`).
        self.sync_base_tiles(device, queue);

        let res = self.res.as_ref().expect("checked above");

        // Rebuild pipelines lazily only if the target surface format changed.
        let format = frame.format();
        if self.pipelines.as_ref().is_none_or(|p| p.format != format) {
            self.pipelines = Some(Self::build_pipelines(device, res, format));
        }

        // Always keep viewport dimensions accurate even on resize before camera sync.
        let mut cam = self.packet.camera;
        cam.viewport_px = [frame.width() as f32, frame.height() as f32];
        queue.write_buffer(&res.camera_buf, 0, &cam.to_bytes());
        queue.write_buffer(&res.bg_buf, 0, &self.packet.bg_preview.to_bytes());
        queue.write_buffer(&res.fx_buf, 0, &self.packet.image_effect_preview.to_bytes());

        // Upload premultiplied annotation layers only when changed (translation skips upload).
        Self::sync_layer_slot(
            &mut self.below,
            device,
            queue,
            "sharex-below-layer",
            self.packet.below.as_ref(),
        );
        Self::sync_layer_slot(
            &mut self.active,
            device,
            queue,
            "sharex-active-layer",
            self.packet.active.as_ref(),
        );
        Self::sync_layer_slot(
            &mut self.above,
            device,
            queue,
            "sharex-above-layer",
            self.packet.above.as_ref(),
        );

        let z = cam.effective_zoom_px.max(0.0001);
        let ox = cam.image_origin_px[0];
        let oy = cam.image_origin_px[1];
        let use_nearest = z >= NEAREST_ZOOM_THRESHOLD;

        // Prepare effect slots & tight source patches before starting the render pass.
        let needed_effects = self.packet.active_effects.len();
        while self.effect_slots.len() < needed_effects {
            let (texture, view) = Self::upload_rgba_texture(
                device,
                queue,
                "sharex-effect-patch",
                1,
                1,
                &[0, 0, 0, 0],
            );
            self.effect_slots.push(EffectSlot {
                width: 1,
                height: 1,
                texture,
                view,
                uniform_buf: Self::write_uniform_buffer(
                    device,
                    "sharex-effect-uniform",
                    EFFECT_UNIFORM_BYTES,
                ),
                last_bounds: None,
                last_base_gen: 0,
            });
        }
        let img_w = cam.image_dims[0].max(0.0) as u32;
        let img_h = cam.image_dims[1].max(0.0) as u32;
        let mut effect_meta: Vec<(bool, wgpu::BindGroup)> = Vec::with_capacity(needed_effects);

        for (i, op) in self.packet.active_effects.iter().enumerate() {
            let slot = &mut self.effect_slots[i];
            let (kind, is_ellipse, rect, params, color, holes, sample_bounds, is_multiply) =
                match op {
                    GpuEffectOp::Blur {
                        rect,
                        radius,
                        ellipse,
                        sample_bounds,
                    } => (
                        0u32,
                        u32::from(*ellipse),
                        *rect,
                        [*radius, 0.0, 0.0, 0.0],
                        [0.0; 4],
                        Vec::new(),
                        Some(*sample_bounds),
                        false,
                    ),
                    GpuEffectOp::Pixelate {
                        rect,
                        pixel_size,
                        ellipse,
                        sample_bounds,
                    } => (
                        1u32,
                        u32::from(*ellipse),
                        *rect,
                        [*pixel_size, 0.0, 0.0, 0.0],
                        [0.0; 4],
                        Vec::new(),
                        Some(*sample_bounds),
                        false,
                    ),
                    GpuEffectOp::Highlight { rect, color } => {
                        (2u32, 0u32, *rect, [0.0; 4], *color, Vec::new(), None, true)
                    }
                    GpuEffectOp::Magnify {
                        rect,
                        factor,
                        ellipse,
                        sample_bounds,
                    } => (
                        3u32,
                        u32::from(*ellipse),
                        *rect,
                        [*factor, 0.0, 0.0, 0.0],
                        [0.0; 4],
                        Vec::new(),
                        Some(*sample_bounds),
                        false,
                    ),
                    GpuEffectOp::Spotlight {
                        holes,
                        darken_alpha,
                        blur_radius,
                    } => {
                        let hs: Vec<_> = holes
                            .iter()
                            .map(|h| (h.rect, h.ellipse, h.rotation))
                            .collect();
                        let sb = if *blur_radius > 0.5 && img_w > 0 && img_h > 0 {
                            Some(PixelRect {
                                x: 0,
                                y: 0,
                                width: img_w,
                                height: img_h,
                            })
                        } else {
                            None
                        };
                        (
                            4u32,
                            0u32,
                            sharex_annotate::Rect::from_xywh(0.0, 0.0, img_w as f32, img_h as f32),
                            [
                                *darken_alpha,
                                *blur_radius,
                                hs.len().min(MAX_SPOTLIGHT_HOLES) as f32,
                                0.0,
                            ],
                            [0.0; 4],
                            hs,
                            sb,
                            false,
                        )
                    }
                };

            if let Some(sb) = sample_bounds {
                let mut slot_ref = Some(slot);
                Self::ensure_effect_slot(
                    &mut slot_ref,
                    device,
                    queue,
                    self.packet.base.as_ref(),
                    self.packet.gens.base_gen,
                    sb,
                );
            }
            let slot = &self.effect_slots[i];
            let actual_bounds = slot.last_bounds.unwrap_or(PixelRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            });
            let quad_px = [
                ox + rect.left * z,
                oy + rect.top * z,
                rect.width().max(0.0) * z,
                rect.height().max(0.0) * z,
            ];
            let ubytes = effect_uniform_bytes(
                quad_px,
                [rect.left, rect.top, rect.right, rect.bottom],
                [
                    actual_bounds.x as f32,
                    actual_bounds.y as f32,
                    actual_bounds.width as f32,
                    actual_bounds.height as f32,
                ],
                params,
                color,
                kind,
                is_ellipse,
                &holes,
            );
            queue.write_buffer(&slot.uniform_buf, 0, &ubytes);
            let tex_view = if sample_bounds.is_some() {
                &slot.view
            } else {
                &res.fallback_view
            };
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sharex-effect-bg"),
                layout: &res.effect_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: res.camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: slot.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(tex_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&res.linear_sampler),
                    },
                ],
            });
            effect_meta.push((is_multiply, bg));
        }

        // Write tile quad uniforms & bind groups.
        let tile_sampler = if use_nearest {
            &res.nearest_sampler
        } else {
            &res.linear_sampler
        };
        let clip_enabled = if self.packet.bg_preview.enabled != 0 {
            1.0
        } else {
            0.0
        };
        let corner_px = self.packet.bg_preview.corner_radius * z;
        let mut tile_bgs = Vec::with_capacity(self.tiles.len());
        for (i, tile) in self.tiles.iter().enumerate() {
            let qbytes = quad_uniform_bytes(
                [
                    ox + tile.x as f32 * z,
                    oy + tile.y as f32 * z,
                    tile.width as f32 * z,
                    tile.height as f32 * z,
                ],
                [0.0, 0.0, 1.0, 1.0],
                [
                    corner_px,
                    clip_enabled,
                    cam.image_dims[0],
                    cam.image_dims[1],
                ],
            );
            queue.write_buffer(&self.tile_bufs[i], 0, &qbytes);
            tile_bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sharex-tile-bg"),
                layout: &res.tile_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: res.camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.tile_bufs[i].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: res.fx_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&tile.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(tile_sampler),
                    },
                ],
            }));
        }

        // Write layer quad uniforms & bind groups.
        let build_layer_bg = |slot: Option<&GpuLayerSlot>, buf: Option<&wgpu::Buffer>| {
            let (slot, buf) = (slot?, buf?);
            let tr = slot.target_rect;
            let qbytes = quad_uniform_bytes(
                [tr.left, tr.top, tr.width().max(0.0), tr.height().max(0.0)],
                [0.0, 0.0, 1.0, 1.0],
                [0.0; 4],
            );
            queue.write_buffer(buf, 0, &qbytes);
            Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sharex-layer-bg"),
                layout: &res.layer_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: res.camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&slot.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&res.linear_sampler),
                    },
                ],
            }))
        };
        let below_bg = build_layer_bg(self.below.as_ref(), self.below_buf.as_ref());
        let active_bg = build_layer_bg(self.active.as_ref(), self.active_buf.as_ref());
        let above_bg = build_layer_bg(self.above.as_ref(), self.above_buf.as_ref());

        let bg_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharex-bg-checker-bg"),
            layout: &res.bg_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: res.camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: res.bg_buf.as_entire_binding(),
                },
            ],
        });

        let pipelines = self.pipelines.as_ref().expect("pipelines built above");
        let target_view = frame.target().clone();
        let clear = cam.bg_color;

        let mut pass = frame
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sharex-editor-viewport"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0] as f64,
                            g: clear[1] as f64,
                            b: clear[2] as f64,
                            a: clear[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

        // 1. Workspace background + transparency checkerboard + Background panel backdrop/shadow.
        pass.set_pipeline(&pipelines.bg);
        pass.set_bind_group(0, &bg_bind_group, &[]);
        pass.draw(0..3, 0..1);

        // 2. Tiled base image (with optional live Image Effects preview).
        if !tile_bgs.is_empty() {
            pass.set_pipeline(&pipelines.tile);
            for bg in &tile_bgs {
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..6, 0..1);
            }
        }

        // 3. Frozen `below` premultiplied annotation layer.
        if let Some(bg) = &below_bg {
            pass.set_pipeline(&pipelines.layer);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }

        // 4. Live WGSL effect passes (Blur / Pixelate / Highlight / Magnify / Spotlight).
        for (is_multiply, bg) in &effect_meta {
            let p = if *is_multiply {
                &pipelines.effect_multiply
            } else {
                &pipelines.effect_over
            };
            pass.set_pipeline(p);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }

        // 5. Active premultiplied annotation layer.
        if let Some(bg) = &active_bg {
            pass.set_pipeline(&pipelines.layer);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }

        // 6. Frozen `above` premultiplied annotation layer.
        if let Some(bg) = &above_bg {
            pass.set_pipeline(&pipelines.layer);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..6, 0..1);
        }

        drop(pass);
        if !self.emitted_ready {
            self.emitted_ready = true;
            frame.emit("gpu_ready", nsh_core::JsonValue::Null);
        }
    }
}

impl Drop for EditorGpuRenderer {
    fn drop(&mut self) {
        if self.renderer_id != 0 {
            self.shared.release_renderer(self.renderer_id);
        }
    }
}

/// Ensures `Arc<[u8]>` re-export convenience check compiles cleanly without unused warnings.
#[allow(dead_code)]
fn _assert_renderer_send() {
    fn is_send<T: Send + 'static>() {}
    is_send::<EditorGpuRenderer>();
    is_send::<Arc<[u8]>>();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate_wgsl(name: &str, src: &str) {
        let module = wgpu::naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{name} failed WGSL parse:\n{}", e.emit_to_string(src)));
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} failed WGSL validation:\n{e:?}"));
    }

    #[test]
    fn all_wgsl_shaders_parse_and_validate_cleanly() {
        validate_wgsl("BG_CHECKER_SHADER", BG_CHECKER_SHADER);
        validate_wgsl("TILE_SHADER", TILE_SHADER);
        validate_wgsl("LAYER_SHADER", LAYER_SHADER);
        validate_wgsl("EFFECT_SHADER", EFFECT_SHADER);
    }

    #[test]
    fn renderer_does_not_animate_when_idle() {
        let renderer = EditorGpuRenderer::new(SharedGpuState::new());
        assert!(!renderer.animating());
    }

    #[test]
    fn effect_and_quad_uniform_byte_layouts_are_aligned() {
        assert_eq!(QUAD_UNIFORM_BYTES % 16, 0);
        assert_eq!(EFFECT_UNIFORM_BYTES % 16, 0);

        let q = quad_uniform_bytes(
            [1.0, 2.0, 3.0, 4.0],
            [0.0, 0.0, 1.0, 1.0],
            [8.0, 1.0, 0.0, 0.0],
        );
        assert_eq!(f32::from_le_bytes(q[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(q[32..36].try_into().unwrap()), 8.0);

        let holes = vec![(Rect::from_xywh(10.0, 20.0, 30.0, 40.0), true, 0.5f32)];
        let e = effect_uniform_bytes(
            [0.0, 0.0, 100.0, 100.0],
            [0.0, 0.0, 100.0, 100.0],
            [0.0, 0.0, 100.0, 100.0],
            [0.6, 4.0, 1.0, 0.0],
            [1.0, 1.0, 0.0, 0.5],
            4,
            0,
            &holes,
        );
        assert_eq!(u32::from_le_bytes(e[80..84].try_into().unwrap()), 4);
        assert_eq!(f32::from_le_bytes(e[96..100].try_into().unwrap()), 10.0);
        assert_eq!(
            f32::from_le_bytes(e[96 + 16 * 16..96 + 16 * 16 + 4].try_into().unwrap()),
            1.0
        );
        assert_eq!(
            f32::from_le_bytes(e[96 + 16 * 16 + 4..96 + 16 * 16 + 8].try_into().unwrap()),
            0.5
        );
    }
}
