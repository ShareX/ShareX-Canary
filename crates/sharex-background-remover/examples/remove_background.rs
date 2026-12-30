//! Runs the Background remover on an image and writes the result.
//! Usage: `remove_background <model.onnx> <image> <out.png> [Auto|GPU|CPU]`

use sharex_background_remover::{Device, Model, Service};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let path = std::path::PathBuf::from(&args[1]);
    let model = Model {
        file_name: path.file_name().unwrap().to_string_lossy().into_owned(),
        file_size: std::fs::metadata(&path)?.len(),
        path,
    };
    let image = image::open(&args[2])?.to_rgba8();
    let device = args
        .get(4)
        .and_then(|d| Device::from_name(d))
        .unwrap_or(Device::CPU);
    let service = Service::new();
    service.remove_background(&image, &model, device)?;
    let r = service.remove_background(&image, &model, device)?;
    println!(
        "{}: setup {} ms, pre {} ms, inference {} ms, post {} ms",
        r.execution_device,
        r.session_setup_ms,
        r.preprocessing_ms,
        r.inference_ms,
        r.postprocessing_ms
    );
    r.image.save(&args[3])?;
    Ok(())
}
