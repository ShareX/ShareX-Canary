//! Finds ringtones in sound that is made here, so where it repeats and where it is quiet is known.

use sharex_audio_editor::export::{ExportSettings, Format, Outcome, Refused, export};
use sharex_audio_editor::history::History;
use sharex_audio_editor::library::{Library, probe};
use sharex_audio_editor::measure::Measures;
use sharex_audio_editor::model::Project;
use sharex_audio_editor::ringtone::{Found, LIMITS, Part, find, find_in, longest};
use sharex_audio_editor::time::Time;
use sharex_ffmpeg::{AudioSettings, Input, Kind, Output, sys};
use sharex_media::sound::{SoundReader, SoundWriter};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const RATE: u32 = 44_100;
/// How far a cut may be from where it should be, in seconds.
const CUT: f64 = 0.02;
/// How far the length of a loop may be from the true one, in seconds.
const LENGTH: f64 = 0.001;

type Sound = Vec<[f32; 2]>;

/// The same numbers in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }
}

fn samples(seconds: f64) -> usize {
    (seconds * f64::from(RATE)).round() as usize
}

/// A melody of plucked notes, which last between a quarter and a whole second. The last `gap` seconds are silent.
fn melody(seed: u64, seconds: f64, gap: f64, loud: f32) -> Sound {
    let mut numbers = Numbers(seed);
    let mut sound = vec![[0.0; 2]; samples(seconds)];
    let end = samples(seconds - gap);
    let mut at = 0;
    while at < end {
        let length = samples([0.25, 0.25, 0.5, 1.0][(numbers.next() * 4.0) as usize]).min(end - at);
        let hz = 220.0 * 2f64.powf((numbers.next() * 24.0).floor() / 12.0);
        for i in 0..length {
            let t = i as f64 / f64::from(RATE);
            let shape = (t * 200.0).min(1.0)
                * (-t * 3.0).exp()
                * ((length - i) as f64 / samples(0.01) as f64).min(1.0);
            let wave = (1..4)
                .map(|n| (t * hz * f64::from(n) * std::f64::consts::TAU).sin() / f64::from(n * n))
                .sum::<f64>();
            let s = (wave * shape * 0.5) as f32 * loud;
            sound[at + i] = [s, s];
        }
        at += length;
    }
    sound
}

fn times(sound: &Sound, times: usize) -> Sound {
    sound.repeat(times)
}

fn look(sound: &Sound, limit: u32) -> Found {
    let read = |at: i64, out: &mut [f32]| {
        for (i, o) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *o = usize::try_from(at + i as i64)
                .ok()
                .and_then(|i| sound.get(i))
                .copied()
                .unwrap_or_default();
        }
        Ok(())
    };
    let found = find_in(
        sound.len() as i64,
        RATE,
        longest(limit),
        read,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    if let Found::Parts(parts) = &found {
        assert!((1..=3).contains(&parts.len()));
        for p in parts {
            assert!(
                p.length() <= longest(limit)
                    && p.from >= Time::ZERO
                    && p.to.seconds() <= sound.len() as f64 / f64::from(RATE) + 1e-6,
                "{p:?}"
            );
        }
    }
    found
}

fn best(sound: &Sound, limit: u32) -> Part {
    match look(sound, limit) {
        Found::Parts(parts) => parts[0],
        other => panic!("{other:?}"),
    }
}

/// Whether a length is a number of whole rounds.
fn is_round(part: &Part, round: f64) -> bool {
    let rounds = (part.length().seconds() / round).round();
    rounds >= 1.0 && (part.length().seconds() - rounds * round).abs() < LENGTH
}

#[test]
fn a_loop_is_found_and_cut_in_its_pauses() {
    let (round, gap, before) = (12.0, 0.3, 5.0);
    let mut sound = melody(1, before, 0.0, 1.0);
    sound.extend(times(&melody(2, round, gap, 1.0), 5));
    for limit in LIMITS {
        let part = best(&sound, limit);
        assert!(
            part.loops && part.fade_in.is_zero() && part.fade_out.is_zero(),
            "{part:?}"
        );
        assert!(is_round(&part, round), "{part:?}");
        assert!(part.quiet > 0.95, "{part:?}");
        for cut in [part.from, part.to] {
            // From the start of the melody, which begins as a pause ends.
            let place = (cut.seconds() - before).rem_euclid(round);
            assert!(
                place >= round - gap - CUT || place <= CUT,
                "{limit}: cut at {place} of {round}: {part:?}"
            );
        }
    }
}

#[test]
fn a_short_loop_is_played_whole_times() {
    let part = best(&times(&melody(3, 4.0, 0.2, 1.0), 12), 30);
    assert!(
        part.loops && is_round(&part, 4.0) && part.length().seconds() > 10.0,
        "{part:?}"
    );
}

#[test]
fn a_loop_without_silence_is_cut_where_it_is_quietest() {
    // Held notes under the melody, that are never silent; the melody rests for a while.
    let (round, gap) = (11.0, 0.4);
    let mut sound = times(&melody(4, round, gap, 1.0), 6);
    for (i, s) in sound.iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        let held = ((t * 110.0 * std::f64::consts::TAU).sin() * 0.03) as f32;
        *s = [s[0] + held, s[1] + held];
    }
    let part = best(&sound, 30);
    assert!(part.loops && is_round(&part, round), "{part:?}");
    let place = part.from.seconds().rem_euclid(round);
    assert!(place >= round - gap - 0.1 || place <= CUT, "{part:?}");
    // No click: the wave goes on at the join about as it does everywhere.
    let (a, b) = (
        sound[samples(part.from.seconds())],
        sound[samples(part.to.seconds()) - 1],
    );
    assert!((a[0] - b[0]).abs() < 0.01, "{a:?} {b:?}");
}

#[test]
fn a_quiet_intro_does_not_win() {
    let mut sound = times(&melody(5, 10.0, 0.5, 0.03), 4);
    sound.extend(times(&melody(6, 13.0, 0.2, 1.0), 4));
    let part = best(&sound, 30);
    assert!(
        part.loops && part.from.seconds() > 39.0 && is_round(&part, 13.0),
        "{part:?}"
    );
}

#[test]
fn a_song_that_never_repeats_gives_a_phrase_with_fades() {
    let mut sound = Vec::new();
    // Phrases of 7 seconds, each other notes in another key.
    for n in 0..8 {
        sound.extend(melody(100 + n, 7.0, 0.5, 1.0));
    }
    let part = best(&sound, 30);
    assert!(
        !part.loops && !part.fade_in.is_zero() && !part.fade_out.is_zero(),
        "{part:?}"
    );
    assert!(
        part.quiet > 0.9 && part.length().seconds() > 10.0,
        "{part:?}"
    );
}

#[test]
fn stereo_counts_as_much() {
    let round = melody(7, 12.0, 0.3, 1.0);
    let sides: [fn(f32) -> [f32; 2]; 3] = [|s| [0.0, s], |s| [s, 0.0], |s| [s, -s]];
    for side in sides {
        let sound: Sound = times(&round, 4).into_iter().map(|s| side(s[0])).collect();
        let part = best(&sound, 30);
        assert!(part.loops && is_round(&part, 12.0), "{part:?}");
    }
}

#[test]
fn nothing_is_found_in_silence_or_next_to_nothing() {
    assert_eq!(look(&vec![[0.0; 2]; samples(30.0)], 30), Found::Silent);
    assert_eq!(
        look(&vec![[0.0001, -0.0001]; samples(30.0)], 30),
        Found::Silent
    );
    assert_eq!(look(&Vec::new(), 30), Found::TooShort);
    assert_eq!(look(&melody(8, 1.5, 0.0, 1.0), 30), Found::TooShort);
    for seconds in [2.0, 2.3, 3.1, 5.0, 9.9] {
        let part = best(&melody(9, seconds, 0.1, 1.0), 30);
        assert!(part.length().seconds() > 1.0, "{seconds}: {part:?}");
    }
}

#[test]
fn it_stops_when_it_is_told() {
    let cancel = AtomicBool::new(false);
    let mut blocks = 0;
    let read = |_: i64, out: &mut [f32]| {
        out.fill(0.1);
        blocks += 1;
        cancel.store(blocks == 3, Ordering::Relaxed);
        Ok(())
    };
    assert_eq!(
        find_in(
            i64::from(RATE) * 600,
            RATE,
            longest(30),
            read,
            &cancel,
            |_| {}
        )
        .unwrap(),
        Found::Cancelled
    );
    assert_eq!(blocks, 3);
}

fn write(path: &Path, sound: &Sound) {
    let mut output = Output::create(path, "wav").unwrap();
    let mut writer = SoundWriter::open(
        "pcm_f32le",
        sys::AV_SAMPLE_FMT_FLT,
        AudioSettings {
            sample_rate: RATE,
            bit_rate: 0,
            channels: 2,
            bits: 0,
        },
        &mut output,
    )
    .unwrap();
    output.begin(&[]).unwrap();
    writer.write(sound.as_flattened(), &mut output).unwrap();
    writer.finish(&mut output).unwrap();
    output.finish().unwrap();
}

fn opened(path: &Path) -> Project {
    let (source, rate) = probe(path).unwrap();
    let mut p = Project::default();
    p.set_rate(Project::usual_rate(rate));
    let source = p.add_source(source);
    let track = p.add_track(String::new());
    let clip = p.new_clip(source).unwrap();
    p.insert(track, clip, Time::ZERO);
    p
}

#[test]
fn a_ringtone_is_saved_and_reads_back() {
    match sharex_ffmpeg::init() {
        Ok(()) => {}
        // macOS has no pinned build of the libraries.
        Err(e) if e.is_missing_library() && cfg!(target_os = "macos") => return,
        Err(e) => panic!("{e}"),
    }
    let folder = sharex_test_support::temp_dir("ringtone");
    let song = folder.join("song.wav");
    write(&song, &times(&melody(10, 12.0, 0.3, 1.0), 4));
    let (library, measures) = (Arc::new(Library::new(|| {})), Arc::new(Measures::default()));
    let mut history = History::new(opened(&song));
    let Found::Parts(parts) = find(
        history.present(),
        &library,
        &measures,
        longest(30),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap() else {
        panic!()
    };
    history.edit(|p| p.use_ringtone(&parts[0]));
    let ringtone = history.present().ringtone.unwrap();
    let settings = ExportSettings {
        format: Format::M4r,
        range: Some((ringtone.from, ringtone.to)),
        ..Default::default()
    };
    let path = folder.join("song.m4r");
    let save = |path: &Path| {
        export(
            history.present(),
            &library,
            &measures,
            &settings,
            path,
            &AtomicBool::new(false),
            |_| {},
        )
    };
    assert_eq!(save(&path).unwrap(), Outcome::Saved);
    let input = Input::open(&path).unwrap();
    assert!(
        input
            .streams()
            .iter()
            .any(|s| s.kind == Kind::Audio && s.codec == "aac")
    );
    drop(input);
    let mut reader = SoundReader::open(&path, RATE, Some(2)).unwrap();
    let mut back = Vec::new();
    while reader.read(&mut back).unwrap() {}
    let length = back.len() as f64 / 2.0 / f64::from(RATE);
    // AAC is saved in blocks of 1024 samples.
    assert!(
        (length - parts[0].length().seconds()).abs() < 0.05 && length < 30.0,
        "{length}"
    );
    // What it was made of stays as it is.
    let before = std::fs::read(&song).unwrap();
    assert!(save(&song).unwrap_err().is::<Refused>());
    assert_eq!(std::fs::read(&song).unwrap(), before);
}

#[test]
fn a_part_with_fades_is_one_step_and_goes_whole() {
    let mut p = Project::default();
    let source = p.add_source(sharex_audio_editor::model::Source {
        id: sharex_audio_editor::model::Id(0),
        path: "a.wav".into(),
        duration: Time::from_seconds(60.0),
        channels: 2,
    });
    let track = p.add_track(String::new());
    let clip = p.new_clip(source).unwrap();
    p.insert(track, clip, Time::ZERO);
    let s = Time::from_seconds;
    let part = |from: f64, to: f64, fade: f64| Part {
        from: s(from),
        to: s(to),
        loops: fade == 0.0,
        join: 0.0,
        quiet: 1.0,
        strength: 1.0,
        score: 1.0,
        fade_in: s(fade),
        fade_out: s(fade),
    };
    let mut history = History::new(p.clone());
    history.edit(|p| p.use_ringtone(&part(10.0, 30.0, 0.5)));
    let clips = |p: &Project| {
        p.clips()
            .map(|c| {
                (
                    c.start.seconds(),
                    c.end().seconds(),
                    c.fade_in.seconds(),
                    c.fade_out.seconds(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        clips(history.present()),
        [
            (0.0, 10.0, 0.0, 0.0),
            (10.0, 30.0, 0.5, 0.5),
            (30.0, 60.0, 0.0, 0.0)
        ]
    );
    // Another one leaves nothing of the first behind.
    history.edit(|p| p.use_ringtone(&part(20.0, 40.0, 0.0)));
    assert_eq!(clips(history.present()), [(0.0, 60.0, 0.0, 0.0)]);
    assert!(history.undo() && history.undo() && !history.can_undo());
    assert_eq!(**history.present(), p);
    // The part can still be cut by hand.
    history.redo();
    let tracks = history
        .present()
        .tracks
        .iter()
        .map(|t| t.id)
        .collect::<Vec<_>>();
    history.edit(|p| p.keep(s(11.0), s(29.0), &tracks));
    assert_eq!(history.present().duration(), s(18.0));
}
