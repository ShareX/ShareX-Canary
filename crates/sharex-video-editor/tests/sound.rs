//! One sound, trimmed, played and written to a file of its own. Needs no graphics device.

mod support;

use sharex_video_editor::edit::Edge;
use sharex_video_editor::export::{export_sound, Outcome, Quality, SoundFormat};
use sharex_video_editor::mixer::{Mixer, RATE};
use sharex_video_editor::model::{MediaKind, Project};
use sharex_video_editor::player::Player;
use sharex_video_editor::probe::probe;
use sharex_video_editor::time::Time;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{libraries, Folder, Video};

fn seconds(s: f64) -> Time {
    Time::from_seconds(s)
}

/// The two seconds of a video's sound, of which half a second to one and a half stay.
fn trimmed(folder: &Folder) -> Project {
    let source = folder.file("a.mp4");
    Video { tone: Some(440.0), ..Default::default() }.write(&source);
    let mut p = Project::of_sound(probe(&source).unwrap()).unwrap();
    let clip = p.sound_clip().unwrap().id;
    assert!(p.trim(clip, Edge::Start, seconds(0.5)) && p.trim(clip, Edge::End, seconds(1.5)));
    p
}

/// The left channel of a file, from its start.
fn heard(path: &Path, length: f64) -> Vec<f32> {
    let p = Project::of_sound(probe(path).unwrap()).unwrap();
    let mut out = vec![0.0; (length * f64::from(RATE)) as usize * 2];
    let mut mixer = Mixer::default();
    mixer.mix(&p, 0, &mut out);
    assert!(mixer.broken().is_empty());
    out.into_iter().step_by(2).collect()
}

fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |m, s| m.max(s.abs()))
}

#[test]
fn a_ringtone_has_only_the_part_that_stays() {
    if !libraries() {
        return;
    }
    let folder = Folder::new("ringtone");
    let mut p = trimmed(&folder);
    let clip = p.sound_clip().unwrap().clone();
    // The clip stays where it is in the file.
    assert_eq!((clip.start, clip.source().unwrap().offset, clip.length), (seconds(0.5), seconds(0.5), seconds(1.0)));
    assert_eq!(p.sound_alone().duration(), seconds(1.0));

    let run = AtomicBool::new(false);
    for (format, quality) in SoundFormat::ALL.into_iter().zip([Quality::Balanced, Quality::Small]) {
        let path = folder.file("out").with_extension(format.extension());
        let mut done = 0.0;
        let outcome = export_sound(&p.sound_alone(), quality, &path, &run, |d| done = d).unwrap();
        assert_eq!((outcome, done), (Outcome::Saved, 1.0));
        let media = probe(&path).unwrap();
        assert_eq!((media.kind, media.has_audio), (MediaKind::Audio, true));
        assert!((media.duration.seconds() - 1.0).abs() < 0.03, "{:?}", media.duration);
        let input = sharex_ffmpeg::Input::open(&path).unwrap();
        assert_eq!(input.best(sharex_ffmpeg::Kind::Audio).unwrap().sample_rate, 44_100);
        // The kind of MP4 Apple's players know, with the index in front.
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[4..12], b"ftypM4A ");
        let at = |name: &[u8]| bytes.windows(4).position(|w| w == name).unwrap();
        assert!(at(b"moov") < at(b"mdat"));
        let sound = heard(&path, 0.9);
        let rises = sound.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64 / 0.9;
        assert!((rises - 440.0).abs() < 8.0 && (peak(&sound) - 0.5).abs() < 0.08, "{rises} Hz at {}", peak(&sound));
    }

    // Fades follow the part that stays.
    let sound = &mut p.clip_mut(clip.id).unwrap().sound;
    (sound.fade_in, sound.fade_out) = (seconds(0.4), seconds(0.4));
    let path = folder.file("faded.m4r");
    export_sound(&p.sound_alone(), Quality::High, &path, &run, |_| ()).unwrap();
    let sound = heard(&path, 1.0);
    let part = |from: f64, to: f64| peak(&sound[(from * f64::from(RATE)) as usize..(to * f64::from(RATE)) as usize]);
    assert!(part(0.0, 0.05) < 0.12 && part(0.45, 0.55) > 0.4 && part(0.95, 1.0) < 0.12);

    // A cancelled one leaves what was there, and the file that is read is never written.
    let before = std::fs::read(&path).unwrap();
    assert_eq!(export_sound(&p.sound_alone(), Quality::Small, &path, &AtomicBool::new(true), |_| ()).unwrap(), Outcome::Cancelled);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(export_sound(&p.sound_alone(), Quality::Small, &folder.file("a.mp4"), &run, |_| ()).is_err());
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 4);
}

#[test]
fn sound_alone_plays_to_its_end() {
    if !libraries() {
        return;
    }
    let folder = Folder::new("sound-player");
    let p = trimmed(&folder);
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    let player = Player::sound_only(Arc::new(p), move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    player.set_volume(0.0);
    let wait = |what: &str, until: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !until() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what} took too long");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    player.seek(seconds(1.2));
    player.play();
    wait("playing", &|| player.position() > seconds(1.3));
    player.seek(seconds(0.5));
    wait("a jump", &|| player.position() > seconds(0.6) && player.position() < seconds(1.2));
    wait("the end", &|| !player.is_playing());
    assert_eq!((player.position(), player.error()), (seconds(1.5), None));
    assert_eq!(woken.load(Ordering::Relaxed), 1);
    player.play();
    player.pause();
    assert!(!player.is_playing());
}
