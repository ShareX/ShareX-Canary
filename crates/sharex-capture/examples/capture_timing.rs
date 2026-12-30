//! Times `capture_all` and compares the direct Wayland grab with xcap, in memory only (nothing is saved):
//! `cargo run --release -p sharex-capture --example capture_timing -- [runs]`.
//!
//! Prints the time of each step on its own, then `capture_all` on the default path (direct where the session has it)
//! and with `SHAREX_CAPTURE_DIRECT=0` (xcap), and checks that both give the same origin, monitors and size, opaque
//! pixels, and nearly the same pixels (the screen keeps changing between the two captures: a clock, a cursor).

use std::time::{Duration, Instant};

fn time<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let t = Instant::now();
    let v = f();
    (v, t.elapsed())
}

fn summary(label: &str, times: &[Duration]) {
    let ms: Vec<f64> = times.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    let min = ms.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = ms.iter().cloned().fold(0.0, f64::max);
    let mean = ms.iter().sum::<f64>() / ms.len().max(1) as f64;
    println!(
        "{label:<34} min {min:>7.1} ms  mean {mean:>7.1} ms  max {max:>7.1} ms  ({} runs)",
        ms.len()
    );
}

fn main() {
    let runs: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let (_, t) = time(sharex_capture::windows);
    println!(
        "windows()                          {:>7.1} ms",
        t.as_secs_f64() * 1000.0
    );
    let (_, t) = time(sharex_capture::monitors);
    println!(
        "monitors()                         {:>7.1} ms",
        t.as_secs_f64() * 1000.0
    );

    let mut direct_times = Vec::new();
    let mut direct = None;
    for _ in 0..runs {
        let (shot, t) = time(|| sharex_capture::capture_all().expect("capture"));
        direct_times.push(t);
        direct = Some(shot);
    }
    summary("capture_all (default path)", &direct_times);
    let direct = direct.expect("one run");
    println!("  pointer at capture: {:?}", direct.pointer);

    // SAFETY: no other thread is running here; capture_all joins the threads it starts.
    unsafe { std::env::set_var("SHAREX_CAPTURE_DIRECT", "0") };
    let mut xcap_times = Vec::new();
    let mut xcap = None;
    for _ in 0..runs {
        let (shot, t) = time(|| sharex_capture::capture_all().expect("capture"));
        xcap_times.push(t);
        xcap = Some(shot);
    }
    summary("capture_all (SHAREX_CAPTURE_DIRECT=0)", &xcap_times);
    let xcap = xcap.expect("one run");

    println!(
        "origin   default {:?}  xcap {:?}",
        direct.origin, xcap.origin
    );
    println!(
        "size     default {:?}  xcap {:?}",
        direct.image.dimensions(),
        xcap.image.dimensions()
    );
    for (a, b) in direct.monitors.iter().zip(&xcap.monitors) {
        println!("monitor  default {a:?}\n         xcap    {b:?}");
    }
    let same_layout = direct.origin == xcap.origin
        && direct.image.dimensions() == xcap.image.dimensions()
        && direct.monitors.len() == xcap.monitors.len()
        && direct.monitors.iter().zip(&xcap.monitors).all(|(a, b)| {
            a.name == b.name
                && a.bounds == b.bounds
                && a.logical == b.logical
                && a.scale_factor == b.scale_factor
                && a.primary == b.primary
        });
    let opaque = direct.image.pixels().all(|p| p.0[3] == 255);
    let equal = if direct.image.dimensions() == xcap.image.dimensions() {
        direct
            .image
            .pixels()
            .zip(xcap.image.pixels())
            .filter(|(a, b)| a == b)
            .count()
    } else {
        0
    };
    let total = (direct.image.width() as usize * direct.image.height() as usize).max(1);
    println!(
        "same layout: {same_layout}  opaque: {opaque}  identical pixels: {:.2}%",
        equal as f64 * 100.0 / total as f64
    );
}
