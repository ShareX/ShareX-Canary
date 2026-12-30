//! The list editors of the task settings (#2009): Actions, Watch folders, Uploader filters and the notification
//! buttons. The GPUI app opens most of them in a modal over the window; here the editor is a card that opens under the
//! list, with the same fields, buttons, checks, validation and Save / Cancel.
//!
//! Every list is a JSON array at one path of the task settings, edited as `serde_json::Value`s so the keys this app
//! doesn't know stay as they are.

use nsh_base::button;
use nsh_core::{geometry::px, prelude::*};
use serde_json::{Value, json};
use sharex_core::{
    enums::ToastClickAction,
    external_program::{ExternalProgram, INPUT, OUTPUT},
    settings::NotificationActionButton,
    text::enum_description,
};
use sharex_icons::app as i;
use sharex_l10n::{Key, helpers as h, main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, icon, setting_toggle_row,
};
use sharex_uploaders::UploaderService;

use crate::settings_task::{
    Ctx, Pick, Target, code_button, hint_text, label_text, labelled, pick_into, text_box_with,
};

/// Which list a row edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lists {
    Actions,
    WatchFolders,
    UploaderFilters,
    NotificationButtons,
}

/// One line of a list: an optional check, the text, and the muted text after it.
#[derive(Clone, PartialEq)]
struct Line {
    on: Option<bool>,
    title: String,
    detail: String,
    icon: Option<&'static str>,
}

fn items(ts: Ctx, path: &str) -> Vec<Value> {
    ts.get(path).as_array().cloned().unwrap_or_default()
}

fn set_items(ts: Ctx, path: &'static str, list: Vec<Value>) {
    ts.write(path, Value::Array(list));
}

fn text_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn bool_of(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn extensions_text(v: &Value) -> String {
    v.get("Extensions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn action_of(v: &Value) -> Option<ToastClickAction> {
    serde_json::from_value::<NotificationActionButton>(v.clone())
        .ok()
        .map(|b| b.action)
}

/// `WatchFolderTitle`: "folder — filter — Include subfolders: Yes".
pub(crate) fn watch_folder_title(v: &Value) -> String {
    let sub = if bool_of(v, "IncludeSubdirectories") {
        tr(m::TaskSettingsWindow_Yes)
    } else {
        tr(m::TaskSettingsWindow_No)
    };
    tr(m::TaskSettingsWindow_WatchFolderSummary)
        .replace("{0}", &text_of(v, "FolderPath"))
        .replace("{1}", &text_of(v, "Filter"))
        .replace("{2}", sub)
}

fn action_title(action: ToastClickAction) -> String {
    enum_description("ToastClickAction", action.name()).to_owned()
}

fn line(which: Lists, v: &Value) -> Line {
    match which {
        Lists::Actions => Line {
            on: Some(bool_of(v, "IsActive")),
            title: text_of(v, "Name"),
            detail: format!("\u{2014} {}", text_of(v, "Path")),
            icon: None,
        },
        Lists::WatchFolders => Line {
            on: None,
            title: watch_folder_title(v),
            detail: String::new(),
            icon: None,
        },
        Lists::UploaderFilters => Line {
            on: None,
            title: format!("{} \u{2014} {}", text_of(v, "Uploader"), extensions_text(v)),
            detail: String::new(),
            icon: None,
        },
        Lists::NotificationButtons => {
            let action = action_of(v).unwrap_or(ToastClickAction::CloseNotification);
            Line {
                on: None,
                title: action_title(action),
                detail: String::new(),
                icon: Some(crate::notification::default_icon(action)),
            }
        }
    }
}

/// The selected line when it still exists.
fn chosen(selected: Signal<Option<usize>>, count: usize) -> Option<usize> {
    selected.get().filter(|&n| n < count)
}

/// The list: a line per item, a press selects it, the check of an action's line turns it on or off.
/// The index of a row, as `list` handed it out.
#[derive(Clone, Copy)]
struct At(usize);
impl At {
    fn index(self) -> usize {
        self.0
    }
}

fn list_view(
    t: ShareXTheme,
    which: Lists,
    source: impl Fn() -> Vec<Value> + Copy + 'static,
    selected: Signal<Option<usize>>,
    on_toggle: impl Fn(usize) + Copy + 'static,
    on_select: impl Fn(usize) + Copy + 'static,
) -> View {
    let rows = each(
        move || (0..source().len()).collect::<Vec<usize>>(),
        |i| *i,
        move |idx_sig, _| {
            let at = At(idx_sig.get_untracked());
            let item = computed(move || source().get(at.index()).map(|v| line(which, v)));
            let picked = move || chosen(selected, source().len()) == Some(at.index());
            let mut row = view().flex_row().items_center().gap_2();
            if which == Lists::Actions {
                let on = move || item.get().and_then(|l| l.on).unwrap_or(false);
                row = row.child(
                    button()
                        .on_press(move || on_toggle(at.index()))
                        .w(px(20.0))
                        .h(px(20.0))
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .border_1()
                        .bg(move || if on() { t.accent() } else { t.control_bg() })
                        .border_color(move || {
                            if on() {
                                t.accent_border()
                            } else {
                                t.control_border()
                            }
                        })
                        .child(when(on, move || {
                            view()
                                .text_color(move || t.accent_fg())
                                .child(icon(i::CHECK, 14.0))
                        })),
                );
            }
            let mut body = view().flex_row().items_center().gap_2();
            if which == Lists::NotificationButtons {
                body = body.child(
                    view()
                        .text_color(move || if picked() { t.accent_fg() } else { t.accent() })
                        .child(icon(
                            item.get().and_then(|l| l.icon).unwrap_or(i::CLOSE),
                            16.0,
                        )),
                );
            }
            body = body
                .child(
                    text(move || item.get().map(|l| l.title).unwrap_or_default())
                        .text_size(px(13.0))
                        .text_color(move || if picked() { t.accent_fg() } else { t.text() }),
                )
                .child(
                    text(move || item.get().map(|l| l.detail).unwrap_or_default())
                        .text_size(px(13.0))
                        .text_color(move || {
                            if picked() {
                                t.accent_fg()
                            } else {
                                t.text_secondary()
                            }
                        }),
                );
            row.child(
                button()
                    .on_press(move || on_select(at.index()))
                    .flex_1()
                    .h(px(28.0))
                    .px_2()
                    .items_center()
                    .rounded(px(4.0))
                    .bg(move || {
                        if picked() {
                            t.accent()
                        } else {
                            Hsla::transparent_black()
                        }
                    })
                    .child(body),
            )
        },
    );
    view()
        .w_full()
        .min_h(px(120.0))
        .p_1()
        .rounded(px(4.0))
        .border_1()
        .border_color(move || t.control_border())
        .bg(move || t.control_bg())
        .child(rows)
}

/// A button of a button row: pressed only while `can` says so, dimmed otherwise.
fn row_button(
    t: ShareXTheme,
    label: Key,
    can: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .opacity(move || if can() { 1.0_f32 } else { 0.45_f32 })
        .child(action_button(
            t,
            tr(label),
            ActionVariant::Secondary,
            move || {
                if can() {
                    press();
                }
            },
        ))
}

/// A square button with an icon only (the arrows of the notification buttons editor).
fn icon_button(
    t: ShareXTheme,
    glyph: &'static str,
    can: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    view()
        .opacity(move || if can() { 1.0_f32 } else { 0.45_f32 })
        .child(
            button()
                .on_press(move || {
                    if can() {
                        press();
                    }
                })
                .w(px(32.0))
                .h(px(32.0))
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .child(view().text_color(move || t.text()).child(icon(glyph, 14.0))),
        )
}

/// A labelled text box over its row.
fn field(t: ShareXTheme, label: Key, value: Signal<String>) -> View {
    view()
        .gap_1()
        .child(label_text(t, label))
        .child(text_box_with(
            t,
            Some(480.0),
            tr(label),
            move || value.get(),
            move |v| value.set(v),
        ))
}

/// A check box line.
fn check_line(
    t: ShareXTheme,
    label: Key,
    value: Signal<bool>,
    can: impl Fn() -> bool + Copy + 'static,
) -> View {
    view()
        .opacity(move || if can() { 1.0_f32 } else { 0.45_f32 })
        .child(setting_toggle_row(
            t,
            tr(label),
            move || value.get(),
            move |v| {
                if can() {
                    value.set(v);
                }
            },
        ))
}

/// The editor card: a title that tells Add from Edit, its hint, the fields, an error line, Save and Cancel.
fn editor_card(
    t: ShareXTheme,
    title: impl Fn() -> String + Copy + 'static,
    subtitle: Key,
    body: View,
    error: Signal<String>,
    save: impl Fn() + Copy + 'static,
    cancel: impl Fn() + Copy + 'static,
) -> View {
    card(t)
        .gap_2()
        .child(text(title).text_size(px(16.0)).text_color(move || t.text()))
        .child(hint_text(t, move || tr(subtitle).to_owned()))
        .child(body)
        .child(when(
            move || !error.get().is_empty(),
            move || view().child(hint_text(t, move || error.get())),
        ))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_Save),
                    ActionVariant::Primary,
                    save,
                ))
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_Cancel),
                    ActionVariant::Secondary,
                    cancel,
                )),
        )
}

/// The list editor row of a page.
pub(crate) fn editor(
    t: ShareXTheme,
    ts: Ctx,
    which: Lists,
    label: Option<Key>,
    path: &'static str,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    match which {
        Lists::Actions => actions(t, ts, path, ok),
        Lists::WatchFolders => watch_folders(t, ts, path, ok),
        Lists::UploaderFilters => filters(t, ts, path, ok),
        Lists::NotificationButtons => notification_buttons(t, ts, label, path, ok),
    }
}

// ---- Actions ----------------------------------------------------------------------------------------------------

fn actions(
    t: ShareXTheme,
    ts: Ctx,
    path: &'static str,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    // `AddDefaultExternalPrograms` when the page is built: the image programs found on this system, once by name.
    if ts.target == Target::Default {
        let mut found: Vec<ExternalProgram> = items(ts, path)
            .iter()
            .filter_map(|v| serde_json::from_value(v.clone()).ok())
            .collect();
        let before = found.len();
        sharex_core::external_program::add_default_programs(
            &mut found,
            sharex_core::sys::search_program_path,
        );
        if found.len() != before {
            let mut all = items(ts, path);
            all.extend(
                found[before..]
                    .iter()
                    .filter_map(|p| serde_json::to_value(p).ok()),
            );
            set_items(ts, path, all);
        }
    }
    let source = move || items(ts, path);
    let selected = signal(None::<usize>);
    // `None`: closed; `Some(None)`: a new action; `Some(Some(n))`: the action at n.
    let editing = signal(None::<Option<usize>>);
    let (name, program, args, output_extension, extensions) = (
        signal(String::new()),
        signal(String::new()),
        signal(String::new()),
        signal(String::new()),
        signal(String::new()),
    );
    let (hidden, delete_input) = (signal(false), signal(false));
    let error = signal(String::new());
    let tokens = signal(false);

    let load = move |values: &Value| {
        name.set(text_of(values, "Name"));
        program.set(text_of(values, "Path"));
        args.set(text_of(values, "Args"));
        output_extension.set(text_of(values, "OutputExtension"));
        extensions.set(text_of(values, "Extensions"));
        hidden.set(bool_of(values, "HiddenWindow"));
        delete_input.set(bool_of(values, "DeleteInputFile"));
        error.set(String::new());
    };
    let count = move || source().len();
    let have_selection = move || ok() && chosen(selected, count()).is_some();

    let list = list_view(
        t,
        Lists::Actions,
        source,
        selected,
        move |n| {
            if ok() {
                let mut all = source();
                if let Some(a) = all.get_mut(n) {
                    a["IsActive"] = Value::Bool(!bool_of(a, "IsActive"));
                }
                set_items(ts, path, all);
                selected.set(Some(n));
            }
        },
        move |n| {
            if ok() {
                selected.set(Some(n));
            }
        },
    );
    let buttons = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(row_button(
            t,
            m::TaskSettingsWindow_AddWithEllipsis,
            ok,
            move || {
                load(&serde_json::to_value(ExternalProgram::default()).unwrap_or(Value::Null));
                editing.set(Some(None));
            },
        ))
        .child(row_button(
            t,
            m::TaskSettingsWindow_EditWithEllipsis,
            have_selection,
            move || {
                if let Some(n) = chosen(selected, count())
                    && let Some(v) = source().get(n)
                {
                    load(v);
                    editing.set(Some(Some(n)));
                }
            },
        ))
        .child(row_button(
            t,
            m::TaskSettingsWindow_Duplicate,
            have_selection,
            move || {
                if let Some(n) = chosen(selected, count()) {
                    let mut all = source();
                    let copy = all[n].clone();
                    all.push(copy);
                    selected.set(Some(all.len() - 1));
                    set_items(ts, path, all);
                }
            },
        ))
        .child(row_button(
            t,
            m::TaskSettingsWindow_Remove,
            have_selection,
            move || {
                if let Some(n) = chosen(selected, count()) {
                    let mut all = source();
                    all.remove(n);
                    set_items(ts, path, all);
                    selected.set(None);
                }
            },
        ));

    let save = move || {
        if name.get().trim().is_empty() {
            error.set(tr(m::ActionsForm_btnOK_Click_Name_can_t_be_empty_).to_owned());
            return;
        }
        if program.get().trim().is_empty() {
            error.set(tr(m::ActionsForm_btnOK_Click_File_path_can_t_be_empty_).to_owned());
            return;
        }
        let mut all = source();
        let at = editing.get().flatten().filter(|&n| n < all.len());
        let mut value = match at {
            Some(n) => all[n].clone(),
            None => {
                // A new action starts on.
                let mut v = serde_json::to_value(ExternalProgram {
                    is_active: true,
                    ..Default::default()
                })
                .unwrap_or(Value::Null);
                v["IsActive"] = Value::Bool(true);
                v
            }
        };
        value["Name"] = json!(name.get());
        value["Path"] = json!(program.get());
        value["Args"] = json!(args.get());
        value["OutputExtension"] = json!(output_extension.get());
        value["Extensions"] = json!(extensions.get());
        value["HiddenWindow"] = json!(hidden.get());
        value["DeleteInputFile"] = json!(delete_input.get() && !output_extension.get().is_empty());
        let now = match at {
            Some(n) => {
                all[n] = value;
                n
            }
            None => {
                all.push(value);
                all.len() - 1
            }
        };
        set_items(ts, path, all);
        selected.set(Some(now));
        editing.set(None);
    };

    let panel = move || {
        let token_chips = move || {
            view()
        .flex_row()
        .flex_wrap()
        .gap_1()
        .child(choice_chip(t, format!("{INPUT} \u{2014} {}", tr(h::ActionsCodeMenuEntry_FilePath_File_path)), || false, move || args.update(|a| a.push_str(INPUT))))
        .child(choice_chip(
            t,
            format!("{OUTPUT} \u{2014} {}", tr(h::ActionsCodeMenuEntry_OutputFilePath_File_path_without_extension____Output_file_name_extension_)),
            || false,
            move || args.update(|a| a.push_str(OUTPUT)),
        ))
        };
        let body = view()
            .gap_2()
            .child(field(t, m::TaskSettingsWindow_Name, name))
            .child(
                view()
                    .gap_1()
                    .child(label_text(t, m::TaskSettingsWindow_FilePath))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(text_box_with(
                                t,
                                Some(400.0),
                                tr(m::TaskSettingsWindow_FilePath),
                                move || program.get(),
                                move |v| program.set(v),
                            ))
                            .child(action_button(
                                t,
                                tr(m::TaskSettingsWindow_BrowseWithEllipsis),
                                ActionVariant::Secondary,
                                move || {
                                    pick_into(Pick::Program, move |p| {
                                        program.set(p);
                                        error.set(String::new());
                                    })
                                },
                            )),
                    ),
            )
            .child(
                view()
                    .gap_1()
                    .child(label_text(t, m::TaskSettingsWindow_Arguments))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(code_button(t, tokens))
                            .child(text_box_with(
                                t,
                                Some(440.0),
                                tr(m::TaskSettingsWindow_Arguments),
                                move || args.get(),
                                move |v| args.set(v),
                            )),
                    )
                    .child(when(move || tokens.get(), token_chips))
                    .child(hint_text(t, move || {
                        tr(m::TaskSettingsWindow_RightClickToInsertAnInputOrOutputFileToken)
                            .to_owned()
                    })),
            )
            .child(field(
                t,
                m::TaskSettingsWindow_OutputFileNameExtensionEmptyUsesTheSameFileName,
                output_extension,
            ))
            .child(field(
                t,
                m::TaskSettingsWindow_ExtensionFilterExampleJpgPngMp4,
                extensions,
            ))
            .child(check_line(
                t,
                m::TaskSettingsWindow_HiddenWindow,
                hidden,
                || true,
            ))
            .child(check_line(
                t,
                m::TaskSettingsWindow_DeleteInputFile,
                delete_input,
                move || !output_extension.get().is_empty(),
            ));
        let title = move || {
            tr(if editing.get().flatten().is_some() {
                m::TaskSettingsWindow_EditAction
            } else {
                m::TaskSettingsWindow_AddAction
            })
            .to_owned()
        };
        editor_card(
            t,
            title,
            m::TaskSettingsWindow_RunAnExternalProgramAsPartOfACaptureWorkflow,
            body,
            error,
            save,
            move || editing.set(None),
        )
    };
    view()
        .gap_2()
        .child(list)
        .child(buttons)
        .child(when(move || editing.get().is_some(), panel))
}

// ---- Watch folders ----------------------------------------------------------------------------------------------

fn watch_folders(
    t: ShareXTheme,
    ts: Ctx,
    path: &'static str,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    let source = move || items(ts, path);
    let selected = signal(None::<usize>);
    let editing = signal(None::<Option<usize>>);
    let (folder, filter) = (signal(String::new()), signal(String::new()));
    let (subdirectories, move_to_screenshots) = (signal(false), signal(false));
    let error = signal(String::new());
    let count = move || source().len();
    let have_selection = move || ok() && chosen(selected, count()).is_some();
    let load = move |v: &Value| {
        folder.set(text_of(v, "FolderPath"));
        filter.set(text_of(v, "Filter"));
        subdirectories.set(bool_of(v, "IncludeSubdirectories"));
        move_to_screenshots.set(bool_of(v, "MoveFilesToScreenshotsFolder"));
        error.set(String::new());
    };

    let list = list_view(
        t,
        Lists::WatchFolders,
        source,
        selected,
        |_| {},
        move |n| {
            if ok() {
                selected.set(Some(n));
            }
        },
    );
    let buttons = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(row_button(t, m::TaskSettingsWindow_AddWithEllipsis, ok, move || {
            load(&json!({ "FolderPath": "", "Filter": "", "IncludeSubdirectories": false, "MoveFilesToScreenshotsFolder": false }));
            editing.set(Some(None));
        }))
        .child(row_button(t, m::TaskSettingsWindow_EditWithEllipsis, have_selection, move || {
            if let Some(n) = chosen(selected, count())
                && let Some(v) = source().get(n)
            {
                load(v);
                editing.set(Some(Some(n)));
            }
        }))
        .child(row_button(t, m::TaskSettingsWindow_Remove, have_selection, move || {
            if let Some(n) = chosen(selected, count()) {
                let mut all = source();
                all.remove(n);
                set_items(ts, path, all);
                selected.set(None);
            }
        }));

    let save = move || {
        let mut all = source();
        let at = editing.get().flatten().filter(|&n| n < all.len());
        let mut value = match at {
            Some(n) => all[n].clone(),
            None => json!({}),
        };
        value["FolderPath"] = json!(folder.get());
        value["Filter"] = json!(filter.get());
        value["IncludeSubdirectories"] = json!(subdirectories.get());
        value["MoveFilesToScreenshotsFolder"] = json!(move_to_screenshots.get());
        let now = match at {
            Some(n) => {
                all[n] = value;
                n
            }
            None => {
                all.push(value);
                all.len() - 1
            }
        };
        set_items(ts, path, all);
        selected.set(Some(now));
        editing.set(None);
    };
    let panel = move || {
        let body = view()
            .gap_2()
            .child(
                view()
                    .gap_1()
                    .child(label_text(t, m::TaskSettingsWindow_FolderPath))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(text_box_with(
                                t,
                                Some(400.0),
                                tr(m::TaskSettingsWindow_FolderPath),
                                move || folder.get(),
                                move |v| folder.set(v),
                            ))
                            .child(action_button(
                                t,
                                tr(m::TaskSettingsWindow_BrowseWithEllipsis),
                                ActionVariant::Secondary,
                                move || pick_into(Pick::WatchFolder, move |p| folder.set(p)),
                            )),
                    ),
            )
            .child(field(t, m::TaskSettingsWindow_Filter, filter))
            .child(hint_text(t, move || {
                tr(m::TaskSettingsWindow_ExamplePng).to_owned()
            }))
            .child(check_line(
                t,
                m::TaskSettingsWindow_IncludeSubdirectories,
                subdirectories,
                || true,
            ))
            .child(check_line(
                t,
                m::TaskSettingsWindow_MoveFileToScreenshotsFolder,
                move_to_screenshots,
                || true,
            ));
        let title = move || {
            tr(if editing.get().flatten().is_some() {
                m::TaskSettingsWindow_EditWatchFolder
            } else {
                m::TaskSettingsWindow_AddWatchFolder
            })
            .to_owned()
        };
        editor_card(
            t,
            title,
            m::TaskSettingsWindow_UploadFilesWhenTheyAreCreatedInThisFolder,
            body,
            error,
            save,
            move || editing.set(None),
        )
    };
    view()
        .gap_2()
        .child(list)
        .child(buttons)
        .child(when(move || editing.get().is_some(), panel))
}

// ---- Uploader filters -------------------------------------------------------------------------------------------

/// All generic uploader services sorted by their localized name.
fn services() -> &'static [UploaderService] {
    static SERVICES: std::sync::OnceLock<Vec<UploaderService>> = std::sync::OnceLock::new();
    SERVICES.get_or_init(|| {
        let mut all = UploaderService::all();
        all.sort_by_key(|s| s.service_name());
        all
    })
}

fn service_index(identifier: &str) -> Option<usize> {
    services()
        .iter()
        .position(|s| s.identifier().eq_ignore_ascii_case(identifier))
}

/// `UploaderFilter.SetExtensions`: a comma separated list.
fn extension_values(text: &str) -> Vec<Value> {
    text.split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(|e| Value::String(e.to_owned()))
        .collect()
}

fn filters(
    t: ShareXTheme,
    ts: Ctx,
    path: &'static str,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    let source = move || items(ts, path);
    let selected = signal(None::<usize>);
    let service = signal(0_usize);
    let extensions = signal(String::new());
    let count = move || source().len();
    let have_selection = move || ok() && chosen(selected, count()).is_some();
    // Picking a filter puts its uploader and extensions into the editor under the list.
    let show = move |v: &Value| {
        if let Some(n) = service_index(&text_of(v, "Uploader")) {
            service.set(n);
        }
        extensions.set(extensions_text(v));
    };
    let build = move || json!({ "Uploader": services()[service.get().min(services().len() - 1)].identifier(), "Extensions": extension_values(&extensions.get()) });

    let list = list_view(
        t,
        Lists::UploaderFilters,
        source,
        selected,
        |_| {},
        move |n| {
            if ok() {
                selected.set(Some(n));
                if let Some(v) = source().get(n) {
                    show(v);
                }
            }
        },
    );
    let mut chips = view().flex_row().flex_wrap().gap_1().justify_end();
    for (n, s) in services().iter().enumerate() {
        chips = chips.child(choice_chip(
            t,
            s.service_name(),
            move || service.get() == n,
            move || {
                if ok() {
                    service.set(n);
                }
            },
        ));
    }
    let buttons = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(row_button(t, m::TaskSettingsWindow_Add, ok, move || {
            let mut all = source();
            all.push(build());
            selected.set(Some(all.len() - 1));
            set_items(ts, path, all);
        }))
        .child(row_button(
            t,
            m::TaskSettingsWindow_Update,
            have_selection,
            move || {
                if let Some(n) = chosen(selected, count()) {
                    let mut all = source();
                    all[n] = build();
                    set_items(ts, path, all);
                }
            },
        ))
        .child(row_button(
            t,
            m::TaskSettingsWindow_Remove,
            have_selection,
            move || {
                if let Some(n) = chosen(selected, count()) {
                    let mut all = source();
                    all.remove(n);
                    // The one now at its place, or the last, is selected and shown.
                    let next = (!all.is_empty()).then(|| n.min(all.len() - 1));
                    let shown = next.and_then(|k| all.get(k).cloned());
                    set_items(ts, path, all);
                    selected.set(next);
                    if let Some(v) = shown {
                        show(&v);
                    }
                }
            },
        ));
    view()
        .gap_2()
        .child(list)
        .child(labelled(t, Some(m::TaskSettingsWindow_Uploader), chips))
        .child(labelled(
            t,
            Some(m::TaskSettingsWindow_Extensions),
            text_box_with(
                t,
                Some(300.0),
                tr(m::TaskSettingsWindow_Extensions),
                move || extensions.get(),
                move |v| {
                    if ok() {
                        extensions.set(v);
                    }
                },
            ),
        ))
        .child(hint_text(t, move || {
            tr(m::TaskSettingsWindow_SeparateExtensionsWithCommasForExamplePngJpgJpeg).to_owned()
        }))
        .child(buttons)
}

// ---- Notification buttons ---------------------------------------------------------------------------------------

/// The buttons the editor starts with: the saved ones, each action once, in order.
pub(crate) fn editable(buttons: &[Value]) -> Vec<Value> {
    let mut seen = Vec::new();
    buttons
        .iter()
        .filter(|v| match action_of(v) {
            Some(a) if !seen.contains(&a) => {
                seen.push(a);
                true
            }
            _ => false,
        })
        .cloned()
        .collect()
}

/// The actions Add... offers: those not listed yet, in the enum's order.
pub(crate) fn addable(items: &[Value]) -> Vec<ToastClickAction> {
    ToastClickAction::ALL
        .iter()
        .copied()
        .filter(|a| !items.iter().any(|v| action_of(v) == Some(*a)))
        .collect()
}

fn notification_buttons(
    t: ShareXTheme,
    ts: Ctx,
    label: Option<Key>,
    path: &'static str,
    ok: impl Fn() -> bool + Copy + 'static,
) -> View {
    let draft = signal(Vec::<Value>::new());
    let selected = signal(None::<usize>);
    let editing = signal(false);
    let add_open = signal(false);
    let source = move || draft.get();
    let count = move || draft.with(Vec::len);
    let can_add = move || !addable(&draft.get()).is_empty();
    let can_remove = move || chosen(selected, count()).is_some();
    let can_up = move || chosen(selected, count()).is_some_and(|n| n > 0);
    let can_down = move || chosen(selected, count()).is_some_and(|n| n + 1 < count());

    let open = move || {
        let items = editable(&items(ts, path));
        selected.set((!items.is_empty()).then_some(0));
        draft.set(items);
        add_open.set(false);
        editing.set(true);
    };
    let head = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .py_1()
        .child(label_text(
            t,
            label.unwrap_or(m::TaskSettingsWindow_NotificationButtonsLabel),
        ))
        .child(
            view()
                .opacity(move || if ok() { 1.0_f32 } else { 0.45_f32 })
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_ConfigureWithEllipsis),
                    ActionVariant::Secondary,
                    move || {
                        if ok() {
                            open();
                        }
                    },
                )),
        );

    let panel = move || {
        let list = list_view(
            t,
            Lists::NotificationButtons,
            source,
            selected,
            |_| {},
            move |n| selected.set(Some(n)),
        );
        let move_by = move |offset: isize| {
            if let Some(n) = chosen(selected, count())
                && let Some(to) = n.checked_add_signed(offset).filter(|&to| to < count())
            {
                draft.update(|d| d.swap(n, to));
                selected.set(Some(to));
            }
        };
        let add_chips = move || {
            let mut add_chips = view().flex_row().flex_wrap().gap_1();
            for action in ToastClickAction::ALL.iter().copied() {
                let listed = move || draft.with(|d| d.iter().any(|v| action_of(v) == Some(action)));
                add_chips = add_chips.child(when(move || !listed(), move || {
            choice_chip(t, action_title(action), || false, move || {
                draft.update(|d| d.push(json!({ "Action": action.name(), "Label": Value::Null, "Icon": Value::Null, "DismissNotification": true })));
                selected.set(Some(count() - 1));
                add_open.set(false);
            })
        }));
            }
            add_chips
        };
        let tools = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(row_button(
                t,
                m::TaskSettingsWindow_AddWithEllipsis,
                can_add,
                move || add_open.update(|v| *v = !*v),
            ))
            .child(row_button(
                t,
                m::TaskSettingsWindow_Remove,
                can_remove,
                move || {
                    if let Some(n) = chosen(selected, count()) {
                        draft.update(|d| {
                            d.remove(n);
                        });
                        // The button now at its place (or the last) is selected.
                        selected.set((count() > 0).then(|| n.min(count() - 1)));
                    }
                },
            ))
            .child(icon_button(t, i::CHEVRON_UP, can_up, move || move_by(-1)))
            .child(icon_button(t, i::CHEVRON_DOWN, can_down, move || {
                move_by(1)
            }));
        let body = view()
        .gap_2()
        .child(tools)
        .child(when(move || add_open.get(), add_chips))
        .child(list)
        .child(when(move || count() == 0, move || hint_text(t, move || tr(m::TaskSettingsWindow_NoButtonsConfiguredTheNotificationToolbarWillBeHidden).to_owned())));
        let save = move || {
            let items = draft.get();
            ts.write(path, Value::Array(items));
            editing.set(false);
        };
        editor_card(
            t,
            move || tr(m::TaskSettingsWindow_NotificationButtons).to_owned(),
            m::TaskSettingsWindow_ChooseTheActionsShownAtTheBottomOfAfterCaptureNotifications,
            body,
            signal(String::new()),
            save,
            move || editing.set(false),
        )
    };
    view()
        .gap_2()
        .child(head)
        .child(when(move || editing.get(), panel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(action: ToastClickAction) -> Value {
        serde_json::to_value(NotificationActionButton {
            action,
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn the_editor_lists_each_action_once() {
        let saved = vec![
            button(ToastClickAction::Upload),
            button(ToastClickAction::CopyUrl),
            button(ToastClickAction::Upload),
        ];
        let items = editable(&saved);
        assert_eq!(items.len(), 2);
        assert_eq!(action_of(&items[0]), Some(ToastClickAction::Upload));
    }

    #[test]
    fn add_offers_the_actions_not_listed_in_the_enums_order() {
        let items = vec![button(ToastClickAction::CloseNotification)];
        let offered = addable(&items);
        assert_eq!(offered.len(), ToastClickAction::ALL.len() - 1);
        assert!(!offered.contains(&ToastClickAction::CloseNotification));
        assert_eq!(offered[0], ToastClickAction::AnnotateImage);
    }

    #[test]
    fn watch_folder_titles_follow_the_summary_format() {
        let v =
            json!({ "FolderPath": "/tmp/shots", "Filter": "*.png", "IncludeSubdirectories": true });
        let title = watch_folder_title(&v);
        assert!(title.contains("/tmp/shots") && title.contains("*.png"));
    }

    #[test]
    fn filters_read_and_write_their_extensions_like_the_core() {
        assert_eq!(
            extension_values(" png, ,jpg ,"),
            vec![json!("png"), json!("jpg")]
        );
        let v = json!({ "Uploader": "Imgur", "Extensions": ["png", "jpg"] });
        assert_eq!(
            line(Lists::UploaderFilters, &v).title,
            "Imgur \u{2014} png, jpg"
        );
        assert!(service_index("imgur").is_some());
        assert!(service_index("FileUploader").is_none());
    }

    #[test]
    fn an_action_line_has_its_check_and_path() {
        let v = json!({ "IsActive": true, "Name": "Paint", "Path": "mspaint.exe" });
        let l = line(Lists::Actions, &v);
        assert_eq!(l.on, Some(true));
        assert_eq!(l.detail, "\u{2014} mspaint.exe");
    }
}
