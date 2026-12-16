//! Prints what the engine reads in an image.
//! Usage: `cargo run --release -p sharex-ocr --example ocr -- <models folder> <image>`

use std::time::Instant;

use sharex_ocr::{DEFAULT_MIN_SCORE, OcrEngine};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let image = image::open(&args[2])?.to_rgba8();
    let load = Instant::now();
    let mut engine = OcrEngine::new(std::path::Path::new(&args[1]))?;
    let load_ms = load.elapsed().as_millis();
    engine.recognize(&image, DEFAULT_MIN_SCORE)?;
    let run = Instant::now();
    let result = engine.recognize(&image, DEFAULT_MIN_SCORE)?;
    println!("load {load_ms} ms, recognize {} ms", run.elapsed().as_millis());
    for region in &result.regions {
        let points: Vec<String> = region.points.iter().map(|p| format!("{:.1},{:.1}", p.x, p.y)).collect();
        println!("region {:.3} {} {}", region.score, points.join(" "), region.text);
    }
    println!("---");
    println!("{}", result.text(false, true, "\n"));
    Ok(())
}
