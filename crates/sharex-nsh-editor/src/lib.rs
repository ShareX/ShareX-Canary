//! Native Shell (NSH) Image Annotation Editor backed by `sharex-annotate` and `sharex-render`.

use image::RgbaImage;
use nsh_core::{
    desktop::WindowKind,
    element::{ImageSrc, desktop::window as app_window},
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_annotate::{Editor, EditorOptions, EditorTool, Modifiers, Point as AnnotPoint, Rgba8};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button};
use sharex_render::{EngineMeasure, Renderer};
use std::cell::RefCell;

/// Active annotation editing session holding `sharex_annotate::Editor` and `sharex_render::Renderer`.
pub struct EditorSession {
    pub editor: Editor,
    pub renderer: Renderer,
}

impl EditorSession {
    pub fn new(image: RgbaImage) -> Self {
        let mut editor = Editor::new(image, EditorOptions::default());
        editor.set_text_measure(Box::new(EngineMeasure));
        editor.set_tool(EditorTool::Rectangle);
        Self { editor, renderer: Renderer::new() }
    }

    pub fn flatten(&mut self) -> RgbaImage {
        let editor = &self.editor;
        self.renderer
            .flatten(&editor.document, &|a| editor.step_radius(a))
    }

    pub fn render_src(&mut self) -> (ImageSrc, u32, u32) {
        let img = self.flatten();
        let w = img.width();
        let h = img.height();
        (ImageSrc::rgba(w, h, img.into_raw()), w, h)
    }
}

const TOOLBAR_TOOLS: &[(EditorTool, &str)] = &[
    (EditorTool::Select, "Select"),
    (EditorTool::Rectangle, "Rect"),
    (EditorTool::Ellipse, "Ellipse"),
    (EditorTool::Line, "Line"),
    (EditorTool::Arrow, "Arrow"),
    (EditorTool::Freehand, "Pen"),
    (EditorTool::Highlight, "Highlight"),
    (EditorTool::Blur, "Blur"),
    (EditorTool::Pixelate, "Pixelate"),
    (EditorTool::Step, "Step"),
    (EditorTool::Spotlight, "Spotlight"),
    (EditorTool::Crop, "Crop"),
];

const SWATCH_COLORS: &[(&str, Rgba8)] = &[
    ("Red", Rgba8::rgb(0xE81123)),
    ("Blue", Rgba8::rgb(0x09AAFF)),
    ("Green", Rgba8::rgb(0x16C60C)),
    ("Yellow", Rgba8::rgb(0xFFF100)),
    ("White", Rgba8::rgb(0xFFFFFF)),
    ("Black", Rgba8::rgb(0x000000)),
];

/// Renders the ShareX Annotation Editor window when `open` is true.
pub fn editor_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    session: Stored<RefCell<Option<EditorSession>>>,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
    active_tool: Signal<EditorTool>,
    on_save: impl Fn(RgbaImage) + Copy + 'static,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let viewport = signal((900.0f32, 600.0f32));
    let dragging = signal(false);
    let stroke_width = signal(4.0f32);
    let zoom = signal(1.0f32);

    let refresh = move || {
        let next = session.with(|cell| cell.borrow_mut().as_mut().map(EditorSession::render_src));
        rendered.set(next);
    };

    app_window()
        .id("sharex-nsh-editor")
        .kind(WindowKind::Normal)
        .default_size(size(px(1080.0), px(720.0)))
        .title("ShareX Image Editor (NSH)")
        .open(move || open.get())
        .on_open_change(move |change| {
            if !change.open {
                on_close();
            }
        })
        .content(move || {
            let mut toolbar = view()
                .flex_row()
                .items_center()
                .gap_1()
                .px_3()
                .py_2()
                .bg(move || theme.bg_toolbar())
                .border_b_1()
                .border_color(move || theme.border());

            for &(tool, label) in TOOLBAR_TOOLS {
                toolbar = toolbar.child(action_button(
                    theme,
                    label,
                    ActionVariant::Secondary,
                    move || {
                        session.with(|cell| {
                            if let Some(s) = cell.borrow_mut().as_mut() {
                                s.editor.set_tool(tool);
                            }
                        });
                        active_tool.set(tool);
                    },
                ));
            }

            toolbar = toolbar
                .child(view().flex_1())
                .child(action_button(theme, "Undo", ActionVariant::Ghost, move || {
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.editor.undo();
                        }
                    });
                    refresh();
                }))
                .child(action_button(theme, "Redo", ActionVariant::Ghost, move || {
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.editor.redo();
                        }
                    });
                    refresh();
                }))
                .child(action_button(theme, "Clear", ActionVariant::Ghost, move || {
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.editor.clear_annotations();
                        }
                    });
                    refresh();
                }))
                .child(action_button(theme, "Save", ActionVariant::Primary, move || {
                    if let Some(img) =
                        session.with(|cell| cell.borrow_mut().as_mut().map(EditorSession::flatten))
                    {
                        on_save(img);
                    }
                }));

            let mut options_bar = view()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(move || theme.bg_panel())
                .border_b_1()
                .border_color(move || theme.border())
                .child(
                    text("Color:")
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary()),
                );

            for &(name, color) in SWATCH_COLORS {
                options_bar = options_bar.child(
                    nsh_base::button()
                        .on_press(move || {
                            session.with(|cell| {
                                if let Some(s) = cell.borrow_mut().as_mut() {
                                    s.editor.options.border_color = color;
                                }
                            });
                        })
                        .accessibility_label(name)
                        .size(px(20.0))
                        .rounded(px(4.0))
                        .bg(color.to_hsla())
                        .border_1()
                        .border_color(move || theme.control_border()),
                );
            }

            options_bar = options_bar
                .child(
                    text(move || format!("Stroke: {}px", stroke_width.get().round() as i32))
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary()),
                )
                .child(action_button(theme, "-", ActionVariant::Ghost, move || {
                    let next = (stroke_width.get_untracked() - 1.0).max(1.0);
                    stroke_width.set(next);
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.editor.options.thickness = next.round() as i32;
                        }
                    });
                }))
                .child(action_button(theme, "+", ActionVariant::Ghost, move || {
                    let next = (stroke_width.get_untracked() + 1.0).min(32.0);
                    stroke_width.set(next);
                    session.with(|cell| {
                        if let Some(s) = cell.borrow_mut().as_mut() {
                            s.editor.options.thickness = next.round() as i32;
                        }
                    });
                }))
                .child(view().flex_1())
                .child(
                    text(move || format!("Zoom: {}%", (zoom.get() * 100.0).round() as i32))
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary()),
                )
                .child(action_button(theme, "100%", ActionVariant::Ghost, move || {
                    zoom.set(1.0);
                }));

            view()
                .flex_1()
                .flex_col()
                .bg(move || theme.bg_main())
                .child(toolbar)
                .child(options_bar)
                .child(
                    view()
                        .flex_1()
                        .on_layout(move |b: &Bounds<Points>| {
                            viewport.set((b.size.width.0.max(1.0), b.size.height.0.max(1.0)));
                        })
                        .on_press_down(move |e: &PressEvent| {
                            dragging.set(true);
                            let (vw, vh) = viewport.get_untracked();
                            let pt = to_image_point(e.position.x.0, e.position.y.0, vw, vh, rendered);
                            session.with(|cell| {
                                if let Some(s) = cell.borrow_mut().as_mut() {
                                    s.editor.press(pt, Modifiers::default());
                                }
                            });
                            refresh();
                        })
                        .on_mouse_move(move |e: &MouseEvent| {
                            if !dragging.get_untracked() {
                                return;
                            }
                            let (vw, vh) = viewport.get_untracked();
                            let pt = to_image_point(e.position.x.0, e.position.y.0, vw, vh, rendered);
                            session.with(|cell| {
                                if let Some(s) = cell.borrow_mut().as_mut() {
                                    s.editor.drag(pt, Modifiers::default());
                                }
                            });
                            refresh();
                        })
                        .on_mouse_up(move |e: &MouseEvent| {
                            if !dragging.get_untracked() {
                                return;
                            }
                            dragging.set(false);
                            let (vw, vh) = viewport.get_untracked();
                            let pt = to_image_point(e.position.x.0, e.position.y.0, vw, vh, rendered);
                            session.with(|cell| {
                                if let Some(s) = cell.borrow_mut().as_mut() {
                                    s.editor.release(pt, Modifiers::default());
                                }
                            });
                            refresh();
                        })
                        .child(
                            canvas(move || {
                                let (vw, vh) = viewport.get();
                                let mut painter = Painter::new();
                                if let Some((ref src, iw, ih)) = rendered.get() {
                                    let dest = fit_rect(iw as f32, ih as f32, vw, vh);
                                    painter = painter.draw_image_src(src, dest);
                                }
                                painter
                            })
                            .flex_1(),
                        ),
                )
        })
}

fn fit_rect(iw: f32, ih: f32, vw: f32, vh: f32) -> Bounds<Points> {
    let scale = (vw / iw.max(1.0)).min(vh / ih.max(1.0)).min(1.0);
    let dw = iw * scale;
    let dh = ih * scale;
    let dx = (vw - dw) * 0.5;
    let dy = (vh - dh) * 0.5;
    bounds(point(px(dx), px(dy)), size(px(dw), px(dh)))
}

fn to_image_point(
    x: f32,
    y: f32,
    vw: f32,
    vh: f32,
    rendered: Signal<Option<(ImageSrc, u32, u32)>>,
) -> AnnotPoint {
    let Some((iw, ih)) = rendered.with(|r| r.as_ref().map(|(_, w, h)| (*w as f32, *h as f32))) else {
        return AnnotPoint { x, y };
    };
    let dest = fit_rect(iw, ih, vw, vh);
    let scale = (dest.size.width.0 / iw.max(1.0)).max(0.001);
    AnnotPoint {
        x: ((x - dest.origin.x.0) / scale).clamp(0.0, iw),
        y: ((y - dest.origin.y.0) / scale).clamp(0.0, ih),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_session_draws_rectangle_and_undoes() {
        let img = RgbaImage::from_pixel(200, 120, image::Rgba([30, 30, 30, 255]));
        let mut session = EditorSession::new(img);
        session.editor.set_tool(EditorTool::Rectangle);
        session.editor.press(AnnotPoint { x: 10.0, y: 10.0 }, Modifiers::default());
        session.editor.drag(AnnotPoint { x: 100.0, y: 80.0 }, Modifiers::default());
        session.editor.release(AnnotPoint { x: 100.0, y: 80.0 }, Modifiers::default());
        assert!(session.editor.can_undo());
        let out = session.flatten();
        assert_eq!(out.dimensions(), (200, 120));
        session.editor.undo();
        assert!(session.editor.can_redo());
    }
}
