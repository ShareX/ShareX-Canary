//! Signature ShareX-Canary GPU WGSL `shader()` overlay — **Optical Aperture & Prism Shutter Pulse**.
//!
//! Radiates across the Main Window using NSH's native GPU `shader()` (`ShaderRole::Fill`) at
//! `render_scale(0.6)` with zero CPU readback and smooth 60 FPS:
//! - 8-blade expanding camera aperture shockwave with offset RGB spectral prism dispersion rings
//! - Rotating volumetric aperture light rays + secondary harmonic echo ring
//! - Precision viewfinder micro-grid illuminated ONLY inside the passing wave crest
//! - Cinematic deep-sapphire optical vignette + pulsing aperture halo around the centered Restart
//!   pill during the 600 ms handoff hold
//! - Automatic solid-tint fallback when `!shaders_available()`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use nsh_core::{element::shader, prelude::*, shader::Shader};
use sharex_l10n::{main as m, tr};

use crate::store::AppStore;

const BEAM_MS: f32 = 1350.0;
const RESTART_HOLD_MS: f32 = 600.0;
const BEHIND: f32 = 0.28;
const BEAM_SPREAD: f32 = 0.48;
const BEAM_ALPHA: f32 = 0.96;

const SHAREX_APERTURE_WGSL: &str = r#"
struct Uniforms {
    u_radius: f32,
    u_progress: f32,
    u_alpha: f32,
    u_direction: f32,
    u_holding: f32,
    u_pad: f32,
    u_origin: vec2f,
}

const AHEAD: f32 = 0.11;
const BEHIND: f32 = 0.28;
const SPREAD: f32 = 0.48;

fn prism_color(t: f32) -> vec3f {
    let a = vec3f(0.46, 0.58, 0.76);
    let b = vec3f(0.46, 0.42, 0.34);
    let c = vec3f(1.00, 1.00, 1.00);
    let d = vec3f(0.55, 0.20, 0.08);
    return clamp(a + b * cos(6.2831853 * (c * t + d)), vec3f(0.0), vec3f(1.0));
}

fn shade(uv: vec2f) -> vec4f {
    let res = max(nsh.size, vec2f(1.0, 1.0));
    let frag = uv * res;
    let p = (frag - uniforms.u_origin) / res.y;
    let dist = length(p);
    let t = nsh.time;
    let angle = atan2(p.y, p.x);

    // 8-blade optical aperture contour + subtle harmonic breath
    let aperture_shape = 1.0
        + 0.036 * cos(angle * 8.0 - t * 2.6)
        + 0.015 * sin(angle * 16.0 + t * 4.2);
    let ring = uniforms.u_radius * aperture_shape;
    let s = dist - ring;
    let reach = select(BEHIND, AHEAD, s > 0.0) * SPREAD;
    let active_wave = 1.0 - uniforms.u_holding;

    // Chromatic prism dispersion: three offset spectral rings (R ahead, G core, B trailing)
    let split = 0.018 * uniforms.u_direction;
    let s_r = s - split;
    let s_g = s;
    let s_b = s + split;

    let crest_r = exp(-(s_r * s_r) / max((reach * 0.28) * (reach * 0.28), 0.0001)) * uniforms.u_alpha * active_wave;
    let crest_g = exp(-(s_g * s_g) / max((reach * 0.24) * (reach * 0.24), 0.0001)) * uniforms.u_alpha * active_wave;
    let crest_b = exp(-(s_b * s_b) / max((reach * 0.28) * (reach * 0.28), 0.0001)) * uniforms.u_alpha * active_wave;

    // Broad luminous prism wash + razor-sharp leading shutter edge + harmonic echo
    let band = exp(-(s * s) / max(reach * reach, 0.0001)) * uniforms.u_alpha * active_wave;
    let razor = exp(-(s * s) / max((reach * 0.11) * (reach * 0.11), 0.00004)) * uniforms.u_alpha * active_wave;
    let inner_echo = exp(-pow((s + reach * 0.58) / max(reach * 0.20, 0.001), 2.0))
        * uniforms.u_alpha
        * active_wave
        * 0.56;

    // Volumetric rotating 8-blade aperture rays riding inside the wave band
    let rays = pow(0.5 + 0.5 * cos(angle * 8.0 - t * 3.0 + dist * 4.0), 4.0) * band * 0.55;

    let hue = uniforms.u_progress * 0.72 + s * 1.45 + 0.16 * sin(angle * 4.0 - t * 2.2);
    let prism = prism_color(hue);
    let echo_col = prism_color(hue + 0.36);

    // Precision viewfinder micro-grid illuminated ONLY inside the wave band
    let grid_spacing = 36.0;
    let gx = abs(fract(frag.x / grid_spacing + 0.5) - 0.5) * grid_spacing;
    let gy = abs(fract(frag.y / grid_spacing + 0.5) - 0.5) * grid_spacing;
    let grid_line = max(1.0 - smoothstep(0.0, 1.35, gx), 1.0 - smoothstep(0.0, 1.35, gy));
    let viewfinder = grid_line * band * 0.55;

    let chroma_split = vec3f(crest_r * 1.00, crest_g * 0.92, crest_b * 1.08);
    let rgb = prism * (band * 0.52)
        + chroma_split * 0.62
        + echo_col * (inner_echo * 0.72)
        + vec3f(0.86, 0.97, 1.00) * (razor * 0.95)
        + vec3f(0.42, 0.85, 1.00) * (rays + viewfinder);

    let alpha = clamp(
        band * 0.52
            + max(crest_r, max(crest_g, crest_b)) * 0.45
            + inner_echo * 0.42
            + razor * 0.82
            + (rays + viewfinder) * 0.40,
        0.0,
        0.92,
    );

    // Deep-sapphire optical vignette & pulsing center-aperture halo during Restart hold
    let center_d = length((uv - vec2f(0.5, 0.5)) * vec2f(res.x / res.y, 1.0));
    let vignette = smoothstep(0.22, 0.95, center_d);
    let hold_strength = uniforms.u_holding * 1.0
        + (1.0 - uniforms.u_holding) * smoothstep(0.52, 1.0, uniforms.u_progress) * max(0.0, -uniforms.u_direction);
    let dim_alpha = (0.20 + 0.42 * vignette) * hold_strength;
    let dark_tint = vec3f(0.03, 0.06, 0.14);

    let combined_alpha = clamp(alpha + dim_alpha * (1.0 - alpha), 0.0, 0.94);
    let halo = exp(-pow((center_d - 0.17) / 0.085, 2.0)) * uniforms.u_holding * (0.32 + 0.12 * sin(t * 6.5));
    let final_rgb = mix(dark_tint, clamp(rgb, vec3f(0.0), vec3f(1.0)), clamp(alpha / max(combined_alpha, 0.001), 0.0, 1.0))
        + vec3f(0.28, 0.78, 1.00) * halo;

    return vec4f(clamp(final_rgb, vec3f(0.0), vec3f(1.0)), clamp(combined_alpha + halo * 0.65, 0.0, 0.96));
}
"#;

fn compiled_beam_shader() -> Option<Shader> {
    static SHADER: OnceLock<Option<Shader>> = OnceLock::new();
    SHADER
        .get_or_init(|| match Shader::compile(SHAREX_APERTURE_WGSL) {
            Ok(s) => Some(s),
            Err(err) => {
                log::warn!("failed to compile ShareX aperture WGSL shader: {err}");
                None
            }
        })
        .clone()
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct UpdateBeamState {
    pub direction_out: bool,
    pub progress: f32,
    pub holding: bool,
    pub label: String,
    pub viewport: (f32, f32),
}

/// Starts the Optical Aperture & Prism Shutter GPU effect across `MainWindow`, then runs `on_complete`.
///
/// The animation timer is spawned inside `restart_fx_overlay` (which lives on `MainWindow`), so
/// closing a dialog such as About immediately after triggering the effect never cancels the sweep.
pub(crate) fn play_restart_sweep(
    store: AppStore,
    label: impl Into<SharedString>,
    on_complete: impl FnOnce() + 'static,
) {
    let label = label.into().to_string();
    log::info!(
        "update_fx: play_restart_sweep(shaders_available={}, label={:?})",
        shaders_available(),
        label
    );
    let generation = store.restart_fx_gen.get_untracked().wrapping_add(1);
    store.restart_fx_gen.set(generation);
    store.restart_fx_on_complete.with(|cell| {
        *cell.borrow_mut() = Some(Box::new(on_complete));
    });
    store.restart_fx_state.update(|s| {
        s.direction_out = true;
        s.progress = 0.0;
        s.holding = false;
        s.label = label;
        if s.viewport.0 < 10.0 {
            s.viewport = (960.0, 620.0);
        }
    });
    store.restart_fx_active.set(true);

    if crate::store_settings::headless() {
        let cb = store.restart_fx_on_complete.with(|c| c.borrow_mut().take());
        if let Some(cb) = cb {
            cb();
        }
    }
}

/// Dismisses any active restart sweep overlay and invalidates its pending timer/callback.
pub(crate) fn dismiss_restart_sweep(store: AppStore) {
    let generation = store.restart_fx_gen.get_untracked().wrapping_add(1);
    store.restart_fx_gen.set(generation);
    store.restart_fx_on_complete.with(|cell| {
        *cell.borrow_mut() = None;
    });
    store.restart_fx_active.set(false);
    store.restart_fx_state.update(|s| {
        s.holding = false;
        s.progress = 0.0;
    });
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn compute_uniforms(st: &UpdateBeamState) -> (f32, f32, f32, f32, f32, [f32; 2]) {
    let (vw, vh) = (st.viewport.0.max(1.0), st.viewport.1.max(1.0));
    let ox = (vw - 240.0).max(120.0);
    let oy = 26.0_f32;
    let corner = ox
        .hypot(oy)
        .max((vw - ox).hypot(oy))
        .max(ox.hypot(vh - oy))
        .max((vw - ox).hypot(vh - oy));
    let end_radius = (corner / vh + 2.0 * BEHIND * BEAM_SPREAD) / 0.88;

    let forward = if st.direction_out {
        st.progress
    } else {
        1.0 - st.progress
    };
    let reach = ease_in_out(forward);
    let radius = (end_radius * reach).max(0.001);
    let alpha = if st.holding {
        0.0
    } else {
        BEAM_ALPHA * smoothstep(0.015, 0.14, radius) * (1.0 - smoothstep(0.78, 1.0, forward))
    };
    let dir = if st.direction_out { -1.0 } else { 1.0 };
    let holding = if st.holding { 1.0 } else { 0.0 };
    (radius, st.progress, alpha, dir, holding, [ox, oy])
}

/// Full-window GPU `shader()` overlay + centered Restart hold pill, mounted on `MainWindow`.
pub(crate) fn restart_fx_overlay(store: AppStore) -> impl IntoElement {
    let t = store.theme;

    // Drive the sweep from MainWindow's reactive scope so closing About never cancels the timer.
    if !crate::store_settings::headless() {
        let generation = store.restart_fx_gen.get_untracked();
        spawn(async move {
            let started = Instant::now();
            loop {
                timer(Duration::from_millis(16)).await;
                if store.restart_fx_gen.get_untracked() != generation
                    || !store.restart_fx_active.get_untracked()
                {
                    return;
                }
                let elapsed_ms = started.elapsed().as_secs_f32() * 1000.0;
                if elapsed_ms >= BEAM_MS + RESTART_HOLD_MS {
                    store.restart_fx_active.set(false);
                    store.restart_fx_state.update(|s| {
                        s.holding = false;
                        s.progress = 0.0;
                    });
                    log::info!("update_fx: GPU Optical Aperture sweep complete");
                    let cb = store.restart_fx_on_complete.with(|c| c.borrow_mut().take());
                    if let Some(cb) = cb {
                        cb();
                    }
                    return;
                }
                let progress = (elapsed_ms / BEAM_MS).clamp(0.0, 1.0);
                let holding = elapsed_ms >= BEAM_MS;
                store.restart_fx_state.update(|s| {
                    s.progress = progress;
                    s.holding = holding;
                });
            }
        });
    }

    let shader_el: AnyElement = if shaders_available()
        && let Some(compiled) = compiled_beam_shader()
    {
        shader()
            .absolute()
            .inset_0()
            .w_full()
            .h_full()
            .pointer_events(PointerEvents::None)
            .source(compiled)
            .render_scale(0.6_f32)
            .uniform("u_radius", move || {
                compute_uniforms(&store.restart_fx_state.get()).0
            })
            .uniform("u_progress", move || {
                compute_uniforms(&store.restart_fx_state.get()).1
            })
            .uniform("u_alpha", move || {
                compute_uniforms(&store.restart_fx_state.get()).2
            })
            .uniform("u_direction", move || {
                compute_uniforms(&store.restart_fx_state.get()).3
            })
            .uniform("u_holding", move || {
                compute_uniforms(&store.restart_fx_state.get()).4
            })
            .uniform("u_pad", 0.0_f32)
            .uniform("u_origin", move || {
                compute_uniforms(&store.restart_fx_state.get()).5
            })
            .on_ready(|| {
                log::info!("update_fx: GPU aperture shader first frame ready");
            })
            .on_error(|err: &ShaderErrorEvent| {
                log::warn!("update_fx: GPU aperture shader refused: {}", err.message);
            })
            .into_element()
    } else {
        view()
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None)
            .bg(move || {
                let st = store.restart_fx_state.get();
                let a = if st.holding {
                    0.42
                } else {
                    (st.progress * 0.28).min(0.28)
                };
                let c = t.accent();
                hsla(c.h, c.s, c.l, a)
            })
            .into_element()
    };

    view()
        .test_id("update-beam-overlay")
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .on_layout(move |b: &Bounds<Points>| {
            let w = b.size.width.0;
            let h = b.size.height.0;
            if w > 10.0 && h > 10.0 {
                store.restart_fx_state.update(|s| s.viewport = (w, h));
            }
        })
        .child(shader_el)
        .child(when(
            move || {
                let st = store.restart_fx_state.get();
                st.direction_out && (st.holding || st.progress > 0.65)
            },
            move || {
                let label_text = move || {
                    let lbl = store.restart_fx_state.with(|s| s.label.clone());
                    if lbl.is_empty() {
                        tr(m::UpdateMessageWindow_RestartToUpdate).to_owned()
                    } else {
                        lbl
                    }
                };
                view()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharex_aperture_wgsl_compiles_cleanly() {
        let compiled = Shader::compile(SHAREX_APERTURE_WGSL);
        assert!(compiled.is_ok(), "WGSL compile error: {:?}", compiled.err());
    }
}
