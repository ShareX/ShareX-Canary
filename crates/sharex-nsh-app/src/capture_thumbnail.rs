//! The "Save thumbnail image to file" after capture task (C# `TaskHelpers.CreateThumbnail`).

use crate::flow_capture_upload::{PendingSave, open_file_exist_window};
use crate::store::AppStore;
use image::RgbaImage;
use nsh_core::element::blocking;
use sharex_core::settings::TaskSettingsImage;
use sharex_core::task_helpers::{ExistingFile, handle_exists_file, unique_file_path};
use sharex_tools::image_resizer;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The thumbnail's size for an image of `width` x `height`, as C# `ApplyAspectRatio`: a side set to 0 follows the
/// aspect ratio. `None` when the settings ask for no thumbnail: both sides at 0, or an image that is not bigger
/// while the size check is on.
fn thumbnail_size(settings: &TaskSettingsImage, width: u32, height: u32) -> Option<(u32, u32)> {
    let (to_width, to_height) = (settings.thumbnail_width.max(0) as u32, settings.thumbnail_height.max(0) as u32);
    if (to_width, to_height) == (0, 0)
        || !crate::store::should_create_thumbnail(
            settings.thumbnail_check_size,
            width,
            height,
            settings.thumbnail_width,
            settings.thumbnail_height,
        )
    {
        return None;
    }
    let scaled = |to: u32, from: u32, other: u32| (to as f32 / from as f32 * other as f32).round_ties_even() as u32;
    let size = match (to_width, to_height) {
        (0, h) => (scaled(h, height, width), h),
        (w, 0) => (w, scaled(w, width, height)),
        size => size,
    };
    // A side that rounds to 0 keeps the image's own size, as C# `ResizeImage` does.
    Some(if size.0 == 0 || size.1 == 0 { (width, height) } else { size })
}

/// A thumbnail waiting for its path, which the File exists window can hold.
#[derive(Clone)]
pub(crate) struct PendingThumbnail {
    entry_id: u64,
    img: Arc<RgbaImage>,
    size: (u32, u32),
}

/// Starts saving the thumbnail of a capture, if the settings ask for one. `saved` is where the capture is, or would be
/// when it is not saved itself. A thumbnail of the same name follows the task's file exists action, as in C#.
pub(crate) fn start(store: AppStore, entry_id: u64, img: &Arc<RgbaImage>, saved: &Path, settings: &TaskSettingsImage) {
    let Some(size) = thumbnail_size(settings, img.width(), img.height()) else {
        return;
    };
    let pending = PendingThumbnail { entry_id, img: Arc::clone(img), size };
    match handle_exists_file(thumbnail_path(saved, settings), settings.file_exist_action) {
        ExistingFile::Use(path) => save(store, pending, path),
        // The window holds one question, and replacing it would lose the capture it may be asking about.
        ExistingFile::Ask(path) if store.flow.file_exist_open.get_untracked() => {
            save(store, pending, unique_file_path(&path));
        }
        ExistingFile::Ask(path) => open_file_exist_window(store, path, PendingSave::Thumbnail(pending)),
        ExistingFile::Cancel => {}
    }
}

/// Resizes and saves the thumbnail on a worker thread. The task entry gets the path once the file is written.
pub(crate) fn save(store: AppStore, pending: PendingThumbnail, path: PathBuf) {
    let PendingThumbnail { entry_id, img, size } = pending;
    let job = blocking(move || write(&img, size, &path).map(|()| path));
    store.spawn_on_app_owner(async move {
        match job.await {
            Ok(Ok(path)) => store.entries.update(|entries| {
                if let Some(entry) = entries.iter_mut().find(|entry| entry.id == entry_id) {
                    entry.thumbnail_file = Some(path.to_string_lossy().into_owned());
                }
            }),
            Ok(Err(error)) => store.status_line.set(format!("Could not save the thumbnail: {error:#}")),
            Err(error) => store.status_line.set(format!("Could not save the thumbnail: {error}")),
        }
    });
}

/// `<name>-thumbnail.jpg` beside the capture at `saved`.
fn thumbnail_path(saved: &Path, settings: &TaskSettingsImage) -> PathBuf {
    let stem = sharex_core::files::file_stem(saved);
    saved.with_file_name(format!("{stem}{}.jpg", settings.thumbnail_name))
}

/// Writes `img` at `size` as a JPEG on white, creating the folder if it is missing.
fn write(img: &RgbaImage, (width, height): (u32, u32), path: &Path) -> anyhow::Result<()> {
    let thumbnail = image::imageops::resize(img, width, height, image::imageops::FilterType::Lanczos3);
    image_resizer::save(
        &thumbnail,
        path,
        image_resizer::ImageResizeOutputFormat::Jpeg,
        image_resizer::DEFAULT_JPEG_QUALITY,
        image_resizer::DEFAULT_BACKGROUND_COLOR,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sharex-thumbnail-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Saves a thumbnail of a `source` sized capture and returns the size of the file on disk.
    fn saved_size(source: (u32, u32), settings: &TaskSettingsImage) -> Option<(u32, u32)> {
        let dir = temp_dir();
        let img = RgbaImage::from_pixel(source.0, source.1, image::Rgba([10, 120, 200, 255]));
        let size = save_now(&img, &dir.join("shot.png"), settings).map(|path| image::image_dimensions(path).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        size
    }

    fn save_now(img: &RgbaImage, saved: &Path, settings: &TaskSettingsImage) -> Option<PathBuf> {
        let size = thumbnail_size(settings, img.width(), img.height())?;
        let path = thumbnail_path(saved, settings);
        write(img, size, &path).unwrap();
        Some(path)
    }

    fn sized(width: i32, height: i32) -> TaskSettingsImage {
        TaskSettingsImage { thumbnail_width: width, thumbnail_height: height, ..Default::default() }
    }

    #[test]
    fn a_zero_side_follows_the_aspect_ratio() {
        assert_eq!(saved_size((800, 600), &TaskSettingsImage::default()), Some((200, 150)));
        assert_eq!(saved_size((800, 600), &sized(0, 150)), Some((200, 150)));
        assert_eq!(saved_size((800, 600), &sized(100, 100)), Some((100, 100)));
        // C# rounds halves to even: 200 / 400 * 5 = 2.5.
        assert_eq!(saved_size((400, 5), &sized(200, 0)), Some((200, 2)));
        // Both sides at 0 create nothing, with the size check on or off.
        assert_eq!(saved_size((800, 600), &sized(0, 0)), None);
        // A side that rounds to 0 keeps the image as it is, as C# `ResizeImage` does.
        assert_eq!(saved_size((4000, 4), &sized(200, 0)), Some((4000, 4)));
    }

    #[test]
    fn a_thumbnail_is_a_jpeg_on_white() {
        let dir = temp_dir();
        let img = RgbaImage::from_pixel(80, 60, image::Rgba([0, 0, 0, 0]));
        // The folder is missing when the capture itself is not saved.
        let path = save_now(&img, &dir.join("new/shot.png"), &sized(40, 0)).unwrap();
        assert_eq!(path, dir.join("new/shot-thumbnail.jpg"));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(image::guess_format(&bytes).unwrap(), image::ImageFormat::Jpeg);
        let saved = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert!(saved.pixels().all(|pixel| pixel.0.iter().all(|&channel| channel >= 250)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_existing_thumbnail_follows_the_file_exists_action() {
        use crate::flow_capture_upload::{FileExistAnswer, complete_file_exist};
        use nsh_core::prelude::*;
        use sharex_core::enums::FileExistAction;

        #[component]
        fn Probe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            let dir = temp_dir();
            let shot = |name: &str, action| {
                let saved = dir.join(format!("{name}.png"));
                let thumbnail = dir.join(format!("{name}-thumbnail.jpg"));
                std::fs::write(&thumbnail, "old").unwrap();
                let img = Arc::new(RgbaImage::new(80, 60));
                let settings = TaskSettingsImage { file_exist_action: action, ..sized(40, 0) };
                start(store, 0, &img, &saved, &settings);
                thumbnail
            };
            let is_open = || store.flow.file_exist_open.get_untracked();

            let overwritten = shot("overwrite", FileExistAction::Overwrite);
            let kept = shot("unique", FileExistAction::UniqueName);
            let cancelled = shot("cancel", FileExistAction::Cancel);
            assert!(!is_open());

            let refused = shot("ask-cancel", FileExistAction::Ask);
            assert!(is_open());
            // A second question does not replace the first one.
            let second = shot("ask-second", FileExistAction::Ask);
            complete_file_exist(store, FileExistAnswer::Cancel);
            assert!(!is_open());
            let replaced = shot("ask-overwrite", FileExistAction::Ask);
            complete_file_exist(store, FileExistAnswer::Overwrite);

            let done = signal(false);
            spawn(async move {
                let size = |path: &Path| image::image_dimensions(path).ok();
                let unique = |path: &Path| {
                    let stem = path.file_stem().unwrap().to_string_lossy();
                    path.with_file_name(format!("{stem} (2).jpg"))
                };
                let written = [overwritten, unique(&kept), unique(&second), replaced];
                while written.iter().any(|path| size(path) != Some((40, 30))) {
                    blocking(|| std::thread::sleep(std::time::Duration::from_millis(10))).await.unwrap();
                }
                for old in [&kept, &cancelled, &refused, &second] {
                    assert_eq!(std::fs::read(old).unwrap(), b"old", "{}", old.display());
                }
                for path in [&cancelled, &refused] {
                    assert!(!unique(path).exists());
                }
                std::fs::remove_dir_all(&dir).unwrap();
                done.set(true);
            });
            text(move || if done.get() { "thumbnails-ok" } else { "saving" })
        }

        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<Probe>())).unwrap();
        app.wait_for("thumbnails-ok").unwrap();
    }
}
