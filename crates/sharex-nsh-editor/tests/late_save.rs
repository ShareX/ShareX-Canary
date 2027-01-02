//! A save or another background job that ends after its image was replaced or edited: the editor stays open, and what is
//! in it stays unsaved. An image nobody touched meanwhile still closes with its save.

use image::{Rgba, RgbaImage};
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use sharex_annotate::{EditorOptions, EditorTool, Modifiers, Point};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_editor::{EditorConfig, EditorSession, HostServices, editor_window};
use sharex_nsh_ui::ShareXTheme;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const EDITOR: &str = "sharex-nsh-editor";
const OLD_SIZE: (u32, u32) = (64, 48);
const NEW_SIZE: (u32, u32) = (100, 50);

/// What happens to the image while the job runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    Nothing,
    /// The editor loads another image, as "New image" and "Open" do.
    Loaded,
    /// The app opens the editor again with another image.
    Reopened,
    Edited,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// Closes the window and answers Yes to the exit question.
    ExitQuestion,
    /// Saves with "auto close" on.
    AutoClose,
}

#[derive(Clone, Default)]
struct Setup {
    path: Option<PathBuf>,
    auto_close: bool,
    host_saves: bool,
    /// Pinning and copying replace the image, as an app that opens the editor again from there would.
    replaced_by_host: bool,
}

/// Tells the editor that the host has saved its image.
type SaveDone = Box<dyn FnOnce(Option<PathBuf>)>;

enum Host {
    Meanwhile(Meanwhile),
    FinishSave(PathBuf),
    State(mpsc::Sender<State>),
}

#[derive(Debug, PartialEq)]
struct State {
    size: (u32, u32),
    path: Option<PathBuf>,
    dirty: bool,
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);
static HOST: Mutex<Option<mpsc::Sender<Host>>> = Mutex::new(None);
/// The tests share the statics above.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn draw(session: &mut EditorSession) {
    session.editor.set_tool(EditorTool::Rectangle);
    session.editor.press(Point::new(10.0, 10.0), Modifiers::default());
    session.editor.drag(Point::new(50.0, 40.0), Modifiers::default());
    session.editor.release(Point::new(50.0, 40.0), Modifiers::default());
}

/// An image with one edit, so every image here has the same edit count.
fn edited(size: (u32, u32), setup: &Setup, path: Option<PathBuf>, services: HostServices) -> EditorSession {
    let options = EditorOptions {
        auto_close_editor_on_task: setup.auto_close,
        ..Default::default()
    };
    let config = EditorConfig {
        services,
        ..Default::default()
    };
    let image = RgbaImage::from_pixel(size.0, size.1, Rgba([20, 40, 200, 255]));
    let mut session = EditorSession::with_options(image, path, options, config);
    draw(&mut session);
    session
}

#[component]
fn Window() -> impl IntoElement {
    let setup = SETUP.lock().unwrap().clone().unwrap();
    let open = signal(true);
    let session = stored(RefCell::new(None));
    let finish: Rc<RefCell<Option<SaveDone>>> = Rc::default();

    let reopen = {
        let setup = setup.clone();
        move || {
            let next = edited(NEW_SIZE, &setup, None, HostServices::default());
            session.with(|c: &mut RefCell<Option<EditorSession>>| *c.borrow_mut() = Some(next));
        }
    };
    let mut services = HostServices::default();
    if setup.host_saves {
        let finish = finish.clone();
        services.save = Some(Rc::new(move |_, _, done| *finish.borrow_mut() = Some(done)));
    }
    if setup.replaced_by_host {
        let (pinned, copied) = (reopen.clone(), reopen.clone());
        services.pin = Some(Rc::new(move |_| pinned()));
        services.copy = Some(Rc::new(move |_| copied()));
    }
    let first = edited(OLD_SIZE, &setup, setup.path.clone(), services);
    session.with(|c| *c.borrow_mut() = Some(first));

    let (commands, received) = mpsc::channel();
    *HOST.lock().unwrap() = Some(commands);
    let received = Arc::new(Mutex::new(received));
    spawn(async move {
        loop {
            let received = received.clone();
            let next = blocking(move || received.lock().unwrap().recv_timeout(Duration::from_secs(10)));
            let Ok(Ok(command)) = next.await else { return };
            let with_session = |f: &dyn Fn(&mut EditorSession)| session.with(|c| f(c.borrow_mut().as_mut().unwrap()));
            match command {
                Host::Meanwhile(Meanwhile::Nothing) => {}
                Host::Meanwhile(Meanwhile::Loaded) => with_session(&|st| {
                    st.load_image(RgbaImage::new(NEW_SIZE.0, NEW_SIZE.1), None);
                    draw(st);
                }),
                Host::Meanwhile(Meanwhile::Reopened) => reopen(),
                Host::Meanwhile(Meanwhile::Edited) => with_session(&draw),
                Host::FinishSave(path) => {
                    let done = finish.borrow_mut().take().expect("a running save");
                    done(Some(path));
                }
                Host::State(reply) => with_session(&|st| {
                    let document = &st.editor.document;
                    let state = State {
                        size: (document.width(), document.height()),
                        path: st.file_path.clone(),
                        dirty: st.dirty(),
                    };
                    reply.send(state).unwrap();
                }),
            }
        }
    });
    view().flex_1().child(editor_window(
        ShareXTheme::new(true),
        open,
        session,
        signal(None),
        signal(EditorTool::Rectangle),
        |_| {},
        move || open.set(false),
    ))
}

fn start(setup: Setup) -> Headless {
    sharex_nsh_editor::set_headless_for_tests(false);
    *SETUP.lock().unwrap() = Some(setup);
    let mut config = EngineConfig::new(Root::of::<Window>());
    config.environment.os = nsh_core::platform::Os::Linux;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("id:editor-canvas").unwrap();
    app.settle();
    app
}

fn tell_host(command: Host) {
    HOST.lock().unwrap().as_ref().unwrap().send(command).unwrap();
}

/// What the editor holds, once the host has done everything it was told before.
fn state(app: &mut Headless) -> State {
    let (reply, state) = mpsc::channel();
    tell_host(Host::State(reply));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.wait(Duration::from_millis(10)).unwrap();
        if let Ok(state) = state.try_recv() {
            return state;
        }
        assert!(Instant::now() < deadline, "the host did not answer");
    }
}

fn save(app: &mut Headless, ask: Ask) {
    match ask {
        Ask::ExitQuestion => {
            app.press_window_close(EDITOR).unwrap();
            app.press("role:button[Yes]").unwrap();
        }
        Ask::AutoClose => app.press("role:button[/^Save image \\(/]").unwrap(),
    }
}

/// Waits for the job to end: the editor either closes or says what it did. Returns whether it is still open.
fn stays_open(app: &mut Headless, message: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if !app.window_ids().unwrap().iter().any(|id| id == EDITOR) {
            return false;
        }
        if app.screen().texts().iter().any(|text| text.starts_with(message)) {
            return true;
        }
        assert!(Instant::now() < deadline, "{message:?} never came: {:?}", app.screen().texts());
        app.wait(Duration::from_millis(10)).unwrap();
    }
}

fn check(app: &mut Headless, meanwhile: Meanwhile, saved: &std::path::Path, case: &str) {
    let open = stays_open(app, tr(s::MainViewModel_ImageSavedToFile));
    assert_eq!(open, meanwhile != Meanwhile::Nothing, "{case}: still open");
    let expected = match meanwhile {
        Meanwhile::Nothing => State { size: OLD_SIZE, path: Some(saved.into()), dirty: false },
        Meanwhile::Edited => State { size: OLD_SIZE, path: Some(saved.into()), dirty: true },
        Meanwhile::Loaded | Meanwhile::Reopened => State { size: NEW_SIZE, path: None, dirty: true },
    };
    assert_eq!(state(app), expected, "{case}");
}

const ALL: [Meanwhile; 4] = [Meanwhile::Nothing, Meanwhile::Loaded, Meanwhile::Reopened, Meanwhile::Edited];

#[test]
fn a_late_host_save_only_closes_the_image_it_saved() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let saved = PathBuf::from("saved-by-the-host.png");
    for ask in [Ask::ExitQuestion, Ask::AutoClose] {
        for meanwhile in ALL {
            let mut app = start(Setup {
                auto_close: ask == Ask::AutoClose,
                host_saves: true,
                ..Default::default()
            });
            save(&mut app, ask);
            // The image is flattened in the background before the host gets it.
            for _ in 0..20 {
                app.wait(Duration::from_millis(10)).unwrap();
            }
            tell_host(Host::Meanwhile(meanwhile));
            tell_host(Host::FinishSave(saved.clone()));
            check(&mut app, meanwhile, &saved, &format!("{ask:?}, {meanwhile:?}"));
        }
    }
}

/// The editor's own save, held up by a pipe that nobody reads yet.
#[cfg(unix)]
#[test]
fn a_late_save_to_its_file_only_closes_the_image_it_saved() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // Not a PNG: those are written to a temporary file first.
    let pipe = std::env::temp_dir().join(format!("sharex-late-save-{}.jpg", std::process::id()));
    for ask in [Ask::ExitQuestion, Ask::AutoClose] {
        for meanwhile in ALL {
            let _ = std::fs::remove_file(&pipe);
            assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
            let mut app = start(Setup {
                path: Some(pipe.clone()),
                auto_close: ask == Ask::AutoClose,
                ..Default::default()
            });
            save(&mut app, ask);
            tell_host(Host::Meanwhile(meanwhile));
            state(&mut app);
            let reader = std::thread::spawn({
                let pipe = pipe.clone();
                move || std::fs::read(pipe).unwrap()
            });
            check(&mut app, meanwhile, &pipe, &format!("{ask:?}, {meanwhile:?}"));
            assert!(!reader.join().unwrap().is_empty(), "the old image was saved");
        }
    }
    std::fs::remove_file(&pipe).unwrap();
}

#[test]
fn pinning_and_copying_with_auto_close_keep_an_image_that_replaced_theirs() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    for (button, message) in [
        ("role:button[/^Pin image to screen \\(/]", s::MainViewModel_ImagePinnedToScreen),
        ("role:button[/^Copy image to clipboard \\(/]", s::MainViewModel_ImageCopiedToClipboard),
    ] {
        let mut app = start(Setup {
            auto_close: true,
            replaced_by_host: true,
            ..Default::default()
        });
        app.press(button).unwrap();
        assert!(stays_open(&mut app, tr(message)), "{button}: still open");
        let expected = State { size: NEW_SIZE, path: None, dirty: true };
        assert_eq!(state(&mut app), expected, "{button}");
    }
}
