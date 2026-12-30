//! The window without a screen: its keys, its pointer, its panels, the ringtone, and files that are opened and saved.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use nsh_core::geometry::{point, px, size};
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, TouchAction, TouchPointer};
use sharex_audio_editor::edit::{Edge, Selection};
use sharex_audio_editor::effects::Kind;
use sharex_audio_editor::export::Format;
use sharex_audio_editor::library::Sound;
use sharex_audio_editor::model::{Id, Source};
use sharex_audio_editor::player::Player;
use sharex_audio_editor::ringtone::{Found, longest};
use sharex_audio_editor::time::Time;
use sharex_l10n::{audio_editor as a, tr};
use sharex_nsh_media_ui::Place;
use sharex_nsh_media_ui::window::stroke;
use sharex_nsh_ui::ShareXTheme;

use crate::AudioEditorServices;
use crate::editor::{Ask, AudioEditor, Dialog, Handle, add_sources};
use crate::layout;
use crate::ringtone::Note;
use crate::timeline::Drag;
use crate::window::{KEYS, workspace};

/// Something a test does to the editor, on the thread that has it.
type Job = Box<dyn FnOnce(Handle) + Send>;

/// The jobs of the window that is starting: one starts at a time.
static STARTING: Mutex<Option<async_channel::Receiver<Job>>> = Mutex::new(None);
static ONE: Mutex<()> = Mutex::new(());

#[component]
fn Host() -> impl IntoElement {
    let h = Handle::new(
        ShareXTheme::new(true),
        AudioEditor::new(AudioEditorServices::default(), Player::silent),
        Rc::new(|| ()),
    );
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

const NAME: f32 = 8.0;
const BODY: f32 = 80.0;

struct Window {
    app: Headless,
    jobs: async_channel::Sender<Job>,
}

fn s(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

impl Window {
    /// An editor with nothing open.
    fn empty() -> Self {
        let (jobs, given) = async_channel::unbounded();
        let one = ONE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *STARTING.lock().unwrap() = Some(given);
        let mut config = EngineConfig::new(nsh_testing::windowed_root::<Host>());
        config.viewport = size(px(1360.0), px(820.0));
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = Headless::start(config).unwrap();
        app.settle();
        assert!(STARTING.lock().unwrap().is_none(), "the window is there");
        drop(one);
        Self { app, jobs }
    }

    fn run<R: Send + 'static>(
        &mut self,
        f: impl FnOnce(&mut AudioEditor) -> R + Send + 'static,
    ) -> R {
        let (send, answer) = mpsc::channel();
        self.jobs
            .try_send(Box::new(move |h| {
                let result = RefCell::new(None);
                h.run(|e| *result.borrow_mut() = Some(f(e)));
                let _ = send.send(result.into_inner());
            }))
            .unwrap();
        let result = answer
            .recv_timeout(PATIENCE)
            .expect("the editor answers")
            .unwrap();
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
        self.app
            .press(&format!("role:button[{name}]"))
            .unwrap_or_else(|e| panic!("{e}"));
        self.app.settle();
    }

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

    fn shows(&self, text: &str) -> bool {
        self.app.screen().texts().iter().any(|t| t.contains(text))
    }

    /// The place at `time` on track `track`, this far down on it.
    fn at(&mut self, track: usize, time: f64, down: f32) -> Place {
        self.run(move |e| {
            (
                e.timeline.view.x(s(time)),
                layout::top(track, e.timeline.height) - e.timeline.view.scroll_y + down,
            )
        })
    }

    fn click(&mut self, at: Place, toggle: bool, shift: bool) {
        self.run(move |e| {
            e.timeline_down(at, toggle, shift);
            e.timeline_up();
        });
    }

    fn drag(&mut self, from: Place, to: Place) {
        self.run(move |e| {
            e.timeline_down(from, false, false);
            for i in 1..=4u8 {
                let part = f32::from(i) / 4.0;
                e.timeline_move((
                    from.0 + (to.0 - from.0) * part,
                    from.1 + (to.1 - from.1) * part,
                ));
            }
            e.timeline_up();
        });
    }

    /// The start and length of every track's clips, in seconds.
    fn spans(&mut self) -> Vec<Vec<(f64, f64)>> {
        let round = |t: Time| (t.seconds() * 100.0).round() / 100.0;
        self.run(move |e| {
            e.project()
                .tracks
                .iter()
                .map(|t| {
                    t.clips
                        .iter()
                        .map(|c| (round(c.start), round(c.length)))
                        .collect()
                })
                .collect()
        })
    }

    fn selected(&mut self) -> Selection {
        self.run(|e| e.selection.clone())
    }

    fn position(&mut self) -> Time {
        self.run(|e| e.player.position())
    }
}

fn source(name: &str, duration: f64) -> (Source, u32) {
    (
        Source {
            id: Id(0),
            path: name.into(),
            duration: s(duration),
            channels: 2,
        },
        48_000,
    )
}

/// An editor with two 4 s files on tracks of their own, at 100 pixels a second. The files don't exist: the window works
/// without their waveforms.
fn editor() -> (Window, [Id; 2]) {
    let mut w = Window::empty();
    let clips = w.run(|e| {
        e.edit(|p| add_sources(p, vec![source("a.wav", 4.0), source("b.wav", 4.0)], None))
    });
    w.run(|e| {
        e.timeline.fit_next = false;
        e.timeline.view.zoom = 100.0;
    });
    (w, [clips[0], clips[1]])
}

/// Whether FFmpeg's libraries are not there, as on macOS without them.
fn ffmpeg_is_missing() -> bool {
    cfg!(target_os = "macos") && sharex_ffmpeg::init().is_err()
}

/// A key that can't be listened to would end the app, on that system only.
#[test]
fn every_system_takes_the_keys() {
    use nsh_core::platform::Os;
    for (command, shift, key) in KEYS {
        for os in [Os::Linux, Os::Windows, Os::MacOs] {
            let stroke = nsh_core::keymap::Keystroke::parse_with(
                &stroke(command, shift, key),
                os == Os::MacOs,
            )
            .unwrap();
            assert_eq!(stroke.reserved(os), None, "{key}");
        }
    }
}

#[test]
fn it_knows_the_files_it_opens() {
    assert!(
        sharex_core::files::AUDIO_EXTENSIONS
            .iter()
            .all(|e| crate::opens(Path::new(&format!("a.{e}"))))
    );
    assert!(
        crate::opens(Path::new("a.M4A"))
            && crate::opens(Path::new("a.mp4"))
            && crate::opens(Path::new("a.sxae"))
            && !crate::opens(Path::new("a.png"))
    );
}

#[test]
fn a_part_is_selected_and_taken_out() {
    let (mut w, _) = editor();
    let track = w.run(move |v| v.project().tracks[0].id);
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.5, BODY));
    w.drag(from, to);
    assert_eq!(
        w.selected(),
        Selection::Range {
            from: s(1.0),
            to: s(2.5),
            tracks: vec![track]
        }
    );
    assert_eq!(w.position(), s(1.0), "it plays from there");
    w.keys(&["delete"]);
    assert_eq!(w.spans(), [vec![(0.0, 1.0), (1.0, 1.5)], vec![(0.0, 4.0)]]);
    assert!(w.selected().is_none());
    w.keys(&["mod+z"]);
    // Backwards, and over both tracks.
    let (from, to) = (w.at(1, 2.5, BODY), w.at(0, 1.0, BODY));
    w.drag(from, to);
    assert!(
        matches!(w.selected(), Selection::Range { from, to, tracks } if from == s(1.0) && to == s(2.5) && tracks.len() == 2)
    );
    w.keys(&["mod+l"]);
    assert_eq!(
        w.spans(),
        [[(0.0, 1.0), (2.5, 1.5)]; 2],
        "silence leaves the time"
    );
    w.keys(&["mod+z", "mod+t"]);
    assert_eq!(
        w.spans(),
        [[(0.0, 1.5)]; 2],
        "what was silenced is still selected, and all that is kept"
    );
}

#[test]
fn the_selected_part_can_be_changed() {
    let (mut w, _) = editor();
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.0, BODY));
    w.drag(from, to);
    // Its end, and then with Shift from anywhere.
    let farther = w.at(0, 3.0, BODY);
    w.drag(to, farther);
    assert_eq!(w.run(move |v| v.selection.range()), Some((s(1.0), s(3.0))));
    let place = w.at(0, 1.5, BODY);
    w.click(place, false, true);
    assert_eq!(w.run(move |v| v.selection.range()), Some((s(1.5), s(3.0))));
    w.keys(&["mod+t"]);
    assert_eq!(w.spans(), [vec![(1.5, 1.5)], vec![(0.0, 4.0)]]);
    w.keys(&["mod+z"]);
    // Twice on a waveform is all of its clip.
    let place = w.at(1, 2.2, BODY);
    w.click(place, false, false);
    w.click(place, false, false);
    assert_eq!(
        w.run(move |v| v.selection.range()),
        Some((Time::ZERO, s(4.0)))
    );
}

#[test]
fn a_click_selects_a_clip_and_moves_the_playhead() {
    let (mut w, [a, b]) = editor();
    let place = w.at(1, 2.2, BODY);
    w.click(place, false, false);
    assert_eq!(
        (w.selected(), w.position()),
        (Selection::Clips(vec![b]), s(2.2))
    );
    let place = w.at(0, 1.0, BODY);
    w.click(place, true, false);
    assert_eq!(
        (w.selected(), w.position()),
        (Selection::Clips(vec![b, a]), s(2.2))
    );
    let place = w.at(0, 6.0, BODY);
    w.click(place, false, false);
    assert!(w.selected().is_none());
    // The ruler only moves the playhead.
    w.keys(&["mod+a"]);
    let ruler = w.at(0, 3.0, -20.0);
    w.click(ruler, false, false);
    assert_eq!(
        (w.selected(), w.position()),
        (Selection::Clips(vec![a, b]), s(3.0))
    );
    w.keys(&["s"]);
    assert_eq!(w.spans(), [[(0.0, 3.0), (3.0, 1.0)]; 2]);
    w.keys(&["left", "home"]);
    assert_eq!(w.position(), Time::ZERO);
}

#[test]
fn clips_are_moved_trimmed_and_faded() {
    let (mut w, [a, _]) = editor();
    // By its name, near the end of the other clip, which it catches on.
    let from = w.at(0, 2.0, NAME);
    w.drag(from, (from.0 + 397.0, from.1));
    assert_eq!(w.spans(), [[(4.0, 4.0)], [(0.0, 4.0)]]);
    // To the other track, after the clip there, and below both to a new one.
    let from = w.at(0, 6.0, NAME);
    let to = w.at(1, 6.0, NAME);
    w.drag(from, to);
    assert_eq!(w.spans(), [vec![], vec![(0.0, 4.0), (4.0, 4.0)]]);
    let to = w.at(2, 2.0, NAME);
    let from = w.at(1, 6.0, NAME);
    w.drag(from, to);
    assert_eq!(w.spans(), [vec![], vec![(0.0, 4.0)], vec![(0.0, 4.0)]]);
    // Each drag is one step.
    w.keys(&["mod+z", "mod+z", "mod+z"]);
    assert_eq!(w.spans(), [[(0.0, 4.0)]; 2]);

    let from = w.at(0, 3.98, BODY);
    w.drag(from, (from.0 - 148.0, from.1));
    assert_eq!(w.spans()[0], [(0.0, 2.5)]);
    // The handle of the fade in, under the name at the start.
    let handle = w.at(0, 0.14, layout::NAME_HEIGHT + layout::HANDLE_TOP);
    let to = w.at(0, 1.0, layout::NAME_HEIGHT + layout::HANDLE_TOP);
    w.drag(handle, to);
    assert_eq!(w.run(move |v| v.project().clip(a).unwrap().fade_in), s(1.0));
    w.keys(&["mod+z"]);
    assert_eq!(
        w.run(move |v| v.project().clip(a).unwrap().fade_in),
        Time::ZERO
    );
}

#[test]
fn what_is_cut_is_pasted_at_the_playhead() {
    let (mut w, _) = editor();
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.0, BODY));
    w.drag(from, to);
    w.keys(&["mod+x"]);
    assert_eq!(w.spans()[0], [(0.0, 1.0), (1.0, 2.0)]);
    let place = w.at(1, 3.0, BODY);
    w.click(place, false, false);
    w.keys(&["mod+v"]);
    assert_eq!(w.spans()[1], [(0.0, 3.0), (3.0, 1.0), (4.0, 1.0)]);
    assert_eq!(w.selected().clips().len(), 1);
    w.keys(&["shift+delete"]);
    assert_eq!(w.spans()[1], [(0.0, 3.0), (3.0, 1.0)]);
    // In place of a range.
    let (from, to) = (w.at(1, 0.0, BODY), w.at(1, 2.0, BODY));
    w.drag((from.0 + 20.0, from.1), to);
    w.keys(&["mod+v"]);
    assert_eq!(
        w.spans()[1].iter().map(|s| s.1).sum::<f64>(),
        4.0 - 1.8 + 1.0
    );
}

#[test]
fn a_range_becomes_a_clip_and_fades() {
    let (mut w, _) = editor();
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.0, BODY));
    w.drag(from, to);
    w.run(move |v| v.fade(Edge::Start));
    assert_eq!(
        w.run(move |v| v.project().tracks[0].clips[1].fade_in),
        s(1.0)
    );
    w.keys(&["mod+z", "escape"]);
    w.drag(from, to);
    w.keys(&["s"]);
    assert_eq!(w.spans()[0], [(0.0, 1.0), (1.0, 1.0), (2.0, 2.0)]);
    let middle = w.run(move |v| v.project().tracks[0].clips[1].id);
    assert_eq!(w.selected(), Selection::Clips(vec![middle]));
    w.keys(&["mod+a", "mod+j"]);
    assert_eq!(w.spans()[0], [(0.0, 4.0)]);
}

#[test]
fn tracks_are_named_muted_and_scaled() {
    let (mut w, _) = editor();
    let track = w.run(move |v| v.project().tracks[0].id);
    assert_eq!(w.run(move |v| v.track_name(&v.project().tracks[0])), "a");
    w.run(move |v| v.rename_track(track));
    // The editor's keys are letters here.
    w.app.type_text("id:rename-track", "sm").unwrap();
    w.app.settle();
    assert_eq!(w.spans()[0].len(), 1);
    w.keys(&["enter"]);
    assert_eq!(
        w.run(move |v| (
            v.project().track(track).unwrap().name.clone(),
            v.renaming.is_none()
        )),
        ("sm".into(), true)
    );
    w.keys(&["m"]);
    assert_eq!(
        w.run(move |v| v.project().markers.len()),
        1,
        "the editor has the keys again"
    );
    let before = w.run(move |v| v.timeline.height);
    w.keys(&["alt+down"]);
    assert!(w.run(move |v| v.timeline.height) < before);
}

#[test]
fn markers_are_dragged_on_the_ruler() {
    let (mut w, _) = editor();
    w.run(move |v| v.seek(s(1.0)));
    w.keys(&["m"]);
    w.run(move |v| v.seek(s(3.0)));
    let from = w.at(0, 1.03, -14.0);
    w.run(move |v| v.timeline_down(from, false, false));
    assert!(matches!(
        w.run(move |v| v.timeline.drag.clone()),
        Some(Drag::Marker(_))
    ));
    let to = w.at(0, 2.0, -14.0);
    w.run(move |v| {
        v.timeline_move(to);
        v.timeline_up();
    });
    assert_eq!(w.run(move |v| v.project().markers[0].time), s(2.0));
    assert_eq!(w.position(), s(3.0));
}

#[test]
fn the_view_zooms_and_scrolls() {
    let (mut w, _) = editor();
    let zoom = |w: &mut Window| w.run(move |v| v.timeline.view.zoom);
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.0, BODY));
    w.drag(from, to);
    w.keys(&["z"]);
    let (start, end, width) = w.run(move |v| {
        (
            v.timeline.view.x(s(1.0)),
            v.timeline.view.x(s(2.0)),
            v.timeline.size.0,
        )
    });
    assert!(
        (start - 20.0).abs() < 1.0 && (end - width + 20.0).abs() < 1.0,
        "{start} {end} {width}"
    );
    w.keys(&["mod+0"]);
    let whole = zoom(&mut w);
    assert!(w.run(move |v| v.timeline.view.x(s(4.0))) <= width);
    w.keys(&["mod+="]);
    assert!(zoom(&mut w) > whole);
    let over = w.at(0, 1.0, BODY);
    w.run(move |v| v.timeline_wheel(over.0, false, (0.0, -3.0), false, true, false));
    assert!(w.run(move |v| v.timeline.view.scroll) > 0.0);
}

#[test]
fn space_plays_the_selected_part() {
    let (mut w, _) = editor();
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 1.2, BODY));
    w.drag(from, to);
    // The window settles only once a part that is played once is over.
    let playing = w.run(|v| {
        v.toggle_play();
        v.player.is_playing()
    });
    assert!(playing);
    w.until(|v| !v.player.is_playing());
    assert_eq!(w.position(), s(1.0));
    w.keys(&["l", "space"]);
    assert!(w.run(move |v| v.player.is_playing() && v.player.is_looping()));
    assert!(w.position() <= s(1.2));
    w.keys(&["space", "escape"]);
    assert!(!w.run(move |v| v.player.is_playing()));
}

#[test]
fn the_export_and_the_menus_open() {
    let (mut w, _) = editor();
    w.keys(&["mod+e"]);
    assert!(w.run(move |v| v.export.is_open()));
    // The editor's keys do nothing under it.
    w.keys(&["mod+z", "s"]);
    assert_eq!(w.spans(), [[(0.0, 4.0)]; 2]);
    w.keys(&["escape"]);
    assert!(w.run(move |v| !v.export.is_open()));
    for keys in ["alt+e", "alt+t", "alt+v"] {
        w.keys(&[keys]);
        assert!(!w.menu().is_empty(), "{keys}");
        w.app.close_menu().unwrap();
    }
}

#[test]
fn it_starts_with_a_way_to_begin() {
    let (mut w, _) = editor();
    w.run(move |v| {
        let tracks: Vec<Id> = v.project().tracks.iter().map(|t| t.id).collect();
        v.edit(|p| tracks.iter().for_each(|&t| p.remove_track(t)));
    });
    // Nothing breaks without tracks.
    w.drag((400.0, 200.0), (450.0, 205.0));
    w.keys(&[
        "s", "delete", "mod+v", "mod+a", "space", "mod+e", "m", "mod+0", "z",
    ]);
    assert!(w.run(move |v| v.project().is_empty() && !v.export.is_open()));
}

#[test]
fn a_recording_comes_onto_a_track_of_its_own() {
    if ffmpeg_is_missing() {
        return;
    }
    let (mut w, _) = editor();
    let path = sharex_test_support::temp_dir("audio-window-record").join("Recording 1.flac");
    let recorder = sharex_audio_editor::recorder::Recorder::test_tone(path, 2);
    w.run(move |v| {
        v.play_along = false;
        v.begin(recorder, s(1.0));
    });
    let start = std::time::Instant::now();
    while w.run(move |v| v.recording.is_some()) {
        assert!(start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (tracks, name, start) = w.run(move |v| {
        (
            v.project().tracks.len(),
            v.track_name(&v.project().tracks[2]),
            v.project().tracks[2].clips[0].start,
        )
    });
    assert_eq!((tracks, name.as_str(), start), (3, "Recording 1", s(1.0)));
    assert_eq!(w.position(), s(1.0));
}

#[test]
fn an_effect_on_a_range_makes_it_a_clip() {
    let (mut w, [a, _]) = editor();
    let (from, to) = (w.at(0, 1.0, BODY), w.at(0, 2.0, BODY));
    w.drag(from, to);
    w.run(move |v| v.add_effect(Kind::Echo, None));
    let middle = w.run(move |v| {
        let clips = &v.project().tracks[0].clips;
        assert_eq!(
            clips.iter().map(|c| c.effects.len()).collect::<Vec<_>>(),
            [0, 1, 0]
        );
        assert_eq!(
            v.open_effect,
            Some(clips[1].effects[0].id),
            "its settings are shown"
        );
        clips[1].id
    });
    assert_eq!(w.selected(), Selection::Clips(vec![middle]));
    // It is one step to undo, with the cuts.
    w.keys(&["mod+z"]);
    assert_eq!(w.spans()[0], [(0.0, 4.0)]);
    // On a clip nothing is cut, and with nothing selected it goes on the track.
    w.run(move |v| {
        v.select(Selection::Clips(vec![a]));
        v.add_effect(Kind::Reverb, None);
        v.select(Selection::None);
        v.add_effect(Kind::Compressor, None);
    });
    w.run(move |v| {
        let track = &v.project().tracks[0];
        assert_eq!(
            (
                track.clips.len(),
                track.clips[0].effects.len(),
                track.effects[0].kind
            ),
            (1, 1, Kind::Compressor)
        );
    });
}

#[test]
fn the_equalizer_is_set_by_its_curve() {
    let (mut w, _) = editor();
    w.run(move |v| v.add_effect(Kind::Equalizer, None));
    let gain = |w: &mut Window| w.run(move |v| v.project().tracks[0].effects[0].values.clone());
    let press = |w: &mut Window, times: usize| {
        let down = || TouchAction::Down {
            target: "id:equalizer".into(),
            position: Some(point(px(5.0), px(26.0))),
        };
        w.app
            .touch(&[TouchPointer::new(
                1,
                (0..times).flat_map(|_| [down(), TouchAction::Up]).collect(),
            )])
            .unwrap();
        w.app.settle();
    };
    // The first band, above the middle.
    press(&mut w, 1);
    assert_eq!(gain(&mut w)[0], 7.0);
    w.keys(&["mod+z"]);
    assert_eq!(gain(&mut w)[0], 0.0);
    w.keys(&["mod+y"]);
    std::thread::sleep(Duration::from_millis(450));
    press(&mut w, 2);
    assert_eq!(gain(&mut w)[0], 0.0, "a double click puts a band back");
}

#[test]
fn pauses_are_removed_and_noise_is_learned() {
    let (mut w, [a, _]) = editor();
    // A word of a second, two seconds of quiet, and another word.
    let sound = sharex_audio_editor::library::Sound::new(2);
    let part = |loud: f32, seconds: usize| {
        (0..seconds * 48_000).flat_map(move |i| [(i as f32 * 0.1).sin() * loud; 2])
    };
    sound
        .push(
            &part(0.5, 1)
                .chain(part(0.001, 2))
                .chain(part(0.5, 1))
                .collect::<Vec<_>>(),
        )
        .unwrap();
    sound.finish(Ok(()));
    w.run(move |v| {
        v.library
            .insert(Path::new("a.wav"), 48_000, Arc::new(sound));
        v.select(Selection::Clips(vec![a]));
    });
    w.keys(&["escape"]);
    let (from, to) = (w.at(0, 1.5, BODY), w.at(0, 2.5, BODY));
    w.drag(from, to);
    let noise = w.run(move |v| v.selected_noise()).unwrap();
    assert_eq!((noise.from, noise.to), (s(1.5), s(2.5)));
    w.keys(&["escape"]);
    w.run(move |v| {
        v.select(Selection::Clips(vec![a]));
        v.remove_silences();
    });
    let spans = w.spans();
    assert_eq!((spans[0].len(), spans[1].len()), (2, 1));
    let left: f64 = spans[0].iter().map(|s| s.1).sum();
    assert!((2.25..2.4).contains(&left), "{left}");
}

#[test]
fn a_clip_is_played_faster_and_backwards() {
    let (mut w, [a, _]) = editor();
    for speed in [1.5, 3.7, 2.0] {
        w.run(move |v| v.speed_to(a, speed));
    }
    w.run(move |v| v.finish_edit());
    assert_eq!(w.spans()[0], [(0.0, 2.0)]);
    w.run(move |v| {
        v.select(Selection::Clips(vec![a]));
        v.reverse();
    });
    assert!(w.run(move |v| v.project().clip(a).unwrap().reversed));
    w.keys(&["mod+z", "mod+z"]);
    assert_eq!(w.spans()[0], [(0.0, 4.0)]);
}

#[test]
fn the_buttons_open_menus() {
    let (mut w, _) = editor();
    let effects = format!("role:button[{}] >> nth=0", tr(a::AddEffect));
    for button in [effects, format!("role:button[{}]", tr(a::WhatToRecord))] {
        w.app.press(&button).unwrap();
        w.app.settle();
        assert!(!w.menu().is_empty(), "{button}");
        w.app.close_menu().unwrap();
    }
}

/// Exporting and recording go on with what is selected, whatever a search that began before finds.
#[test]
fn a_search_ends_when_an_export_or_a_recording_begins() {
    let mut w = with_tune();
    w.run(|e| {
        let tracks = e.project().tracks.iter().map(|t| t.id).collect();
        e.select(Selection::Range {
            from: s(1.0),
            to: s(2.0),
            tracks,
        });
        e.find_ringtone();
        e.open_export();
        assert!(e.export.is_open() && !e.ringtone.is_running());
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        w.run(|e| (e.selection.range(), e.project().ringtone.is_some())),
        (Some((s(1.0), s(2.0))), false)
    );
    let path = sharex_test_support::temp_dir("audio-window-search").join("Recording 1.flac");
    w.run(|e| {
        e.close_export();
        e.find_ringtone();
        assert!(e.ringtone.is_running());
        e.begin(
            sharex_audio_editor::recorder::Recorder::test_tone(path, 2),
            s(3.0),
        );
        assert!(!e.ringtone.is_running() && !e.can_find_ringtone());
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(w.run(|e| e.project().ringtone.is_none()));
}

/// A tune of 8 s, three times after an intro of 3 s; between its notes there is a little quiet.
fn tune() -> Sound {
    const RATE: usize = 48_000;
    let sound = Sound::new(2);
    let notes = [
        220.0, 330.0, 262.0, 392.0, 294.0, 440.0, 247.0, 349.0, 196.0, 523.0, 311.0, 415.0, 277.0,
        370.0, 233.0, 466.0,
    ];
    let samples: Vec<f32> = (0..27 * RATE)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            let (within, hz) = if t < 3.0 {
                (t % 1.5, 110.0 + (t / 1.5).floor() * 13.0)
            } else {
                (t % 0.5, notes[((t - 3.0) % 8.0 / 0.5) as usize])
            };
            let loud = (within * 60.0).min(1.0) * (-within * 5.0).exp() * 0.6;
            [((t * hz * std::f64::consts::TAU).sin() * loud) as f32; 2]
        })
        .collect();
    sound.push(&samples).unwrap();
    sound.finish(Ok(()));
    sound
}

/// An editor with the tune.
fn with_tune() -> Window {
    let mut w = Window::empty();
    w.run(|e| {
        e.library
            .insert(Path::new("tune.wav"), 48_000, Arc::new(tune()));
        e.edit(|p| add_sources(p, vec![source("tune.wav", 27.0)], None));
    });
    w
}

#[test]
fn the_best_part_is_found_selected_and_undone_in_one_step() {
    let mut w = with_tune();
    assert!(
        w.run(|e| e.selection.is_none()),
        "nothing is chosen by itself"
    );
    w.press(tr(a::RingtoneFind));
    w.until(|e| !e.ringtone.is_running());
    let (from, to) = w.run(|e| e.selection.range()).expect("a part is selected");
    let length = (to - from).seconds();
    assert!(
        to - from <= longest(30) && (length / 8.0 - (length / 8.0).round()).abs() < 0.02,
        "whole times of the tune: {length}"
    );
    assert_eq!(w.position(), from);
    assert!(w.run(|e| e.history.can_undo()
        && e.ringtone.found[0].loops
        && e.project().ringtone.is_some()));
    // It is looped so that the join is heard.
    w.press(tr(a::RingtonePlay));
    assert!(w.run(|e| e.player.is_playing() && e.player.is_looping()));
    w.run(|e| e.player.pause());
    w.keys(&["mod+z"]);
    assert!(
        w.run(|e| e.project().ringtone.is_none() && e.selection.is_none()),
        "one step takes it back"
    );
    assert_eq!(w.spans(), [[(0.0, 27.0)]]);
    w.keys(&["mod+y"]);
    assert_eq!(w.run(|e| e.selection.range()), Some((from, to)));
    // The part can still be changed by hand.
    let (a, b) = (
        w.at(0, to.seconds(), BODY),
        w.at(0, from.seconds() + 5.0, BODY),
    );
    w.drag(a, b);
    let now = w.run(|e| e.selection.range()).unwrap();
    assert!(now.0 == from && now.1 < to, "{now:?}");
}

#[test]
fn a_cancelled_search_and_one_for_another_project_change_nothing() {
    let mut w = with_tune();
    let late = w.run(|e| {
        e.find_ringtone();
        assert!(e.ringtone.is_running());
        e.cancel_ringtone();
        e.ringtone.is_running()
    });
    assert!(!late);
    // The first search answers late, while a second one runs.
    w.run(|e| {
        e.find_ringtone();
        e.found(1, Ok(Found::Silent));
        assert!(e.ringtone.is_running() && e.ringtone.note.is_none());
        // Another project stops it.
        e.new_project();
    });
    w.press(tr(sharex_l10n::helpers::MyMessageBox_MyMessageBox_No));
    std::thread::sleep(Duration::from_millis(300));
    assert!(w.run(|e| e.project().is_empty()
        && !e.ringtone.is_running()
        && e.ringtone.found.is_empty()
        && e.selection.is_none()));
    // So does closing the window.
    w.run(|e| {
        e.library
            .insert(Path::new("tune.wav"), 48_000, Arc::new(tune()));
        e.edit(|p| add_sources(p, vec![source("tune.wav", 27.0)], None));
        e.find_ringtone();
        e.answer_dialog(None);
        e.close();
    });
    w.press(tr(sharex_l10n::helpers::MyMessageBox_MyMessageBox_No));
    assert!(!w.run(|e| e.ringtone.is_running()));
}

#[test]
fn silence_and_very_short_sound_leave_the_selection() {
    for (length, loud, note) in [(20usize, 0.0f32, Note::Silent), (1, 0.5, Note::TooShort)] {
        let mut w = Window::empty();
        let sound = Sound::new(2);
        sound
            .push(
                &(0..length * 48_000)
                    .flat_map(|i| [(i as f32 * 0.05).sin() * loud; 2])
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        sound.finish(Ok(()));
        w.run(move |e| {
            e.library
                .insert(Path::new("a.wav"), 48_000, Arc::new(sound));
            let clips = e.edit(|p| add_sources(p, vec![source("a.wav", length as f64)], None));
            e.select(Selection::Clips(clips));
            e.find_ringtone();
        });
        let before = w.selected();
        w.until(|e| !e.ringtone.is_running());
        assert_eq!(
            (w.run(|e| e.ringtone.note.clone()), w.selected()),
            (Some(note), before)
        );
    }
}

#[test]
fn a_part_that_is_too_long_is_shortened_to_the_limit() {
    let mut w = Window::empty();
    w.run(|e| {
        e.edit(|p| add_sources(p, vec![source("long.wav", 60.0)], None));
        e.select_all();
        let tracks = e.project().tracks.iter().map(|t| t.id).collect();
        e.select(Selection::Range {
            from: s(2.0),
            to: s(50.0),
            tracks,
        });
    });
    assert!(w.shows(&tr(a::RingtoneTooLong).replace("{0}", "30")));
    w.press(&tr(a::ShortenTo).replace("{0}", "29"));
    assert_eq!(w.run(|e| e.selection.range()), Some((s(2.0), s(31.0))));
    assert!(w.shows(tr(a::RingtoneFits)));
    w.run(|e| {
        let tracks = e.project().tracks.iter().map(|t| t.id).collect();
        e.set_ringtone_limit(40);
        e.select(Selection::Range {
            from: s(2.0),
            to: s(50.0),
            tracks,
        });
    });
    w.press(&tr(a::ShortenTo).replace("{0}", "39"));
    assert_eq!(w.run(|e| e.selection.range()), Some((s(2.0), s(41.0))));
}

/// 16 bits, one channel, 8000 samples a second.
fn write_wav(path: &Path, samples: impl Iterator<Item = f64>) {
    let data: Vec<u8> = samples
        .flat_map(|v| ((v * 32000.0) as i16).to_le_bytes())
        .collect();
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    file.extend([8000u32, 16000].iter().flat_map(|v| v.to_le_bytes()));
    file.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    file.extend(b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    std::fs::write(path, file).unwrap();
}

#[test]
fn a_file_is_opened_and_its_ringtone_saved() {
    if ffmpeg_is_missing() {
        return;
    }
    let folder: PathBuf = sharex_test_support::temp_dir("audio-editor-ringtone");
    let path = folder.join("song.wav");
    // A tune of 6 s, four times.
    write_wav(
        &path,
        (0..24 * 8000).map(|i| {
            let t = f64::from(i) / 8000.0;
            let within = t % 0.5;
            (t * (200.0 + ((t % 6.0) / 0.5).floor() * 47.0) * std::f64::consts::TAU).sin()
                * (within * 60.0).min(1.0)
                * (-within * 6.0).exp()
                * 0.6
        }),
    );
    let original = std::fs::read(&path).unwrap();
    std::fs::write(folder.join("notes.wav"), "no sound").unwrap();
    let mut w = Window::empty();
    let opened = path.clone();
    w.run(move |e| e.open_files(vec![opened], None));
    w.until(|e| !e.project().is_empty());
    assert!(w.run(|e| e.selection.range().is_none()));
    // What is not a sound changes nothing.
    let bad = folder.join("notes.wav");
    w.run(move |e| e.import(vec![bad], None));
    w.until(|e| matches!(e.dialog, Some(Dialog::Error(_))));
    w.keys(&["escape"]);
    w.press(tr(a::RingtoneFind));
    w.until(|e| !e.ringtone.is_running());
    let (from, to) = w.run(|e| e.selection.range()).expect("a part is selected");
    w.press(tr(a::RingtoneSave));
    assert!(w.run(|e| e.export_settings.format == Format::M4r && e.export_selection));
    let ask = w.run(|e| {
        e.ask_export();
        e.asks.pop_front()
    });
    let Some(Ask::Export { extension, .. }) = &ask else {
        panic!("no file dialog")
    };
    assert_eq!(*extension, "m4r");
    let out = folder.join("ringtone.m4r");
    let chosen = out.clone();
    w.run(move |e| {
        e.dialog = None;
        e.answer(ask.unwrap(), vec![chosen]);
    });
    w.until(|e| !e.export.is_running());
    let (saved, _) = sharex_audio_editor::library::probe(&out).unwrap();
    assert!(
        (saved.duration.seconds() - (to - from).seconds()).abs() < 0.1
            && saved.duration.seconds() <= 30.0,
        "{saved:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
}
