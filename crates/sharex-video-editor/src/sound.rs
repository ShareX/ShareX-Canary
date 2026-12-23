//! A project of one sound that is trimmed, as the Audio editor makes. The clip lies where it is in its file, so a time of
//! the project is the same time of the file.

use crate::model::{Clip, Media, MediaKind, Project, TrackKind};
use crate::time::{FrameRate, TICKS, Time};

/// The least that stays of a sound.
pub const SHORTEST_SOUND: Time = Time(TICKS / 10);

impl Project {
    /// The whole sound of `media`, which can be a video. Its edges move in hundredths of a second.
    pub fn of_sound(mut media: Media) -> Option<Self> {
        if !media.has_audio {
            return None;
        }
        // Its pictures are not for this project.
        media.kind = MediaKind::Audio;
        let mut project = Self::default();
        project.canvas.rate = FrameRate::new(100, 1)?;
        let track = project.add_track(TrackKind::Sound);
        let media = project.add_media(media);
        let clip = project.new_clip(media)?;
        project.insert(track, clip, Time::ZERO)?;
        Some(project)
    }

    /// The clip of [`Self::of_sound`].
    pub fn sound_clip(&self) -> Option<&Clip> {
        self.tracks.iter().rfind(|t| t.kind == TrackKind::Sound)?.clips.first()
    }

    /// Makes the clip the part of its file from `start` to `end`, both within the file. Fades longer than it become as long.
    /// Whether anything changed.
    pub fn set_sound_range(&mut self, start: Time, end: Time) -> bool {
        let Some(id) = self.sound_clip().map(|c| c.id) else { return false };
        let rate = self.canvas.rate;
        let Some(whole) = self.media.first().map(|m| rate.snap(m.duration).min(m.duration)) else { return false };
        let shortest = SHORTEST_SOUND.min(whole);
        let start = rate.snap(start).clamp(Time::ZERO, whole - shortest);
        let end = rate.snap(end).clamp(start + shortest, whole);
        let Some(clip) = self.clip_mut(id).filter(|c| (c.start, c.end()) != (start, end)) else { return false };
        (clip.start, clip.length) = (start, end - start);
        if let Some(source) = clip.source_mut() {
            source.offset = start;
        }
        clip.sound.fade_in = clip.sound.fade_in.min(clip.length);
        clip.sound.fade_out = clip.sound.fade_out.min(clip.length);
        true
    }

    /// The project with all of its file again and without fades, to listen for the part to keep.
    pub fn sound_whole(&self) -> Self {
        let mut project = self.clone();
        project.set_sound_range(Time::ZERO, Time::MAX);
        for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            (clip.sound.fade_in, clip.sound.fade_out) = (Time::ZERO, Time::ZERO);
        }
        project
    }

    /// The project with the clip at the start: what an export of the trimmed sound writes.
    pub fn sound_alone(&self) -> Self {
        let mut project = self.clone();
        for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            clip.start = Time::ZERO;
        }
        project
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Id;

    #[test]
    fn a_range_stays_within_its_file() {
        let s = Time::from_seconds;
        let media = Media { id: Id(0), path: "a.m4a".into(), kind: MediaKind::Audio, width: 0, height: 0, duration: s(60.004), rate: None, has_audio: true, pointer: None };
        assert!(Project::of_sound(Media { has_audio: false, ..media.clone() }).is_none());
        let mut p = Project::of_sound(media).unwrap();
        let range = |p: &Project| p.sound_clip().map(|c| (c.start, c.end(), c.source().unwrap().offset)).unwrap();
        let end = range(&p).1;
        assert!(p.set_sound_range(s(10.0), s(40.0)) && !p.set_sound_range(s(10.0), s(40.0)));
        assert_eq!(range(&p), (s(10.0), s(40.0), s(10.0)));
        let id = p.sound_clip().unwrap().id;
        p.clip_mut(id).unwrap().sound.fade_out = s(5.0);
        assert!(p.set_sound_range(s(59.0), Time::MAX));
        assert_eq!((range(&p).0, range(&p).1 <= end, p.sound_clip().unwrap().sound.fade_out), (s(59.0), true, p.sound_clip().unwrap().length));
        // The wrong way round it is as short as it gets.
        p.set_sound_range(s(30.0), s(20.0));
        assert_eq!(range(&p), (s(30.0), s(30.1), s(30.0)));
        p.set_sound_range(s(70.0), s(80.0));
        assert!(range(&p).1 <= end && range(&p).1 - range(&p).0 == SHORTEST_SOUND);
        let whole = p.sound_whole();
        assert_eq!((range(&whole).0, whole.sound_clip().unwrap().sound.fade_out), (Time::ZERO, Time::ZERO));
        assert!(end - range(&whole).1 < s(0.02) && whole.is_valid() && p.is_valid());
    }
}
