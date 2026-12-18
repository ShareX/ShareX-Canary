//! Signature ShareX-Canary GPUI update Restart UI effect — **Optical Aperture & Prism Shutter Pulse**.
//!
//! Renders an expanding 8-blade optical aperture shockwave with RGB spectral prism dispersion,
//! rotating volumetric aperture rays, an illuminated precision viewfinder micro-grid inside the
//! passing wave crest, and a deep-sapphire optical vignette + centered status pill during the
//! restart hold.
//!
//! Each frame is synthesized into a compact aspect-matched BGRA buffer (<= 384 px long edge,
//! < 1.5 ms/frame), uploaded to GPUI as a `RenderImage` with hardware bilinear scaling, and the
//! previous frame's GPU texture is immediately released via `window.drop_image` so VRAM stays flat.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, FontWeight, Global, ImageSource, InteractiveElement, IntoElement,
    ParentElement, RenderImage, SharedString, Styled, Window, div, img, px,
};
use image::{Frame, RgbaImage};
use sharex_ui::{Theme, border::ScaledBorder, fonts::TextFont as _, hsla};

const BEAM_MS: f32 = 1350.0;
const RESTART_HOLD_MS: u64 = 550;
const AHEAD: f32 = 0.11;
const BEHIND: f32 = 0.28;
const BEAM_SPREAD: f32 = 0.48;
const BEAM_ALPHA: f32 = 0.96;
const MAX_RENDER_SIDE: f32 = 384.0;

struct ActiveBeam {
    started: Instant,
    hold_started: Option<Instant>,
    label: SharedString,
    on_complete: Option<Box<dyn FnOnce(&mut App)>>,
    last_image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
struct UpdateBeamGlobal {
    active: Option<ActiveBeam>,
}

impl Global for UpdateBeamGlobal {}

/// Plays the Optical Aperture & Prism Shutter Pulse across `MainWindow`, then runs `on_complete`.
///
/// If `open_main_if_closed` is `true` (e.g. preview from About), opens `MainWindow` first.
/// Otherwise, if `MainWindow` is not open (background/tray restart), runs `on_complete` immediately.
pub fn play_restart_sweep(
    label: SharedString,
    open_main_if_closed: bool,
    on_complete: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) {
    if !crate::main_window::is_open(cx) {
        if open_main_if_closed {
            if let Err(e) = crate::main_window::open(cx) {
                log::warn!("update_fx: could not open main window for preview: {e:#}");
                on_complete(cx);
                return;
            }
        } else {
            on_complete(cx);
            return;
        }
    }

    cx.default_global::<UpdateBeamGlobal>();
    let prev_img = cx
        .global_mut::<UpdateBeamGlobal>()
        .active
        .take()
        .and_then(|b| b.last_image);
    cx.global_mut::<UpdateBeamGlobal>().active = Some(ActiveBeam {
        started: Instant::now(),
        hold_started: None,
        label,
        on_complete: Some(Box::new(on_complete)),
        last_image: prev_img,
    });
    log::info!("update_fx: started Optical Aperture & Prism Shutter sweep");
    crate::main_window::refresh(cx);
}

/// Renders the active update beam overlay on top of `MainWindow` and drives vsync frames.
pub fn render_overlay(window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    if !cx.has_global::<UpdateBeamGlobal>() {
        return None;
    }

    let now = Instant::now();
    let (progress, holding, elapsed_secs, label, prev_img, finished_cb) = {
        let g = cx.global_mut::<UpdateBeamGlobal>();
        let active = g.active.as_mut()?;

        if let Some(hold_at) = active.hold_started {
            if hold_at.elapsed() >= Duration::from_millis(RESTART_HOLD_MS) {
                let done = g.active.take().unwrap();
                if let Some(old) = done.last_image {
                    let _ = window.drop_image(old);
                }
                log::info!("update_fx: Optical Aperture sweep complete");
                if let Some(cb) = done.on_complete {
                    cx.defer(move |cx| cb(cx));
                }
                return None;
            }
            (
                1.0_f32,
                true,
                active.started.elapsed().as_secs_f32(),
                active.label.clone(),
                active.last_image.take(),
                None::<Box<dyn FnOnce(&mut App)>>,
            )
        } else {
            let elapsed_secs = active.started.elapsed().as_secs_f32();
            let progress = ((elapsed_secs * 1000.0) / BEAM_MS).clamp(0.0, 1.0);
            let holding = if progress >= 1.0 {
                active.hold_started = Some(now);
                true
            } else {
                false
            };
            (
                progress,
                holding,
                elapsed_secs,
                active.label.clone(),
                active.last_image.take(),
                None,
            )
        }
    };
    let _ = finished_cb;

    if let Some(old) = prev_img {
        let _ = window.drop_image(old);
    }

    let viewport = window.viewport_size();
    let vw = f32::from(viewport.width).max(320.0);
    let vh = f32::from(viewport.height).max(240.0);
    let scale = (MAX_RENDER_SIDE / vw.max(vh)).min(1.0);
    let bw = ((vw * scale).round() as u32).max(64);
    let bh = ((vh * scale).round() as u32).max(48);

    let bgra = render_aperture_frame(bw, bh, vw, vh, progress, holding, elapsed_secs);
    let render_img = Arc::new(RenderImage::new([Frame::new(bgra)]));

    if let Some(active) = cx.global_mut::<UpdateBeamGlobal>().active.as_mut() {
        active.last_image = Some(render_img.clone());
    }
    window.request_animation_frame();

    let theme = Theme::get(cx).clone();
    let p = &theme.palette;
    let show_pill = holding || progress > 0.62;

    Some(
        div()
            .id("update-beam-overlay")
            .absolute()
            .inset_0()
            .child(img(ImageSource::Render(render_img)).size_full())
            .children(show_pill.then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .px(px(20.0))
                            .py(px(12.0))
                            .rounded(px(10.0))
                            .bg(hsla(p.background_panel).opacity(0.92))
                            .scaled_border(1.0)
                            .border_color(hsla(p.accent).opacity(0.85))
                            .text_font(theme.font_family)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(p.text))
                            .child(label),
                    )
            }))
            .into_any_element(),
    )
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn prism_color(t: f32) -> [f32; 3] {
    let tau = std::f32::consts::TAU;
    [
        (0.46 + 0.46 * (tau * (t + 0.55)).cos()).clamp(0.0, 1.0),
        (0.58 + 0.42 * (tau * (t + 0.20)).cos()).clamp(0.0, 1.0),
        (0.76 + 0.34 * (tau * (t + 0.08)).cos()).clamp(0.0, 1.0),
    ]
}

/// Synthesizes one frame of the Optical Aperture & Prism Shutter Pulse as BGRA pixels.
fn render_aperture_frame(
    bw: u32,
    bh: u32,
    vw: f32,
    vh: f32,
    progress: f32,
    holding: bool,
    t: f32,
) -> RgbaImage {
    // Radiate from the left navigation bar's bottom-left area diagonally across the task grid.
    let ox = 92.0_f32;
    let oy = (vh - 64.0).max(40.0);
    let corner = ox
        .hypot(oy)
        .max((vw - ox).hypot(oy))
        .max(ox.hypot(vh - oy))
        .max((vw - ox).hypot(vh - oy));
    let end_radius = (corner / vh + 2.0 * BEHIND * BEAM_SPREAD) / 0.88;

    let reach_p = ease_in_out(progress);
    let u_radius = (end_radius * reach_p).max(0.001);
    let u_alpha = if holding {
        0.0
    } else {
        BEAM_ALPHA * smoothstep(0.015, 0.14, u_radius) * (1.0 - smoothstep(0.78, 1.0, progress))
    };
    let active_wave = if holding { 0.0_f32 } else { 1.0_f32 };
    let hold_f = if holding { 1.0_f32 } else { 0.0_f32 };
    let hold_strength = hold_f + (1.0 - hold_f) * smoothstep(0.52, 1.0, progress);
    let halo_pulse = hold_f * (0.32 + 0.12 * (t * 6.5).sin());

    let aspect = vw / vh;
    let inv_bw = 1.0 / bw as f32;
    let inv_bh = 1.0 / bh as f32;
    let inv_vh = 1.0 / vh;
    let grid_spacing = 36.0_f32;

    let mut raw = vec![0u8; (bw * bh * 4) as usize];

    for y in 0..bh {
        let uv_y = (y as f32 + 0.5) * inv_bh;
        let frag_y = uv_y * vh;
        let py = (frag_y - oy) * inv_vh;
        let gy = (((frag_y / grid_spacing + 0.5).fract() - 0.5).abs()) * grid_spacing;
        let grid_y = 1.0 - smoothstep(0.0, 1.6, gy);
        let cy = uv_y - 0.5;
        let row_off = (y * bw * 4) as usize;

        for x in 0..bw {
            let uv_x = (x as f32 + 0.5) * inv_bw;
            let frag_x = uv_x * vw;
            let px = (frag_x - ox) * inv_vh;
            let dist = (px * px + py * py).sqrt();
            let angle = py.atan2(px);

            let aperture_shape = 1.0
                + 0.036 * (angle * 8.0 - t * 2.6).cos()
                + 0.015 * (angle * 16.0 + t * 4.2).sin();
            let ring = u_radius * aperture_shape;
            let s = dist - ring;
            let reach = (if s > 0.0 { AHEAD } else { BEHIND }) * BEAM_SPREAD;

            // Chromatic prism dispersion: three offset spectral rings (R ahead, G core, B trailing)
            let split = -0.018_f32;
            let s_r = s - split;
            let s_b = s + split;
            let inv_cr = 1.0 / (reach * 0.28).max(0.001).powi(2);
            let inv_cg = 1.0 / (reach * 0.24).max(0.001).powi(2);

            let crest_r = (-(s_r * s_r) * inv_cr).exp() * u_alpha * active_wave;
            let crest_g = (-(s * s) * inv_cg).exp() * u_alpha * active_wave;
            let crest_b = (-(s_b * s_b) * inv_cr).exp() * u_alpha * active_wave;

            let band = (-(s * s) / (reach * reach).max(0.0001)).exp() * u_alpha * active_wave;
            let razor =
                (-(s * s) / ((reach * 0.11).powi(2)).max(0.00004)).exp() * u_alpha * active_wave;
            let echo_t = (s + reach * 0.58) / (reach * 0.20).max(0.001);
            let inner_echo = (-(echo_t * echo_t)).exp() * u_alpha * active_wave * 0.56;

            let ray_base = 0.5 + 0.5 * (angle * 8.0 - t * 3.0 + dist * 4.0).cos();
            let rays = (ray_base * ray_base * ray_base * ray_base) * band * 0.55;

            let hue = progress * 0.72 + s * 1.45 + 0.16 * (angle * 4.0 - t * 2.2).sin();
            let prism = prism_color(hue);
            let echo_col = prism_color(hue + 0.36);

            let gx = (((frag_x / grid_spacing + 0.5).fract() - 0.5).abs()) * grid_spacing;
            let grid_line = (1.0 - smoothstep(0.0, 1.6, gx)).max(grid_y);
            let viewfinder = grid_line * band * 0.55;

            let r = prism[0] * (band * 0.52)
                + crest_r * 0.62
                + echo_col[0] * (inner_echo * 0.72)
                + 0.86 * (razor * 0.95)
                + 0.42 * (rays + viewfinder);
            let g = prism[1] * (band * 0.52)
                + crest_g * 0.57
                + echo_col[1] * (inner_echo * 0.72)
                + 0.97 * (razor * 0.95)
                + 0.85 * (rays + viewfinder);
            let b = prism[2] * (band * 0.52)
                + crest_b * 0.67
                + echo_col[2] * (inner_echo * 0.72)
                + 1.00 * (razor * 0.95)
                + 1.00 * (rays + viewfinder);

            let wave_alpha = (band * 0.52
                + crest_r.max(crest_g).max(crest_b) * 0.45
                + inner_echo * 0.42
                + razor * 0.82
                + (rays + viewfinder) * 0.40)
                .clamp(0.0, 0.92);

            let cx_d = (uv_x - 0.5) * aspect;
            let center_d = (cx_d * cx_d + cy * cy).sqrt();
            let vignette = smoothstep(0.22, 0.95, center_d);
            let dim_alpha = (0.20 + 0.42 * vignette) * hold_strength;

            let combined_alpha = (wave_alpha + dim_alpha * (1.0 - wave_alpha)).clamp(0.0, 0.94);
            let mix_w = (wave_alpha / combined_alpha.max(0.001)).clamp(0.0, 1.0);
            let halo_t = (center_d - 0.17) / 0.085;
            let halo = (-(halo_t * halo_t)).exp() * halo_pulse;

            let fr = (0.03 + (r.clamp(0.0, 1.0) - 0.03) * mix_w + 0.28 * halo).clamp(0.0, 1.0);
            let fg = (0.06 + (g.clamp(0.0, 1.0) - 0.06) * mix_w + 0.78 * halo).clamp(0.0, 1.0);
            let fb = (0.14 + (b.clamp(0.0, 1.0) - 0.14) * mix_w + 1.00 * halo).clamp(0.0, 1.0);
            let fa = (combined_alpha + halo * 0.65).clamp(0.0, 0.96);

            // GPUI RenderImage uses BGRA byte order.
            let idx = row_off + (x * 4) as usize;
            raw[idx] = (fb * 255.0) as u8;
            raw[idx + 1] = (fg * 255.0) as u8;
            raw[idx + 2] = (fr * 255.0) as u8;
            raw[idx + 3] = (fa * 255.0) as u8;
        }
    }

    RgbaImage::from_raw(bw, bh, raw).expect("aperture buffer matches dimensions")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aperture_frame_renders_luminous_prism_wave() {
        let img = render_aperture_frame(192, 128, 960.0, 640.0, 0.45, false, 0.6);
        assert_eq!(img.dimensions(), (192, 128));
        let max_alpha = img.pixels().map(|p| p.0[3]).max().unwrap_or(0);
        let max_blue = img.pixels().map(|p| p.0[0]).max().unwrap_or(0);
        assert!(max_alpha > 160, "expected strong wave alpha, got {max_alpha}");
        assert!(max_blue > 200, "expected luminous cyan/blue crest, got {max_blue}");
    }
}
