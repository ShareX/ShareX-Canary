//! The window without a screen: its keys, its pointer, its panel, and files that are opened and saved.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use nsh_core::geometry::{point, px, size};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, TouchAction, TouchPointer};
use sharex_l10n::{audio_editor as a, helpers as hl, image_editor as im, photo_editor as ph, tools as t, tr};
use sharex_nsh_media_ui::Editor;
use sharex_nsh_media_ui::export::Exports;
use sharex_nsh_media_ui::timeline::RULER_HEIGHT;
use sharex_nsh_media_ui::window::stroke;
use sharex_nsh_ui::ShareXTheme;
use sharex_video_editor::export::SoundFormat;
use sharex_video_editor::model::{Id, Media, MediaKind, Project};
use sharex_video_editor::probe::probe;
use sharex_video_editor::time::Time;

use crate::AudioEditorServices;
use crate::editor::{After, Ask, AudioEditor, Dialog, Event, Handle};
use crate::wave::{GRIP, PAD};
use crate::window::{KEYS, workspace};

/// Something a test does to the editor, on the thread that has it.
type Job = Box<dyn FnOnce(Handle) + Send>;

/// The jobs of the window that is starting: one starts at a time.
static STARTING: Mutex<Option<async_channel::Receiver<Job>>> = Mutex::new(None);
static ONE: Mutex<()> = Mutex::new(());

#[component]
fn Host() -> impl IntoElement {
    let h = Handle::new(ShareXTheme::new(true), AudioEditor::new(AudioEditorServices::default()), Rc::new(|| ()));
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

fn song(duration: f64) -> Project {
    let media = Media { id: Id(0), path: "song.m4a".into(), kind: MediaKind::Audio, width: 0, height: 0, duration: seconds(duration), rate: None, has_audio: true, pointer: None };
    Project::of_sound(media).unwrap()
}

fn range(e: &AudioEditor) -> (f64, f64) {
    let (start, end) = e.range();
    let round = |t: Time| (t.seconds() * 100.0).round() / 100.0;
    (round(start), round(end))
}

impl Window {
    /// An editor with nothing open.
    fn empty() -> Self {
        let (jobs, given) = async_channel::unbounded();
        let one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *STARTING.lock().unwrap() = Some(given);
        let mut config = EngineConfig::new(nsh_testing::windowed_root::<Host>());
        config.viewport = size(px(1060.0), px(620.0));
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = Headless::start(config).unwrap();
        app.settle();
        assert!(STARTING.lock().unwrap().is_none(), "the window is there");
        drop(one);
        Self { app, jobs }
    }

    /// An editor with a song of 60 s. The file doesn't exist: the window works without its sound.
    fn new() -> Self {
        let mut w = Self::empty();
        w.run(|e| e.show(song(60.0).into()));
        w
    }

    fn run<R: Send + 'static>(&mut self, f: impl FnOnce(&mut AudioEditor) -> R + Send + 'static) -> R {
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

    fn until(&mut self, f: impl Fn(&mut AudioEditor) -> bool + Copy + Send + 'static) {
        let start = Instant::now();
        while !self.run(f) {
            assert!(start.elapsed() < PATIENCE, "it never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn keys(&mut self, keys: &[&str]) {
        self.app.press_keys(keys).unwrap();
        self.app.settle();
    }

    fn press(&mut self, name: &str) {
        self.app.press(&format!("role:button[{name}]")).unwrap_or_else(|e| panic!("{e}"));
        self.app.settle();
    }

    /// Where `time` is on the waveform.
    fn x(&mut self, time: f64) -> f32 {
        self.run(move |e| PAD + e.wave.view.x(seconds(time)))
    }

    /// A drag on the waveform.
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.run(move |e| {
            e.wave_down(from);
            for i in 1..=4u8 {
                let part = f32::from(i) / 4.0;
                e.wave_drag((from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part));
            }
            e.wave_up();
        });
    }

    fn range(&mut self) -> (f64, f64) {
        self.run(|e| range(e))
    }

    fn position(&mut self) -> f64 {
        self.run(|e| (e.player.position().seconds() * 100.0).round() / 100.0)
    }

    fn shows(&self, text: &str) -> bool {
        self.app.screen().texts().iter().any(|t| t.contains(text))
    }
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
fn the_app_and_the_engine_know_the_same_sounds() {
    assert_eq!(sharex_core::files::AUDIO_EXTENSIONS, sharex_video_editor::probe::AUDIO_EXTENSIONS);
    assert!(crate::opens(Path::new("a.M4A")) && crate::opens(Path::new("a.mp4")) && !crate::opens(Path::new("a.png")));
}

#[test]
fn nothing_is_open_at_first() {
    let mut w = Window::empty();
    assert!(w.shows(tr(a::Empty)) && w.app.screen().layout("id:audio-panel").unwrap().is_none());
    let bounds = w.app.screen().layout("id:audio-empty").unwrap().unwrap().bounds;
    assert!((bounds.size.width.0 - 1060.0).abs() < 1.0, "empty state should span the whole window, got width={}", bounds.size.width.0);
    // None of the keys has anything to do yet.
    w.keys(&["space", "q", "w", "home", "end", "mod+s", "mod+z", "mod+0", "right"]);
    assert!(w.run(|e| e.asks.is_empty() && e.history.is_saved() && e.dialog.is_none()));
    w.run(|e| e.show(song(60.0).into()));
    assert!(!w.shows(tr(a::Empty)) && w.app.screen().layout("id:audio-panel").unwrap().is_some() && w.shows(tr(a::PartToKeep)));
}

#[test]
fn the_keys_choose_the_part() {
    let mut w = Window::new();
    assert_eq!(w.range(), (0.0, 60.0));
    w.run(|e| e.seek(seconds(10.0)));
    w.keys(&["q"]);
    w.run(|e| e.seek(seconds(30.0)));
    w.keys(&["w"]);
    assert_eq!((w.range(), w.position()), ((10.0, 30.0), 10.0), "Space plays the part next");
    w.keys(&["right", "shift+right", "left"]);
    assert_eq!(w.position(), 11.0);
    w.keys(&["end"]);
    assert_eq!(w.position(), 30.0);
    // After the end: from there on.
    w.run(|e| e.seek(seconds(40.0)));
    w.keys(&["q"]);
    assert_eq!(w.range(), (40.0, 60.0));
    // Before the start: until there.
    w.run(|e| e.seek(seconds(20.0)));
    w.keys(&["w"]);
    assert_eq!((w.range(), w.position()), ((0.0, 20.0), 0.0));
    w.keys(&["mod+z", "mod+z"]);
    assert_eq!(w.range(), (10.0, 30.0));
    w.keys(&["mod+shift+z"]);
    assert_eq!(w.range(), (40.0, 60.0));
    w.keys(&["mod+z", "mod+z", "mod+z"]);
    assert!(w.run(|e| e.history.is_saved()) && w.range() == (0.0, 60.0));
}

#[test]
fn the_pointer_trims_moves_and_seeks() {
    let mut w = Window::new();
    let middle = RULER_HEIGHT + GRIP + 100.0;
    let bar = RULER_HEIGHT + GRIP / 2.0;
    // All of the file is shown, with its handles beside it.
    let (from, to) = (w.x(0.0), w.x(60.0));
    assert!((from - PAD).abs() < 0.1 && w.run(move |e| (e.wave.size.0 - PAD - to).abs() < 0.1 && to > 500.0));
    let (ten, thirty) = (w.x(10.0), w.x(30.0));
    w.drag((from - 5.0, middle), (ten - 5.0, middle));
    assert_eq!((w.range(), w.position()), ((10.0, 60.0), 10.0));
    w.drag((to + 5.0, middle), (thirty + 5.0, middle));
    assert_eq!(w.range(), (10.0, 30.0));
    // The bar over the part moves it, and stops where the file does.
    let twenty = w.x(20.0);
    w.drag((twenty, bar), (twenty + (thirty - ten), bar));
    assert_eq!((w.range(), w.position()), ((30.0, 50.0), 30.0));
    let forty = w.x(40.0);
    w.drag((forty, bar), (forty + 5000.0, bar));
    assert_eq!(w.range(), (40.0, 60.0));
    // Each drag is one step.
    w.keys(&["mod+z", "mod+z"]);
    assert_eq!(w.range(), (10.0, 30.0));
    // An end stops at the other one.
    w.drag((ten - 5.0, middle), (5000.0, middle));
    assert_eq!(w.range(), (29.9, 30.0));
    w.keys(&["mod+z"]);
    // Elsewhere, in the part too, it is the playhead that moves. This one goes through the window.
    let x = w.x(45.0);
    let down = TouchAction::Down { target: "id:wave".into(), position: Some(point(px(x), px(middle))) };
    w.app.touch(&[TouchPointer::new(1, vec![down, TouchAction::Up])]).unwrap();
    w.app.settle();
    assert!((w.position() - 45.0).abs() < 0.1);
    w.drag((twenty, middle), (twenty + 1.0, middle));
    assert!((w.position() - 20.0).abs() < 0.2 && w.range() == (10.0, 30.0));
}

#[test]
fn the_view_zooms_and_stays_on_the_sound() {
    let mut w = Window::new();
    let far = w.run(|e| e.wave.view.zoom);
    w.keys(&["mod+-"]);
    assert_eq!(w.run(|e| e.wave.view.zoom), far, "no further than all of it");
    w.run(|e| {
        for _ in 0..40 {
            e.wheel(300.0, (0.0, 1.0), true);
        }
    });
    assert_eq!(w.run(|e| e.wave.view.zoom), crate::wave::CLOSEST);
    w.run(|e| e.wheel(300.0, (0.0, 1e6), false));
    assert_eq!(w.run(|e| e.wave.view.scroll), 0.0);
    w.run(|e| e.wheel(300.0, (0.0, -1e6), false));
    let left = w.run(|e| e.wave.view.time(e.wave.width()).seconds());
    assert!((left - 60.0).abs() < 0.01, "{left}");
    w.keys(&["mod+0"]);
    assert_eq!(w.run(|e| (e.wave.view.zoom, e.wave.view.scroll)), (far, 0.0));
}

#[test]
fn the_panel_shortens_to_a_ringtone() {
    let mut w = Window::new();
    let long = tr(a::RingtoneTooLong).replace("{0}", "30");
    let shorten = tr(a::ShortenTo).replace("{0}", "29");
    assert!(w.shows(&long) && !w.shows(tr(a::RingtoneFits)) && w.shows(&shorten));
    w.run(|e| e.set_start(seconds(5.0)));
    w.press(&shorten);
    assert_eq!(w.range(), (5.0, 34.0));
    assert!(!w.shows(&long) && w.shows(tr(a::RingtoneFits)) && w.shows("00:29.00") && !w.shows(&shorten));
    w.run(|e| e.set_range(Time::ZERO, Time::MAX));
    assert!(w.shows(&shorten));
    w.run(|e| e.format = SoundFormat::M4a);
    assert!(!w.shows(&long) && !w.shows(tr(a::RingtoneFits)) && !w.shows(&shorten), "an audio file may be as long as it likes");
}

#[test]
fn times_can_be_typed() {
    let mut w = Window::new();
    let write = |w: &mut Window, id: &str, text: &str| {
        w.app.type_text(&format!("id:{id}"), text).unwrap();
        w.app.settle();
    };
    write(&mut w, "start", "12,5");
    assert_eq!(w.range(), (0.0, 60.0), "not before it is done");
    w.keys(&["enter"]);
    assert_eq!(w.range(), (12.5, 60.0));
    write(&mut w, "end", "0:20");
    w.keys(&["enter"]);
    assert_eq!(w.range(), (12.5, 20.0));
    write(&mut w, "end", "soon");
    w.keys(&["enter"]);
    assert_eq!(w.range(), (12.5, 20.0));
    // The letters are the window's again.
    w.run(|e| e.seek(seconds(15.0)));
    w.keys(&["q"]);
    assert_eq!(w.range(), (15.0, 20.0));
}

#[test]
fn changes_are_asked_about_before_they_go() {
    let mut w = Window::new();
    w.run(|e| e.set_start(seconds(5.0)));
    w.run(|e| e.close());
    assert!(w.run(|e| matches!(e.dialog, Some(Dialog::SaveChanges { .. })) && e.closes() == 0));
    // Its keys are not the editor's.
    w.keys(&["w"]);
    assert_eq!(w.range(), (5.0, 60.0));
    w.keys(&["escape"]);
    assert!(w.run(|e| e.dialog.is_none() && e.has_sound()));
    w.run(|e| e.close());
    w.press(tr(hl::MyMessageBox_MyMessageBox_No));
    assert!(w.run(|e| e.closes() == 1 && !e.has_sound() && e.history.is_saved()));
}

/// A tone of `length` seconds, louder in its second half.
fn write_wav(path: &Path, length: u32) {
    const RATE: u32 = 8000;
    let samples = (0..RATE * length).flat_map(|i| {
        let loud = if i < RATE * length / 2 { 2000.0 } else { 16000.0 };
        (((f64::from(i) * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() * loud) as i16).to_le_bytes()
    });
    let data: Vec<u8> = samples.collect();
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    file.extend([RATE, RATE * 2].iter().flat_map(|v| v.to_le_bytes()));
    file.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    file.extend(b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    std::fs::write(path, file).unwrap();
}

#[test]
fn a_file_is_opened_trimmed_and_saved() {
    let folder: PathBuf = sharex_test_support::temp_dir("audio-editor-save");
    let source = folder.join("song.wav");
    write_wav(&source, 40);
    if probe(&source).is_err() && cfg!(target_os = "macos") {
        // A Mac has no FFmpeg libraries of its own.
        return;
    }
    std::fs::write(folder.join("song.m4r"), "something else").unwrap();
    std::fs::write(folder.join("notes.wav"), "no sound").unwrap();
    let mut w = Window::empty();
    let opened = source.clone();
    w.run(move |e| e.open_files(vec!["picture.png".into(), opened]));
    w.until(|e| e.has_sound());
    assert_eq!(w.range(), (0.0, 40.0));
    assert!(w.shows("song.wav") && !w.shows("*song.wav"));
    // The second half is the louder one.
    w.until(|e| e.levels.as_ref().is_some_and(|l| l.len() > 1900));
    assert!(w.run(|e| e.levels.as_ref().is_some_and(|l| l[1500] > l[500])));

    w.run(|e| e.set_range(seconds(10.0), seconds(30.0)));
    assert!(w.shows("*song.wav"));
    // What is not a sound changes nothing.
    let bad = folder.join("notes.wav");
    w.run(move |e| e.answer(Ask::Sound { folder: None }, vec![bad]));
    w.press(tr(hl::MyMessageBox_MyMessageBox_No));
    w.until(|e| matches!(e.dialog, Some(Dialog::Error(_))));
    w.keys(&["escape"]);
    assert_eq!(w.range(), (10.0, 30.0));

    // Another file has the name; the dialog would ask about one that is given to it, but not about the ending it lacks.
    let ask = w.run(|e| {
        e.save_as();
        e.asks.pop_front()
    });
    let Some(Ask::Save { name, folder: beside, format, .. }) = &ask else { panic!("no file dialog") };
    assert_eq!((name.as_str(), beside, *format), ("song (2).m4r", &folder, SoundFormat::M4r));
    let chosen = folder.join("song");
    w.run(move |e| e.answer(ask.unwrap(), vec![chosen]));
    w.until(|e| !e.export().is_running());
    let saved = folder.join("song (2).m4r");
    let media = probe(&saved).unwrap();
    assert!((media.duration.seconds() - 20.0).abs() < 0.1 && media.has_audio, "{media:?}");
    assert_eq!(std::fs::read_to_string(folder.join("song.m4r")).unwrap(), "something else");
    assert!(w.run(|e| e.history.is_saved()) && w.shows("song (2).m4r") && !w.shows("*song.wav"));
    w.press(tr(ph::ToolbarCustomizeDialog_Done));

    // Closing saves first when that is the answer.
    w.run(|e| e.set_start(seconds(20.0)));
    w.run(|e| e.close());
    w.press(tr(hl::MyMessageBox_MyMessageBox_Yes));
    let last = folder.join("last.m4r");
    let chosen = last.clone();
    // The window has no file dialog here, so dismiss its headless error and give the answer from the test.
    w.run(move |e| {
        e.dialog = None;
        let ask = Ask::Save { opened: e.opened(), folder: PathBuf::new(), name: String::new(), format: SoundFormat::M4r, then: After::Close };
        e.answer(ask, vec![chosen]);
    });
    w.until(|e| e.closes() == 1);
    assert!((probe(&last).unwrap().duration.seconds() - 10.0).abs() < 0.1);
    assert!(w.run(|e| !e.has_sound() && !e.export().is_open()));
}

#[test]
fn space_plays_the_part_from_its_start() {
    let mut w = Window::new();
    w.run(|e| {
        e.set_range(seconds(10.0), seconds(50.0));
        e.seek(seconds(50.0));
    });
    w.keys(&["space"]);
    w.until(|e| e.player.is_playing());
    assert!((10.0..49.0).contains(&w.position()));
    // Moving on in the file goes past the part.
    w.run(|e| e.seek(seconds(55.0)));
    assert!(w.position() >= 55.0);
    w.press(tr(t::AnimatedGifTrimmer_Pause));
    assert!(w.run(|e| !e.player.is_playing()));
    assert!(w.shows(tr(im::AnnotationToolbar_SaveasEllipsis)));
}

fn named_song(name: &str, duration: f64) -> Media {
    Media { id: Id(0), path: name.into(), kind: MediaKind::Audio, width: 0, height: 0, duration: seconds(duration), rate: None, has_audio: true, pointer: None }
}

#[test]
fn stale_save_and_blocked_opens_are_ignored() {
    let folder: PathBuf = sharex_test_support::temp_dir("audio-editor-stale");
    let mut w = Window::new();

    // Switching files while a Save dialog is open drops the old Save answer.
    let ask_folder = folder.clone();
    let stale_save = w.run(move |e| {
        let ask = Ask::Save { opened: e.opened(), folder: ask_folder, name: "old.m4r".into(), format: SoundFormat::M4r, then: After::Close };
        e.show(Project::of_sound(named_song("second.m4a", 20.0)).unwrap().into());
        ask
    });
    let out = folder.join("should-not-exist.m4r");
    let chosen = out.clone();
    w.run(move |e| e.answer(stale_save, vec![chosen]));
    assert!(!out.exists() && w.run(|e| !e.export().is_open() && e.closes() == 0 && e.name() == "second"));

    // While SaveChanges is up, external opens, Ask::Sound and late probes do not replace the sound or dialog.
    let (opened_before_prompt, before_prompt) = w.run(|e| {
        e.set_start(seconds(2.0));
        let snapshot = (e.opened(), e.project().clone());
        e.close();
        snapshot
    });
    assert!(w.run(|e| matches!(e.dialog, Some(Dialog::SaveChanges { .. }))));
    let other_path = folder.join("other.m4a");
    w.run(move |e| {
        e.open_files(vec![other_path.clone()]);
        e.answer(Ask::Sound { folder: None }, vec![other_path.clone()]);
        // Even with the current `opened`, a blocked editor ignores a late Opened event.
        e.take(Event::Opened { opened: e.opened(), before: e.project().clone(), path: other_path.clone(), read: Ok(named_song("third.m4a", 15.0)) });
        // And an earlier probe from before the close prompt is stale by `opened`.
        e.take(Event::Opened { opened: opened_before_prompt, before: before_prompt.clone(), path: other_path.clone(), read: Ok(named_song("fourth.m4a", 15.0)) });
    });
    assert!(w.run(|e| matches!(e.dialog, Some(Dialog::SaveChanges { .. })) && e.name() == "second"));

    // Cancelling the prompt still rejects the pre-prompt probe because `opened` bumped.
    w.keys(&["escape"]);
    let before = w.run(|e| e.project().clone());
    w.run(move |e| {
        e.take(Event::Opened { opened: opened_before_prompt, before, path: "late.m4a".into(), read: Ok(named_song("late.m4a", 12.0)) });
    });
    assert!(w.run(|e| e.dialog.is_none() && e.name() == "second"));
}

#[test]
fn missing_file_is_reported_and_can_fail_again_after_retry() {
    let mut w = Window::new();
    w.keys(&["space"]);
    let start = Instant::now();
    while !w.run(|e| e.is_broken()) {
        if start.elapsed() >= Duration::from_secs(2) {
            // Headless hosts without an audio output device do not run `run_sound`.
            w.run(|e| e.player.pause());
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(w.shows(sharex_l10n::tr(sharex_l10n::video_editor::MissingFile)));
    w.run(|e| {
        e.player.pause();
        e.retry_file();
    });
    assert!(!w.shows(sharex_l10n::tr(sharex_l10n::video_editor::MissingFile)));
    // Playing the still-missing file again must rebuild and show the notice a second time.
    w.keys(&["space"]);
    w.until(|e| e.is_broken());
    assert!(w.shows(sharex_l10n::tr(sharex_l10n::video_editor::MissingFile)));
    w.run(|e| e.player.pause());
}
