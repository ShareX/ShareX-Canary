//! A project of one sound that is trimmed, as the Audio editor makes. The clip lies where it is in its file, so a time of
//! the project is the same time of the file.

use crate::model::{Clip, Media, MediaKind, Project, TrackKind};
use crate::time::{FrameRate, Time};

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

    /// The project with the clip at the start: what an export of the trimmed sound writes.
    pub fn sound_alone(&self) -> Self {
        let mut project = self.clone();
        for clip in project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            clip.start = Time::ZERO;
        }
        project
    }
}
