//! Plays a file headless and prints what the engine does: `cargo run -p sharex-media --example probe -- <file> [ffmpeg]`.

use sharex_media::{Player, Status};
use std::time::{Duration, Instant};

fn wait(p: &Player, secs: f64) -> (usize, u64) {
    let (start, v0) = (Instant::now(), p.version());
    let mut frames = 0;
    while start.elapsed().as_secs_f64() < secs {
        if p.take_frame().is_some() {
            frames += 1;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    (frames, p.version() - v0)
}

fn main() {
    let path = std::env::args().nth(1).expect("a file");
    let ffmpeg = std::env::args().nth(2).unwrap_or_else(|| "ffmpeg".into());
    let t = Instant::now();
    let p = Player::open(path.as_ref(), ffmpeg.as_ref()).expect("open");
    let info = loop {
        match p.status() {
            Status::Loading => std::thread::sleep(Duration::from_millis(5)),
            Status::Ready(info) => break info,
            other => {
                println!("status: {other:?} after {:?}", t.elapsed());
                return;
            }
        }
    };
    println!("ready in {:?}: {info:?}", t.elapsed());
    let t = Instant::now();
    match sharex_media::thumbnails(
        path.as_ref(),
        ffmpeg.as_ref(),
        info.duration,
        12,
        (160, 90),
        &Default::default(),
    ) {
        Ok(frames) => {
            let summary: Vec<String> = frames
                .iter()
                .map(|f| {
                    format!(
                        "{:.2}s {}x{} first {:?}",
                        f.position,
                        f.width,
                        f.height,
                        &f.bgra[..4]
                    )
                })
                .collect();
            println!(
                "{} thumbnails in {:?}: {}",
                frames.len(),
                t.elapsed(),
                summary.join(", ")
            );
            if let (Some(f), Ok(out)) = (frames.get(4), std::env::var("PROBE_BMP")) {
                // A 32-bit top-down BMP of the fifth frame.
                let mut bmp = Vec::new();
                let size = 54 + f.bgra.len() as u32;
                bmp.extend_from_slice(b"BM");
                for v in [size, 0, 54, 40] {
                    bmp.extend_from_slice(&v.to_le_bytes());
                }
                bmp.extend_from_slice(&(f.width as i32).to_le_bytes());
                bmp.extend_from_slice(&(-(f.height as i32)).to_le_bytes());
                bmp.extend_from_slice(&1u16.to_le_bytes());
                bmp.extend_from_slice(&32u16.to_le_bytes());
                for v in [0u32, f.bgra.len() as u32, 2835, 2835, 0, 0] {
                    bmp.extend_from_slice(&v.to_le_bytes());
                }
                bmp.extend_from_slice(&f.bgra);
                std::fs::write(out, bmp).expect("writing the BMP");
            }
        }
        Err(e) => println!("thumbnails failed: {e:#}"),
    }
    let (frames, changes) = wait(&p, 0.5);
    println!("paused 0.5s: {frames} frames, {changes} changes");
    p.play();
    let (frames, _) = wait(&p, 2.0);
    println!(
        "played 2s: {frames} frames, at {:.3}, playing {}",
        p.position(),
        p.is_playing()
    );
    p.seek(info.duration + 5.0);
    let (frames, _) = wait(&p, 1.0);
    println!(
        "seek past end: {frames} frames, at {:.6}, ended {}, playing {}",
        p.position(),
        p.is_ended(),
        p.is_playing()
    );
    p.pause();
    p.seek(10.0);
    wait(&p, 0.5);
    p.step(false);
    let (frames, _) = wait(&p, 0.5);
    println!(
        "seek 10 then step back: {frames} frames, at {:.3}",
        p.position()
    );
    let (frames, changes) = wait(&p, 1.0);
    println!("idle 1s: {frames} frames, {changes} changes");
}
