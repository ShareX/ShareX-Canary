//! The Channels, Paths, Navigator and Info panels. (Owner: panels.)

use crate::gfx::RenderImage;

/// The Channels and Navigator panels' pictures of a document.
#[derive(Default)]
pub struct PanelThumbs {
    images: Vec<RenderImage>,
}

impl PanelThumbs {
    pub fn take_all(&mut self) -> Vec<RenderImage> {
        std::mem::take(&mut self.images)
    }
}

use sharex_photo_editor::{ResampleMethod, items::ChannelView, transforms};
use tiny_skia::Pixmap;
pub fn channel_thumbnail(source: &Pixmap, view: ChannelView) -> Pixmap {
    let mut out = source.clone();
    for px in out.data_mut().chunks_exact_mut(4) {
        let v = match view {
            ChannelView::Composite => {
                px[3] = 0xFF;
                continue;
            }
            ChannelView::Red => px[0],
            ChannelView::Green => px[1],
            ChannelView::Blue => px[2],
        };
        px.copy_from_slice(&[v, v, v, 0xFF]);
    }
    out
}

/// The composite scaled down to fit `max_w` by `max_h` (`ImageOps.Resize`, bilinear), as the Channels panel (30 by 30)
/// and the Navigator (240 by 170) make it.
pub fn small_composite(composite: &Pixmap, max_w: f32, max_h: f32) -> Pixmap {
    let (w, h) = (composite.width() as f32, composite.height() as f32);
    let (tw, th) = if max_w == max_h {
        // The Channels panel's `30f * W / Max(W, H)`, which keeps the long side whole where `W * (30 / W)` can fall a
        // hair short of it.
        let long = w.max(h);
        (((max_w * w / long) as i32).max(1), ((max_w * h / long) as i32).max(1))
    } else {
        // The Navigator's `W * Min(240 / W, 170 / H)`.
        let scale = (max_w / w).min(max_h / h);
        (((w * scale) as i32).max(1), ((h * scale) as i32).max(1))
    };
    transforms::resize_image_pixels(composite, tw, th, ResampleMethod::Bilinear)
}
pub(crate) fn press_channel(e: &mut crate::editor::PhotoEditor, n: usize, rename: bool, load: bool) {
    use sharex_l10n::{photo_editor as s, tr};
    let Some(d) = e.active_doc_mut() else { return };
    let Some(ch) = d.channels.get(n) else { return };
    if rename {
        let name = ch.name.clone();
        e.prompt(
            tr(s::ChannelsPanel_ChannelOptions).into(),
            tr(s::EditorCommands_NameColon).into(),
            name,
            false,
            move |e, name| {
                if let Some(name) = name.filter(|s| !s.trim().is_empty())
                    && let Some(d) = e.active_doc_mut()
                    && let Some(ch) = d.channels.get_mut(n)
                {
                    ch.name = name;
                    d.commit(tr(s::ChannelsPanel_ChannelOptions))
                }
            },
        );
        return;
    }
    if load {
        d.set_selection(Some(ch.mask.deep_clone()));
        d.commit(tr(s::EditorCommands_LoadSelection))
    } else {
        d.active_channel = (d.active_channel != Some(n)).then_some(n);
        if d.active_channel.is_some() {
            d.channels[n].visible = true
        }
    }
    d.invalidate(None)
}
