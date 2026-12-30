//! Finds the part of a song that makes the best ringtone: one that can be played over and over without the join being
//! heard.
//!
//! 1. The sound is read once, at a low rate and in mono. Ten times a second it is described by the notes that sound (so a
//!    melody is known again when it is played louder) and by how the low, middle and high sounds come and go (the rhythm).
//! 2. A part from `a` to `b` loops well when the seconds around `b` are like those around `a`: what comes after the end is
//!    then what the listener expects. Every start is compared with every end within the longest length.
//! 3. The parts are ranked by that likeness, by how quiet it is where they are cut, and by how strong they are: how loud,
//!    and how often the song comes back to them. A quiet intro doesn't win.
//! 4. The best ones are cut exactly. The length is set by the beats around the join, or to the sample where the sound itself
//!    repeats. Then the start and the end move together to the quietest moment near them, and to where the wave is near zero.
//!
//! Where nothing repeats, it is a good phrase between two quiet moments, with short fades.

use crate::engine::Engine;
use crate::fft::Fft;
use crate::library::Library;
use crate::measure::Measures;
use crate::model::{Project, Ringtone};
use anyhow::Result;
use sharex_media::time::Time;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How long a ringtone may be, in seconds. iPhones take up to 40, and 30 from everywhere.
pub const LIMITS: [u32; 2] = [30, 40];

/// The longest part for a limit: a second below it, as a phone may count the end of the file differently.
pub fn longest(limit: u32) -> Time {
    Time::from_seconds(f64::from(limit) - 1.0)
}

/// A part that would be a good ringtone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub from: Time,
    pub to: Time,
    /// Whether it goes over into its own start. If not, it is only a good phrase.
    pub loops: bool,
    /// How alike the sound around its start and around its end is, up to 1.
    pub join: f32,
    /// How quiet it is where it is cut, 0 to 1, by what is usual in the song.
    pub quiet: f32,
    /// How loud it is and how often the song comes back to it, 0 to 1.
    pub strength: f32,
    pub score: f32,
    pub fade_in: Time,
    pub fade_out: Time,
}

impl Part {
    pub fn length(&self) -> Time {
        self.to - self.from
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// The best first, and at most [`MOST_PARTS`].
    Parts(Vec<Part>),
    Silent,
    TooShort,
    Cancelled,
}

/// How many parts there are to choose from.
pub const MOST_PARTS: usize = 3;

/// The rate the sound is looked at with is near this.
const LOW_RATE: u32 = 11_025;
/// Descriptions a second.
const STEPS: usize = 10;
/// Levels a second.
const FINE: usize = 100;
/// Levels in a description.
const FINE_IN_STEP: usize = FINE / STEPS;
const WINDOW: usize = 4096;
/// Numbers in a description: 12 notes, and the level and the attacks of 3 ranges.
const SIZE: usize = 18;
/// How much of the sound on each side of a join is compared, in steps.
const AROUND: usize = 25;
/// The first seconds of a part, in steps.
const OPENING: usize = 50;
/// Below this likeness a part is no loop.
const CONVINCING: f32 = 0.6;
/// The shortest sound that is looked at, and the shortest loop, in seconds.
const SHORTEST: f64 = 2.0;
/// Loops from here on are as good as longer ones, in seconds.
const GOOD_LENGTH: f64 = 10.0;
/// Nothing in the sound is louder than this: it is silent (dB).
const SILENCE: f32 = -60.0;

/// Finds ringtones in all that is heard of a project, at most `most` long.
pub fn find(
    project: &Arc<Project>,
    library: &Arc<Library>,
    measures: &Arc<Measures>,
    most: Time,
    cancel: &AtomicBool,
    progress: impl FnMut(f64),
) -> Result<Found> {
    // As it is without the fades of the ringtone before.
    let mut project = (**project).clone();
    project.forget_ringtone();
    let project = Arc::new(project);
    let mut engine = Engine::new(library.clone(), measures.clone(), true);
    let frames = project.sample_at(project.heard_duration());
    find_in(
        frames,
        project.rate,
        most,
        |at, out| Ok(engine.render(&project, at, out)?),
        cancel,
        progress,
    )
}

/// Finds ringtones in a sound of `frames` samples, of which `read` gives a place as interleaved stereo.
pub fn find_in(
    frames: i64,
    rate: u32,
    most: Time,
    mut read: impl FnMut(i64, &mut [f32]) -> Result<()>,
    cancel: &AtomicBool,
    progress: impl FnMut(f64),
) -> Result<Found> {
    if (frames as f64) < SHORTEST * f64::from(rate) {
        return Ok(Found::TooShort);
    }
    let Some(song) = Song::read(frames, rate, &mut read, cancel, progress)? else {
        return Ok(Found::Cancelled);
    };
    if song.loud < SILENCE {
        return Ok(Found::Silent);
    }
    let Some(mut places) = song.places(most.seconds(), cancel) else {
        return Ok(Found::Cancelled);
    };
    places.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut parts: Vec<Part> = Vec::new();
    let mut chosen: Vec<Place> = Vec::new();
    for place in places {
        if parts.len() == MOST_PARTS {
            break;
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(Found::Cancelled);
        }
        if chosen.iter().any(|c| song.is_same(c, &place)) {
            continue;
        }
        if let Some(part) = song.cut(&place, most, &mut read)? {
            parts.push(part);
            chosen.push(place);
        }
    }
    if parts.is_empty() {
        parts.extend(song.phrase(most, &mut read)?);
    }
    Ok(if parts.is_empty() {
        Found::Silent
    } else {
        Found::Parts(parts)
    })
}

/// A part, in steps.
#[derive(Clone, Copy, Debug)]
struct Place {
    from: usize,
    length: usize,
    join: f32,
    strength: f32,
    score: f32,
}

/// What is known of a sound.
struct Song {
    rate: u32,
    frames: i64,
    /// The descriptions.
    steps: Vec<[f32; SIZE]>,
    /// The levels (dB).
    levels: Vec<f32>,
    /// How strongly the low, middle and high sounds begin at each level.
    attacks: Vec<[f32; 3]>,
    /// The level of the loud places (dB).
    loud: f32,
    /// How often the song comes back to each step, up to 1.
    returns: Vec<f32>,
}

fn decibels(square: f32) -> f32 {
    10.0 * square.max(1e-12).log10()
}

fn likeness(a: &[f32; SIZE], b: &[f32; SIZE]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn mean(values: impl ExactSizeIterator<Item = f32>) -> f32 {
    let count = values.len().max(1) as f32;
    values.sum::<f32>() / count
}

/// The value that `part` (0 to 1) of all are below.
fn share(values: &[f32], part: f64) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted
        .get(((sorted.len() as f64 * part) as usize).min(sorted.len().saturating_sub(1)))
        .copied()
        .unwrap_or_default()
}

/// One number for both channels. They don't count the same, or a sound that is reversed in one would be silent.
fn both(sample: &[f32; 2]) -> f32 {
    sample[0] * 0.6 + sample[1] * 0.4
}

impl Song {
    /// Reads all of the sound. `None` when it was cancelled.
    fn read(
        frames: i64,
        rate: u32,
        read: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(f64),
    ) -> Result<Option<Self>> {
        let every = (rate / LOW_RATE).max(1) as usize;
        let low_rate = f64::from(rate) / every as f64;
        let mut tones = Tones::new(low_rate);
        let mut ranges = Ranges::new(low_rate);
        let mut part = vec![0.0; every * 4096 * 2];
        let mut low = Vec::new();
        let mut at = 0;
        while at < frames {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let count = ((frames - at) as usize).min(part.len() / 2);
            read(at, &mut part[..count * 2])?;
            low.clear();
            low.extend(
                part[..count * 2]
                    .as_chunks::<2>()
                    .0
                    .chunks(every)
                    .map(|s| mean(s.iter().map(both))),
            );
            tones.push(&low);
            ranges.push(&low);
            at += count as i64;
            progress(at as f64 / frames as f64);
        }
        let notes = tones.finish();
        let (squares, all) = (ranges.squares, ranges.all);
        let levels: Vec<f32> = all.into_iter().map(decibels).collect();
        let loud = share(&levels, 0.9);
        // An attack is a level that goes up. What is far below the loud places is not heard as one.
        let floor = loud - 45.0;
        let logs: Vec<[f32; 3]> = squares
            .iter()
            .map(|s| s.map(|s| decibels(s).max(floor)))
            .collect();
        let attacks: Vec<[f32; 3]> = (0..logs.len())
            .map(|i| std::array::from_fn(|r| (logs[i][r] - logs[i.saturating_sub(2)][r]).max(0.0)))
            .collect();
        let count = notes.len().min(levels.len() / FINE_IN_STEP);
        // The ranges are compared with what is usual in this song.
        let raw: Vec<[f32; 6]> = (0..count)
            .map(|i| {
                let fine = i * FINE_IN_STEP..(i + 1) * FINE_IN_STEP;
                std::array::from_fn(|k| {
                    if k < 3 {
                        mean(logs[fine.clone()].iter().map(|l| l[k]))
                    } else {
                        attacks[fine.clone()]
                            .iter()
                            .map(|a| a[k - 3])
                            .fold(0.0, f32::max)
                    }
                })
            })
            .collect();
        let usual: [(f32, f32); 6] = std::array::from_fn(|k| {
            let m = mean(raw.iter().map(|r| r[k]));
            (
                m,
                mean(raw.iter().map(|r| (r[k] - m).powi(2))).sqrt().max(1.0),
            )
        });
        let steps = (0..count)
            .map(|i| {
                let heard = levels[i * FINE_IN_STEP..(i + 1) * FINE_IN_STEP]
                    .iter()
                    .any(|&l| l > floor.max(SILENCE));
                let mut d = [0.0; SIZE];
                if heard {
                    d[..12].copy_from_slice(&notes[i].map(|n| n * 0.65f32.sqrt()));
                    let r: [f32; 6] =
                        std::array::from_fn(|k| (raw[i][k] - usual[k].0) / usual[k].1);
                    let size = (r.iter().map(|v| v * v).sum::<f32>() + 0.5).sqrt();
                    (0..6).for_each(|k| d[12 + k] = r[k] / size * 0.35f32.sqrt());
                }
                d
            })
            .collect();
        let mut song = Self {
            rate,
            frames,
            steps,
            levels,
            attacks,
            loud,
            returns: Vec::new(),
        };
        let Some(returns) = song.find_returns(cancel) else {
            return Ok(None);
        };
        song.returns = returns;
        Ok(Some(song))
    }

    /// For each step, how much of the rest of the song is like what is around it.
    fn find_returns(&self, cancel: &AtomicBool) -> Option<Vec<f32>> {
        // A long recording is looked at more coarsely, as every place is compared with every other.
        let coarse = self.steps.len().div_ceil(3000).max(1);
        let steps: Vec<[f32; SIZE]> = self
            .steps
            .chunks(coarse)
            .map(|c| std::array::from_fn(|k| mean(c.iter().map(|s| s[k]))))
            .collect();
        let around = (AROUND * 2 / coarse).max(1);
        let mut sums = vec![0.0f32; steps.len()];
        for lag in (8 * STEPS / coarse).max(1)..steps.len() {
            if lag % 64 == 0 && cancel.load(Ordering::Relaxed) {
                return None;
            }
            let row: Vec<f32> = steps
                .iter()
                .zip(&steps[lag..])
                .map(|(a, b)| likeness(a, b))
                .collect();
            let mut sum = 0.0;
            for i in 0..row.len() {
                sum += row[i] - if i >= around { row[i - around] } else { 0.0 };
                if i + 1 >= around {
                    let alike = (sum / around as f32 - 0.5).max(0.0);
                    let middle = i + 1 - around / 2 - 1;
                    sums[middle] += alike;
                    sums[middle + lag] += alike;
                }
            }
        }
        let most = share(&sums, 0.95).max(0.5);
        Some(
            (0..self.steps.len())
                .map(|i| (sums[(i / coarse).min(sums.len() - 1)] / most).min(1.0))
                .collect(),
        )
    }

    /// The level around a time: of the 30 ms from just before it.
    fn level(&self, fine: usize) -> f32 {
        let (from, to) = (fine.saturating_sub(1), (fine + 2).min(self.levels.len()));
        if from >= to {
            SILENCE * 2.0
        } else {
            self.levels[from..to]
                .iter()
                .copied()
                .fold(f32::MIN, f32::max)
        }
    }

    /// How quiet a time is, 0 to 1: beside the loud places of the song, and beside what is around it.
    fn quiet(&self, fine: usize) -> f32 {
        let level = self.level(fine);
        let near = &self.levels[fine.saturating_sub(FINE).min(self.levels.len() - 1)
            ..(fine + FINE).min(self.levels.len())];
        let near = near.iter().copied().fold(f32::MIN, f32::max);
        let in_song = ((self.loud - level) / 40.0).clamp(0.0, 1.0);
        let in_place = ((near - level) / 30.0).clamp(0.0, 1.0);
        if level < SILENCE {
            1.0
        } else {
            (in_song + in_place) / 2.0
        }
    }

    /// The quietest moment of a step.
    fn quiet_step(&self, step: usize) -> f32 {
        (0..FINE_IN_STEP)
            .step_by(2)
            .map(|f| self.quiet(step * FINE_IN_STEP + f))
            .fold(0.0, f32::max)
    }

    /// The sums of what makes each step strong, to get that of a part quickly.
    fn strengths(&self) -> Vec<f32> {
        let mut sums = vec![0.0];
        for i in 0..self.steps.len() {
            let level = mean(
                self.levels[i * FINE_IN_STEP..(i + 1) * FINE_IN_STEP]
                    .iter()
                    .map(|&l| l.max(self.loud - 40.0)),
            );
            let loud = (1.0 + (level - self.loud) / 25.0).clamp(0.0, 1.0);
            sums.push(sums[i] + loud * 0.5 + self.returns[i] * 0.5);
        }
        sums
    }

    /// How strong a part is. Its first seconds count as much as all of it: they are what is heard of a ringtone.
    fn strength(&self, sums: &[f32], from: usize, length: usize) -> f32 {
        let part = |length: usize| (sums[from + length] - sums[from]) / length as f32;
        (part(length) + part(length.min(OPENING))) / 2.0
    }

    /// Every part that could loop, the best of those that are nearly the same.
    fn places(&self, most: f64, cancel: &AtomicBool) -> Option<Vec<Place>> {
        let count = self.steps.len();
        let quiet: Vec<f32> = (0..count).map(|i| self.quiet_step(i)).collect();
        let strengths = self.strengths();
        // Room for the cuts to move.
        let longest = ((most - 0.2) * STEPS as f64) as usize;
        // The best of each second of starts and each second of lengths.
        let (rows, columns) = (count / STEPS + 1, longest / STEPS + 1);
        let mut best: Vec<Option<Place>> = vec![None; rows * columns];
        for length in (SHORTEST * STEPS as f64) as usize..=longest.min(count.saturating_sub(1)) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let alike: Vec<f32> = self
                .steps
                .iter()
                .zip(&self.steps[length..])
                .map(|(a, b)| likeness(a, b))
                .collect();
            let mut sums = vec![0.0];
            alike
                .iter()
                .for_each(|a| sums.push(sums[sums.len() - 1] + a));
            // Shorter loops only win where no longer one is as good.
            let seconds = length as f64 / STEPS as f64;
            let by_length = if seconds < GOOD_LENGTH {
                0.55 + 0.35 * seconds / GOOD_LENGTH
            } else {
                0.9 + 0.1 * ((seconds - GOOD_LENGTH) / 8.0).min(1.0)
            } as f32;
            for from in 0..alike.len() {
                let (a, b) = (
                    from.saturating_sub(AROUND),
                    (from + AROUND).min(alike.len()),
                );
                // At the beginning or the end of the song there is only one side to compare.
                if b - a < AROUND {
                    continue;
                }
                let sure = 0.85 + 0.15 * (b - a) as f32 / (AROUND * 2) as f32;
                let join = (sums[b] - sums[a]) / (b - a) as f32 * sure;
                if join < CONVINCING {
                    continue;
                }
                let quiet = quiet[from].min(quiet[from + length]);
                let strength = self.strength(&strengths, from, length);
                let score = (join * 0.4 + quiet * 0.25 + strength * 0.35) * by_length;
                let cell = &mut best[from / STEPS * columns + length / STEPS];
                if cell.is_none_or(|c| c.score < score) {
                    *cell = Some(Place {
                        from,
                        length,
                        join,
                        strength,
                        score,
                    });
                }
            }
        }
        Some(best.into_iter().flatten().collect())
    }

    /// Whether two parts are not clearly different: most of one is in the other, or it is the same music at another time.
    fn is_same(&self, a: &Place, b: &Place) -> bool {
        let shared = (a.from + a.length)
            .min(b.from + b.length)
            .saturating_sub(a.from.max(b.from));
        if shared * 2 > a.length.min(b.length) {
            return true;
        }
        let length = a.length.min(b.length);
        // The start may be a little earlier or later in one of them.
        (0..=20).any(|shift| {
            let (x, y) = (a.from + shift, b.from + 10);
            let length = length.min(self.steps.len() - x.max(y).min(self.steps.len()));
            length > 0
                && mean(
                    self.steps[x..x + length]
                        .iter()
                        .zip(&self.steps[y..y + length])
                        .map(|(a, b)| likeness(a, b)),
                ) > CONVINCING
        })
    }

    /// Cuts a part exactly. `None` when it can't be within the longest length.
    fn cut(
        &self,
        place: &Place,
        most: Time,
        read: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<Option<Part>> {
        let from = place.from * FINE_IN_STEP;
        // By the beats: the attacks after and before the start against those at the end.
        let around = FINE * 3 / 2;
        let alike = |length: usize| -> f32 {
            let (mut product, mut a2, mut b2) = (0.0, 1e-6, 1e-6);
            for i in from.saturating_sub(around)
                ..(from + around).min(self.attacks.len().saturating_sub(length))
            {
                for (a, b) in self.attacks[i].iter().zip(&self.attacks[i + length]) {
                    product += a * b;
                    a2 += a * a;
                    b2 += b * b;
                }
            }
            product / f32::sqrt(a2 * b2)
        };
        let usual = place.length * FINE_IN_STEP;
        let mut length = usual;
        for near in usual - FINE_IN_STEP..=usual + FINE_IN_STEP {
            // The nearest wins where it makes no difference.
            if alike(near) - 0.002 * near.abs_diff(usual) as f32
                > alike(length) - 0.002 * length.abs_diff(usual) as f32
            {
                length = near;
            }
        }
        // To the quietest moment near, both together. In silence it is the latest: the sound begins soon after.
        let end = self.levels.len();
        let floor = (self.loud - 50.0).max(SILENCE);
        let cost = |at: usize| self.level(at).max(floor) + self.level(at + length).max(floor);
        let reach = FINE * 35 / 100;
        let mut at = from;
        for near in from.saturating_sub(reach)..=(from + reach).min(end.saturating_sub(length)) {
            let (new, old) = (cost(near), cost(at));
            if new < old - 0.5 || new <= old + 0.01 && near > at {
                at = near;
            }
        }
        let per_level = f64::from(self.rate) / FINE as f64;
        let first = (at as f64 * per_level) as i64;
        let mut samples = (length as f64 * per_level) as i64;
        let exact = self.exact_length(first, samples, read)?;
        samples = exact.unwrap_or(samples);
        let (a, b) = self.quiet_samples(first, first + samples, exact.is_some(), read)?;
        let (from, to) = (self.time(a), self.time(b));
        if b <= a || b > self.frames || to - from > most {
            return Ok(None);
        }
        let quiet = self.quiet(at).min(self.quiet(at + length));
        Ok(Some(Part {
            from,
            to,
            loops: true,
            join: place.join.min(1.0),
            quiet,
            strength: place.strength,
            score: place.score,
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
        }))
    }

    fn time(&self, sample: i64) -> Time {
        Time::from_seconds(sample as f64 / f64::from(self.rate))
    }

    /// The length to the sample, when it is the very same sound again: music made by a machine, or a copied part.
    fn exact_length(
        &self,
        from: i64,
        length: i64,
        read: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<Option<i64>> {
        let rate = i64::from(self.rate);
        let (count, reach) = (rate, rate / 25);
        let start = (from - count / 2).max(0);
        let mut mono = |at: i64, count: i64| -> Result<Vec<f32>> {
            let mut stereo = vec![0.0; count as usize * 2];
            read(at, &mut stereo)?;
            Ok(stereo.as_chunks::<2>().0.iter().map(both).collect())
        };
        if start + length < reach || start + length + count + reach > self.frames {
            return Ok(None);
        }
        let a = mono(start, count)?;
        let b = mono(start + length - reach, count + reach * 2)?;
        let alike = |shift: i64, every: usize| -> f32 {
            let b = &b[(reach + shift) as usize..];
            let (mut product, mut a2, mut b2) = (0.0f32, 1e-9f32, 1e-9f32);
            for (a, b) in a.iter().step_by(every).zip(b.iter().step_by(every)) {
                product += a * b;
                a2 += a * a;
                b2 += b * b;
            }
            product / (a2 * b2).sqrt()
        };
        // Every 4th place first, with few samples, then all near the best.
        let best = |places: &mut dyn Iterator<Item = i64>, every: usize| {
            places
                .map(|s| (s, alike(s, every)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 0.0))
        };
        let (near, _) = best(&mut (-reach..=reach).step_by(2), 7);
        let (shift, alike) = best(&mut (near - 4..=near + 4).filter(|s| s.abs() <= reach), 1);
        Ok((alike > 0.9).then_some(length + shift))
    }

    /// Moves both cuts by up to 5 ms to where the wave is nearest to zero and goes on in the same direction.
    fn quiet_samples(
        &self,
        a: i64,
        b: i64,
        together: bool,
        read: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<(i64, i64)> {
        let reach = i64::from(self.rate) / 200;
        let mut around = |at: i64| -> Result<Vec<[f32; 2]>> {
            let mut out = vec![0.0; (reach as usize * 2 + 2) * 2];
            read(at - reach - 1, &mut out)?;
            Ok(out.as_chunks::<2>().0.to_vec())
        };
        let (x, y) = (around(a)?, around(b)?);
        // At place `i` the part begins with sample `i + 1`, and the one before the end is `i`.
        let size = |s: &[f32; 2]| s[0].abs() + s[1].abs();
        let allowed = |at: i64, i: usize| (0..=self.frames).contains(&(at + i as i64 - reach));
        let places = 0..=reach as usize * 2;
        if together {
            // Where the end goes on in the start as the song itself does.
            let cost = |i: usize| size(&x[i + 1]) + size(&y[i]);
            let i = places
                .filter(|&i| allowed(a, i) && allowed(b, i))
                .min_by(|&i, &j| cost(i).total_cmp(&cost(j)))
                .unwrap_or(reach as usize);
            return Ok((a + i as i64 - reach, b + i as i64 - reach));
        }
        let rises = |s: &[[f32; 2]], i: usize| both(&s[i + 1]) >= both(&s[i]);
        let nearest = |s: &[[f32; 2]], at: i64, rising: Option<bool>| {
            let cost = |i: usize| size(&s[i]) + size(&s[i + 1]);
            places
                .clone()
                .filter(|&i| allowed(at, i) && rising.is_none_or(|r| rises(s, i) == r))
                .min_by(|&i, &j| cost(i).total_cmp(&cost(j)))
                .unwrap_or(reach as usize)
        };
        let i = nearest(&x, a, None);
        let j = nearest(&y, b, Some(rises(&x, i)));
        Ok((a + i as i64 - reach, b + j as i64 - reach))
    }

    /// A good phrase between two quiet moments, for a song in which nothing repeats.
    fn phrase(
        &self,
        most: Time,
        read: &mut impl FnMut(i64, &mut [f32]) -> Result<()>,
    ) -> Result<Option<Part>> {
        let end = self.levels.len();
        let heard = |l: &f32| *l > (self.loud - 40.0).max(SILENCE);
        let (Some(first), Some(last)) = (
            self.levels.iter().position(heard),
            self.levels.iter().rposition(heard),
        ) else {
            return Ok(None);
        };
        // The quietest moment of each second, and where the sound begins and ends.
        let (first, last) = (first.saturating_sub(5), (last + 10).min(end));
        let mut moments = vec![first, last];
        // A sound too short to be cut into phrases stays whole.
        let whole = last - first < (GOOD_LENGTH * FINE as f64) as usize
            && last - first <= (most.seconds() * FINE as f64) as usize;
        moments.extend(
            (first..last)
                .step_by(FINE)
                .filter(|_| !whole)
                .filter_map(|s| {
                    (s..(s + FINE).min(last))
                        .max_by(|&a, &b| self.quiet(a).total_cmp(&self.quiet(b)))
                }),
        );
        moments.sort_unstable();
        moments.dedup();
        let strengths = self.strengths();
        let longest = ((most.seconds() - 0.05) * FINE as f64) as usize;
        let mut best: Option<(f32, usize, usize, f32)> = None;
        for (n, &a) in moments.iter().enumerate() {
            for &b in moments[n + 1..].iter().take_while(|&&b| b - a <= longest) {
                let (i, j) = (
                    a / FINE_IN_STEP,
                    (b / FINE_IN_STEP).min(strengths.len() - 1),
                );
                if j <= i {
                    continue;
                }
                let strength = self.strength(&strengths, i, j - i);
                let score = self.quiet(a).min(self.quiet(b.min(end - 1))) * 0.35
                    + strength * 0.35
                    + (b - a) as f32 / longest.min(last - first) as f32 * 0.3;
                if best.is_none_or(|b| b.0 < score) {
                    best = Some((score, a, b, strength));
                }
            }
        }
        let Some((score, a, b, strength)) = best else {
            return Ok(None);
        };
        let per_level = f64::from(self.rate) / FINE as f64;
        let (x, y) = self.quiet_samples(
            (a as f64 * per_level) as i64,
            ((b as f64 * per_level) as i64).min(self.frames),
            false,
            read,
        )?;
        let (from, to) = (self.time(x), self.time(y));
        let length = (to - from).seconds();
        if length <= 0.0 || to - from > most {
            return Ok(None);
        }
        let quiet = self.quiet(a).min(self.quiet(b.min(end - 1)));
        let fade = |seconds: f64| Time::from_seconds(seconds.min(length / 4.0));
        Ok(Some(Part {
            from,
            to,
            loops: false,
            join: 0.0,
            quiet,
            strength,
            score,
            fade_in: fade(0.05),
            fade_out: fade(0.5),
        }))
    }
}

/// Finds the notes that sound, [`STEPS`] times a second.
struct Tones {
    fft: Fft,
    window: Vec<f32>,
    /// For each frequency of the transform, which note it is.
    notes: Vec<Option<usize>>,
    waiting: Vec<f32>,
    /// Where the next step begins in what waits, which can be between two samples.
    next: f64,
    step: f64,
    found: Vec<[f32; 12]>,
}

impl Tones {
    fn new(rate: f64) -> Self {
        let notes = (0..WINDOW / 2)
            .map(|i| {
                let hz = i as f64 * rate / WINDOW as f64;
                (80.0..2200.0)
                    .contains(&hz)
                    .then(|| (12.0 * (hz / 440.0).log2()).round().rem_euclid(12.0) as usize)
            })
            .collect();
        let window = (0..WINDOW)
            .map(|i| (0.5 - 0.5 * (i as f64 / WINDOW as f64 * std::f64::consts::TAU).cos()) as f32)
            .collect();
        // The first step is in the middle of its window.
        let step = rate / STEPS as f64;
        Self {
            fft: Fft::new(WINDOW),
            window,
            notes,
            waiting: vec![0.0; WINDOW / 2 - (step / 2.0) as usize],
            next: 0.0,
            step,
            found: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32]) {
        self.waiting.extend_from_slice(samples);
        while self.next as usize + WINDOW <= self.waiting.len() {
            let from = self.next as usize;
            let mut x: Vec<[f32; 2]> = self.waiting[from..from + WINDOW]
                .iter()
                .zip(&self.window)
                .map(|(s, w)| [s * w, 0.0])
                .collect();
            self.fft.forward(&mut x);
            let mut notes = [0.0f32; 12];
            for (v, note) in x.iter().zip(&self.notes) {
                if let Some(note) = note {
                    notes[*note] += (v[0] * v[0] + v[1] * v[1]).sqrt();
                }
            }
            // The loudest doesn't drown the others, and only what is above the average counts.
            let mut notes = notes.map(f32::sqrt);
            let usual = notes.iter().sum::<f32>() / 12.0;
            notes.iter_mut().for_each(|n| *n -= usual);
            let size = notes.iter().map(|n| n * n).sum::<f32>().sqrt();
            self.found
                .push(notes.map(|n| if size > 1e-6 { n / size } else { 0.0 }));
            self.next += self.step;
        }
        let done = (self.next as usize).min(self.waiting.len());
        self.waiting.drain(..done);
        self.next -= done as f64;
    }

    fn finish(mut self) -> Vec<[f32; 12]> {
        self.push(&[0.0; WINDOW / 2]);
        self.found
    }
}

/// Finds how loud all of the sound and its low, middle and high ranges are, [`FINE`] times a second.
struct Ranges {
    /// How much of a new sample each filter takes.
    takes: [f32; 2],
    held: [f32; 2],
    sum: [f32; 4],
    count: usize,
    /// The sample, counted from the start, that ends the level now being summed up.
    until: f64,
    at: usize,
    step: f64,
    squares: Vec<[f32; 3]>,
    all: Vec<f32>,
}

impl Ranges {
    fn new(rate: f64) -> Self {
        let take = |hz: f64| (1.0 - (-std::f64::consts::TAU * hz / rate).exp()) as f32;
        let step = rate / FINE as f64;
        Self {
            takes: [take(200.0), take(1800.0)],
            held: [0.0; 2],
            sum: [0.0; 4],
            count: 0,
            until: step,
            at: 0,
            step,
            squares: Vec::new(),
            all: Vec::new(),
        }
    }

    fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            for (held, take) in self.held.iter_mut().zip(self.takes) {
                *held += (s - *held) * take;
            }
            let [low, middle] = self.held;
            for (sum, v) in self.sum.iter_mut().zip([low, middle - low, s - middle, s]) {
                *sum += v * v;
            }
            self.count += 1;
            self.at += 1;
            if self.at as f64 >= self.until {
                let [low, middle, high, all] = self.sum.map(|sum| sum / self.count as f32);
                self.squares.push([low, middle, high]);
                self.all.push(all);
                (self.sum, self.count) = ([0.0; 4], 0);
                self.until += self.step;
            }
        }
    }
}

impl Project {
    /// Makes a found part the project's ringtone, in place of the one before, with its fades on the clips it cuts through.
    pub fn use_ringtone(&mut self, part: &Part) {
        self.forget_ringtone();
        let (from, to) = (self.snap(part.from), self.snap(part.to));
        let faded = !(part.fade_in.is_zero() && part.fade_out.is_zero());
        self.ringtone = Some(Ringtone { from, to, faded });
        if !faded {
            return;
        }
        let tracks: Vec<_> = self.tracks.iter().map(|t| t.id).collect();
        self.isolate(from, to, &tracks);
        let (fade_in, fade_out) = (self.snap(part.fade_in), self.snap(part.fade_out));
        for clip in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if clip.start == from {
                clip.fade_in = fade_in.min(clip.length - clip.fade_out);
            }
            if clip.end() == to {
                clip.fade_out = fade_out.min(clip.length - clip.fade_in);
            }
        }
    }

    /// Takes the ringtone away again, and the fades that came with it.
    pub fn forget_ringtone(&mut self) {
        let Some(Ringtone {
            from,
            to,
            faded: true,
        }) = self.ringtone.take()
        else {
            return;
        };
        for clip in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if clip.start == from {
                clip.fade_in = Time::ZERO;
            }
            if clip.end() == to {
                clip.fade_out = Time::ZERO;
            }
        }
        for time in [from, to] {
            let halves: Vec<_> = self
                .clips()
                .filter(|c| c.start == time || c.end() == time)
                .map(|c| c.id)
                .collect();
            self.join(&halves);
        }
    }
}
