//! Native Shell (NSH) Photo Editor window backed by `sharex-photo-editor` (39.6k LOC core).
//!
//! Supports full layered `PhotoDocument` compositing, interactive brush painting on the active
//! raster layer (`layer_ops::composite_path_solid`), per-layer visibility toggles, New Layer,
//! New Group, Duplicate, Merge Down, Flatten, Delete, Undo/Redo, and Export PNG.

use image::RgbaImage;
use nsh_core::{
    desktop::WindowKind,
    element::{ImageSrc, Position, desktop::window as app_window},
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, section_heading};
use sharex_photo_editor::{
    LayerId,
    blend::LayerBlendMode,
    compositor,
    document::PhotoDocument,
    layer_ops,
    vector::FillType,
};
use sharex_theme::Rgba8;
use std::cell::RefCell;
use tiny_skia::PathBuilder;

const BRUSH_COLORS: &[(&str, Rgba8)] = &[
    ("Blue", Rgba8::rgb(0x09AAFF)),
    ("Red", Rgba8::rgb(0xE81123)),
    ("Green", Rgba8::rgb(0x16C60C)),
    ("Yellow", Rgba8::rgb(0xFFF100)),
    ("White", Rgba8::rgb(0xFFFFFF)),
    ("Black", Rgba8::rgb(0x000000)),
];

/// Active interactive painting tool in the Photo Editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhotoTool {
    Brush,
    Eraser,
}

/// Active Photo Editor session owning a layered `sharex_photo_editor::PhotoDocument`.
pub struct PhotoSession {
    pub doc: PhotoDocument,
}

impl PhotoSession {
    pub fn new(width: i32, height: i32) -> Self {
        Self { doc: PhotoDocument::new(width.max(1), height.max(1)) }
    }

    pub fn from_rgba(img: &RgbaImage, title: Option<&str>) -> Self {
        let w = img.width().max(1);
        let h = img.height().max(1);
        let mut pm = tiny_skia::Pixmap::new(w, h)
            .unwrap_or_else(|| tiny_skia::Pixmap::new(1, 1).expect("1x1 pixmap"));
        for (dst, src) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
            *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
        }
        Self { doc: sharex_photo_editor::image_io::from_bitmap(pm, title) }
    }

    pub fn flatten_rgba(&self) -> RgbaImage {
        let pm = compositor::flatten(&self.doc);
        let w = pm.width();
        let h = pm.height();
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

    /// Toggles visibility of the `index`-th layer in `all_layers()`.
    pub fn toggle_layer_visibility(&mut self, index: usize) {
        let id: Option<LayerId> = self.doc.all_layers().get(index).map(|l| l.id());
        if let Some(id) = id
            && let Some(layer) = self.doc.find_layer_mut(id)
        {
            layer.visible = !layer.visible;
        }
    }

    /// Paints a circular brush dab at `(x, y)` onto the active raster layer.
    pub fn paint_dab(&mut self, x: f32, y: f32, radius: f32, color: Rgba8) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| {
                self.doc
                    .all_layers()
                    .into_iter()
                    .find(|l| l.is_raster())
                    .map(|l| l.id())
            });
        let Some(layer_id) = target_id else { return };
        if let Some(path) = PathBuilder::from_circle(x, y, radius.max(1.0)) {
            let premul = ((color.a as u32) << 24)
                | ((color.b as u32) << 16)
                | ((color.g as u32) << 8)
                | (color.r as u32);
            layer_ops::composite_path_solid(
                &mut self.doc,
                layer_id,
                Some(&path),
                FillType::Winding,
                true,
                premul,
                1.0,
                LayerBlendMode::Normal,
            );
        }
    }

    /// Fills the entire active raster layer with a solid color.
    pub fn fill_active_layer(&mut self, color: Rgba8) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| {
                self.doc
                    .all_layers()
                    .into_iter()
                    .find(|l| l.is_raster())
                    .map(|l| l.id())
            });
        let Some(layer_id) = target_id else { return };
        let w = self.doc.width() as f32;
        let h = self.doc.height() as f32;
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w.max(1.0), h.max(1.0)) {
            let path = PathBuilder::from_rect(rect);
            let premul = ((color.a as u32) << 24)
                | ((color.b as u32) << 16)
                | ((color.g as u32) << 8)
                | (color.r as u32);
            layer_ops::composite_path_solid(
                &mut self.doc,
                layer_id,
                Some(&path),
                FillType::Winding,
                false,
                premul,
                1.0,
                LayerBlendMode::Normal,
            );
        }
    }

    /// Clears the active raster layer to transparent using `layer_ops::erase_masked`.
    pub fn clear_active_layer(&mut self) {
        let target_id = self
            .doc
            .active()
            .filter(|l| l.is_raster())
            .map(|l| l.id())
            .or_else(|| {
                self.doc
                    .all_layers()
                    .into_iter()
                    .find(|l| l.is_raster())
                    .map(|l| l.id())
            });
        if let Some(layer_id) = target_id {
            layer_ops::erase_masked(&mut self.doc, layer_id, None, 1.0);
        }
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
    let painting = signal(false);
    let tool = signal(PhotoTool::Brush);
    let brush_radius = signal(12.0f32);
    let brush_color = signal(sharex_theme::DEFAULT_ACCENT);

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

    let paint_at = move |vx: f32, vy: f32| {
        let (vw, vh) = viewport.get_untracked();
        let Some((iw, ih)) =
            rendered.with(|r| r.as_ref().map(|(_, w, h)| (*w as f32, *h as f32)))
        else {
            return;
        };
        let scale = (vw / iw.max(1.0)).min(vh / ih.max(1.0)).min(1.0);
        let dw = iw * scale;
        let dh = ih * scale;
        let ox = (vw - dw) * 0.5;
        let oy = (vh - dh) * 0.5;
        let ix = ((vx - ox) / scale.max(0.001)).clamp(0.0, iw);
        let iy = ((vy - oy) / scale.max(0.001)).clamp(0.0, ih);
        let r = brush_radius.get_untracked();
        let c = match tool.get_untracked() {
            PhotoTool::Brush => brush_color.get_untracked(),
            PhotoTool::Eraser => Rgba8::rgb(0xFFFFFF),
        };
        session.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                s.paint_dab(ix, iy, r, c);
            }
        });
        refresh();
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
            let mut brush_bar = view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(move || theme.bg_panel())
                .border_b_1()
                .border_color(move || theme.border())
                .child(
                    text("Brush:")
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary()),
                );

            for &(name, col) in BRUSH_COLORS {
                brush_bar = brush_bar.child(
                    nsh_base::button()
                        .on_press(move || brush_color.set(col))
                        .accessibility_label(name)
                        .size(px(20.0))
                        .rounded(px(4.0))
                        .bg(col.to_hsla())
                        .border_1()
                        .border_color(move || theme.control_border()),
                );
            }

            brush_bar = brush_bar
                .child(
                    text(move || format!("Radius: {}px", brush_radius.get().round() as i32))
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary()),
                )
                .child(action_button(theme, "-", ActionVariant::Ghost, move || {
                    brush_radius.set((brush_radius.get_untracked() - 3.0).max(2.0));
                }))
                .child(action_button(theme, "+", ActionVariant::Ghost, move || {
                    brush_radius.set((brush_radius.get_untracked() + 3.0).min(80.0));
                }))
                .child(action_button(
                    theme,
                    move || match tool.get() {
                        PhotoTool::Brush => "Tool: Brush",
                        PhotoTool::Eraser => "Tool: Eraser",
                    },
                    ActionVariant::Secondary,
                    move || {
                        tool.set(match tool.get_untracked() {
                            PhotoTool::Brush => PhotoTool::Eraser,
                            PhotoTool::Eraser => PhotoTool::Brush,
                        });
                    },
                ))
                .child(action_button(theme, "Fill Layer", ActionVariant::Secondary, move || {
                    let c = brush_color.get_untracked();
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.fill_active_layer(c);
                        }
                    });
                    refresh();
                }))
                .child(action_button(theme, "Clear Layer", ActionVariant::Ghost, move || {
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.clear_active_layer();
                        }
                    });
                    refresh();
                }));

            view()
                .flex_1()
                .flex_col()
                .bg(move || theme.bg_main())
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(move || theme.bg_toolbar())
                        .border_b_1()
                        .border_color(move || theme.border())
                        .child(section_heading(theme, "ShareX Photo Editor"))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap_1()
                                .child(action_button(theme, "New Layer", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.new_layer();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "New Group", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.new_group();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Duplicate", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.duplicate_layers();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Merge Down", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.merge_down();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Flatten", ActionVariant::Secondary, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.flatten_image();
                                        }
                                    });
                                    refresh();
                                }))
                                .child(action_button(theme, "Delete", ActionVariant::Ghost, move || {
                                    session.with(|cell| {
                                        if let Some(s) = cell.borrow_mut().as_mut() {
                                            s.doc.delete_layers();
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
                .child(brush_bar)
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
                                .on_press_down(move |e: &PressEvent| {
                                    painting.set(true);
                                    paint_at(e.position.x.0, e.position.y.0);
                                })
                                .on_mouse_move(move |e: &MouseEvent| {
                                    if painting.get_untracked() {
                                        paint_at(e.position.x.0, e.position.y.0);
                                    }
                                })
                                .on_mouse_up(move |_: &MouseEvent| {
                                    painting.set(false);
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
                                .w(px(280.0))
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
                                        list(
                                            move || layers.with(Vec::len),
                                            move |at: Position| {
                                                let row = computed(move || {
                                                    layers.with(|ls| ls.get(at.index()).cloned())
                                                });
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .justify_between()
                                                    .py_2()
                                                    .px_2()
                                                    .border_b_1()
                                                    .border_color(move || theme.separator())
                                                    .child(
                                                        text(move || {
                                                            row.get()
                                                                .map(|(name, _)| name)
                                                                .unwrap_or_default()
                                                        })
                                                        .text_size(px(12.0))
                                                        .text_color(move || theme.text()),
                                                    )
                                                    .child(action_button(
                                                        theme,
                                                        move || {
                                                            if row.get().is_some_and(|(_, vis)| vis) {
                                                                "Visible"
                                                            } else {
                                                                "Hidden"
                                                            }
                                                        },
                                                        ActionVariant::Ghost,
                                                        move || {
                                                            session.with(|cell| {
                                                                if let Some(s) =
                                                                    cell.borrow_mut().as_mut()
                                                                {
                                                                    s.toggle_layer_visibility(
                                                                        at.index(),
                                                                    );
                                                                }
                                                            });
                                                            refresh();
                                                        },
                                                    ))
                                            },
                                        )
                                        .keys(move || {
                                            (0..layers.with(Vec::len) as u64).collect::<Vec<u64>>()
                                        })
                                        .estimated_item_size(px(38.0))
                                        .flex_1(),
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
    fn photo_session_paints_fills_clears_toggles_visibility_and_flattens() {
        let mut session = PhotoSession::new(320, 180);
        session.doc.new_layer();
        session.fill_active_layer(sharex_theme::DEFAULT_ACCENT);
        session.paint_dab(100.0, 90.0, 12.0, Rgba8::rgb(0xE81123));
        session.clear_active_layer();
        session.toggle_layer_visibility(0);
        let img = session.flatten_rgba();
        assert_eq!(img.dimensions(), (320, 180));
    }

    #[test]
    fn photo_session_from_rgba_preserves_dimensions_and_pixels() {
        let src = RgbaImage::from_pixel(137, 89, image::Rgba([22, 144, 211, 255]));
        let session = PhotoSession::from_rgba(&src, Some("Captured.png"));
        assert_eq!(session.doc.width(), 137);
        assert_eq!(session.doc.height(), 89);
        assert_eq!(session.doc.title, "Captured.png");
        let flat = session.flatten_rgba();
        assert_eq!(flat.dimensions(), (137, 89));
        assert_eq!(flat.get_pixel(10, 10).0, [22, 144, 211, 255]);
    }
}
