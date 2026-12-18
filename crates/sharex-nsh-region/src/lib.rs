//! Native Shell (NSH) fullscreen region capture & select-region overlay.
//!
//! Opens a fullscreen `WindowLevel::AboveDock` surface (`zwlr_layer_shell_v1` on Wayland),
//! reuses `sharex-region`'s geometry/ruler/FPS logic and `sharex-nsh-editor`'s annotation
//! engine & customizable toolbar (`RegionCaptureWindow_*`, `ClassicRulerOverlayControl_*`).

use image::RgbaImage;
use nsh_core::{
    color::hsla,
    desktop::{WindowAttributes, WindowFrameStyle, WindowLevel, WindowMode},
    element::{
        ImageSrc, KeyEvent, MouseEvent, Painter, PinchEvent, PressEvent, WheelEvent,
        desktop::window as app_window,
        dynamic, when,
    },
    geometry::{Bounds, Points, bounds, point, px, size},
    prelude::*,
};
use sharex_annotate::{
    Changes, Editor as AnnotEditor, EditorTool, Modifiers as AnnotMods, Point as AnnotPoint,
    PressResult,
};
use sharex_annotate::options::{EditorOptions, ToolbarItemOptions};
use sharex_capture::PixelRect;
use sharex_icons::image_editor as ie;
use sharex_l10n::{screen_capture as sc, tr};
use sharex_nsh_editor::toolbar::{Popup, ToolbarMetrics, main_toolbar, options_toolbar};
use sharex_nsh_editor::toolbar_items::{HostItem, ItemKind, ToolbarLayout};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button};
use sharex_render::Renderer;
use std::cell::RefCell;
use std::time::Instant;

#[path = "../../sharex-region/src/fps.rs"]
pub mod fps;
#[path = "../../sharex-region/src/selection.rs"]
pub mod selection;

use fps::FpsCounter;
use selection::{
    CaptureRegion, PointD, RectD, RegionShape, ResizeNode, normalize_magnifier_pixel_count,
    resize_magnifier, ruler_key_rect, ruler_text, ruler_ticks, selection_rect, uncovered_rects,
    zoom_magnifier,
};

pub const RECTANGLE_REGION_ITEM_ID: &str = "RegionRectangle";
pub const ELLIPSE_REGION_ITEM_ID: &str = "RegionEllipse";
pub const FREEHAND_REGION_ITEM_ID: &str = "RegionFreehand";

/// `RegionCaptureToolbar.CreateRegionItems` matching `sharex-region`.
pub fn region_host_items() -> [HostItem; 3] {
    [
        HostItem {
            id: RECTANGLE_REGION_ITEM_ID,
            name: sc::RegionCaptureWindow_RectangleRegion,
            icon: ie::REGION,
            hotkey: "Tab",
            secondary_hotkey: "NumPad0",
            visible_by_default: true,
            begin_group_by_default: false,
        },
        HostItem {
            id: ELLIPSE_REGION_ITEM_ID,
            name: sc::RegionCaptureWindow_EllipseRegion,
            icon: ie::REGION_ELLIPSE,
            hotkey: "",
            secondary_hotkey: "",
            visible_by_default: false,
            begin_group_by_default: false,
        },
        HostItem {
            id: FREEHAND_REGION_ITEM_ID,
            name: sc::RegionCaptureWindow_FreehandRegion,
            icon: ie::REGION_FREEHAND,
            hotkey: "",
            secondary_hotkey: "",
            visible_by_default: false,
            begin_group_by_default: false,
        },
    ]
}

/// Filters `ToolbarLayout` for Region Capture (`region_host_items` + annotation tools without Crop/CutOut).
pub fn region_toolbar_layout(
    options: &[ToolbarItemOptions],
    enable_annotations: bool,
) -> ToolbarLayout {
    ToolbarLayout::from_options(options, &region_host_items())
        .retain(|i| {
            i.is_host_item()
                || (enable_annotations
                    && i.kind
                        .tool()
                        .is_some_and(|t| !matches!(t, EditorTool::Crop | EditorTool::CutOut)))
        })
        .with_emoji_easter_egg()
}

/// Active interaction mode inside the region capture overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionMode {
    Select,
    AnnotateRect,
    AnnotateHighlight,
    AnnotateRedact,
}

/// Normalized selection rectangle in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RegionSelection {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RegionSelection {
    pub fn from_drag(start: (f32, f32), current: (f32, f32)) -> Self {
        let x = start.0.min(current.0);
        let y = start.1.min(current.1);
        let width = (current.0 - start.0).abs();
        let height = (current.1 - start.1).abs();
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn to_pixel_rect(self, scale: f32) -> PixelRect {
        PixelRect {
            x: (self.x * scale).round() as i32,
            y: (self.y * scale).round() as i32,
            width: (self.width * scale).round().max(1.0) as u32,
            height: (self.height * scale).round().max(1.0) as u32,
        }
    }

    pub fn from_pixel_rect(rect: PixelRect, scale: f32) -> Self {
        let inv = if scale > 0.0 { 1.0 / scale } else { 1.0 };
        Self {
            x: rect.x as f32 * inv,
            y: rect.y as f32 * inv,
            width: rect.width as f32 * inv,
            height: rect.height as f32 * inv,
        }
    }

    pub fn from_rect_d(r: RectD) -> Self {
        Self {
            x: r.x as f32,
            y: r.y as f32,
            width: r.width as f32,
            height: r.height as f32,
        }
    }

    pub fn to_rect_d(self) -> RectD {
        RectD::new(self.x as f64, self.y as f64, self.width as f64, self.height as f64)
    }

    pub fn to_bounds(self) -> Bounds<Points> {
        bounds(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }
}

/// Runtime options controlling Region Capture vs SelectRegion mode.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionOverlayOptions {
    pub select_only: bool,
    pub enable_annotations: bool,
    pub multi_region_mode: bool,
    pub show_magnifier: bool,
    pub show_info: bool,
    pub show_fps: bool,
    pub show_screen_crosshair: bool,
    pub show_center_crosshair: bool,
    pub magnifier_size: u32,
    pub magnifier_pixel_count: u32,
    pub editor_options: EditorOptions,
}

impl Default for RegionOverlayOptions {
    fn default() -> Self {
        Self {
            select_only: false,
            enable_annotations: true,
            multi_region_mode: false,
            show_magnifier: true,
            show_info: true,
            show_fps: false,
            show_screen_crosshair: false,
            show_center_crosshair: true,
            magnifier_size: 150,
            magnifier_pixel_count: 15,
            editor_options: EditorOptions::default(),
        }
    }
}

/// Captured screen backdrop handed to the region overlay, including top-level window snap rects
/// and raw RGBA pixels for live hex color sampling and loupe rendering.
#[derive(Clone, PartialEq)]
pub struct RegionBackdrop {
    pub image: ImageSrc,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale: f32,
    pub snap_rects: Vec<PixelRect>,
    pub raw_rgba: std::sync::Arc<Vec<u8>>,
}

impl RegionBackdrop {
    pub fn sample_hex(&self, px_x: u32, px_y: u32) -> Option<String> {
        if px_x >= self.pixel_width || px_y >= self.pixel_height {
            return None;
        }
        let idx = ((px_y * self.pixel_width + px_x) * 4) as usize;
        if idx + 2 >= self.raw_rgba.len() {
            return None;
        }
        Some(format!(
            "#{:02X}{:02X}{:02X}",
            self.raw_rgba[idx],
            self.raw_rgba[idx + 1],
            self.raw_rgba[idx + 2]
        ))
    }

    pub fn snap_at(&self, px_x: i32, px_y: i32) -> Option<PixelRect> {
        self.snap_rects
            .iter()
            .find(|r| {
                px_x >= r.x
                    && px_y >= r.y
                    && px_x < r.x + r.width as i32
                    && px_y < r.y + r.height as i32
            })
            .copied()
    }

    pub fn to_rgba_image(&self) -> Option<RgbaImage> {
        RgbaImage::from_raw(self.pixel_width, self.pixel_height, (*self.raw_rgba).clone())
    }
}

struct AnnotState {
    editor: AnnotEditor,
    renderer: Renderer,
    active_host: Option<&'static str>,
}

impl Default for AnnotState {
    fn default() -> Self {
        let blank = RgbaImage::from_pixel(16, 16, image::Rgba([0, 0, 0, 0]));
        let editor = AnnotEditor::new(blank, EditorOptions::default());
        Self {
            editor,
            renderer: Renderer::default(),
            active_host: Some(RECTANGLE_REGION_ITEM_ID),
        }
    }
}

fn drag_resize_handle(
    mouse_pos: (f32, f32),
    r: RectD,
    hit_radius: f64,
) -> Option<ResizeNode> {
    let p: PointD = (mouse_pos.0 as f64, mouse_pos.1 as f64);
    ResizeNode::ALL.into_iter().find(|n| {
        let np = n.position(&r);
        (p.0 - np.0).abs() <= hit_radius && (p.1 - np.1).abs() <= hit_radius
    })
}

/// Fullscreen region overlay supporting customizable toolbar, shape modes, 8-handle resize,
/// multi-region capture, magnifier wheel resize/zoom, ruler telemetry, arrow nudge, and SelectRegion.
#[allow(clippy::too_many_arguments)]
pub fn region_overlay_window_with_options(
    theme: ShareXTheme,
    open: Signal<bool>,
    backdrop: Signal<Option<RegionBackdrop>>,
    options: Signal<RegionOverlayOptions>,
    on_confirm: impl Fn(RegionSelection) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let drag_start = signal(Option::<(f32, f32)>::None);
    let cursor = signal((120.0f32, 120.0f32));
    let selection = signal(Option::<RegionSelection>::None);
    let active_resize = signal(Option::<ResizeNode>::None);
    let move_drag = signal(Option::<((f32, f32), RegionSelection)>::None);
    let hovered_snap = signal(Option::<RegionSelection>::None);
    let viewport = signal((1280.0f32, 800.0f32));
    let scale_sig = signal(1.0f32);
    let shape_sig = signal(RegionShape::Rectangle);
    let regions_sig = signal(Vec::<CaptureRegion>::new());
    let freehand_pts = signal(Vec::<PointD>::new());
    let mag_size = signal(150u32);
    let mag_pixels = signal(15u32);
    let show_magnifier = signal(true);
    let show_fps = signal(false);
    let fps_counter = stored(RefCell::new(FpsCounter::default()));
    let fps_readout = signal(Option::<u32>::None);
    let toolbar_offset = signal((0.0f32, 0.0f32));
    let annot_store = stored(RefCell::new(Some(AnnotState::default())));
    let editor_ver = signal(0u64);
    let layout_ver = signal(0u64);
    let popup = signal(Option::<Popup>::None);
    let layout_sig = signal(region_toolbar_layout(&[], true));
    let rendered_annot = signal(Option::<(ImageSrc, u32, u32)>::None);
    let init_flag = signal(false);

    let sync_open = move || {
        let is_open = open.get();
        if is_open && !init_flag.get_untracked() {
            init_flag.set(true);
            let opts = options.get_untracked();
            show_magnifier.set(opts.show_magnifier);
            show_fps.set(opts.show_fps);
            mag_size.set(opts.magnifier_size);
            mag_pixels.set(normalize_magnifier_pixel_count(
                opts.magnifier_pixel_count as i32,
                opts.magnifier_size,
                scale_sig.get_untracked(),
            ));
            let base = backdrop
                .with(|b| b.as_ref().and_then(RegionBackdrop::to_rgba_image))
                .unwrap_or_else(|| RgbaImage::from_pixel(1280, 800, image::Rgba([0, 0, 0, 0])));
            annot_store.with(|cell| {
                let mut guard = cell.borrow_mut();
                if let Some(st) = guard.as_mut() {
                    st.editor = AnnotEditor::new(base, opts.editor_options.clone());
                    st.active_host = Some(RECTANGLE_REGION_ITEM_ID);
                }
            });
            layout_sig.set(region_toolbar_layout(
                &opts.editor_options.toolbar_items,
                !opts.select_only && opts.enable_annotations,
            ));
            layout_ver.update(|v| *v += 1);
            regions_sig.set(Vec::new());
            freehand_pts.set(Vec::new());
            rendered_annot.set(None);
        } else if !is_open && init_flag.get_untracked() {
            init_flag.set(false);
        }
    };

    let apply_changes = move |ch: Changes| {
        if ch.image || ch.content {
            let next_src = annot_store.with(|cell| {
                let mut guard = cell.borrow_mut();
                let st_mut = guard.as_mut()?;
                if st_mut.editor.document.annotations.is_empty() {
                    return None;
                }
                let img = st_mut
                    .renderer
                    .flatten(&st_mut.editor.document, &|a| st_mut.editor.step_radius(a));
                let (w, h) = (img.width(), img.height());
                Some((ImageSrc::rgba(w, h, img.into_raw()), w, h))
            });
            rendered_annot.set(next_src);
        }
        editor_ver.update(|v| *v += 1);
    };

    let reset_and_cancel = move || {
        drag_start.set(None);
        selection.set(None);
        active_resize.set(None);
        move_drag.set(None);
        hovered_snap.set(None);
        regions_sig.set(Vec::new());
        freehand_pts.set(Vec::new());
        on_cancel();
    };

    let confirm_sel = move |sel: RegionSelection| {
        drag_start.set(None);
        selection.set(None);
        active_resize.set(None);
        move_drag.set(None);
        hovered_snap.set(None);
        regions_sig.set(Vec::new());
        on_confirm(sel);
    };

    let mut attrs = WindowAttributes::default();
    attrs.level = Some(WindowLevel::AboveDock);
    attrs.frame = Some(WindowFrameStyle::None);
    attrs.transparent = Some(true);
    attrs.resizable = Some(false);
    attrs.movable = Some(false);
    app_window()
        .id("sharex-nsh-region")
        .default_mode(WindowMode::FullScreen)
        .attributes(attrs)
        .title(tr(sc::RegionCaptureWindow_RectangleRegion))
        .open(move || {
            sync_open();
            open.get()
        })
        .on_open_change(move |change| {
            if !change.open {
                reset_and_cancel();
            }
        })
        .content(move || {
            let _ = editor_ver.get();
            let opts = options.get();
            let to_mods = |m: nsh_core::keymap::Modifiers| AnnotMods {
                shift: m.shift,
                control: m.ctrl || m.cmd,
                alt: m.alt,
            };
            let is_drawing_region = move || {
                annot_store.with(|c| c.borrow().as_ref().is_some_and(|st| st.active_host.is_some()))
            };

            let toolbar_block = when(
                move || !opts.select_only,
                move || {
                    let off = toolbar_offset.get();
                    view()
                        .absolute()
                        .top(px(14.0 + off.1))
                        .left(px(16.0 + off.0))
                        .gap_1()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    view()
                                        .px_2()
                                        .py_2()
                                        .rounded(px(4.0))
                                        .bg(move || theme.bg_toolbar())
                                        .border_1()
                                        .border_color(move || theme.border())
                                        .tooltip(text(tr(sc::RegionCaptureWindow_MoveToolbar)))
                                        .on_press_down(move |e: &PressEvent| {
                                            if e.clicks >= 2 {
                                                toolbar_offset.set((0.0, 0.0));
                                            }
                                        })
                                        .child(
                                            text("⋮⋮")
                                                .text_size(px(12.0))
                                                .text_color(move || theme.text_secondary()),
                                        ),
                                )
                                .child(main_toolbar::<AnnotState>(
                                    theme,
                                    ToolbarMetrics {
                                        compact: true,
                                        scale: 1.0,
                                    },
                                    layout_sig,
                                    layout_ver,
                                    popup,
                                    false,
                                    false,
                                    move || {
                                        let _ = editor_ver.get();
                                        annot_store.with(|c| {
                                            c.borrow()
                                                .as_ref()
                                                .map(|st| (st.editor.tool, false, false, false))
                                        })
                                    },
                                    Vec::new,
                                    move |id| {
                                        annot_store.with(|c| {
                                            c.borrow()
                                                .as_ref()
                                                .is_some_and(|st| st.active_host == Some(id))
                                        })
                                    },
                                    Vec::new,
                                    move |kind| {
                                        match kind {
                                            ItemKind::Host(id) => {
                                                let shape = match id {
                                                    ELLIPSE_REGION_ITEM_ID => RegionShape::Ellipse,
                                                    FREEHAND_REGION_ITEM_ID => RegionShape::Freehand,
                                                    _ => RegionShape::Rectangle,
                                                };
                                                shape_sig.set(shape);
                                                annot_store.with(|c| {
                                                    if let Some(st) = c.borrow_mut().as_mut() {
                                                        st.active_host = Some(id);
                                                    }
                                                });
                                            }
                                            ItemKind::Builtin(bt) => {
                                                if let Some(tool) = bt.tool() {
                                                    annot_store.with(|c| {
                                                        if let Some(st) = c.borrow_mut().as_mut() {
                                                            st.active_host = None;
                                                            st.editor.set_tool(tool);
                                                        }
                                                    });
                                                }
                                            }
                                        }
                                        editor_ver.update(|v| *v += 1);
                                    },
                                    move || {},
                                    move |_| {},
                                    move || toolbar_offset.set((0.0, 0.0)),
                                    std::marker::PhantomData,
                                )),
                        )
                        .child(when(
                            move || !is_drawing_region(),
                            move || {
                                view().child(dynamic(move || {
                                    let _ = editor_ver.get();
                                    vec![
                                        options_toolbar(
                                            theme,
                                            ToolbarMetrics {
                                                compact: true,
                                                scale: 1.0,
                                            },
                                            annot_store,
                                            editor_ver,
                                            popup,
                                            |s: &AnnotState| &s.editor,
                                            |s: &mut AnnotState| &mut s.editor,
                                            apply_changes,
                                            None::<fn(Popup)>,
                                        )
                                        .into_element(),
                                    ]
                                }))
                            },
                        ))
                },
            );

            let hud_bar = view()
                .absolute()
                .bottom(px(16.0))
                .left(px(16.0))
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(6.0))
                .bg(hsla(0.0, 0.0, 0.08, 0.9))
                .child(
                    text(move || {
                        let (cx, cy) = cursor.get();
                        let scale = scale_sig.get();
                        let hex = backdrop.with(|b| {
                            let bg = b.as_ref()?;
                            let (vw, vh) = viewport.get_untracked();
                            let px_x = (cx * bg.pixel_width as f32 / vw.max(1.0)).round() as u32;
                            let px_y = (cy * bg.pixel_height as f32 / vh.max(1.0)).round() as u32;
                            bg.sample_hex(px_x, px_y)
                        });
                        let fps_suffix = if show_fps.get() {
                            fps_readout
                                .get()
                                .map(|f| format!(" · {f} FPS"))
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        match (selection.get(), hovered_snap.get(), hex) {
                            (Some(sel), _, _) => {
                                let pr = sel.to_pixel_rect(scale);
                                let info = ruler_text(pr).replace('\n', " · ");
                                format!("{info}{fps_suffix}")
                            }
                            (None, Some(snap), Some(h)) => format!(
                                "Snap ({} × {}) · {h}{fps_suffix}",
                                snap.width.round() as u32,
                                snap.height.round() as u32
                            ),
                            (_, _, Some(h)) => format!(
                                "({}, {}) · {h}{fps_suffix}",
                                cx.round() as i32,
                                cy.round() as i32
                            ),
                            _ => format!(
                                "({:.0}, {:.0}){fps_suffix}",
                                cx, cy
                            ),
                        }
                    })
                    .text_size(px(12.0))
                    .text_color(hsla(0.0, 0.0, 0.96, 1.0)),
                )
                .child(action_button(
                    theme,
                    move || match shape_sig.get() {
                        RegionShape::Rectangle => tr(sc::RegionCaptureWindow_RectangleRegion),
                        RegionShape::Ellipse => tr(sc::RegionCaptureWindow_EllipseRegion),
                        RegionShape::Freehand => tr(sc::RegionCaptureWindow_FreehandRegion),
                    },
                    ActionVariant::Secondary,
                    move || {
                        let next = match shape_sig.get_untracked() {
                            RegionShape::Rectangle => RegionShape::Ellipse,
                            RegionShape::Ellipse => RegionShape::Freehand,
                            RegionShape::Freehand => RegionShape::Rectangle,
                        };
                        shape_sig.set(next);
                        let id = match next {
                            RegionShape::Rectangle => RECTANGLE_REGION_ITEM_ID,
                            RegionShape::Ellipse => ELLIPSE_REGION_ITEM_ID,
                            RegionShape::Freehand => FREEHAND_REGION_ITEM_ID,
                        };
                        annot_store.with(|c| {
                            if let Some(st) = c.borrow_mut().as_mut() {
                                st.active_host = Some(id);
                            }
                        });
                        editor_ver.update(|v| *v += 1);
                    },
                ))
                .child(action_button(
                    theme,
                    move || {
                        if show_magnifier.get() {
                            "Magnifier: On"
                        } else {
                            "Magnifier: Off"
                        }
                    },
                    ActionVariant::Secondary,
                    move || show_magnifier.update(|v| *v = !*v),
                ))
                .child(when(
                    move || opts.multi_region_mode && selection.with(Option::is_some),
                    move || {
                        action_button(
                            theme,
                            "Confirm",
                            ActionVariant::Primary,
                            move || {
                                if let Some(sel) = selection.get_untracked() {
                                    confirm_sel(sel);
                                }
                            },
                        )
                    },
                ))
                .child(action_button(
                    theme,
                    "Fullscreen",
                    ActionVariant::Primary,
                    move || {
                        let (vw, vh) = viewport.get_untracked();
                        confirm_sel(RegionSelection {
                            x: 0.0,
                            y: 0.0,
                            width: vw,
                            height: vh,
                        });
                    },
                ))
                .child(action_button(
                    theme,
                    "Cancel",
                    ActionVariant::Secondary,
                    move || reset_and_cancel(),
                ));

            view()
                .flex_1()
                .relative()
                .bg(hsla(0.0, 0.0, 0.0, 0.0))
                .on_layout(move |b: &Bounds<Points>| {
                    viewport.set((b.size.width.0.max(1.0), b.size.height.0.max(1.0)));
                })
                .on_key_down(move |e: &KeyEvent| {
                    let k = e.key.as_str();
                    let m = e.modifiers;
                    let step = if m.shift { 10.0 } else { 1.0 };
                    let (vw, vh) = viewport.get_untracked();
                    match k {
                        "escape" => reset_and_cancel(),
                        "enter" => {
                            if let Some(sel) = selection.get_untracked() {
                                confirm_sel(sel);
                            }
                        }
                        "tab" => {
                            let next = match shape_sig.get_untracked() {
                                RegionShape::Rectangle => RegionShape::Ellipse,
                                RegionShape::Ellipse => RegionShape::Freehand,
                                RegionShape::Freehand => RegionShape::Rectangle,
                            };
                            shape_sig.set(next);
                        }
                        "left" | "right" | "up" | "down" => {
                            let delta = match k {
                                "left" => (-step, 0.0),
                                "right" => (step, 0.0),
                                "up" => (0.0, -step),
                                _ => (0.0, step),
                            };
                            if let Some(sel) = selection.get_untracked() {
                                let next = ruler_key_rect(
                                    sel.to_rect_d(),
                                    delta,
                                    m.ctrl || m.cmd,
                                    m.alt,
                                    (vw as f64, vh as f64),
                                );
                                selection.set(Some(RegionSelection::from_rect_d(next)));
                            }
                        }
                        "delete" => {
                            if annot_store.with(|c| {
                                c.borrow()
                                    .as_ref()
                                    .and_then(|st| st.editor.selected_id())
                                    .is_some()
                            }) {
                                let ch = annot_store.with(|c| {
                                    c.borrow_mut()
                                        .as_mut()
                                        .map_or(Changes::NONE, |st| st.editor.delete_selected())
                                });
                                apply_changes(ch);
                            } else {
                                selection.set(None);
                            }
                        }
                        _ => {}
                    }
                })
                .on_wheel(move |e: &WheelEvent| {
                    let grow = e.delta.xy().1 > 0.0;
                    if e.modifiers.ctrl || e.modifiers.cmd {
                        let next = zoom_magnifier(
                            mag_size.get_untracked(),
                            mag_pixels.get_untracked(),
                            grow,
                            scale_sig.get_untracked(),
                        );
                        mag_pixels.set(next);
                    } else {
                        match resize_magnifier(mag_size.get_untracked(), mag_pixels.get_untracked(), grow)
                        {
                            selection::MagnifierChange::Set { size, pixel_count } => {
                                show_magnifier.set(true);
                                mag_size.set(size);
                                mag_pixels.set(pixel_count);
                            }
                            selection::MagnifierChange::Hide => show_magnifier.set(false),
                            selection::MagnifierChange::Unchanged => {}
                        }
                    }
                })
                .on_pinch(move |e: &PinchEvent| {
                    let grow = e.delta.0 > 0.0;
                    let next = zoom_magnifier(
                        mag_size.get_untracked(),
                        mag_pixels.get_untracked(),
                        grow,
                        scale_sig.get_untracked(),
                    );
                    mag_pixels.set(next);
                })
                .on_press_down(move |ev: &PressEvent| {
                    let pt = (ev.position.x.0, ev.position.y.0);
                    cursor.set(pt);
                    if !is_drawing_region() && !opts.select_only {
                        let scale = scale_sig.get_untracked();
                        let ap = AnnotPoint::new(pt.0 * scale, pt.1 * scale);
                        let mods = to_mods(ev.modifiers);
                        let ch = annot_store.with(|c| {
                            let mut guard = c.borrow_mut();
                            let Some(st) = guard.as_mut() else {
                                return Changes::NONE;
                            };
                            let res = st.editor.press(ap, mods);
                            if matches!(res, PressResult::None) {
                                Changes::SELECTION
                            } else {
                                Changes::ALL
                            }
                        });
                        apply_changes(ch);
                        return;
                    }
                    if let Some(sel) = selection.get_untracked() {
                        let rd = sel.to_rect_d();
                        if let Some(node) = drag_resize_handle(pt, rd, 8.0) {
                            active_resize.set(Some(node));
                            drag_start.set(Some(pt));
                            return;
                        }
                        if rd.contains((pt.0 as f64, pt.1 as f64)) {
                            move_drag.set(Some((pt, sel)));
                            return;
                        }
                    }
                    drag_start.set(Some(pt));
                    if shape_sig.get_untracked() == RegionShape::Freehand {
                        freehand_pts.set(vec![(pt.0 as f64, pt.1 as f64)]);
                    }
                    hovered_snap.set(None);
                })
                .on_mouse_move(move |ev: &MouseEvent| {
                    let pt = (ev.position.x.0, ev.position.y.0);
                    cursor.set(pt);
                    if !is_drawing_region() && !opts.select_only {
                        let scale = scale_sig.get_untracked();
                        let ap = AnnotPoint::new(pt.0 * scale, pt.1 * scale);
                        let mods = to_mods(ev.modifiers);
                        let ch = annot_store.with(|c| {
                            c.borrow_mut()
                                .as_mut()
                                .map_or(Changes::NONE, |st| st.editor.drag(ap, mods))
                        });
                        apply_changes(ch);
                        return;
                    }
                    if let (Some(node), Some(prev)) = (active_resize.get_untracked(), drag_start.get_untracked()) {
                        if let Some(sel) = selection.get_untracked() {
                            let resized = node.resize(
                                &sel.to_rect_d(),
                                ((pt.0 - prev.0) as f64, (pt.1 - prev.1) as f64),
                            );
                            selection.set(Some(RegionSelection::from_rect_d(resized)));
                            drag_start.set(Some(pt));
                        }
                        return;
                    }
                    if let Some((orig_pt, orig_sel)) = move_drag.get_untracked() {
                        let dx = pt.0 - orig_pt.0;
                        let dy = pt.1 - orig_pt.1;
                        let (vw, vh) = viewport.get_untracked();
                        selection.set(Some(RegionSelection {
                            x: (orig_sel.x + dx).clamp(0.0, (vw - orig_sel.width).max(0.0)),
                            y: (orig_sel.y + dy).clamp(0.0, (vh - orig_sel.height).max(0.0)),
                            width: orig_sel.width,
                            height: orig_sel.height,
                        }));
                        return;
                    }
                    if let Some(start) = drag_start.get_untracked() {
                        if shape_sig.get_untracked() == RegionShape::Freehand {
                            freehand_pts.update(|pts| pts.push((pt.0 as f64, pt.1 as f64)));
                            let cr = freehand_pts.with(|pts| CaptureRegion::freehand(pts.clone()));
                            selection.set(Some(RegionSelection::from_rect_d(cr.bounds)));
                        } else {
                            let (vw, vh) = viewport.get_untracked();
                            let rd = selection_rect(
                                (start.0 as f64, start.1 as f64),
                                (pt.0 as f64, pt.1 as f64),
                                (vw as f64, vh as f64),
                                ev.modifiers.shift,
                            );
                            selection.set(Some(RegionSelection::from_rect_d(rd)));
                        }
                    } else if let Some(snap) = backdrop.with(|b| {
                        let bg = b.as_ref()?;
                        let (vw, vh) = viewport.get_untracked();
                        let px_x = (pt.0 * bg.pixel_width as f32 / vw.max(1.0)).round() as i32;
                        let px_y = (pt.1 * bg.pixel_height as f32 / vh.max(1.0)).round() as i32;
                        let rect = bg.snap_at(px_x, px_y)?;
                        Some(RegionSelection {
                            x: rect.x as f32 * vw / bg.pixel_width.max(1) as f32,
                            y: rect.y as f32 * vh / bg.pixel_height.max(1) as f32,
                            width: rect.width as f32 * vw / bg.pixel_width.max(1) as f32,
                            height: rect.height as f32 * vh / bg.pixel_height.max(1) as f32,
                        })
                    }) {
                        hovered_snap.set(Some(snap));
                    } else {
                        hovered_snap.set(None);
                    }
                })
                .on_mouse_up(move |ev: &MouseEvent| {
                    let pt = (ev.position.x.0, ev.position.y.0);
                    if !is_drawing_region() && !opts.select_only {
                        let scale = scale_sig.get_untracked();
                        let ap = AnnotPoint::new(pt.0 * scale, pt.1 * scale);
                        let mods = to_mods(ev.modifiers);
                        let ch = annot_store.with(|c| {
                            c.borrow_mut()
                                .as_mut()
                                .map_or(Changes::NONE, |st| st.editor.release(ap, mods))
                        });
                        apply_changes(ch);
                        return;
                    }
                    if active_resize.get_untracked().is_some() || move_drag.get_untracked().is_some() {
                        active_resize.set(None);
                        move_drag.set(None);
                        drag_start.set(None);
                        return;
                    }
                    let start_opt = drag_start.get_untracked();
                    drag_start.set(None);
                    if let Some(start) = start_opt {
                        let dragged = RegionSelection::from_drag(start, pt);
                        if dragged.width >= 4.0 && dragged.height >= 4.0 {
                            if opts.multi_region_mode || opts.select_only {
                                let rd = dragged.to_rect_d();
                                regions_sig.update(|rs| {
                                    rs.push(CaptureRegion::new(shape_sig.get_untracked(), rd));
                                });
                                selection.set(Some(dragged));
                            } else {
                                confirm_sel(dragged);
                            }
                        } else if let Some(snap) = hovered_snap.get_untracked() {
                            if opts.multi_region_mode || opts.select_only {
                                selection.set(Some(snap));
                            } else {
                                confirm_sel(snap);
                            }
                        }
                    }
                })
                .child(
                    canvas(move || {
                        fps_counter.with(|c| {
                            let mut f = c.borrow_mut();
                            f.tick(Instant::now());
                            if let Some(val) = f.fps() {
                                fps_readout.set(Some(val));
                            }
                        });
                        let mut painter = Painter::new();
                        let (vw, vh) = viewport.get();
                        let (cx, cy) = cursor.get();
                        let accent = theme.accent();
                        let full = bounds(point(px(0.0), px(0.0)), size(px(vw), px(vh)));

                        if let Some(bg) = backdrop.get() {
                            scale_sig.set(bg.scale);
                            painter = painter.draw_image_src(&bg.image, full);
                            if let Some((annot_src, _, _)) = rendered_annot.get() {
                                painter = painter.draw_image_src(&annot_src, full);
                            }

                            let mut covered: Vec<RectD> =
                                regions_sig.with(|rs| rs.iter().map(|r| r.bounds).collect());
                            if let Some(sel) = selection.get().or_else(|| hovered_snap.get()) {
                                covered.push(sel.to_rect_d());
                            }
                            let dim = hsla(0.0, 0.0, 0.0, 0.45);
                            for hole in uncovered_rects(
                                RectD::new(0.0, 0.0, vw as f64, vh as f64),
                                &covered,
                            ) {
                                painter = painter.fill_color(dim).fill_rect(
                                    hole.x as f32,
                                    hole.y as f32,
                                    hole.width as f32,
                                    hole.height as f32,
                                );
                            }

                            if let Some(sel) = selection.get().or_else(|| hovered_snap.get()) {
                                let b = sel.to_bounds();
                                painter = painter
                                    .stroke_color(accent)
                                    .line_width(2.0)
                                    .stroke_rect(b);
                                let ticks = ruler_ticks(sel.to_rect_d());
                                painter = painter.fill_color(accent);
                                for tk in ticks {
                                    painter = painter.fill_rect(
                                        tk.x as f32,
                                        tk.y as f32,
                                        tk.width as f32,
                                        tk.height as f32,
                                    );
                                }
                                for n in ResizeNode::ALL {
                                    let p = n.position(&sel.to_rect_d());
                                    painter = painter.fill_color(accent).fill_rect(
                                        p.0 as f32 - 4.0,
                                        p.1 as f32 - 4.0,
                                        8.0,
                                        8.0,
                                    );
                                }
                            }

                            if show_magnifier.get() {
                                let loupe = mag_size.get() as f32;
                                let src_cells = mag_pixels.get() as f32;
                                let src_w = src_cells.max(5.0);
                                let px_x = cx * bg.pixel_width as f32 / vw.max(1.0);
                                let px_y = cy * bg.pixel_height as f32 / vh.max(1.0);
                                let src_bounds = bounds(
                                    point(
                                        nsh_core::geometry::ScaledPixels(
                                            (px_x - src_w * 0.5)
                                                .clamp(0.0, (bg.pixel_width as f32 - src_w).max(0.0)),
                                        ),
                                        nsh_core::geometry::ScaledPixels(
                                            (px_y - src_w * 0.5)
                                                .clamp(0.0, (bg.pixel_height as f32 - src_w).max(0.0)),
                                        ),
                                    ),
                                    size(
                                        nsh_core::geometry::ScaledPixels(src_w),
                                        nsh_core::geometry::ScaledPixels(src_w),
                                    ),
                                );
                                let lx = if cx + loupe + 24.0 < vw { cx + 20.0 } else { (cx - loupe - 20.0).max(8.0) };
                                let ly = if cy + loupe + 24.0 < vh { cy + 20.0 } else { (cy - loupe - 20.0).max(8.0) };
                                let loupe_dst = bounds(point(px(lx), px(ly)), size(px(loupe), px(loupe)));
                                painter = painter
                                    .draw_image_part_src(&bg.image, Some(src_bounds), loupe_dst)
                                    .stroke_color(accent)
                                    .line_width(2.0)
                                    .stroke_rect(loupe_dst)
                                    .fill_color(hsla(0.0, 0.0, 1.0, 0.8))
                                    .fill_rect(lx + loupe * 0.5, ly, 1.0, loupe)
                                    .fill_rect(lx, ly + loupe * 0.5, loupe, 1.0);
                            }
                        } else if let Some(sel) = selection.get() {
                            painter = painter
                                .stroke_color(accent)
                                .line_width(2.0)
                                .stroke_rect(sel.to_bounds());
                        }

                        if opts.show_screen_crosshair || opts.show_center_crosshair {
                            painter = painter
                                .fill_color(hsla(0.0, 0.0, 1.0, 0.32))
                                .fill_rect(cx, 0.0, 1.0, vh)
                                .fill_rect(0.0, cy, vw, 1.0);
                        }
                        painter
                    })
                    .flex_1(),
                )
                .child(toolbar_block)
                .child(hud_bar)
        })
}

/// Backward-compatible Region overlay helper using default options.
pub fn region_overlay_window(
    theme: ShareXTheme,
    open: Signal<bool>,
    backdrop: Signal<Option<RegionBackdrop>>,
    on_confirm: impl Fn(RegionSelection) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let default_opts = signal(RegionOverlayOptions::default());
    region_overlay_window_with_options(
        theme,
        open,
        backdrop,
        default_opts,
        on_confirm,
        on_cancel,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_normalizes_reverse_coordinates() {
        let sel = RegionSelection::from_drag((400.0, 300.0), (100.0, 50.0));
        assert_eq!(
            sel,
            RegionSelection {
                x: 100.0,
                y: 50.0,
                width: 300.0,
                height: 250.0
            }
        );
        assert_eq!(
            sel.to_pixel_rect(1.25),
            PixelRect {
                x: 125,
                y: 63,
                width: 375,
                height: 313
            }
        );
    }

    #[test]
    fn backdrop_samples_hex_and_window_snap() {
        let rgba = vec![0x09, 0xAA, 0xFF, 0xFF, 0, 0, 0, 255];
        let bg = RegionBackdrop {
            image: ImageSrc::rgba(2, 1, rgba.clone()),
            pixel_width: 2,
            pixel_height: 1,
            scale: 1.0,
            snap_rects: vec![PixelRect {
                x: 0,
                y: 0,
                width: 2,
                height: 1,
            }],
            raw_rgba: std::sync::Arc::new(rgba),
        };
        assert_eq!(bg.sample_hex(0, 0).as_deref(), Some("#09AAFF"));
        assert!(bg.snap_at(1, 0).is_some());
        assert!(bg.snap_at(5, 5).is_none());
    }

    #[test]
    fn region_toolbar_layout_keeps_host_shapes_and_excludes_crop() {
        let layout = region_toolbar_layout(&[], true);
        assert!(layout.items.iter().any(|i| i.id == RECTANGLE_REGION_ITEM_ID && i.visible));
        assert!(layout.items.iter().any(|i| i.id == ELLIPSE_REGION_ITEM_ID && !i.visible));
        assert!(layout.items.iter().any(|i| i.id == FREEHAND_REGION_ITEM_ID && !i.visible));
        assert!(!layout.items.iter().any(|i| matches!(i.kind.tool(), Some(EditorTool::Crop | EditorTool::CutOut))));
    }
}
