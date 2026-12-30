//! What is under a preview: the clock, the buttons that play, and the volume of the preview.

use nsh_core::element::{Memo, View, dynamic};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{tools as t, tr, video_editor as v};
use sharex_media::time::{Time, format_time};
use sharex_nsh_ui::Rgba8Ext;
use sharex_theme::photo_editor::colors as c;

use crate::controls::{Tool, label, slider};
use crate::{Editor, Handle};

pub const TRANSPORT_HEIGHT: f32 = 36.0;

/// How loud the preview is; what is saved doesn't follow it.
#[derive(Clone, Copy, Debug)]
pub struct Loudness {
    pub volume: f32,
    pub muted: bool,
}

impl Default for Loudness {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
        }
    }
}

/// The bar: the clock, `buttons` in the middle and the volume. `length` is how long it all is.
pub fn transport<E: Editor>(
    h: Handle<E>,
    length: impl Fn(&mut E) -> Time + 'static,
    buttons: Vec<View>,
) -> View {
    let clock = h.memo(|e| format_time(e.position()));
    let length = h.memo(move |e| format_time(length(e)));
    let clock = view()
        .flex_1()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .pl(px(12.0))
        .child(
            text(move || SharedString::from(clock.get()))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c::WHITE.to_hsla()),
        )
        .child(label("/", c::TEXT_DIM))
        .child(label(move || SharedString::from(length.get()), c::TEXT_DIM));
    let mut middle = view().flex_row().items_center().gap(px(2.0));
    for button in buttons {
        middle = middle.child(button);
    }
    view()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .h(px(TRANSPORT_HEIGHT))
        .bg(c::CHROME.to_hsla())
        .child(clock)
        .child(middle)
        .child(volume(h))
}

/// Plays and pauses.
pub fn play_button<E: Editor>(
    h: Handle<E>,
    enabled: impl Fn(&mut E) -> bool + Clone + 'static,
) -> View {
    let playing: Memo<bool> = h.memo(|e| e.is_playing());
    view().child(dynamic(move || {
        let (key, tip) = if playing.get() {
            (i::PAUSE, tr(t::AnimatedGifTrimmer_Pause))
        } else {
            (i::PLAY, tr(t::AnimatedGifTrimmer_Play))
        };
        Tool::new(key, tip)
            .size(36.0, 28.0, 20.0)
            .build(h, enabled.clone(), E::toggle_play)
    }))
}

fn volume<E: Editor>(h: Handle<E>) -> View {
    let volume = h.memo(E::volume);
    let muted = h.memo(|e| e.volume() <= 0.0);
    view()
        .flex_1()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(6.0))
        .pr(px(12.0))
        .child(dynamic(move || {
            let (key, tip) = if muted.get() {
                (i::MUTE, tr(t::VideoPlayer_Unmute))
            } else {
                (i::VOLUME, tr(t::VideoPlayer_Mute))
            };
            Tool::new(key, tip).build(h, |_| true, E::toggle_mute)
        }))
        .child(view().w(px(84.0)).child(slider(
            h,
            tr(v::PreviewVolume),
            (0.0, 1.0),
            0.01,
            move || f64::from(volume.get()),
            |e, v| e.set_volume(v as f32, false),
            |_| (),
        )))
}
