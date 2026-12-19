//! Signature ShareX-Canary update Restart UI effect — **Optical Aperture & Prism Shutter Pulse**.
//!
//! Renders an expanding 8-blade optical aperture shockwave with RGB spectral prism dispersion,
//! rotating volumetric aperture rays, an illuminated precision viewfinder micro-grid inside the
//! passing wave crest, and a deep-sapphire optical vignette + centered status pill during the
//! restart hold.
//!
//! Each frame is synthesized into a compact aspect-matched RGBA buffer (<= 384 px long edge,
//! < 1.5 ms/frame) and presented via NSH's native `image()` element with hardware scaling.

use std::time::{Duration, Instant};

use nsh_core::element::ImageSrc;
use nsh_core::prelude::*;
use sharex_l10n::{main as m, tr};

use crate::store::AppStore;

const BEAM_MS: f32 = 1350.0;
const RESTART_HOLD_MS: f32 = 550.0;
const AHEAD: f32 = 0.11;
const BEHIND: f32 = 0.28;
const BEAM_SPREAD: f32 = 0.48;
const BEAM_ALPHA: f32 = 0.96;
const MAX_RENDER_SIDE: f32 = 384.0;
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone, PartialEq)]
pub(crate) struct UpdateFxFrame {
    pub image: ImageSrc,
    pub show_pill: bool,
    pub label: SharedString,
}

/// Starts the Optical Aperture & Prism Shutter Pulse on `MainWindow`, then runs `on_complete`.
pub(crate) fn play_restart_sweep(
    store: AppStore,
    label: impl Into<SharedString>,
    on_complete: impl FnOnce() + 'static,
) {
    let label: SharedString = label.into();
    let generation = store.restart_fx_gen.get_untracked().wrapping_add(1);
    store.restart_fx_gen.set(generation);
    store.restart_fx_active.set(true);

    let (vw, vh) = (960.0_f32, 620.0_f32);
    let scale = (MAX_RENDER_SIDE / vw.max(vh)).min(1.0);
    let bw = ((vw * scale).round() as u32).max(64);
    let bh = ((vh * scale).round() as u32).max(48);

    // Emit the initial frame immediately so the overlay is visible on the first tick.
    let first = render_aperture_rgba(bw, bh, vw, vh, 0.0, false, 0.0);
    store.restart_fx_frame.set(Some(UpdateFxFrame {
        image: ImageSrc::rgba(bw, bh, first),
        show_pill: false,
        label: label.clone(),
    }));

    if crate::store_settings::headless() {
        on_complete();
        return;
    }

    log::info!("update_fx: started Optical Aperture & Prism Shutter sweep");
    let started = Instant::now();
    spawn(async move {
        let mut on_complete = Some(on_complete);
        loop {
            timer(FRAME_INTERVAL).await;
            if store.restart_fx_gen.get_untracked() != generation || !store.restart_fx_active.get_untracked()
            {
                return;
            }
            let elapsed_ms = started.elapsed().as_secs_f32() * 1000.0;
            if elapsed_ms >= BEAM_MS + RESTART_HOLD_MS {
                store.restart_fx_active.set(false);
                store.restart_fx_frame.set(None);
                log::info!("update_fx: Optical Aperture sweep complete");
                if let Some(cb) = on_complete.take() {
                    cb();
                }
                return;
            }
            let progress = (elapsed_ms / BEAM_MS).clamp(0.0, 1.0);
            let holding = elapsed_ms >= BEAM_MS;
            let t = elapsed_ms / 1000.0;
            let raw = render_aperture_rgba(bw, bh, vw, vh, progress, holding, t);
            store.restart_fx_frame.set(Some(UpdateFxFrame {
                image: ImageSrc::rgba(bw, bh, raw),
                show_pill: holding || progress > 0.62,
                label: label.clone(),
            }));
        }
    });
}

/// Renders the animated Optical Aperture & Prism Shutter overlay on top of `MainWindow`.
pub(crate) fn restart_fx_overlay(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let viewport = signal((960.0_f32, 620.0_f32));
    view()
        .absolute()
        .inset_0()
        .on_layout(move |b: &Bounds<Points>| {
            let w = b.size.width.0.max(320.0);
            let h = b.size.height.0.max(240.0);
            viewport.set((w, h));
        })
        .on_press(move || {
            store.restart_fx_active.set(false);
            store.restart_fx_frame.set(None);
        })
        .child(
            canvas(move || {
                let (vw, vh) = viewport.get();
                let mut painter = Painter::new();
                if let Some(frame) = store.restart_fx_frame.get() {
                    let full = bounds(point(px(0.0), px(0.0)), size(px(vw), px(vh)));
                    painter = painter.draw_image_part_src(&frame.image, None, full);
                }
                painter.finish()
            })
            .absolute()
            .inset_0(),
        )
        .child(when(
            move || {
                store
                    .restart_fx_frame
                    .with(|f| f.as_ref().is_some_and(|x| x.show_pill))
            },
            move || {
                let label_text = move || {
                    store
                        .restart_fx_frame
                        .with(|f| f.as_ref().map(|x| x.label.to_string()))
                        .unwrap_or_else(|| tr(m::UpdateMessageWindow_RestartToUpdate).to_owned())
                };
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .child(
                        view()
                            .px(px(20.0))
                            .py(px(12.0))
                            .rounded(px(10.0))
                            .bg(move || {
                                let c = t.bg_panel();
                                hsla(c.h, c.s, c.l, 0.92)
                            })
                            .border_1()
                            .border_color(move || {
                                let c = t.accent();
                                hsla(c.h, c.s, c.l, 0.85)
                            })
                            .child(
                                text(label_text)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || t.text()),
                            ),
                    )
            },
        ))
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

/// Synthesizes one frame of the Optical Aperture & Prism Shutter Pulse as RGBA8 pixels.
pub(crate) fn render_aperture_rgba(
    bw: u32,
    bh: u32,
    vw: f32,
    vh: f32,
    progress: f32,
    holding: bool,
    t: f32,
) -> Vec<u8> {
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

            let idx = row_off + (x * 4) as usize;
            raw[idx] = (fr * 255.0) as u8;
            raw[idx + 1] = (fg * 255.0) as u8;
            raw[idx + 2] = (fb * 255.0) as u8;
            raw[idx + 3] = (fa * 255.0) as u8;
        }
    }

    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aperture_frame_renders_luminous_prism_wave() {
        let raw = render_aperture_rgba(192, 128, 960.0, 640.0, 0.45, false, 0.6);
        assert_eq!(raw.len(), 192 * 128 * 4);
        let max_alpha = raw.chunks_exact(4).map(|p| p[3]).max().unwrap_or(0);
        let max_blue = raw.chunks_exact(4).map(|p| p[2]).max().unwrap_or(0);
        assert!(max_alpha > 160, "expected strong wave alpha, got {max_alpha}");
        assert!(max_blue > 200, "expected luminous cyan/blue crest, got {max_blue}");
    }
}
