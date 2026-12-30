//! Captures the desktop, applies the HDR colour correction, and saves both: `cargo run -p sharex-capture --example
//! hdr_probe -- <out folder>`. Prints whether a display was corrected and how long it took.

use std::time::Instant;

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    let mut shot = sharex_capture::capture_all().expect("capture");
    shot.image.save(out.join("hdr-before.png")).expect("save");
    let t = Instant::now();
    let corrected = shot.correct_hdr();
    println!(
        "corrected: {corrected} in {:?} ({}x{})",
        t.elapsed(),
        shot.image.width(),
        shot.image.height()
    );
    shot.image.save(out.join("hdr-after.png")).expect("save");
}
