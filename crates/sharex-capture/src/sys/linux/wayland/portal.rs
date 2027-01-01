//! The XDG desktop portal's screenshot (`org.freedesktop.portal.Screenshot`): one picture of the whole desktop,
//! without a picker, cut per monitor. For Wayland compositors with no `wlr-screencopy` (KDE, GNOME), before xcap.
//!
//! The first time, the portal may ask the user whether ShareX may take screenshots. A refusal ends the capture:
//! xcap would ask again. xcap is used only where there is no portal to ask, or the request can't be made.
//!
//! The portal saves the picture to a file, which is deleted as soon as it is read.

use crate::MonitorInfo;
use anyhow::{Context as _, Result};
use ashpd::desktop::screenshot::{Screenshot, ScreenshotProxy};
use image::RgbaImage;
use std::os::unix::ffi::OsStringExt as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

/// How long the portal has to show it is there, starting it included. Nothing has been asked of the user yet, so
/// after this xcap can be used.
const REACH_DEADLINE: Duration = Duration::from_secs(5);
/// How long the answer may take: the first time, a person has to read a question and press a button.
const ANSWER_DEADLINE: Duration = Duration::from_secs(60);
/// How much longer the request is waited for after that, so that a late picture is still deleted.
const LATE_DEADLINE: Duration = Duration::from_secs(240);

/// Set while a request is out, which may have a question on the screen.
static ASKING: AtomicBool = AtomicBool::new(false);

/// Holds [`ASKING`] while a request is out, and clears it when dropped, a panic included.
struct Asking;

impl Asking {
    /// `None` while another request is out.
    fn claim() -> Option<Self> {
        (!ASKING.swap(true, Ordering::AcqRel)).then(|| Self)
    }

    /// Hands over the request's outcome. The flag is cleared first, so that a capture started as soon as this one has
    /// its answer can ask again.
    fn answer(self, send: &mpsc::SyncSender<Step>, step: Step) {
        drop(self);
        // Nobody takes it when the capture stopped waiting; the file is gone either way.
        let _ = send.send(step);
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        ASKING.store(false, Ordering::Release);
    }
}

/// What the portal thread tells the capture.
enum Step {
    /// The portal is there; the request follows.
    Reached,
    /// The picture, or why the capture ends here.
    Answered(Result<RgbaImage>),
    /// There is no portal to ask, or the request failed before an answer: use xcap.
    NoPortal(String),
}

/// The whole desktop through the portal. `None` when there is no portal to ask, for the caller to use xcap; an
/// error ends the capture.
pub(crate) fn screenshot() -> Option<Result<RgbaImage>> {
    if ASKING.load(Ordering::Acquire) {
        return Some(Err(anyhow::anyhow!("an earlier screenshot request is still waiting for an answer")));
    }
    // No room in the channel: a step is sent only if the capture is there to take it, so the thread of a capture
    // that gave up on a silent portal never goes on to ask the user.
    let (send, receive) = mpsc::sync_channel(0);
    let spawned = std::thread::Builder::new().name("portal-screenshot".into()).spawn(move || match zruntime::SharedRuntime::new() {
        Ok(runtime) => runtime.block_on(request(&runtime, send)),
        Err(e) => {
            let _ = send.send(Step::NoPortal(format!("no D-Bus runtime: {e}")));
        }
    });
    if let Err(e) = spawned {
        log::warn!("no thread for the portal screenshot: {e}");
        return None;
    }
    match receive.recv_timeout(REACH_DEADLINE) {
        Ok(Step::Reached) => {}
        Ok(Step::NoPortal(why)) => {
            log::debug!("no screenshot portal, using xcap: {why}");
            return None;
        }
        Ok(Step::Answered(answer)) => return Some(answer),
        Err(_) => {
            log::warn!("the screenshot portal did not answer within {REACH_DEADLINE:?}; using xcap");
            return None;
        }
    }
    match receive.recv_timeout(ANSWER_DEADLINE) {
        Ok(Step::Answered(answer)) => Some(answer),
        Ok(Step::NoPortal(why)) => {
            log::warn!("the screenshot portal failed, using xcap: {why}");
            None
        }
        Ok(Step::Reached) | Err(_) => Some(Err(anyhow::anyhow!("the screenshot portal did not answer within {ANSWER_DEADLINE:?}"))),
    }
}

async fn request(runtime: &zruntime::SharedRuntime, send: mpsc::SyncSender<Step>) {
    // A connection of this capture's own: ashpd's shared one would be served by this thread's runtime, which ends
    // with the thread, and every later capture would find it dead.
    let connection = match zbus::Connection::session().await {
        Ok(connection) => connection,
        Err(e) => {
            let _ = send.send(Step::NoPortal(e.to_string()));
            return;
        }
    };
    match runtime.timeout(REACH_DEADLINE, ScreenshotProxy::with_connection(connection.clone())).await {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => {
            let _ = send.send(Step::NoPortal(e.to_string()));
            return;
        }
        Err(_) => return,
    }
    let Some(asking) = Asking::claim() else {
        let _ = send.send(Step::Answered(Err(anyhow::anyhow!("another screenshot request is waiting for an answer"))));
        return;
    };
    if send.send(Step::Reached).is_ok() {
        let ask = async { Screenshot::request().connection(Some(connection)).interactive(false).send().await?.response() };
        let step = match runtime.timeout(ANSWER_DEADLINE + LATE_DEADLINE, ask).await {
            Ok(Ok(shot)) => Step::Answered(take_file(shot.uri().as_str())),
            Ok(Err(e)) => match refusal(&e) {
                Some(why) => Step::Answered(Err(why)),
                None => Step::NoPortal(e.to_string()),
            },
            Err(_) => Step::Answered(Err(anyhow::anyhow!("the screenshot portal never answered"))),
        };
        asking.answer(&send, step);
    }
}

/// Why the portal's answer ends the capture, or `None` when the request never got one. The portal answers "other"
/// both for a refused permission and for its own failures, so neither goes on to xcap. Nor does an answer that can't
/// be read, such as a "yes" with no file address: the user may already have been asked.
fn refusal(error: &ashpd::Error) -> Option<anyhow::Error> {
    use ashpd::desktop::ResponseError;
    match error {
        ashpd::Error::Response(ResponseError::Cancelled) => Some(crate::CaptureCancelled.into()),
        ashpd::Error::Response(ResponseError::Other) => Some(anyhow::anyhow!("the screenshot was refused, or the portal could not take it")),
        // The ways zbus says a message did not hold what was expected. A failed call is another variant.
        ashpd::Error::Zbus(zbus::Error::Failure(_) | zbus::Error::IncorrectType | zbus::Error::SignatureMismatch(..)) => Some(anyhow::anyhow!("the screenshot portal's answer could not be read")),
        _ => None,
    }
}

/// Deletes the portal's file when dropped, so it goes on every path out.
struct Delete(PathBuf);

impl Drop for Delete {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0) {
            log::warn!("could not delete the portal's screenshot file: {e}");
        }
    }
}

/// Reads and deletes the file the portal returned for this request.
fn take_file(uri: &str) -> Result<RgbaImage> {
    let file = Delete(local_file(uri).context("the screenshot portal did not return a local file")?);
    let reader = image::ImageReader::open(&file.0).context("opening the portal's screenshot")?;
    let image = reader.with_guessed_format().context("reading the portal's screenshot")?;
    let mut picture = image.decode().context("decoding the portal's screenshot")?.into_rgba8();
    // GNOME leaves pixels partly transparent at window corners; a screen has none.
    picture.pixels_mut().for_each(|pixel| pixel.0[3] = u8::MAX);
    Ok(picture)
}

/// The path of a `file:` URI on this computer, when it names a regular file.
fn local_file(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path.starts_with('/') || path.contains(['?', '#']) {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        if byte == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(byte);
            rest = tail;
        }
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    path.symlink_metadata().ok()?.is_file().then_some(path)
}

/// Cuts the picture of the whole desktop into one image per monitor, at each monitor's bounds. The picture spans the
/// monitors' logical rectangles at one scale of its own, which its size gives.
pub(crate) fn cut(desktop: RgbaImage, monitors: &[MonitorInfo]) -> Result<Vec<RgbaImage>> {
    let edges = |m: &MonitorInfo| (m.logical.0, m.logical.1, m.logical.0 + m.logical.2, m.logical.1 + m.logical.3);
    let (left, top, right, bottom) = monitors
        .iter()
        .map(edges)
        .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        .context("no monitors")?;
    anyhow::ensure!(right > left && bottom > top, "the monitors have no size");
    let sx = desktop.width() as f32 / (right - left);
    let sy = desktop.height() as f32 / (bottom - top);
    anyhow::ensure!(
        sx > 0.0 && (sx - sy).abs() <= sx * 0.01,
        "the portal's picture ({}x{}) does not fit the monitors ({}x{} logical)",
        desktop.width(),
        desktop.height(),
        right - left,
        bottom - top
    );
    // Within rounding of the bounds is what the desktop will hold, as for a direct grab.
    let near = |w: u32, h: u32, m: &MonitorInfo| w.abs_diff(m.bounds.width) <= 2 && h.abs_diff(m.bounds.height) <= 2;
    // One monitor that the picture is the size of is the picture itself, not a copy of it.
    if let [only] = monitors
        && near(desktop.width(), desktop.height(), only)
    {
        return Ok(vec![desktop]);
    }
    Ok(monitors
        .iter()
        .map(|m| {
            let (x0, y0, x1, y1) = edges(m);
            let x = ((x0 - left) * sx).round() as u32;
            let y = ((y0 - top) * sy).round() as u32;
            let width = (((x1 - left) * sx).round() as u32).min(desktop.width()).saturating_sub(x);
            let height = (((y1 - top) * sy).round() as u32).min(desktop.height()).saturating_sub(y);
            let part = image::imageops::crop_imm(&desktop, x, y, width, height).to_image();
            if near(width, height, m) {
                part
            } else {
                image::imageops::resize(&part, m.bounds.width, m.bounds.height, image::imageops::FilterType::Triangle)
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelRect;
    use image::Rgba;

    fn monitor(logical: (f32, f32, f32, f32), bounds: (u32, u32)) -> MonitorInfo {
        MonitorInfo {
            name: String::new(),
            primary: false,
            bounds: PixelRect { x: 0, y: 0, width: bounds.0, height: bounds.1 },
            scale_factor: 1.0,
            logical,
            id: 0,
        }
    }

    /// A picture whose every pixel says where it is.
    fn picture(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| Rgba([x as u8, y as u8, 0, 255]))
    }

    fn sizes_and_origins(parts: &[RgbaImage]) -> Vec<(u32, u32, u8, u8)> {
        parts.iter().map(|p| (p.width(), p.height(), p.get_pixel(0, 0)[0], p.get_pixel(0, 0)[1])).collect()
    }

    #[test]
    fn one_monitor_is_the_whole_picture() {
        let parts = cut(picture(100, 60), &[monitor((0.0, 0.0, 100.0, 60.0), (100, 60))]).unwrap();
        assert_eq!(sizes_and_origins(&parts), [(100, 60, 0, 0)]);
        assert_eq!(parts[0], picture(100, 60));
    }

    #[test]
    fn two_monitors_are_cut_side_by_side() {
        let monitors = [monitor((0.0, 0.0, 80.0, 60.0), (80, 60)), monitor((80.0, 0.0, 40.0, 30.0), (40, 30))];
        let parts = cut(picture(120, 60), &monitors).unwrap();
        assert_eq!(sizes_and_origins(&parts), [(80, 60, 0, 0), (40, 30, 80, 0)]);
    }

    #[test]
    fn a_scaled_picture_is_cut_in_its_own_pixels() {
        let monitors = [monitor((0.0, 0.0, 80.0, 40.0), (120, 60)), monitor((80.0, 0.0, 40.0, 40.0), (60, 60))];
        let parts = cut(picture(180, 60), &monitors).unwrap();
        assert_eq!(sizes_and_origins(&parts), [(120, 60, 0, 0), (60, 60, 120, 0)]);
    }

    /// A 2x and a 1x monitor: the picture is at 2x, and the grid too, so both parts are at the grid's scale.
    #[test]
    fn mixed_scales_give_every_monitor_its_bounds() {
        let monitors = [monitor((0.0, 0.0, 60.0, 40.0), (120, 80)), monitor((60.0, 0.0, 60.0, 40.0), (120, 80))];
        let parts = cut(picture(240, 80), &monitors).unwrap();
        assert_eq!(sizes_and_origins(&parts), [(120, 80, 0, 0), (120, 80, 120, 0)]);
        // A picture at another scale than the grid is resized to the bounds.
        let parts = cut(picture(120, 40), &monitors).unwrap();
        assert_eq!(parts.iter().map(RgbaImage::dimensions).collect::<Vec<_>>(), [(120, 80), (120, 80)]);
    }

    #[test]
    fn a_monitor_left_of_or_above_the_origin_starts_the_picture() {
        let monitors = [monitor((0.0, 0.0, 80.0, 60.0), (80, 60)), monitor((-40.0, -30.0, 40.0, 30.0), (40, 30))];
        let parts = cut(picture(120, 90), &monitors).unwrap();
        assert_eq!(sizes_and_origins(&parts), [(80, 60, 40, 30), (40, 30, 0, 0)]);
    }

    #[test]
    fn a_picture_of_another_shape_is_an_error() {
        let monitors = [monitor((0.0, 0.0, 80.0, 60.0), (80, 60)), monitor((80.0, 0.0, 80.0, 60.0), (80, 60))];
        assert!(cut(picture(80, 60), &monitors).is_err());
    }

    #[test]
    fn an_answer_from_the_portal_never_goes_on_to_xcap() {
        use ashpd::desktop::ResponseError;
        let cancelled = refusal(&ashpd::Error::Response(ResponseError::Cancelled)).unwrap();
        assert!(cancelled.is::<crate::CaptureCancelled>());
        let refused = refusal(&ashpd::Error::Response(ResponseError::Other)).unwrap();
        assert!(!refused.is::<crate::CaptureCancelled>());
        assert!(refusal(&ashpd::Error::NoResponse).is_none());
    }

    #[test]
    fn a_yes_with_no_file_address_ends_the_capture() {
        use ashpd::desktop::screenshot::Screenshot;
        let answer = zbus::Message::method_call("/", "Response")
            .build(&(0u32, std::collections::HashMap::<&str, zbus::Variant>::new()))
            .unwrap();
        let error = answer.body().deserialize::<ashpd::desktop::Response<Screenshot>>().unwrap_err();
        assert!(refusal(&ashpd::Error::from(error)).is_some());
    }

    #[test]
    fn the_asking_flag_is_free_before_the_answer_arrives_and_after_a_panic() {
        let first = Asking::claim().unwrap();
        assert!(Asking::claim().is_none());
        let (send, receive) = mpsc::sync_channel(0);
        let thread = std::thread::spawn(move || first.answer(&send, Step::Reached));
        assert!(receive.recv().is_ok());
        drop(Asking::claim().expect("cleared before the answer was sent"));
        thread.join().unwrap();
        let panicked = std::thread::spawn(|| {
            let _asking = Asking::claim();
            panic!("the portal thread dies");
        });
        assert!(panicked.join().is_err());
        assert!(Asking::claim().is_some());
    }

    #[test]
    fn the_portals_file_is_deleted_once_read_or_found_unreadable() {
        let dir = std::env::temp_dir().join(format!("sharex-portal-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("a shot.png");
        picture(4, 2).save(&good).unwrap();
        let uri = format!("file://{}/a%20shot.png", dir.display());
        assert_eq!(take_file(&uri).unwrap(), picture(4, 2));
        assert!(!good.exists());
        let bad = dir.join("bad.png");
        std::fs::write(&bad, b"not a picture").unwrap();
        assert!(take_file(&format!("file://{}", bad.display())).is_err());
        assert!(!bad.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_portals_picture_is_read_opaque() {
        let path = std::env::temp_dir().join(format!("sharex-portal-opaque-{}.png", std::process::id()));
        RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 40])).save(&path).unwrap();
        let image = take_file(&format!("file://{}", path.display())).unwrap();
        assert_eq!(image, RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 255])));
    }

    #[test]
    fn only_a_local_regular_file_is_taken() {
        let file = std::env::current_exe().unwrap();
        assert_eq!(local_file(&format!("file://localhost{}", file.display())), Some(file.clone()));
        for uri in [format!("file://elsewhere{}", file.display()), format!("https://{}", file.display()), "file:///".to_owned(), "file:///%zz".to_owned()] {
            assert_eq!(local_file(&uri), None, "{uri}");
        }
    }
}
