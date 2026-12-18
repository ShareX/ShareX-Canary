//! Native Shell (NSH) Photo Editor window backed by `sharex-photo-editor` (39.6k LOC core).

use image::RgbaImage;
use nsh_core::{
    desktop::WindowKind,
    element::{ImageSrc, desktop::window as app_window},
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, section_heading};
use sharex_photo_editor::{Layer, compositor, document::PhotoDocument};
use std::cell::RefCell;

/// Active Photo Editor session owning a layered `sharex_photo_editor::PhotoDocument`.
pub struct PhotoSession {
    pub doc: PhotoDocument,
}

impl PhotoSession {
    pub fn new(width: i32, height: i32) -> Self {
        Self { doc: PhotoDocument::new(width.max(1), height.max(1)) }
    }

    pub fn flatten_rgba(&self) -> RgbaImage {
        let pm = compositor::flatten(&self.doc);
        let w = pm.width();
        let h = pm.height();
        // Convert premultiplied RGBA from tiny-skia Pixmap to straight RGBA for ImageSrc/PNG.
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for px in pm.pixels() {
            let c = px.demultiply();
            out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        RgbaImage::from_raw(w, h, out).unwrap_or_else(|| RgbaImage::new(w, h))
    }

    pub fn render_src(&self) -> (ImageSrc, u32, u32) {
        let img = self.flatten_rgba();
        let w = img.width();
        let h = img.height();
        (ImageSrc::rgba(w, h, img.into_raw()), w, h)
    }

    pub fn layer_names(&self) -> Vec<(String, bool)> {
        self.doc
            .all_layers()
            .into_iter()
            .map(|l| (l.name.clone(), l.visible))
            .collect()
    }

    pub fn add_blank_layer(&mut self) {
        let next = self.doc.all_layers().len() + 1;
        self.doc.add_layer(Layer::group(format!("Layer {next}")), None);
    }
}

/// Renders the ShareX Photo Editor window when `open` is true.
pub fn photo_editor_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    session: Stored<RefCell<Option<PhotoSession>>>,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    layers: Signal<Vec<(String, bool)>>,
    on_export: impl Fn(RgbaImage) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let viewport = signal((820.0f32, 600.0f32));

    let refresh = move || {
        let (src, names) = session.with(|cell| {
            let b = cell.borrow();
            match b.as_ref() {
                Some(s) => (Some(s.render_src()), s.layer_names()),
                None => (None, Vec::new()),
            }
        });
        rendered.set(src);
        layers.set(names);
    };

    app_window()
        .id("sharex-nsh-photo-editor")
        .kind(WindowKind::Normal)
        .default_size(size(px(1180.0), px(760.0)))
        .title("ShareX Photo Editor (NSH)")
        .open(move || open.get())
        .on_open_change(move |change| {
            if !change.open {
                on_close();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .flex_col()
                .bg(move || theme.bg_main())
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .bg(move || theme.bg_toolbar())
                        .border_b_1()
                        .border_color(move || theme.border())
                        .child(section_heading(theme, "ShareX Photo Editor"))
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(action_button(theme, "Add Layer", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.add_blank_layer();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Undo", ActionVariant::Ghost, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.undo();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Redo", ActionVariant::Ghost, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.redo();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Export PNG", ActionVariant::Primary, move || {
                                    if let Some(img) = session.with(|cell| {
                                        cell.borrow().as_ref().map(PhotoSession::flatten_rgba)
                                    }) {
                                        on_export(img);
                                    }
                                })),
                        ),
                )
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .child(
                            view()
                                .flex_1()
                                .on_layout(move |b: &Bounds<Points>| {
                                    viewport.set((b.size.width.0.max(1.0), b.size.height.0.max(1.0)));
                                })
                                .child(
                                    canvas(move || {
                                        let (vw, vh) = viewport.get();
                                        let mut painter = Painter::new();
                                        if let Some((ref src, iw, ih)) = rendered.get() {
                                            let scale = (vw / (iw as f32).max(1.0))
                                                .min(vh / (ih as f32).max(1.0))
                                                .min(1.0);
                                            let dw = iw as f32 * scale;
                                            let dh = ih as f32 * scale;
                                            let dest = bounds(
                                                point(px((vw - dw) * 0.5), px((vh - dh) * 0.5)),
                                                size(px(dw), px(dh)),
                                            );
                                            painter = painter.draw_image_src(src, dest);
                                        }
                                        painter
                                    })
                                    .flex_1(),
                                ),
                        )
                        .child(
                            view()
                                .w(px(260.0))
                                .p_3()
                                .gap_2()
                                .bg(move || theme.bg_panel())
                                .border_l_1()
                                .border_color(move || theme.border())
                                .child(section_heading(theme, move || {
                                    format!("Layers ({})", layers.with(Vec::len))
                                }))
                                .child(
                                    card(theme).flex_1().child(
                                        text(move || {
                                            layers.with(|ls| {
                                                ls.iter()
                                                    .enumerate()
                                                    .map(|(i, (name, vis))| {
                                                        format!(
                                                            "{}. {} [{}]",
                                                            i + 1,
                                                            name,
                                                            if *vis { "visible" } else { "hidden" }
                                                        )
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join("\n")
                                            })
                                        })
                                        .text_size(px(12.0))
                                        .text_color(move || theme.text()),
                                    ),
                                ),
                        ),
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_session_creates_flattens_and_adds_layers() {
        let mut session = PhotoSession::new(320, 180);
        let initial_layers = session.layer_names().len();
        session.add_blank_layer();
        assert!(session.layer_names().len() > initial_layers);
        let img = session.flatten_rgba();
        assert_eq!(img.dimensions(), (320, 180));
    }
}
