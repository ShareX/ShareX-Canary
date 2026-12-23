//! Modal overlays for the Video Editor: Export quality dialog, confirmation dialogs,
//! and keyboard shortcuts cheat-sheet.

use nsh_base::button;
use nsh_core::{element::FontWeight, geometry::px, prelude::*};
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button};
use sharex_theme::Rgba8;

fn backdrop_color() -> Hsla {
    Rgba8 { r: 0, g: 0, b: 0, a: 196 }.to_hsla()
}

fn dialog_card(t: ShareXTheme) -> View {
    view()
        .p_5()
        .gap_4()
        .min_w(px(360.0))
        .max_w(px(520.0))
        .rounded(px(10.0))
        .bg(move || t.bg_popup())
        .border_1()
        .border_color(move || t.border())
}

/// Export quality selector overlay (`Original`, `1080p`, `720p` — never upscaling).
pub fn export_dialog_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    heights: Signal<Vec<u32>>,
    selected_height: Signal<u32>,
    on_cancel: impl Fn() + Copy + 'static,
    on_export: impl Fn(u32) + Copy + 'static,
) -> impl IntoElement {
    when(
        move || open.get(),
        move || {
            let options = move || {
                let mut opts: Vec<u32> = vec![0];
                opts.extend(heights.get());
                opts
            };
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .items_center()
                .justify_center()
                .bg(backdrop_color)
                .child(
                    dialog_card(t)
                        .child(
                            text(move || tr(tl::VideoEditor_Export).to_owned())
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .gap_2()
                                .child(
                                    text(move || tr(tl::VideoEditor_Quality).to_owned())
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary()),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .children(options().into_iter().map(|h| {
                                            let label = if h == 0 {
                                                tr(tl::VideoEditor_Original).to_owned()
                                            } else {
                                                format!("{h}p")
                                            };
                                            button()
                                                .on_press(move || selected_height.set(h))
                                                .px_3()
                                                .h(px(32.0))
                                                .rounded(px(6.0))
                                                .border_1()
                                                .bg(move || {
                                                    if selected_height.get() == h {
                                                        t.accent()
                                                    } else {
                                                        t.control_bg()
                                                    }
                                                })
                                                .border_color(move || {
                                                    if selected_height.get() == h {
                                                        t.accent_border()
                                                    } else {
                                                        t.control_border()
                                                    }
                                                })
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    text(label)
                                                        .text_size(px(13.0))
                                                        .text_color(move || {
                                                            if selected_height.get() == h {
                                                                t.accent_fg()
                                                            } else {
                                                                t.text()
                                                            }
                                                        }),
                                                )
                                        })),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_Cancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                ))
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_Export),
                                    ActionVariant::Primary,
                                    move || on_export(selected_height.get_untracked()),
                                )),
                        ),
                )
        },
    )
}

/// Confirmation dialog for discarding unexported edits before opening another video.
pub fn open_confirm_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    on_keep: impl Fn() + Copy + 'static,
    on_open: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || open.get(),
        move || {
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .items_center()
                .justify_center()
                .bg(backdrop_color)
                .child(
                    dialog_card(t)
                        .child(
                            text(move || tr(tl::VideoEditor_UnexportedEdit).to_owned())
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            text(move || tr(tl::VideoEditor_DiscardEditPrompt).to_owned())
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_KeepEditing),
                                    ActionVariant::Secondary,
                                    on_keep,
                                ))
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_OpenVideo),
                                    ActionVariant::Primary,
                                    on_open,
                                )),
                        ),
                )
        },
    )
}

/// Confirmation dialog when closing with unexported edits or an active export.
pub fn quit_confirm_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    exporting: Signal<bool>,
    on_cancel: impl Fn() + Copy + 'static,
    on_quit: impl Fn() + Copy + 'static,
    on_export: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || open.get(),
        move || {
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .items_center()
                .justify_center()
                .bg(backdrop_color)
                .child(
                    dialog_card(t)
                        .child(
                            text(move || {
                                if exporting.get() {
                                    tr(tl::VideoEditor_Exporting).to_owned()
                                } else {
                                    tr(tl::VideoEditor_UnexportedEdit).to_owned()
                                }
                            })
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.text()),
                        )
                        .child(
                            text(move || {
                                if exporting.get() {
                                    tr(tl::VideoEditor_ExportRunningQuitPrompt).to_owned()
                                } else {
                                    tr(tl::VideoEditor_UnexportedQuitPrompt).to_owned()
                                }
                            })
                            .text_size(px(13.0))
                            .text_color(move || t.text_secondary()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_Cancel),
                                    ActionVariant::Secondary,
                                    on_cancel,
                                ))
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_Quit),
                                    ActionVariant::Secondary,
                                    on_quit,
                                ))
                                .child(when(
                                    move || !exporting.get(),
                                    move || {
                                        action_button(
                                            t,
                                            tr(tl::VideoEditor_Export),
                                            ActionVariant::Primary,
                                            on_export,
                                        )
                                    },
                                )),
                        ),
                )
        },
    )
}

/// Keyboard shortcuts cheat-sheet overlay (`?`).
pub fn shortcuts_overlay(
    t: ShareXTheme,
    open: Signal<bool>,
    on_close: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || open.get(),
        move || {
            let rows: [(&str, sharex_l10n::Key); 19] = [
                ("Space", tl::VideoEditor_PlayPause),
                ("0–9", tl::VideoEditor_JumpPercent),
                ("← / →", tl::VideoEditor_MovePlayhead1s),
                ("Shift ← / →", tl::VideoEditor_MovePlayhead5s),
                ("Alt ← / →", tl::VideoEditor_StepOneFrame),
                ("[ / ]", tl::VideoEditor_PrevNextClipEdge),
                ("S", tl::VideoEditor_SplitAtPlayhead),
                ("X / Del", tl::VideoEditor_RemoveClip),
                ("Alt [ / ]", tl::VideoEditor_MoveClipEarlierLater),
                ("Ctrl Space", tl::VideoEditor_ClipStartToPlayhead),
                ("Ctrl Shift Space", tl::VideoEditor_ClipEndToPlayhead),
                ("Ctrl Z", tl::VideoEditor_UndoRedo),
                ("Z", tl::VideoEditor_ZoomToClip),
                ("F", tl::VideoEditor_SaveFramePng),
                ("Ctrl O", tl::VideoEditor_OpenAVideo),
                ("Ctrl Shift O", tl::VideoEditor_AddVideoAfterClip),
                ("Ctrl S", tl::VideoEditor_Export),
                ("Q", tl::VideoEditor_Quit),
                ("?", tl::VideoEditor_ShowShortcuts),
            ];
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .items_center()
                .justify_center()
                .bg(backdrop_color)
                .on_press_down(on_close)
                .child(
                    dialog_card(t)
                        .min_w(px(460.0))
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .pb_2()
                                .child(
                                    text(move || tr(tl::VideoEditor_KeyboardShortcuts).to_owned())
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                )
                                .child(action_button(
                                    t,
                                    tr(tl::VideoEditor_Cancel),
                                    ActionVariant::Ghost,
                                    on_close,
                                )),
                        )
                        .children(rows.into_iter().map(|(keys, label)| {
                            view()
                                .flex_row()
                                .items_center()
                                .gap_4()
                                .child(
                                    view().w(px(130.0)).items_end().child(
                                        text(keys)
                                            .text_size(px(12.0))
                                            .text_color(move || t.accent()),
                                    ),
                                )
                                .child(
                                    text(move || tr(label).to_owned())
                                        .text_size(px(12.0))
                                        .text_color(move || t.text()),
                                )
                        })),
                )
        },
    )
}
