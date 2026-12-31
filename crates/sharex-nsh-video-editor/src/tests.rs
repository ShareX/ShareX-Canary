//! The window without a screen: its keys, its pointer and its panels.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use nsh_core::geometry::{Points, point, px, size};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, TouchAction, TouchPointer};
use sharex_l10n::{helpers as hl, image_editor as im, photo_editor as ph, tr, video_editor as v};
use sharex_nsh_media_ui::export::Exports;
use sharex_nsh_media_ui::window::stroke;
use sharex_nsh_media_ui::Editor;
use sharex_nsh_ui::ShareXTheme;
use sharex_video_editor::model::{Content, Id, Media, MediaKind, Placement, Project, Region, TrackKind, Zoom};
use sharex_video_editor::pointer::PointerTrack;
use sharex_video_editor::previews::Preview;
use sharex_video_editor::time::{FrameRate, Time};

use crate::VideoEditorServices;
use crate::editor::{Event, VideoEditor, add_media};
use crate::layout::{self, View};
use crate::ui::Handle;
use crate::window::{KEYS, handle, workspace};

/// Something a test does to the editor, on the thread that has it.
type Job = Box<dyn FnOnce(Handle) + Send>;

/// The jobs of the window that is starting: one starts at a time.
static STARTING: Mutex<Option<async_channel::Receiver<Job>>> = Mutex::new(None);
static ONE: Mutex<()> = Mutex::new(());

#[component]
fn Host() -> impl IntoElement {
    let h = handle(ShareXTheme::new(true), VideoEditor::new(VideoEditorServices::default()), Rc::new(|| ()));
    let jobs = STARTING.lock().unwrap().take();
    spawn(async move {
        while let Some(job) = async { jobs.as_ref()?.recv().await.ok() }.await {
            job(h);
        }
    });
    workspace(h)
}

/// How long a test waits for something before it fails.
const PATIENCE: Duration = Duration::from_secs(60);

struct Window {
    app: Headless,
    jobs: async_channel::Sender<Job>,
}

fn seconds(s: f64) -> Time {
    Time::from_seconds(s)
}

fn media(name: &str, kind: MediaKind) -> Media {
    Media { id: Id(0), path: name.into(), kind, width: 1280, height: 720, duration: seconds(4.0), rate: None, has_audio: true, pointer: None }
}

/// The middle of the first track, from the tracks' corner under the ruler.
fn row(e: &VideoEditor, track: usize) -> f32 {
    let (top, height) = layout::rows(e.project())[track];
    top + height / 2.0
}

fn place(e: &VideoEditor, track: usize, time: f64) -> (f32, f32) {
    (e.timeline.view.x(seconds(time)), row(e, track))
}

/// A drag of the timeline in some steps, not let go yet.
fn hold(e: &mut VideoEditor, from: (f32, f32), by: (f32, f32)) {
    e.timeline_down(from, false);
    for i in 1..=4u8 {
        let part = f32::from(i) / 4.0;
        e.timeline_drag((from.0 + by.0 * part, from.1 + by.1 * part));
    }
}

fn drag(e: &mut VideoEditor, from: (f32, f32), by: (f32, f32)) {
    hold(e, from, by);
    e.timeline_up();
}

type Spans = Vec<Vec<(f64, f64)>>;

fn spans(e: &VideoEditor) -> Spans {
    let round = |t: Time| (t.seconds() * 100.0).round() / 100.0;
    e.project().tracks.iter().map(|t| t.clips.iter().map(|c| (round(c.start), round(c.length))).collect()).collect()
}

impl Window {
    /// An editor with nothing in it.
    fn empty() -> Self {
        let (jobs, given) = async_channel::unbounded();
        let one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *STARTING.lock().unwrap() = Some(given);
        let mut config = EngineConfig::new(nsh_testing::windowed_root::<Host>());
        config.viewport = size(px(1300.0), px(860.0));
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = Headless::start(config).unwrap();
        app.settle();
        assert!(STARTING.lock().unwrap().is_none(), "the window is there");
        drop(one);
        Self { app, jobs }
    }

    /// An editor with two 4 s clips, `a.mp4` and `b.mp4`, at 100 pixels a second. The files don't exist: the window
    /// works without their pictures.
    fn new() -> (Self, [Id; 2]) {
        let mut w = Self::empty();
        w.run(|e| {
            e.edit(|p| {
                for name in ["a.mp4", "b.mp4"] {
                    add_media(p, media(name, MediaKind::Video), true);
                }
            });
        });
        let ids = w.run(|e| {
            e.timeline.fit_next = false;
            e.timeline.view = View { zoom: 100.0, ..View::default() };
            let clips = &e.project().tracks[0].clips;
            [clips[0].id, clips[1].id]
        });
        // The first stage picture comes from another thread and builds the panels again: a press sent meanwhile is lost.
        w.until(|e| e.picture.is_some() || e.player.error().is_some());
        (w, ids)
    }

    fn run<R: Send + 'static>(&mut self, f: impl FnOnce(&mut VideoEditor) -> R + Send + 'static) -> R {
        let (send, answer) = mpsc::channel();
        self.jobs
            .try_send(Box::new(move |h| {
                let result = RefCell::new(None);
                h.run(|e| *result.borrow_mut() = Some(f(e)));
                let _ = send.send(result.into_inner());
            }))
            .unwrap();
        let result = answer.recv_timeout(PATIENCE).expect("the editor answers").unwrap();
        self.app.settle();
        result
    }

    /// Waits until `f` holds: a slow computer takes its time.
    fn until(&mut self, f: impl Fn(&mut VideoEditor) -> bool + Copy + Send + 'static) {
        let start = Instant::now();
        while !self.run(f) {
            assert!(start.elapsed() < PATIENCE, "it never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The menu that opens, waited for as in [`Self::until`].
    fn menu(&mut self) -> Vec<nsh_testing::menu::Entry> {
        let start = Instant::now();
        loop {
            if let Some(items) = self.app.menu() {
                return items;
            }
            assert!(start.elapsed() < PATIENCE, "no menu opened");
            self.app.settle();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn keys(&mut self, keys: &[&str]) {
        self.app.press_keys(keys).unwrap();
        self.app.settle();
    }

    fn press(&mut self, selector: &str) {
        self.app.press(selector).unwrap_or_else(|e| panic!("{e}"));
        self.app.settle();
    }

    /// A click on the timeline at `time` on a track.
    fn click(&mut self, track: usize, time: f64) {
        let at = self.run(move |e| place(e, track, time));
        self.click_at(at);
    }

    /// A click on the timeline, from the tracks' corner under the ruler.
    fn click_at(&mut self, (x, y): (f32, f32)) {
        self.tap("id:tracks", (x, y + layout::RULER_HEIGHT));
    }

    /// A click at a place in a view that hears drags.
    fn tap(&mut self, selector: &str, (x, y): (f32, f32)) {
        let down = TouchAction::Down { target: selector.into(), position: Some(point(px(x), px(y))) };
        self.app.touch(&[TouchPointer::new(1, vec![down, TouchAction::Up])]).unwrap();
        self.app.settle();
    }

    fn spans(&mut self) -> Spans {
        self.run(|e| spans(e))
    }

    fn position(&mut self) -> Time {
        self.run(|e| e.player.position())
    }

    fn bounds(&mut self, selector: &str) -> nsh_core::geometry::Bounds<Points> {
        self.app.settle();
        self.app.screen().layout(selector).unwrap().unwrap_or_else(|| panic!("{selector} is not there: {:?}", self.app.screen().texts())).bounds
    }
}

fn whole() -> Spans {
    vec![vec![(0.0, 4.0), (4.0, 4.0)]]
}

#[test]
fn a_file_for_the_shelf_only_leaves_the_canvas() {
    let mut p = Project::default();
    (p.canvas.width, p.canvas.height) = (1080, 1920);
    add_media(&mut p, media("a.mp4", MediaKind::Video), false);
    assert_eq!((p.canvas.width, p.canvas.height), (1080, 1920));
    add_media(&mut p, media("a.mp4", MediaKind::Video), true);
    assert_eq!((p.canvas.width, p.canvas.height), (1280, 720));
}

#[test]
fn the_first_picture_shapes_the_canvas_also_after_a_sound() {
    let mut p = Project::default();
    add_media(&mut p, media("a.mp3", MediaKind::Audio), true);
    add_media(&mut p, media("b.mp3", MediaKind::Audio), true);
    let sound = &p.tracks[1];
    assert_eq!((sound.kind, sound.end(), p.canvas.width), (TrackKind::Sound, seconds(8.0), 1920));
    p.add_content(Content::Text(Default::default()), Time::ZERO);
    add_media(&mut p, media("a.mp4", MediaKind::Video), true);
    add_media(&mut p, Media { width: 100, ..media("b.mp4", MediaKind::Video) }, true);
    assert_eq!((p.canvas.width, p.canvas.height), (1280, 720));
}

/// A key that can't be listened to would end the app, on that system only.
#[test]
fn every_system_takes_the_keys() {
    use nsh_core::platform::Os;
    for (command, shift, key) in KEYS {
        for os in [Os::Linux, Os::Windows, Os::MacOs] {
            let stroke = nsh_core::keymap::Keystroke::parse_with(&stroke(command, shift, key), os == Os::MacOs).unwrap();
            assert_eq!(stroke.reserved(os), None, "{key}");
        }
    }
}

#[test]
fn the_keys_cut_and_undo() {
    let (mut w, [a, _]) = Window::new();
    // With nothing focused yet.
    w.keys(&["n"]);
    assert!(!w.run(|e| e.timeline.snapping));
    w.keys(&["n"]);
    w.click_at((100.0, -10.0));
    assert_eq!(w.position(), seconds(1.0), "a press on the ruler moves the playhead");
    w.keys(&["s"]);
    assert_eq!(w.spans(), [[(0.0, 1.0), (1.0, 3.0), (4.0, 4.0)]]);
    w.click(0, 0.5);
    assert_eq!(w.run(|e| (e.selection.clone(), e.player.position())), (vec![a], seconds(0.5)), "a click on a clip selects it and moves the playhead there");
    w.keys(&["delete"]);
    assert_eq!(w.spans(), [[(0.0, 3.0), (3.0, 4.0)]]);
    w.keys(&["mod+z", "mod+z"]);
    assert_eq!(w.spans(), whole());
    w.keys(&["mod+y"]);
    assert_eq!(w.spans()[0].len(), 3);
    w.keys(&["right", "right", "shift+right"]);
    let position = w.position();
    assert!((position.seconds() - (1.5 + 2.0 / 30.0)).abs() < 1e-6, "{position:?}");
}

#[test]
fn space_plays_after_a_click_on_a_button() {
    let (mut w, _) = Window::new();
    w.run(|e| e.seek(seconds(1.0)));
    w.press(&format!("role:button[{}]", tr(v::Split)));
    assert_eq!(w.spans()[0].len(), 3);
    // Long enough that a slow computer doesn't get to the end.
    w.run(|e| {
        e.edit(|p| {
            add_media(p, Media { duration: seconds(600.0), ..media("long.mp4", MediaKind::Video) }, true);
        });
    });
    w.app.press_keys(&["space"]).unwrap();
    w.until(|e| e.player.is_playing());
    w.app.press_keys(&["space"]).unwrap();
    w.until(|e| !e.player.is_playing());
    assert!(w.position() < seconds(600.0), "it was paused, not over");
}

#[test]
fn the_import_dialog_starts_where_it_was_last_used() {
    let kept: Rc<RefCell<Option<PathBuf>>> = Rc::default();
    let (read, write) = (kept.clone(), kept.clone());
    let used = std::env::temp_dir();
    let mut e = VideoEditor::new(VideoEditorServices {
        default_folder: Some("screenshots".into()),
        import_folder: Some(Rc::new(move || read.borrow().clone())),
        save_import_folder: Some(Rc::new(move |folder| *write.borrow_mut() = Some(folder))),
        ..Default::default()
    });
    assert_eq!(e.import_folder(), Some("screenshots".into()));
    e.answer(crate::editor::Ask::Media { folder: None }, vec![used.join("a.mp4"), used.join("b.mp4")]);
    assert_eq!(e.import_folder().as_deref(), Some(used.as_path()));
    // A folder that is gone.
    *kept.borrow_mut() = Some(used.join("sharex-no-such-folder"));
    assert_eq!(e.import_folder(), Some("screenshots".into()));
}

#[test]
fn the_menus_open_by_mouse_and_keys() {
    let (mut w, _) = Window::new();
    let undo = tr(ph::EditorCommands_Undo);
    let has = |w: &Window, name: &str| w.app.menu().is_some_and(|items| items.iter().any(|i| i.label == name && !i.disabled));
    let edit = tr(ph::EditorCommands_MenuEdit);
    let letter: String = edit.split('_').nth(1).and_then(|rest| rest.chars().next()).unwrap().to_lowercase().collect();
    w.keys(&[&format!("alt+{letter}")]);
    w.menu();
    assert!(has(&w, undo), "{:?}", w.app.menu());
    w.app.close_menu().unwrap();
    assert!(!has(&w, undo));
    w.press(&format!("role:button[{}]", edit.replacen('_', "", 1)));
    w.app.choose_menu_item(undo).unwrap();
    assert!(w.run(|e| e.project().is_empty()));
    w.keys(&["mod+y"]);
    assert_eq!(w.spans()[0].len(), 2, "the editor has the keys again");
    // Every menu opens: a shortcut spelled wrong would end the window.
    for name in [ph::EditorCommands_MenuFile, v::MenuClip, ph::EditorCommands_MenuView] {
        w.press(&format!("role:button[{}]", tr(name).replacen('_', "", 1)));
        assert!(w.menu().len() > 3);
        w.app.close_menu().unwrap();
    }
    w.click(0, 1.0);
    w.app.right_click("id:tracks").unwrap();
}

/// A preview that arrives builds the panels again, also under an open list.
#[test]
fn a_list_stays_open_when_its_panel_is_built_again() {
    let (mut w, _) = Window::new();
    let before = w.run(|e| e.project().canvas.clone());
    w.press(&format!("role:button[{}]", tr(im::ToolbarCustomizationItemViewModel_CanvasSize)));
    let items = w.menu();
    w.run(|e| e.rebuild = true);
    assert_eq!(w.app.menu().as_ref(), Some(&items));
    let other = items.iter().find(|i| i.checked != Some(true)).unwrap().label.clone();
    w.app.choose_menu_item(&other).unwrap();
    assert_ne!(w.run(|e| e.project().canvas.clone()), before);
}

#[test]
fn a_list_changes_the_canvas() {
    let (mut w, _) = Window::new();
    let before = w.run(|e| e.project().canvas.clone());
    w.press(&format!("role:button[{}]", tr(im::ToolbarCustomizationItemViewModel_CanvasSize)));
    let items = w.menu();
    let other = items.iter().find(|i| i.checked != Some(true)).unwrap().label.clone();
    w.app.choose_menu_item(&other).unwrap();
    assert_ne!(w.run(|e| e.project().canvas.clone()), before);
}

#[test]
fn the_tracks_scroll_up_and_down() {
    let (mut w, _) = Window::new();
    let state = |w: &mut Window| w.run(|e| (e.timeline.view.scroll > 0.0, e.timeline.view.scroll_y));
    let heads = |e: &mut VideoEditor, notches: f64| e.timeline_wheel(0.0, true, (0.0, notches), false, false);
    w.run(move |e| heads(e, -1.5));
    assert_eq!(state(&mut w), (false, 0.0), "one track fits");
    w.run(|e| {
        e.edit(|p| {
            for _ in 0..8 {
                p.add_track(TrackKind::Visual);
            }
        });
    });
    w.run(move |e| heads(e, -1.5));
    let first = state(&mut w);
    assert!(!first.0 && first.1 > 0.0);
    w.run(|e| e.timeline_wheel(300.0, false, (0.0, -1.5), false, true));
    assert_eq!(state(&mut w), (false, first.1 * 2.0));
    w.app.wheel("id:tracks", point(px(0.0), px(60.0))).unwrap();
    assert_eq!(state(&mut w), (true, first.1 * 2.0), "over the clips it goes along the timeline");
    // The thumb, from the top, as far down as it goes.
    w.run(|e| e.timeline.view.scroll_y = 0.0);
    let (top, end, before, after) = w.run(|e| {
        let (before, x) = (e.player.position(), e.timeline.size.0 - 3.0);
        drag(e, (x, 5.0), (0.0, 400.0));
        (e.timeline.view.scroll_y, layout::content_height(e.project()) - e.timeline.size.1, before, e.player.position())
    });
    assert!((top - end).abs() < 0.5, "{top} {end}");
    assert_eq!(before, after, "nothing under the bar was pressed");
}

#[test]
fn the_gutters_size_the_panels_and_groups_fold() {
    let (mut w, _) = Window::new();
    let before = w.bounds("id:stage");
    w.app.drag("id:gutter-shelf", point(px(-60.0), px(0.0)), Default::default()).unwrap();
    let after = w.bounds("id:stage");
    assert!(after.origin.x < before.origin.x && after.size.width > before.size.width, "{before:?} {after:?}");
    let header = format!("role:button[{}]", tr(v::Project));
    w.press(&header);
    assert_eq!(w.run(|e| e.folded.len()), 1);
    w.press(&header);
    assert!(w.run(|e| e.folded.is_empty()));
}

#[test]
fn the_stage_shows_what_is_under_the_pointer() {
    let (mut w, _) = Window::new();
    w.run(|e| e.seek(seconds(1.0)));
    let state = |w: &mut Window| w.run(|e| (e.hover_time(), e.peeked(), e.player.position()));
    let hover = |w: &mut Window, time: f64, up: f32| {
        w.run(move |e| {
            let (x, y) = place(e, 0, time);
            e.timeline_hover((x, y - up));
        });
    };
    // Any pointer over the tracks first.
    w.app.hover("id:tracks").unwrap();
    assert!(state(&mut w).0.is_some());
    hover(&mut w, 2.5, 0.0);
    assert_eq!(state(&mut w), (Some(seconds(2.5)), Some(seconds(2.5)), seconds(1.0)), "the playhead stays");
    // On the ruler too, and next to a cut it is where a click would go.
    hover(&mut w, 3.97, 50.0);
    assert_eq!(state(&mut w).1, Some(seconds(4.0)));
    hover(&mut w, 9.0, 0.0);
    assert_eq!(state(&mut w).0, None, "past the end there is nothing");
    // A key is for the playhead, whose picture shows until the pointer moves again.
    hover(&mut w, 2.5, 0.0);
    w.keys(&["right"]);
    hover(&mut w, 2.5, 0.0);
    assert_eq!(state(&mut w).1, None, "a pointer that rests doesn't count");
    hover(&mut w, 2.6, 0.0);
    assert_eq!(state(&mut w).1, Some(seconds(2.6)));
    w.app.hover("id:stage").unwrap();
    assert_eq!(state(&mut w).0, None);
}

#[test]
fn a_click_on_a_clip_moves_the_playhead() {
    let (mut w, [a, b]) = Window::new();
    let state = |w: &mut Window| w.run(|e| (e.player.position(), e.selection.clone()));
    w.click(0, 5.5);
    assert_eq!(state(&mut w), (seconds(5.5), vec![b]));
    // Adding to the selection leaves the playhead alone, and so do a drag and a trim.
    w.app.hold_keys("shift", true).unwrap();
    w.click(0, 1.0);
    w.app.hold_keys("shift", false).unwrap();
    assert_eq!(state(&mut w), (seconds(5.5), vec![b, a]));
    w.run(|e| {
        let from = place(e, 0, 1.0);
        drag(e, from, (300.0, 0.0));
    });
    assert_eq!(state(&mut w).0, seconds(5.5));
    w.keys(&["mod+z"]);
    w.run(|e| {
        let from = place(e, 0, 3.97);
        drag(e, from, (-97.0, 0.0));
    });
    assert_eq!((state(&mut w).0, w.spans()), (seconds(5.5), vec![vec![(0.0, 3.0), (3.0, 4.0)]]));
    w.keys(&["mod+z"]);
    // Next to a cut it catches on the cut, and trims nothing.
    w.click(0, 3.97);
    assert_eq!((state(&mut w).0, w.spans()), (seconds(4.0), whole()));
    // On a locked track too.
    w.run(|e| e.edit(|p| p.tracks[0].locked = true));
    w.click(0, 2.0);
    assert_eq!(state(&mut w).0, seconds(2.0));
}

#[test]
fn clips_are_trimmed_to_the_playhead() {
    let (mut w, [_, b]) = Window::new();
    // The first clip's first second goes, and the playhead stays on the same picture.
    w.run(|e| e.seek(seconds(1.0)));
    w.keys(&["q"]);
    assert_eq!((w.spans(), w.position()), (vec![vec![(0.0, 3.0), (3.0, 4.0)]], Time::ZERO));
    w.run(|e| e.seek(seconds(2.0)));
    w.keys(&["w"]);
    assert_eq!(w.spans(), [[(0.0, 2.0), (2.0, 4.0)]]);
    // A selected clip that is not under the playhead stays as it is, with nothing to undo.
    let can = w.run(move |e| {
        e.select(vec![b]);
        e.seek(seconds(1.0));
        (e.can_trim(), e.can_split())
    });
    assert_eq!(can, (false, true));
    w.keys(&["q", "w"]);
    assert_eq!(w.spans(), [[(0.0, 2.0), (2.0, 4.0)]]);
    w.keys(&["mod+z", "mod+z"]);
    assert_eq!(w.spans(), whole());
}

#[test]
fn clips_are_dragged_and_trimmed() {
    let (mut w, [a, b]) = Window::new();
    let pull = |w: &mut Window, time: f64, by: (f32, f32)| {
        w.run(move |e| {
            let from = place(e, 0, time);
            drag(e, from, by);
        });
        w.spans()
    };
    // The end of the first clip, a second to the left: the second follows.
    assert_eq!(pull(&mut w, 3.97, (-97.0, 0.0)), [[(0.0, 3.0), (3.0, 4.0)]]);
    // The second clip to the front.
    pull(&mut w, 5.0, (-280.0, 0.0));
    assert_eq!(w.run(|e| e.project().tracks[0].clips.iter().map(|c| c.id).collect::<Vec<_>>()), [b, a]);
    // Above the tracks: a track of its own, next to the playhead it catches on.
    assert_eq!(pull(&mut w, 5.0, (-396.0, -32.0)), [vec![(0.0, 3.0)], vec![(0.0, 4.0)]]);
    // Each drag is one step.
    w.keys(&["mod+z", "mod+z", "mod+z"]);
    assert_eq!(w.spans(), whole());
    // A press that hardly moves only selects.
    pull(&mut w, 5.0, (2.0, 1.0));
    assert_eq!(w.run(|e| (e.selection.clone(), e.history.can_redo())), (vec![b], true));
    // With the real pointer: the tracks' middle is on nothing, so the drag takes the playhead along.
    let before = w.position();
    w.app.drag("id:tracks", point(px(-80.0), px(0.0)), Default::default()).unwrap();
    assert_ne!(w.position(), before);
}

#[test]
fn what_a_drag_cuts_off_stays_until_it_ends() {
    let (mut w, _) = Window::new();
    w.run(|e| e.timeline.snapping = false);
    // The start of the second clip and the end of the first, both a second inwards.
    for (grab, by, after) in [(4.03, 100.0f32, vec![vec![(0.0, 4.0), (4.0, 2.97)]]), (3.97, -100.0, vec![vec![(0.0, 2.97), (2.97, 4.0)]])] {
        let held = w.run(move |e| {
            let from = place(e, 0, grab);
            hold(e, from, (by, 0.0));
            spans(e)
        });
        assert_eq!(held, whole());
        w.run(VideoEditor::timeline_up);
        assert_eq!(w.spans(), after);
        // It is one step, and none when the end came back.
        w.keys(&["mod+z"]);
        assert_eq!(w.spans(), whole());
        w.run(move |e| {
            let (from, cut) = (place(e, 0, grab), place(e, 0, 4.0));
            hold(e, from, (by, 0.0));
            e.timeline_drag(cut);
            e.timeline_up();
        });
        assert_eq!((w.spans(), w.run(|e| e.history.can_redo())), (whole(), true));
    }
}

#[test]
fn thumbnails_go_with_their_file() {
    let (mut w, _) = Window::new();
    let picture = |index| {
        let image = sharex_video_editor::compositor::Image { width: 1, height: 1, bgra: vec![0, 0, 0, 255] };
        crate::editor::Event::Preview(Preview::Picture { path: "a.mp4".into(), step: seconds(1.0), index, image })
    };
    w.run(move |e| {
        for new in [picture(0), picture(3), picture(3), crate::editor::Event::Preview(Preview::Levels { path: "a.mp4".into(), levels: Arc::new(vec![1]) })] {
            e.take(new);
        }
        assert_eq!((e.strips.len(), e.levels.len(), e.strips[Path::new("a.mp4")].pictures.len()), (1, 1, 4));
        let id = e.project().media[0].id;
        e.edit(|p| p.remove_media(id));
        assert!(e.strips.is_empty() && e.levels.is_empty());
        // One that was still being made.
        e.take(picture(1));
        assert!(e.strips.is_empty());
        e.undo();
        e.take(picture(1));
        assert_eq!(e.strips.len(), 1, "it is asked for again");
    });
}

#[test]
fn an_import_stays_with_the_project_it_was_for() {
    let (mut w, _) = Window::new();
    let file = sharex_test_support::temp_path("import.png");
    image::RgbaImage::new(4, 4).save(&file).unwrap();
    let mut import = |replace: bool| {
        let given = file.clone();
        w.run(move |e| {
            e.import(vec![given.to_path_buf()], true);
            if replace {
                e.replace_project(Project::default(), None);
            }
        });
        w.until(|e| !e.is_importing());
        w.run(|e| e.project().media.len())
    };
    assert_eq!(import(false), 3);
    assert_eq!(import(true), 0, "another project was opened meanwhile");
    assert_eq!(import(false), 1);
}

#[test]
fn dropped_files_are_imported() {
    let mut w = Window::empty();
    let file = sharex_test_support::temp_path("drop it.png");
    image::RgbaImage::new(4, 4).save(&file).unwrap();
    w.app.drop_files("id:video-editor", vec![format!("file:///{}", file.display().to_string().replace('\\', "/").trim_start_matches('/')).replace(' ', "%20")]).unwrap();
    w.until(|e| !e.project().media.is_empty());
    assert_eq!(w.spans()[0].len(), 1);
    // Its pictures come from other threads, and each builds the panels again: a press on a button being replaced is lost.
    w.until(|e| e.first_picture(&e.project().media[0].path).is_some() && (e.picture.is_some() || e.player.error().is_some()));
    // The shelf has it now, with a button that puts it on the timeline again.
    w.press(&format!("role:button[{}]", tr(v::AddToTimeline)));
    assert_eq!(w.spans()[0].len(), 2);
}

#[test]
fn a_mute_keeps_the_volume() {
    let mut e = VideoEditor::new(VideoEditorServices::default());
    e.set_volume(0.3, false);
    e.toggle_mute();
    assert_eq!(e.volume(), 0.0);
    e.toggle_mute();
    assert_eq!(e.volume(), 0.3);
    // Turned down to nothing, there is no other to go back to.
    e.set_volume(0.0, false);
    e.toggle_mute();
    assert_eq!(e.volume(), 1.0);
}

#[test]
fn the_speed_goes_back_and_forth() {
    let (mut w, [a, _]) = Window::new();
    w.run(move |e| {
        for speed in [1.1, 2.9, 7.3, 8.0, 5.7] {
            e.speed_to(a, speed);
        }
        assert_eq!(spans(e)[0][0], (0.0, 0.7));
        e.speed_to(a, 1.0);
        assert_eq!(spans(e), whole());
        // It is one step.
        e.speed_to(a, 2.0);
        e.finish_edit();
    });
    w.keys(&["mod+z"]);
    assert_eq!(w.spans(), whole());
}

/// A drag on the stage, from and to parts of its picture.
fn stage_drag(e: &mut VideoEditor, from: (f64, f64), to: (f64, f64)) {
    let area = e.stage.area;
    let at = |p: (f64, f64)| (p.0 * area.0, p.1 * area.1);
    let (from, to) = (at(from), at(to));
    e.stage_down(from, area);
    for i in 1..=4 {
        let part = f64::from(i) / 4.0;
        e.stage_drag((from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part), area);
    }
    e.stage_up();
}

#[test]
fn the_stage_moves_and_scales_the_selected_clip() {
    let (mut w, [a, _]) = Window::new();
    let area = w.run(|e| e.stage.area);
    assert!(area.0 > 400.0);
    let placed = move |e: &mut VideoEditor| e.project().clip(a).unwrap().placement;
    // By the real pointer, which takes the clip in the middle of the picture.
    w.app.drag("id:stage-picture", point(px((area.0 * 0.25) as f32), px(3.0)), Default::default()).unwrap();
    let p = w.run(placed);
    assert!((p.x - 0.25).abs() < 0.01 && p.y == 0.0, "{p:?}: near the middle it catches");
    // A corner, held just inside the stage, halfway to the clip's middle.
    let (inside, half) = ((3.0 / area.0, 3.0 / area.1), 0.25);
    let p = w.run(move |e| {
        stage_drag(e, (0.25 + inside.0, 1.0 - inside.1), (0.75 - half, 0.5 + half));
        placed(e)
    });
    assert!((p.scale - 0.5).abs() < 0.02, "{p:?}");
    // The handle above the clip, a quarter round.
    let p = w.run(move |e| {
        let arm = area.1 * 0.25 + 26.0;
        stage_drag(e, (0.75, 0.5 - arm / area.1), (0.75 + arm / area.0, 0.5));
        placed(e)
    });
    assert_eq!(p.rotation, 90.0);
    w.keys(&["mod+z", "mod+z", "mod+z"]);
    assert_eq!(w.run(placed), Default::default());
}

#[test]
fn the_export_opens_over_the_editor() {
    let (mut w, _) = Window::new();
    w.keys(&["mod+e"]);
    assert!(w.run(|e| e.export.is_open()));
    w.bounds("id:export-dialog");
    // The editor's keys do nothing under it.
    w.keys(&["mod+z", "s"]);
    assert_eq!(w.spans()[0].len(), 2);
    w.keys(&["escape"]);
    assert!(w.run(|e| !e.export.is_open()));
    // What was chosen for a larger canvas doesn't stay for a smaller one.
    w.run(|e| {
        let rate = FrameRate::new(25, 1);
        (e.export_settings.height, e.export_settings.rate) = (Some(480), rate);
        e.open_export();
        assert_eq!((e.export_settings.height, e.export_settings.rate), (Some(480), rate));
        e.close_export();
        e.edit(|p| (p.canvas.width, p.canvas.height, p.canvas.rate) = (640, 360, rate.unwrap()));
        e.open_export();
        assert_eq!((e.export_settings.height, e.export_settings.rate), (None, None));
    });
}

#[test]
fn unsaved_changes_are_asked_about() {
    let (mut w, _) = Window::new();
    w.keys(&["mod+n"]);
    w.bounds("id:video-editor-question");
    w.keys(&["escape"]);
    assert_eq!(w.spans(), whole());
    w.keys(&["mod+n"]);
    w.press(&format!("role:button[{}]", tr(hl::MyMessageBox_MyMessageBox_No)));
    assert!(w.run(|e| e.project().is_empty()));
}

#[test]
fn a_closed_window_keeps_nothing() {
    let (mut w, [a, _]) = Window::new();
    let late = w.run(move |e| {
        e.select(vec![a]);
        e.toggle_play();
        e.open_export();
        hold(e, place(e, 0, 1.0), (50.0, 0.0));
        let project = e.project().clone();
        let late = Event::Opened { closes: e.closes, before: project.clone(), path: "late.sxve".into(), read: Ok((*project).clone()) };
        e.close();
        late
    });
    w.press(&format!("role:button[{}]", tr(hl::MyMessageBox_MyMessageBox_No)));
    // A project that was still being read was for the window that is gone.
    w.run(|e| e.take(late));
    let left = w.run(|e| (e.project().is_empty(), e.history.is_saved(), e.selection.len(), !e.export.is_open(), e.dialog.is_none(), e.player.is_playing(), e.is_dragging_timeline()));
    assert_eq!(left, (true, true, 0, true, true, false, false));
}

#[test]
fn only_what_can_be_changed_can_be_deleted() {
    let (mut w, [a, _]) = Window::new();
    let delete = format!("role:button[{}]", tr(ph::EditorCommands_Delete));
    w.run(move |e| {
        e.edit(|p| p.tracks[0].locked = true);
        e.select(vec![a]);
    });
    assert!(!w.run(|e| e.has_editable()));
    assert!(w.app.press(&delete).is_err());
    assert_eq!(w.spans(), whole());
    w.run(|e| e.edit(|p| p.tracks[0].locked = false));
    w.press(&delete);
    assert_eq!(w.spans()[0].len(), 1);
}

/// Adds a content of the tools beside the stage, at one second.
fn add(w: &mut Window, n: usize) -> Id {
    w.run(move |e| {
        let (content, ..) = crate::properties::addable().swap_remove(n);
        let id = e.edit(|p| p.add_content(content, seconds(1.0)));
        e.select(vec![id]);
        e.seek(seconds(2.0));
        id
    })
}

#[test]
fn text_is_added_written_and_undone() {
    let (mut w, _) = Window::new();
    let id = add(&mut w, 0);
    let text = move |e: &mut VideoEditor| match &e.project().clip(id).unwrap().content {
        Content::Text(t) => t.text.clone(),
        _ => panic!("not text"),
    };
    let first = tr(v::TextPlaceholder);
    // The editor's keys are letters here.
    w.app.type_text("id:clip-text", "Hello").unwrap();
    w.keys(&["s", "n"]);
    assert!(w.run(text).contains("Hello"), "{}", w.run(text));
    assert_eq!((w.spans().concat().len(), w.run(|e| e.timeline.snapping)), (3, true), "they write, and split nothing");
    w.run(VideoEditor::undo);
    while w.run(text) != first {
        w.run(VideoEditor::undo);
    }
    assert!(w.app.screen().texts().iter().all(|t| !t.contains("Hello")), "the box follows");

    // An arrow is dragged by its tip: longer, and turned.
    let arrow = add(&mut w, 2);
    let placement = w.run(move |e| {
        let (width, height) = e.stage.area;
        // Its picture is a little longer than the arrow, for its head.
        let tip = 0.5 + height * (0.35 * 0.5 + 0.045) / width;
        stage_drag(e, (tip, 0.5), (0.5, 0.9));
        e.project().clip(arrow).unwrap().placement
    });
    assert!((placement.rotation - 60.0).abs() < 8.0 && placement.y > 0.15 && placement.x < -0.02, "{placement:?}");
}

#[test]
fn a_zoom_is_set_by_its_frame() {
    let (mut w, _) = Window::new();
    let id = w.run(|e| {
        let id = e.edit(|p| p.add_content(Content::Zoom(Zoom { amount: 2.0, ..Default::default() }), Time::ZERO));
        e.select(vec![id]);
        e.seek(seconds(1.0));
        id
    });
    let zoom = move |e: &mut VideoEditor| match e.project().clip(id).unwrap().content.clone() {
        Content::Zoom(z) => z,
        _ => panic!("not a zoom"),
    };
    let z = w.run(move |e| {
        stage_drag(e, (0.5, 0.5), (0.6, 1.4));
        zoom(e)
    });
    assert!((z.x - 0.6).abs() < 0.01 && z.y == 0.75, "{z:?}: it stays on the canvas");
    // Its corner halfway in: twice as near.
    let z = w.run(move |e| {
        stage_drag(e, (0.35, 0.5), (0.475, 0.625));
        zoom(e)
    });
    assert!((z.amount - 4.0).abs() < 0.2, "{z:?}");
    assert_eq!(w.run(|e| e.bypassed()), Some(id));
}

#[test]
fn a_click_beside_the_frame_of_a_zoom_finds_what_is_shown() {
    let (mut w, _) = Window::new();
    let region = w.run(|e| {
        let ids = e.edit(|p| {
            let region = p.add_content(Content::Region(Region { width: 0.2, height: 0.2, ..Default::default() }), Time::ZERO);
            p.clip_mut(region).unwrap().placement = Placement { x: -0.3, y: -0.3, ..Default::default() };
            [region, p.add_content(Content::Zoom(Zoom { amount: 4.0, ..Default::default() }), Time::ZERO)]
        });
        e.select(vec![ids[1]]);
        e.seek(seconds(1.5));
        ids[0]
    });
    let area = w.run(|e| e.stage.area);
    w.tap("id:stage-picture", ((area.0 * 0.2) as f32, (area.1 * 0.2) as f32));
    assert_eq!(w.run(|e| e.selection.clone()), [region]);
}

#[test]
fn a_recording_is_zoomed_in_where_it_was_clicked() {
    let (mut w, [a, _]) = Window::new();
    w.run(move |e| {
        let track = PointerTrack { drawn: false, moves: vec![(0, 0.2, 0.2), (3000, 0.8, 0.8)], clicks: vec![(2000, 0.6, 0.6)] };
        e.edit(|p| p.media[0].pointer = Some(track.into()));
        e.select(vec![a]);
        // Only the card of the pointer fits.
        e.folded.extend(["placement", "crop", "sound", "speed", "colors", "transition"]);
    });
    w.press(&format!("role:checkbox[{}]", tr(v::PlayClickSound)));
    assert!(w.run(move |e| e.project().clip(a).unwrap().pointer.click_sound));
    let zooms = |e: &mut VideoEditor| e.project().tracks.iter().filter(|t| t.kind == TrackKind::Visual).flat_map(|t| &t.clips).filter_map(|c| if let Content::Zoom(z) = c.content { Some(z.follow) } else { None }).collect::<Vec<_>>();
    let button = format!("role:button[{}]", tr(v::ZoomAtClicks));
    w.press(&button);
    assert_eq!(w.run(zooms), [true]);
    // There is nothing more to add, so the button is off.
    assert!(!w.app.screen().enabled(&button).unwrap());
    w.keys(&["mod+z"]);
    assert!(w.run(zooms).is_empty());
}

#[test]
fn every_kind_of_clip_has_its_properties() {
    let (mut w, _) = Window::new();
    for n in 0..crate::properties::addable().len() {
        let id = add(&mut w, n);
        let name = w.run(move |e| e.clip_name(e.project().clip(id).unwrap()));
        assert!(w.app.screen().layout("id:inspector").unwrap().is_some());
        assert!(w.app.screen().texts().iter().any(|t| *t == name), "{name} in {:?}", w.app.screen().texts());
    }
    assert!(w.app.screen().texts().iter().any(|t| *t == tr(ph::EditorCommands_Properties)));
}
