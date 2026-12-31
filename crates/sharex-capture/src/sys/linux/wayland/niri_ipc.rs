//! niri's IPC socket (`$NIRI_SOCKET`): the window list, which xcap can't see on niri, and each window's pixels
//! (#2139). One JSON request and reply per line.
//!
//! niri gives no positions for tiled windows, so a window can't be cropped out of a screen capture: niri draws it
//! itself (`ScreenshotWindow`), covered or off screen alike. niri 26.12 also has a toplevel image-capture protocol
//! (ext-image-copy-capture), which this doesn't use yet; earlier versions have none. Every version also puts the image of
//! this action on the clipboard. Its own screenshot notification is turned off with `send_notification`, which niri
//! before 26.12 ignores, so there it still shows.

use anyhow::Context;
use image::RgbaImage;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(500);

/// niri replies before it has written the file, which it encodes on another thread.
const SCREENSHOT_DEADLINE: Duration = Duration::from_secs(5);

/// More than any window list.
const REPLY_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window {
    pub id: u64,
    pub title: String,
    pub app_id: String,
    pub pid: u32,
    pub focused: bool,
    /// The window's size in logical pixels.
    pub size: (u32, u32),
    /// `(secs, nanos)` of the last focus.
    focused_at: (u64, u64),
}

/// Whether this is a niri session.
pub(crate) fn available() -> bool {
    std::env::var_os("NIRI_SOCKET").is_some()
}

/// Every window on every workspace, most recently focused first. `None` outside niri or without an answer.
pub(crate) fn windows() -> Option<Vec<Window>> {
    let reply = request(&socket()?, &json!("Windows")).map_err(|e| log::warn!("niri window list: {e:#}")).ok()?;
    parse_windows(&reply)
}

/// The window `id` as niri draws it, with the pointer when `show_pointer` is set and it is over the window.
pub(crate) fn screenshot(id: u64, show_pointer: bool) -> anyhow::Result<RgbaImage> {
    let socket = socket().context("NIRI_SOCKET is not set")?;
    let dir = PrivateDir::new()?;
    screenshot_to(&socket, id, show_pointer, &dir.0.join("window.png"), SCREENSHOT_DEADLINE)
}

fn screenshot_to(socket: &Path, id: u64, show_pointer: bool, path: &Path, deadline: Duration) -> anyhow::Result<RgbaImage> {
    let path_str = path.to_str().context("the temporary folder's path is not UTF-8")?;
    let action = json!({"Action": {"ScreenshotWindow": {"id": id, "write_to_disk": true, "show_pointer": show_pointer, "path": path_str, "send_notification": false}}});
    request(socket, &action)?;
    let end = Instant::now() + deadline;
    loop {
        // A file still being written fails to decode.
        if let Ok(bytes) = std::fs::read(path)
            && let Ok(image) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        {
            return Ok(image.into_rgba8());
        }
        anyhow::ensure!(Instant::now() < end, "niri did not save the window's screenshot (niri 25.11 or newer is needed)");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn socket() -> Option<PathBuf> {
    std::env::var_os("NIRI_SOCKET").map(PathBuf::from)
}

/// The `Ok` value of niri's reply to `request`.
fn request(socket: &Path, request: &Value) -> anyhow::Result<Value> {
    let mut stream = UnixStream::connect(socket).context("connecting to niri")?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = Vec::new();
    BufReader::new(stream.take(REPLY_LIMIT)).read_until(b'\n', &mut line).context("reading niri's reply")?;
    let mut reply: Value = serde_json::from_slice(&line).context("parsing niri's reply")?;
    if let Some(error) = reply.get("Err") {
        anyhow::bail!("niri refused the request: {error}");
    }
    reply.get_mut("Ok").map(Value::take).context("niri's reply has no result")
}

fn parse_windows(reply: &Value) -> Option<Vec<Window>> {
    let mut windows: Vec<Window> = reply["Windows"]
        .as_array()?
        .iter()
        .filter_map(|w| {
            let size = &w["layout"]["window_size"];
            let side = |i: usize| size[i].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
            Some(Window {
                id: w["id"].as_u64()?,
                title: w["title"].as_str().unwrap_or_default().to_owned(),
                app_id: w["app_id"].as_str().unwrap_or_default().to_owned(),
                pid: w["pid"].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
                focused: w["is_focused"].as_bool() == Some(true),
                size: (side(0), side(1)),
                focused_at: (w["focus_timestamp"]["secs"].as_u64().unwrap_or(0), w["focus_timestamp"]["nanos"].as_u64().unwrap_or(0)),
            })
        })
        .collect();
    windows.sort_by(|a, b| b.focused_at.cmp(&a.focused_at).then(a.id.cmp(&b.id)));
    Some(windows)
}

/// A new folder only this user can read, in the runtime directory where there is one, removed on drop.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn new() -> anyhow::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let path = base.join(format!("sharex-niri-{}-{}-{nanos}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::DirBuilder::new().mode(0o700).create(&path).context("creating a temporary folder for niri's screenshot")?;
        Ok(Self(path))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// A socket that answers one request with `reply`, running `then` on the request first.
    fn fake_niri(dir: &Path, reply: &'static str, then: impl FnOnce(Value) + Send + 'static) -> PathBuf {
        let socket = dir.join("niri.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            then(serde_json::from_str(&line).unwrap());
            (&stream).write_all(format!("{reply}\n").as_bytes()).unwrap();
        });
        socket
    }

    #[test]
    fn lists_windows_most_recently_focused_first() {
        let dir = PrivateDir::new().unwrap();
        let socket = fake_niri(
            &dir.0,
            r#"{"Ok":{"Windows":[
                {"id":1,"title":"Old","app_id":"foot","pid":10,"is_focused":false,"layout":{"window_size":[800,600]},"focus_timestamp":{"secs":5,"nanos":0}},
                {"id":2,"title":null,"app_id":null,"pid":null,"is_focused":true,"layout":{"window_size":[1,2]},"focus_timestamp":{"secs":9,"nanos":1}}]}}"#
                .lines()
                .map(str::trim)
                .collect::<String>()
                .leak(),
            |request| assert_eq!(request, json!("Windows")),
        );
        let windows = parse_windows(&request(&socket, &json!("Windows")).unwrap()).unwrap();
        assert_eq!(windows.iter().map(|w| (w.id, w.focused)).collect::<Vec<_>>(), [(2, true), (1, false)]);
        assert_eq!((windows[1].title.as_str(), windows[1].app_id.as_str(), windows[1].pid, windows[1].size), ("Old", "foot", 10, (800, 600)));
        assert_eq!(windows[0].title, "");
    }

    #[test]
    fn reads_the_screenshot_niri_writes_after_replying() {
        let dir = PrivateDir::new().unwrap();
        let path = dir.0.join("window.png");
        let written = path.clone();
        let socket = fake_niri(&dir.0, r#"{"Ok":"Handled"}"#, move |request| {
            assert_eq!(request["Action"]["ScreenshotWindow"], json!({"id": 7, "write_to_disk": true, "show_pointer": true, "path": written.to_str().unwrap(), "send_notification": false}));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 255])).save(written).unwrap();
            });
        });
        let image = screenshot_to(&socket, 7, true, &path, Duration::from_secs(5)).unwrap();
        assert_eq!((image.dimensions(), image.get_pixel(2, 1).0), ((3, 2), [1, 2, 3, 255]));
    }

    #[test]
    fn an_error_reply_or_a_missing_file_fails() {
        let dir = PrivateDir::new().unwrap();
        let path = dir.0.join("window.png");
        let socket = fake_niri(&dir.0, r#"{"Err":"nope"}"#, |_| {});
        assert!(screenshot_to(&socket, 1, false, &path, Duration::from_secs(1)).unwrap_err().to_string().contains("nope"));
        std::fs::remove_file(&socket).unwrap();
        let socket = fake_niri(&dir.0, r#"{"Ok":"Handled"}"#, |_| {});
        assert!(screenshot_to(&socket, 1, false, &path, Duration::from_millis(30)).unwrap_err().to_string().contains("did not save"));
    }
}
