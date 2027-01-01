//! "Load image from URL" and a full screen capture on the start screen: both run off the UI thread, and a late result
//! never replaces anything the user has moved on to.

use nsh_core::{
    geometry::{Points, Size},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_annotate::{Modifiers, Point};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_editor::{EditorConfig, EditorSession, HostServices, editor_window};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// What the fake downloader answers, once the test lets it.
type Answer = Result<Vec<u8>, &'static str>;

static SERVER: Mutex<Option<mpsc::Receiver<Answer>>> = Mutex::new(None);
static DOWNLOADS: AtomicUsize = AtomicUsize::new(0);
/// The tests share the statics above.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// What the test does as the host of the editor, which only the window's own thread can.
enum Host {
    Close,
    LoadAnotherImage,
    Edit,
    /// Hands the editor the screenshot it asked for.
    Captured,
    ImageSize(mpsc::Sender<(u32, u32)>),
}

static HOST: Mutex<Option<mpsc::Sender<Host>>> = Mutex::new(None);

thread_local! {
    /// The editor's request for a screenshot, until the host answers it.
    static CAPTURE: RefCell<Option<Box<dyn FnOnce(Option<image::RgbaImage>)>>> = const { RefCell::new(None) };
}

fn ask_host(command: Host) {
    HOST.lock().unwrap().as_ref().unwrap().send(command).unwrap();
}

/// The size of the image the editor holds.
fn image_size(app: &mut Headless) -> (u32, u32) {
    let (reply, size) = mpsc::channel();
    ask_host(Host::ImageSize(reply));
    for _ in 0..50 {
        app.wait(Duration::from_millis(100)).unwrap();
        if let Ok(size) = size.try_recv() {
            return size;
        }
    }
    panic!("the host did not answer");
}

#[component]
fn Window() -> impl IntoElement {
    let theme = ShareXTheme::new(true);
    let open = signal(true);
    let config = EditorConfig {
        show_start_screen: true,
        // Blocks the thread that calls it, as a slow server does.
        fetch_url: Some(Arc::new(|_: &str| {
            DOWNLOADS.fetch_add(1, Ordering::SeqCst);
            let server = SERVER.lock().unwrap();
            let answer = server.as_ref().unwrap().recv_timeout(Duration::from_secs(3));
            answer.unwrap_or(Err("nobody answered")).map_err(anyhow::Error::msg)
        })),
        services: HostServices {
            capture_fullscreen: Some(Rc::new(|done| CAPTURE.set(Some(done)))),
            ..Default::default()
        },
        ..Default::default()
    };
    let blank = image::RgbaImage::from_pixel(960, 540, image::Rgba([28, 32, 40, 255]));
    let session = stored(RefCell::new(Some(EditorSession::with_options(
        blank,
        None,
        sharex_annotate::EditorOptions::default(),
        config,
    ))));
    let rendered = signal(None);
    let tool = signal(sharex_annotate::EditorTool::Rectangle);
    let (commands, received) = mpsc::channel();
    *HOST.lock().unwrap() = Some(commands);
    let received = Arc::new(Mutex::new(received));
    spawn(async move {
        loop {
            let received = received.clone();
            let next = blocking(move || received.lock().unwrap().recv_timeout(Duration::from_secs(10)));
            let Ok(Ok(command)) = next.await else { return };
            // Closing runs the editor's own effects at once, and they borrow the session.
            if matches!(command, Host::Close) {
                open.set(false);
                continue;
            }
            if matches!(command, Host::Captured) {
                CAPTURE.take().expect("a request")(Some(image::RgbaImage::new(123, 45)));
                continue;
            }
            session.with(|c| {
                let mut session = c.borrow_mut();
                let session = session.as_mut().unwrap();
                match command {
                    Host::Close | Host::Captured => unreachable!(),
                    Host::LoadAnotherImage => session.load_image(image::RgbaImage::new(100, 50), None),
                    Host::Edit => {
                        session.editor.press(Point::new(10.0, 10.0), Modifiers::default());
                        session.editor.drag(Point::new(50.0, 40.0), Modifiers::default());
                        session.editor.release(Point::new(50.0, 40.0), Modifiers::default());
                    }
                    Host::ImageSize(reply) => {
                        let document = &session.editor.document;
                        reply.send((document.width(), document.height())).unwrap();
                    }
                }
            });
        }
    });
    view()
        .flex_1()
        .child(editor_window(theme, open, session, rendered, tool, |_| {}, || {}))
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::new(width, height)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// The editor with the start screen's URL box open, and the server's side of the downloader.
fn start() -> (Headless, mpsc::Sender<Answer>) {
    let (answer, server) = mpsc::channel();
    *SERVER.lock().unwrap() = Some(server);
    DOWNLOADS.store(0, Ordering::SeqCst);
    sharex_nsh_editor::set_headless_for_tests(true);
    let mut config = EngineConfig::new(Root::of::<Window>());
    config.viewport = Size::new(Points(1280.0), Points(820.0));
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for(&button(s::StartScreenDialogView_LoadImageFromURL))
        .unwrap();
    app.settle();
    app.press(&button(s::StartScreenDialogView_LoadImageFromURL)).unwrap();
    app.type_text("text:https://example.com/image.png", "http://192.0.2.1:9/image.png")
        .unwrap();
    (app, answer)
}

fn button(label: sharex_l10n::Key) -> String {
    format!("role:button[{}]", tr(label))
}

/// Lets the download's result reach the window.
fn arrive(app: &mut Headless) {
    for _ in 0..5 {
        app.wait(Duration::from_millis(100)).unwrap();
    }
}

fn downloading(app: &Headless) -> bool {
    app.screen()
        .shows(tr(sharex_l10n::helpers::DownloaderForm_StartDownload_Downloading_))
}

#[test]
fn a_download_leaves_the_ui_free_and_runs_once() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (mut app, server) = start();
    app.press(&button(s::StartScreenDialogView_Load)).unwrap();
    // The server has not answered, and the window still works.
    app.wait_for(tr(sharex_l10n::helpers::DownloaderForm_StartDownload_Downloading_))
        .unwrap();
    app.press(&button(s::StartScreenDialogView_Load)).unwrap();
    server.send(Ok(png(123, 45))).unwrap();
    arrive(&mut app);
    let size = image_size(&mut app);
    assert_eq!(size, (123, 45), "{:?}", app.screen().texts());
    assert!(
        !app.screen().shows(tr(s::StartScreenDialogView_LoadImageFromURL)),
        "the start screen closes"
    );
    assert_eq!(DOWNLOADS.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failed_download_says_so_and_can_be_retried() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let (mut app, server) = start();
    app.press(&button(s::StartScreenDialogView_Load)).unwrap();
    server.send(Err("made-up failure")).unwrap();
    arrive(&mut app);
    let failed = tr(s::EditorView_FailedToDownloadImageFormat).replace("{0}", "made-up failure");
    assert!(app.screen().shows(&failed), "{:?}", app.screen().texts());
    assert!(!downloading(&app));

    app.press(&button(s::StartScreenDialogView_Load)).unwrap();
    server.send(Ok(b"not an image".to_vec())).unwrap();
    arrive(&mut app);
    assert!(
        app.screen().shows(tr(s::EditorView_UrlDoesNotPointToValidImage)),
        "{:?}",
        app.screen().texts()
    );
    assert_eq!(image_size(&mut app), (960, 540));
}

#[test]
fn a_result_nobody_is_waiting_for_is_ignored() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    for leave in ["cancel", "start screen closed", "editor closed", "another image"] {
        let (mut app, server) = start();
        app.press(&button(s::StartScreenDialogView_Load)).unwrap();
        app.wait_for(tr(sharex_l10n::helpers::DownloaderForm_StartDownload_Downloading_))
            .unwrap();
        match leave {
            "cancel" => app.press(&button(s::StartScreenDialogView_Cancel)).unwrap(),
            "start screen closed" => app.press("id:image-editor-start-screen-close").unwrap(),
            "editor closed" => ask_host(Host::Close),
            // The host hands the editor another image while the download is still running.
            _ => ask_host(Host::LoadAnotherImage),
        }
        // The host has done that before the download answers.
        image_size(&mut app);
        server.send(Ok(png(123, 45))).unwrap();
        arrive(&mut app);
        let kept = if leave == "another image" {
            (100, 50)
        } else {
            (960, 540)
        };
        assert_eq!(image_size(&mut app), kept, "{leave}: {:?}", app.screen().texts());
        assert!(!downloading(&app) || leave == "another image", "{leave}");
    }
}

#[test]
fn a_late_screenshot_never_replaces_later_work() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    for (meanwhile, kept) in [
        (None, (123, 45)),
        (Some(Host::Edit), (960, 540)),
        (Some(Host::LoadAnotherImage), (100, 50)),
        (Some(Host::Close), (960, 540)),
    ] {
        let (mut app, _server) = start();
        app.press(&button(s::StartScreenDialogView_Cancel)).unwrap();
        app.press(&button(s::EditorView_NewFromScreenshotFullScreen)).unwrap();
        if let Some(command) = meanwhile {
            ask_host(command);
        }
        ask_host(Host::Captured);
        assert_eq!(image_size(&mut app), kept);
    }
}
