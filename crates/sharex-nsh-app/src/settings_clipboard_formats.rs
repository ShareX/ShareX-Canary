//! Application settings Clipboard formats page (`app_settings/clipboard_formats.rs`) (#2009).

use nsh_base::{button, input};
use nsh_core::{geometry::px, prelude::*};
use sharex_core::settings::ClipboardFormat;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, section_heading};

use crate::{
    settings_task::{Codes, code_button, code_panel, hint_text},
    store_settings::{load_app_config, update_app_config},
};

pub(crate) fn supported_variables_text() -> String {
    tr(m::ClipboardFormatForm_ClipboardFormatForm_Supported_variables___0__and_other_variables_such_as__1__etc_)
        .replace("{0}", &crate::code_menu::UPLOAD_RESULT_TOKENS.join(", "))
        .replace("{1}", "%y, %mo, %d")
}

pub(crate) fn validate(description: &str, format: &str) -> Result<(), sharex_l10n::Key> {
    if description.trim().is_empty() {
        Err(m::ApplicationSettingsWindow_DescriptionCantBeEmpty)
    } else if format.trim().is_empty() {
        Err(m::ApplicationSettingsWindow_FormatCantBeEmpty)
    } else {
        Ok(())
    }
}

/// Clipboard formats page: list of `ClipboardContentFormats`, Add/Edit/Remove, and the format editor with variable menu.
pub(crate) fn clipboard_formats_page(t: ShareXTheme) -> View {
    let items = signal(load_app_config().clipboard_content_formats);
    let selected = signal((!items.get_untracked().is_empty()).then_some(0usize));
    let editing = signal(None::<Option<usize>>);
    let desc_draft = signal(String::new());
    let fmt_draft = signal(String::new());
    let error = signal(None::<sharex_l10n::Key>);
    let menu_open = signal(false);

    let persist = move |next: Vec<ClipboardFormat>| {
        items.set(next.clone());
        update_app_config(move |cfg| cfg.clipboard_content_formats = next);
    };

    let open_editor = move |which: Option<usize>| {
        let current = which
            .and_then(|i| items.get_untracked().get(i).cloned())
            .unwrap_or_default();
        desc_draft.set(current.description);
        fmt_draft.set(current.format);
        error.set(None);
        menu_open.set(false);
        editing.set(Some(which));
    };

    let list_card = card(t)
        .child(each(
            move || items.get().into_iter().enumerate().collect::<Vec<_>>(),
            |(i, f)| format!("{i}:{}:{}", f.description, f.format),
            move |item, _| {
                let (idx, fmt) = item.get_untracked();
                let is_sel = move || selected.get() == Some(idx);
                button()
                    .on_press(move || selected.set(Some(idx)))
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(4.0))
                    .bg(move || if is_sel() { t.accent() } else { t.control_bg() })
                    .border_1()
                    .border_color(move || {
                        if is_sel() {
                            t.accent_border()
                        } else {
                            t.separator()
                        }
                    })
                    .child(
                        view()
                            .gap_1()
                            .child(text(fmt.description).text_size(px(13.0)).text_color(
                                move || if is_sel() { t.accent_fg() } else { t.text() },
                            ))
                            .child(
                                text(fmt.format.replace("\r\n", "\n").replace('\r', "\n"))
                                    .text_size(px(12.0))
                                    .text_color(move || {
                                        if is_sel() {
                                            t.accent_fg()
                                        } else {
                                            t.text_secondary()
                                        }
                                    }),
                            ),
                    )
            },
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::ApplicationSettingsWindow_Add),
                    ActionVariant::Primary,
                    move || {
                        open_editor(None);
                    },
                ))
                .child(
                    view()
                        .opacity(move || {
                            if selected.get().is_some_and(|i| i < items.with(Vec::len)) {
                                1.0_f32
                            } else {
                                0.45_f32
                            }
                        })
                        .child(action_button(
                            t,
                            tr(m::ApplicationSettingsWindow_Edit),
                            ActionVariant::Secondary,
                            move || {
                                if let Some(sel) = selected
                                    .get_untracked()
                                    .filter(|&i| i < items.with_untracked(Vec::len))
                                {
                                    open_editor(Some(sel));
                                }
                            },
                        )),
                )
                .child(
                    view()
                        .opacity(move || {
                            if selected.get().is_some_and(|i| i < items.with(Vec::len)) {
                                1.0_f32
                            } else {
                                0.45_f32
                            }
                        })
                        .child(action_button(
                            t,
                            tr(m::ApplicationSettingsWindow_Remove),
                            ActionVariant::Secondary,
                            move || {
                                let Some(sel) = selected
                                    .get_untracked()
                                    .filter(|&i| i < items.with_untracked(Vec::len))
                                else {
                                    return;
                                };
                                let mut next = items.get_untracked();
                                next.remove(sel);
                                let new_sel = (!next.is_empty()).then(|| sel.min(next.len() - 1));
                                selected.set(new_sel);
                                persist(next);
                            },
                        )),
                ),
        );

    let editor_view = move || {
        let is_edit = editing.get().flatten().is_some();
        let title = tr(if is_edit {
            m::ApplicationSettingsWindow_EditClipboardFormat
        } else {
            m::ApplicationSettingsWindow_AddClipboardFormat
        });
        card(t)
            .child(section_heading(t, title))
            .child(hint_text(t, || {
                tr(m::ApplicationSettingsWindow_CustomizeTheTextCopiedFromCompletedUploads)
                    .to_owned()
            }))
            .child(
                text(tr(m::ApplicationSettingsWindow_Description))
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            )
            .child(
                input()
                    .placeholder(tr(m::ApplicationSettingsWindow_Description))
                    .value(move || desc_draft.get())
                    .on_change(move |v: &str| {
                        desc_draft.set(v.to_owned());
                        if error.get_untracked()
                            == Some(m::ApplicationSettingsWindow_DescriptionCantBeEmpty)
                        {
                            error.set(None);
                        }
                    })
                    .w_full()
                    .h(px(32.0))
                    .px_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text()),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        text(tr(m::ApplicationSettingsWindow_Format))
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    )
                    .child(code_button(t, menu_open)),
            )
            .child(
                input()
                    .placeholder(tr(m::ApplicationSettingsWindow_Format))
                    .multiline(true)
                    .value(move || fmt_draft.get())
                    .on_change(move |v: &str| {
                        fmt_draft.set(v.to_owned());
                        if error.get_untracked()
                            == Some(m::ApplicationSettingsWindow_FormatCantBeEmpty)
                        {
                            error.set(None);
                        }
                    })
                    .on_context_menu(move |_: &ContextMenuEvent| menu_open.update(|v| *v = !*v))
                    .w_full()
                    .h(px(110.0))
                    .p_3()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text()),
            )
            .child(when(
                move || menu_open.get(),
                move || {
                    code_panel(t, Codes::UploadInfo, move |token| {
                        fmt_draft.update(|s| s.push_str(token));
                    })
                },
            ))
            .child(hint_text(t, supported_variables_text))
            .child(hint_text(t, || {
                tr(m::ApplicationSettingsWindow_RightClickToInsertAVariable).to_owned()
            }))
            .child(when(
                move || error.get().is_some(),
                move || {
                    hint_text(t, move || {
                        error.get().map(tr).unwrap_or_default().to_owned()
                    })
                },
            ))
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .child(action_button(
                        t,
                        tr(m::ApplicationSettingsWindow_Save),
                        ActionVariant::Primary,
                        move || {
                            let desc = desc_draft.get_untracked();
                            let fmt = fmt_draft.get_untracked();
                            if let Err(err) = validate(&desc, &fmt) {
                                error.set(Some(err));
                                return;
                            }
                            let mut next = items.get_untracked();
                            let entry = ClipboardFormat::new(desc, fmt);
                            let sel = match editing.get_untracked().flatten() {
                                Some(idx) if idx < next.len() => {
                                    next[idx] = entry;
                                    idx
                                }
                                _ => {
                                    next.push(entry);
                                    next.len() - 1
                                }
                            };
                            selected.set(Some(sel));
                            persist(next);
                            editing.set(None);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(m::ApplicationSettingsWindow_Cancel),
                        ActionVariant::Secondary,
                        move || {
                            editing.set(None);
                        },
                    )),
            )
    };

    view()
        .gap_4()
        .child(section_heading(t, tr(m::ApplicationSettingsWindow_ClipboardFormats)))
        .child(card(t).child(hint_text(t, || tr(m::ApplicationSettingsWindow_TheseFormatsAppearUnderTheCopySubmenuInTheMainWindowContextMenu).to_owned())))
        .child(list_card)
        .child(when(move || editing.get().is_some(), editor_view))
}
