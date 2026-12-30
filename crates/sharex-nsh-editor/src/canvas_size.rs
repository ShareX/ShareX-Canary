//! Canvas Size interactive tool (`EditorView.CanvasResize`): frame overlay and control bar
//! with size readout, fill color picker, Apply, and Cancel.

use nsh_base::button;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_annotate::{Point as AnnotPoint, Rect, Rgba8, canvas_resize};
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, status_badge};

#[derive(Clone, Debug, PartialEq)]
pub struct CanvasResizeState {
    pub rect: Rect,
    pub drag: Option<(canvas_resize::Edges, AnnotPoint, Rect)>,
    pub picker_open: bool,
}

impl CanvasResizeState {
    pub fn for_image(width: u32, height: u32) -> Self {
        Self {
            rect: Rect::new(0.0, 0.0, width as f32, height as f32),
            drag: None,
            picker_open: false,
        }
    }
}

/// Floating control bar shown while Canvas Size mode is active.
pub fn canvas_size_panel(
    t: ShareXTheme,
    state: Signal<Option<CanvasResizeState>>,
    fill_color: impl Fn() -> Rgba8 + Copy + 'static,
    on_fill_color: impl Fn(Rgba8) + Copy + 'static,
    on_apply: impl Fn() + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    const PRESETS: &[Rgba8] = &[
        Rgba8::TRANSPARENT,
        Rgba8::WHITE,
        Rgba8::BLACK,
        Rgba8::rgb(0x1E293B),
        Rgba8::rgb(0x09AAFF),
        Rgba8::rgb(0xE81123),
    ];

    when(
        move || state.with(Option::is_some),
        move || {
            let picker_open = move || state.with(|s| s.as_ref().is_some_and(|r| r.picker_open));
            view()
                .absolute()
                .bottom(px(64.0))
                .left_0()
                .right_0()
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(
                    card(t)
                        .test_id("canvas-size-panel")
                        .p_2()
                        .gap_2()
                        .bg(move || t.bg_toolbar())
                        .child(when(picker_open, move || {
                            sharex_nsh_ui::color_picker_panel_with_screen(
                                t,
                                fill_color,
                                PRESETS,
                                on_fill_color,
                                crate::screen_pick::pick_screen(on_fill_color),
                            )
                        }))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .child(status_badge(t, move || {
                                    state.with(|st| match st {
                                        Some(r) => format!(
                                            "{} × {}",
                                            r.rect.width().round() as i64,
                                            r.rect.height().round() as i64
                                        ),
                                        None => String::new(),
                                    })
                                }))
                                .child(
                                    button()
                                        .on_press(move || {
                                            state.update(|st| {
                                                if let Some(r) = st.as_mut() {
                                                    r.picker_open = !r.picker_open;
                                                }
                                            });
                                        })
                                        .accessibility_label(tr(s::EditorView_CanvasSizeFillColor))
                                        .tooltip(sharex_nsh_ui::styled_tooltip(
                                            t,
                                            tr(s::EditorView_CanvasSizeFillColor),
                                        ))
                                        .w(px(36.0))
                                        .h(px(28.0))
                                        .rounded(px(4.0))
                                        .bg(move || fill_color().to_hsla())
                                        .border_1()
                                        .border_color(move || t.control_border()),
                                )
                                .child(action_button(
                                    t,
                                    tr(s::EditorView_CanvasSizeApply),
                                    ActionVariant::Primary,
                                    on_apply,
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::EditorView_CanvasSizeCancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                )),
                        ),
                )
        },
    )
}
