//! Editor overlays: toast notification, right-click context menu, Insert Image placement dialog,
//! Exit confirmation dialog, Crop confirmation bar, and inline Text/SpeechBalloon editor.

use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::element::desktop::MenuItem;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_annotate::{Editor, Rect};
use sharex_icons::app as i;
use sharex_l10n::{image_editor as s, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, icon, section_heading, shortcut_text,
    status_badge,
};
use std::path::PathBuf;

/// Answer to the unsaved-changes exit dialog (`ConfirmationDialogView`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitAnswer {
    Yes,
    No,
}

/// Which keyboard letter answers Yes/No (`ConfirmationDialogView.OnTopLevelKeyDown`).
pub fn exit_answer_for_key(
    key: &str,
    typed: Option<&str>,
    yes: &str,
    no: &str,
) -> Option<ExitAnswer> {
    fn first_letter(label: &str) -> Option<String> {
        label.chars().next().map(|c| c.to_lowercase().collect())
    }
    let typed: Option<String> = typed.filter(|t| !t.is_empty()).map(str::to_lowercase);
    let answers = |physical: &str, label: &str, other: &str| {
        if key.eq_ignore_ascii_case(physical) {
            return true;
        }
        let (Some(t), Some(first)) = (typed.as_deref(), first_letter(label)) else {
            return false;
        };
        first_letter(other).as_deref() != Some(first.as_str()) && t == first
    };
    if answers("y", yes, no) {
        Some(ExitAnswer::Yes)
    } else if answers("n", no, yes) {
        Some(ExitAnswer::No)
    } else {
        None
    }
}

/// Toast notification shown above the bottom toolbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastNotification {
    pub icon: Option<&'static str>,
    pub text: String,
}

/// Placement choices in `InsertImageDialogView`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertPlacement {
    Center,
    CanvasExpandDown,
    CanvasExpandRight,
}

/// Pending image waiting for placement choice in `InsertImageDialogView`.
#[derive(Clone, Debug)]
pub struct PendingInsertImage {
    pub image: RgbaImage,
    pub path: Option<PathBuf>,
}

impl PartialEq for PendingInsertImage {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.image.dimensions() == other.image.dimensions()
            && self.image.as_raw() == other.image.as_raw()
    }
}
impl Eq for PendingInsertImage {}

/// Builds the `EditorContextMenu` items with ShareX labels, shortcuts, and disabled states.
#[allow(clippy::too_many_arguments)]
pub fn build_context_menu_items(
    editor: &Editor,
    toolbars_hidden: bool,
    on_undo: impl Fn() + Copy + 'static,
    on_redo: impl Fn() + Copy + 'static,
    on_delete: impl Fn() + Copy + 'static,
    on_delete_all: impl Fn() + Copy + 'static,
    on_flatten: impl Fn() + Copy + 'static,
    on_cut: impl Fn() + Copy + 'static,
    on_copy: impl Fn() + Copy + 'static,
    on_paste: impl Fn() + Copy + 'static,
    on_duplicate: impl Fn() + Copy + 'static,
    on_bring_front: impl Fn() + Copy + 'static,
    on_bring_forward: impl Fn() + Copy + 'static,
    on_send_backward: impl Fn() + Copy + 'static,
    on_send_back: impl Fn() + Copy + 'static,
    on_toggle_toolbars: impl Fn() + Copy + 'static,
) -> Vec<MenuItem> {
    let has_selection = editor.selected().is_some();
    let has_annotations = !editor.document.annotations.is_empty();
    let toggle_label = if toolbars_hidden {
        tr(s::MainViewModel_ShowToolbars)
    } else {
        tr(s::MainViewModel_HideToolbars)
    };

    vec![
        MenuItem::new(tr(s::EditorView_Undo))
            .shortcut(shortcut_text("Ctrl+Z").as_ref())
            .disabled(!editor.can_undo())
            .on_select(on_undo),
        MenuItem::new(tr(s::EditorView_Redo))
            .shortcut(shortcut_text("Ctrl+Y").as_ref())
            .disabled(!editor.can_redo())
            .on_select(on_redo),
        MenuItem::separator(),
        MenuItem::new(tr(s::EditorView_Delete))
            .shortcut("Delete")
            .disabled(!has_selection)
            .on_select(on_delete),
        MenuItem::new(tr(s::EditorView_Deleteall))
            .shortcut("Shift+Delete")
            .disabled(!has_annotations)
            .on_select(on_delete_all),
        MenuItem::new(tr(s::EditorView_Flatten))
            .shortcut(shortcut_text("Ctrl+Shift+F").as_ref())
            .disabled(!has_annotations)
            .on_select(on_flatten),
        MenuItem::separator(),
        MenuItem::new(tr(s::EditorView_Cut))
            .shortcut(shortcut_text("Ctrl+X").as_ref())
            .disabled(!has_selection)
            .on_select(on_cut),
        MenuItem::new(tr(s::EditorView_Copy))
            .shortcut(shortcut_text("Ctrl+Shift+C").as_ref())
            .disabled(!has_selection)
            .on_select(on_copy),
        MenuItem::new(tr(s::EditorView_Paste))
            .shortcut(shortcut_text("Ctrl+V").as_ref())
            .on_select(on_paste),
        MenuItem::new(tr(s::EditorView_Duplicate))
            .shortcut(shortcut_text("Ctrl+D").as_ref())
            .disabled(!has_selection)
            .on_select(on_duplicate),
        MenuItem::separator(),
        MenuItem::new(tr(s::EditorView_Bringtofront))
            .shortcut("Home")
            .disabled(!has_selection)
            .on_select(on_bring_front),
        MenuItem::new(tr(s::EditorView_Bringforward))
            .shortcut("PageUp")
            .disabled(!has_selection)
            .on_select(on_bring_forward),
        MenuItem::new(tr(s::EditorView_Sendbackward))
            .shortcut("PageDown")
            .disabled(!has_selection)
            .on_select(on_send_backward),
        MenuItem::new(tr(s::EditorView_Sendtoback))
            .shortcut("End")
            .disabled(!has_selection)
            .on_select(on_send_back),
        MenuItem::separator(),
        MenuItem::new(toggle_label)
            .shortcut(shortcut_text("Ctrl+H").as_ref())
            .on_select(on_toggle_toolbars),
    ]
}

/// Bottom-centered toast banner (`Border.app-toast`), click to dismiss.
pub fn toast_overlay(t: ShareXTheme, toast: Signal<Option<ToastNotification>>) -> impl IntoElement {
    when(
        move || toast.with(Option::is_some),
        move || {
            view()
                .absolute()
                .bottom(px(68.0))
                .left_0()
                .right_0()
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(
                    button()
                        .test_id("toast-overlay")
                        .on_press(move || toast.set(None))
                        .px_4()
                        .py_2()
                        .rounded(px(8.0))
                        .bg(move || t.bg_popup())
                        .border_1()
                        .border_color(move || t.border())
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(when(
                            move || toast.with(|n| n.as_ref().and_then(|v| v.icon).is_some()),
                            move || {
                                let icon_key = toast
                                    .with(|n| n.as_ref().and_then(|v| v.icon))
                                    .unwrap_or(i::CHECK);
                                view()
                                    .text_color(move || t.accent())
                                    .child(icon(icon_key, 18.0))
                            },
                        ))
                        .child(
                            text(move || {
                                toast.with(|n| {
                                    n.as_ref().map(|v| v.text.clone()).unwrap_or_default()
                                })
                            })
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                        ),
                )
        },
    )
}

/// Exit confirmation modal (`ConfirmationDialogView`).
pub fn confirm_exit_modal(
    t: ShareXTheme,
    open: Signal<bool>,
    on_answer: impl Fn(ExitAnswer) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || open.get(),
        move || {
            view()
                .absolute()
                .inset_0()
                .bg(Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.45,
                })
                .items_center()
                .justify_center()
                .on_key_down(move |e: &KeyEvent| {
                    if e.key == "Escape" {
                        open.set(false);
                        on_cancel();
                    } else if let Some(ans) = exit_answer_for_key(
                        e.key.as_str(),
                        None,
                        tr(s::ConfirmationDialogView_Yes),
                        tr(s::ConfirmationDialogView_No),
                    ) {
                        open.set(false);
                        on_answer(ans);
                    }
                })
                .child(
                    card(t)
                        .w(px(400.0))
                        .p_0()
                        .gap_0()
                        .bg(move || t.bg_panel())
                        .child(
                            view()
                                .px_4()
                                .py_2()
                                .bg(move || t.bg_toolbar())
                                .border_b_1()
                                .border_color(move || t.border())
                                .child(section_heading(t, tr(s::ConfirmationDialogView_Title))),
                        )
                        .child(
                            view()
                                .p_5()
                                .flex_row()
                                .items_center()
                                .gap_4()
                                .child(
                                    view()
                                        .text_color(move || t.accent())
                                        .child(icon(i::WARNING, 32.0)),
                                )
                                .child(
                                    view().flex_1().child(
                                        text(tr(s::ConfirmationDialogView_Message))
                                            .text_size(px(13.0))
                                            .text_color(move || t.text()),
                                    ),
                                ),
                        )
                        .child(
                            view()
                                .px_3()
                                .py_2()
                                .bg(move || t.bg_toolbar())
                                .border_t_1()
                                .border_color(move || t.border())
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(action_button(
                                    t,
                                    tr(s::ConfirmationDialogView_Yes),
                                    ActionVariant::Primary,
                                    move || {
                                        open.set(false);
                                        on_answer(ExitAnswer::Yes);
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::ConfirmationDialogView_No),
                                    ActionVariant::Secondary,
                                    move || {
                                        open.set(false);
                                        on_answer(ExitAnswer::No);
                                    },
                                ))
                                .child(action_button(
                                    t,
                                    tr(s::ConfirmationDialogView_Cancel),
                                    ActionVariant::Secondary,
                                    move || {
                                        open.set(false);
                                        on_cancel();
                                    },
                                )),
                        ),
                )
        },
    )
}

/// Insert Image placement dialog (`InsertImageDialogView`).
pub fn insert_image_modal(
    t: ShareXTheme,
    pending: Signal<Option<PendingInsertImage>>,
    on_choose: impl Fn(PendingInsertImage, InsertPlacement) + Copy + 'static,
) -> impl IntoElement {
    when(
        move || pending.with(Option::is_some),
        move || {
            let option_card = |icon_key: &'static str,
                               title: sharex_l10n::Key,
                               desc: sharex_l10n::Key,
                               placement: InsertPlacement| {
                button()
                    .on_press(move || {
                        if let Some(p) = pending.get_untracked() {
                            pending.set(None);
                            on_choose(p, placement);
                        }
                    })
                    .w_full()
                    .p_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        view()
                            .text_color(move || t.accent())
                            .child(icon(icon_key, 20.0)),
                    )
                    .child(
                        view()
                            .flex_1()
                            .gap_1()
                            .child(
                                text(tr(title))
                                    .text_size(px(13.0))
                                    .text_color(move || t.text()),
                            )
                            .child(
                                text(tr(desc))
                                    .text_size(px(11.0))
                                    .text_color(move || t.text_secondary()),
                            ),
                    )
            };

            view()
                .absolute()
                .inset_0()
                .bg(Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: 0.45,
                })
                .items_center()
                .justify_center()
                .on_key_down(move |e: &KeyEvent| {
                    if e.key == "Escape" {
                        pending.set(None);
                    }
                })
                .child(
                    card(t)
                        .w(px(380.0))
                        .p_0()
                        .gap_0()
                        .bg(move || t.bg_panel())
                        .child(
                            view()
                                .px_4()
                                .py_2()
                                .bg(move || t.bg_toolbar())
                                .border_b_1()
                                .border_color(move || t.border())
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(section_heading(t, tr(s::InsertImageDialogView_Title)))
                                .child(
                                    button()
                                        .on_press(move || pending.set(None))
                                        .size(px(28.0))
                                        .rounded(px(4.0))
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            view()
                                                .text_color(move || t.text())
                                                .child(icon(i::CLOSE, 14.0)),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .p_5()
                                .gap_3()
                                .child(option_card(
                                    i::LOCATE,
                                    s::InsertImageDialogView_Center,
                                    s::InsertImageDialogView_CenterDescription,
                                    InsertPlacement::Center,
                                ))
                                .child(option_card(
                                    i::ARROW_DOWN_TO_LINE,
                                    s::InsertImageDialogView_Below,
                                    s::InsertImageDialogView_BelowDescription,
                                    InsertPlacement::CanvasExpandDown,
                                ))
                                .child(option_card(
                                    i::ARROW_RIGHT_TO_LINE,
                                    s::InsertImageDialogView_Right,
                                    s::InsertImageDialogView_RightDescription,
                                    InsertPlacement::CanvasExpandRight,
                                )),
                        ),
                )
        },
    )
}

/// Crop confirmation floating bar shown while a pending crop region exists.
pub fn crop_confirm_bar(
    t: ShareXTheme,
    crop_rect: impl Fn() -> Option<Rect> + Copy + 'static,
    on_confirm: impl Fn() + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(
        move || crop_rect().is_some(),
        move || {
            let label = move || {
                crop_rect().map_or_else(String::new, |r| {
                    format!(
                        "{}, {}  ({} x {})",
                        r.left.round() as i32,
                        r.top.round() as i32,
                        r.width().round() as i32,
                        r.height().round() as i32
                    )
                })
            };
            view()
                .absolute()
                .bottom(px(64.0))
                .left_0()
                .right_0()
                .items_center()
                .pointer_events(nsh_core::PointerEvents::BoxNone)
                .child(
                    card(t)
                        .test_id("crop-confirm-bar")
                        .p_2()
                        .gap_2()
                        .bg(move || t.bg_toolbar())
                        .flex_row()
                        .items_center()
                        .child(status_badge(t, label))
                        .child(action_button(
                            t,
                            tr(s::EditorView_Crop),
                            ActionVariant::Primary,
                            on_confirm,
                        ))
                        .child(action_button(
                            t,
                            tr(s::NewImageDialogView_Cancel),
                            ActionVariant::Secondary,
                            on_cancel,
                        )),
                )
        },
    )
}

/// Inline text editing bar when creating or editing a `Text` or `SpeechBalloon` annotation.
/// Mounts one auto-focused `input` per text edit and tracks a live `draft` signal so typing
/// updates only the active text preview layer without rebuilding the window or dropping focus.
pub fn inline_text_editor(
    t: ShareXTheme,
    open: impl Fn() -> bool + Copy + 'static,
    draft: Signal<String>,
    on_change: impl Fn(&str) + Copy + 'static,
    on_commit: impl Fn(&str) + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    when(open, move || {
        view()
            .absolute()
            .top(px(108.0))
            .left_0()
            .right_0()
            .items_center()
            .pointer_events(nsh_core::PointerEvents::BoxNone)
            .child(
                card(t)
                    .test_id("inline-text-editor")
                    .w(px(420.0))
                    .p_2()
                    .gap_2()
                    .bg(move || t.bg_panel())
                    .flex_row()
                    .items_center()
                    .child(
                        input()
                            .test_id("inline-text-input")
                            .auto_focus(true)
                            .value(move || draft.get())
                            .on_change(move |txt: &str| {
                                draft.set(txt.to_owned());
                                on_change(txt);
                            })
                            .on_submit(move |txt: &str| {
                                draft.set(txt.to_owned());
                                on_commit(txt);
                            })
                            .placeholder(tr(s::ToolbarCustomizationItemViewModel_Text))
                            .flex_1()
                            .h(px(34.0))
                            .px_2()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.accent())
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    )
                    .child(action_button(
                        t,
                        tr(s::NewImageDialogView_OK),
                        ActionVariant::Primary,
                        move || {
                            let txt = draft.get_untracked();
                            on_commit(&txt);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(s::NewImageDialogView_Cancel),
                        ActionVariant::Secondary,
                        on_cancel,
                    )),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::{ExitAnswer, exit_answer_for_key};

    #[test]
    fn exit_answer_handles_physical_and_translated_keys() {
        assert_eq!(
            exit_answer_for_key("y", Some("y"), "Yes", "No"),
            Some(ExitAnswer::Yes)
        );
        assert_eq!(
            exit_answer_for_key("n", Some("n"), "Yes", "No"),
            Some(ExitAnswer::No)
        );
        assert_eq!(
            exit_answer_for_key("j", Some("J"), "Ja", "Nein"),
            Some(ExitAnswer::Yes)
        );
        assert_eq!(exit_answer_for_key("escape", None, "Yes", "No"), None);
    }
}
