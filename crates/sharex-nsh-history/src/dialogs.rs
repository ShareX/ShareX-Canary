//! History dialogs (`Stats`, `Import folder`, `History settings`, `Image history settings`,
//! `Edit history item`, and confirmation/input prompts).

use chrono::Local;
use nsh_base::input;
use nsh_core::element::{dynamic, pick_paths, when};
use nsh_core::file_dialog::OpenDialog;
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_core::files::file_name;
use sharex_core::locale;
use sharex_core::settings::history::ImageHistoryThumbnailHeaderPosition as HeaderPosition;
use sharex_core::settings::{HistorySettings, ImageHistorySettings};
use sharex_history::HistoryItem;
use sharex_l10n::{helpers as hl, history as s, tr};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, choice_chip, section_heading,
    setting_toggle_row,
};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use crate::{format_count, is_image, is_text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptAction {
    EditTag(i64),
    Rename(i64),
    Delete { ids: Vec<i64>, files: bool },
    OpenFile(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum HistoryModal {
    StatsText {
        summary: String,
        calculating: bool,
    },
    Import {
        folder: String,
        images_only: bool,
        skip_duplicates: bool,
        status: String,
        importing: bool,
    },
    Settings {
        remember_search_text: bool,
        remember_window_state: bool,
        preview_below_list: bool,
    },
    ImageSettings {
        hide_missing_files: bool,
        image_only: bool,
        header: HeaderPosition,
        thumb_width: String,
        thumb_height: String,
        load_near_end: bool,
        batch_size: String,
        remember_search_text: bool,
        remember_window_state: bool,
    },
    Edit {
        id: i64,
        date: String,
        file_name: String,
        file_path: String,
        kind: String,
        host: String,
        url: String,
        thumbnail_url: String,
        deletion_url: String,
        shortened_url: String,
        tags_text: String,
    },
    Prompt {
        title: String,
        message: String,
        confirm_label: String,
        value: Option<String>,
        error: Option<String>,
        action: PromptAction,
    },
}

pub fn format_tags(tags: &BTreeMap<String, Option<String>>) -> String {
    tags.iter()
        .map(|(k, v)| match v {
            Some(val) if !val.is_empty() => format!("{k}={val}"),
            _ => k.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_tags(text: &str) -> BTreeMap<String, Option<String>> {
    let mut tags = BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if !k.is_empty() {
                tags.insert(k.to_owned(), Some(v.to_owned()));
            }
        } else {
            tags.insert(line.to_owned(), None);
        }
    }
    tags
}

pub fn import_folder(
    folder: &str,
    images_only: bool,
    skip_duplicates: bool,
    existing: &[HistoryItem],
) -> Result<Vec<HistoryItem>, String> {
    let root = PathBuf::from(folder.trim());
    if folder.trim().is_empty() || !root.exists() || !root.is_dir() {
        return Err(tr(s::HistoryWindow_SelectedFolderDoesNotExist).to_owned());
    }
    let known: HashSet<String> = if skip_duplicates {
        existing
            .iter()
            .filter(|i| !i.file_path.is_empty())
            .map(|i| i.file_path.to_lowercase())
            .collect()
    } else {
        HashSet::new()
    };

    let mut stack = vec![root];
    let mut out = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.is_file() {
                continue;
            }
            let path_str = p.to_string_lossy().into_owned();
            if images_only && !is_image(&path_str) {
                continue;
            }
            if skip_duplicates && known.contains(&path_str.to_lowercase()) {
                continue;
            }
            let kind = if is_image(&path_str) {
                "Image"
            } else if is_text(&path_str) {
                "Text"
            } else {
                "File"
            };
            let dt = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| {
                    let dt: chrono::DateTime<Local> = t.into();
                    dt.fixed_offset()
                })
                .unwrap_or_else(sharex_history::now);
            out.push(HistoryItem {
                id: 0,
                file_name: file_name(&p),
                file_path: path_str,
                date_time: Some(dt),
                kind: kind.to_owned(),
                host: "File".to_owned(),
                ..Default::default()
            });
        }
    }
    Ok(out)
}

pub fn delete_prompt_modal(ids: Vec<i64>, files: bool) -> HistoryModal {
    let count = ids.len();
    let target = match (files, count == 1) {
        (true, true) => tr(s::HistoryWindow_ThisFile).to_owned(),
        (false, true) => tr(s::HistoryWindow_ThisItem).to_owned(),
        (true, false) => format_count(tr(s::HistoryWindow_TheseFilesFormat), count),
        (false, false) => format_count(tr(s::HistoryWindow_TheseItemsFormat), count),
    };
    HistoryModal::Prompt {
        title: tr(if files {
            s::HistoryWindow_DeleteFiles
        } else {
            s::HistoryWindow_DeleteHistoryItems
        })
        .to_owned(),
        message: tr(s::HistoryWindow_ConfirmDeleteFormat).replace("{0}", &target),
        confirm_label: tr(s::HistoryWindow_Delete).to_owned(),
        value: None,
        error: None,
        action: PromptAction::Delete { ids, files },
    }
}

pub fn open_file_prompt_modal(path: &str) -> HistoryModal {
    HistoryModal::Prompt {
        title: tr(s::ImageHistoryWindow_OpenFile).to_owned(),
        message: tr(s::ImageHistoryWindow_ConfirmOpenFileFormat).replace("{0}", path),
        confirm_label: tr(s::HistoryWindows_Open).to_owned(),
        value: None,
        error: None,
        action: PromptAction::OpenFile(path.to_owned()),
    }
}

pub fn stats_summary_text(items: &[HistoryItem]) -> String {
    let mut images = 0usize;
    let mut text_items = 0usize;
    let mut files = 0usize;
    let mut urls = 0usize;
    let mut favorites = 0usize;
    for it in items {
        if it.favorite() {
            favorites += 1;
        }
        match it.kind.as_str() {
            "Image" => images += 1,
            "Text" => text_items += 1,
            "File" => files += 1,
            "URL" => urls += 1,
            _ => {}
        }
    }
    format!(
        "Total: {}\nImages: {}\nText: {}\nFiles: {}\nURLs: {}\nFavorites: {}",
        locale::number(items.len() as i64),
        locale::number(images as i64),
        locale::number(text_items as i64),
        locale::number(files as i64),
        locale::number(urls as i64),
        locale::number(favorites as i64),
    )
}

fn header_label(pos: HeaderPosition) -> &'static str {
    tr(match pos {
        HeaderPosition::None => s::HistoryWindows_None,
        HeaderPosition::Top => s::HistoryWindows_Top,
        HeaderPosition::Bottom => s::HistoryWindows_Bottom,
    })
}

fn modal_input(
    t: ShareXTheme,
    val: impl Fn() -> String + 'static,
    on_change: impl Fn(String) + 'static,
    placeholder: &'static str,
) -> impl IntoElement {
    input()
        .value(val)
        .on_change(move |v: &str| on_change(v.to_owned()))
        .placeholder(placeholder)
        .w_full()
        .h(px(30.0))
        .px_2()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

/// Renders the active modal overlay for History / Image History.
#[allow(clippy::too_many_arguments)]
pub fn history_modal_overlay(
    t: ShareXTheme,
    modal: Signal<Option<HistoryModal>>,
    image_history: bool,
    on_import: impl Fn(String, bool, bool) + 'static,
    on_save_history_settings: impl Fn(bool, bool, bool) + 'static,
    on_save_image_settings: impl Fn(ImageHistorySettings) + 'static,
    on_save_edit: impl Fn(i64, String, String, String, String, String, String, String, String, String) + 'static,
    on_confirm_prompt: impl Fn(PromptAction, Option<String>) + 'static,
) -> impl IntoElement {
    let on_import = stored(on_import);
    let on_save_history_settings = stored(on_save_history_settings);
    let on_save_image_settings = stored(on_save_image_settings);
    let on_save_edit = stored(on_save_edit);
    let on_confirm_prompt = stored(on_confirm_prompt);
    when(
        move || modal.with(Option::is_some),
        move || {
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .bg(sharex_theme::Rgba8 { r: 0, g: 0, b: 0, a: 140 }.to_hsla())
                .child(
                    view()
                        .w(px(520.0))
                        .p_4()
                        .rounded(px(8.0))
                        .bg(move || t.bg_popup())
                        .border_1()
                        .border_color(move || t.border())
                        .gap_3()
                        .child(dynamic(move || {
                            let Some(cur) = modal.get() else {
                                return Vec::new();
                            };
                            match cur {
                                HistoryModal::StatsText {
                                    summary,
                                    calculating,
                                } => vec![
                                    section_heading(t, tr(s::HistoryWindows_History_statistics))
                                        .into_element(),
                                    text(if calculating {
                                        tr(s::HistoryWindow_CalculatingStatistics).to_owned()
                                    } else {
                                        summary
                                    })
                                    .text_size(px(13.0))
                                    .text_color(move || t.text())
                                    .into_element(),
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .child(action_button(
                                            t,
                                            tr(s::HistoryWindows_Close),
                                            ActionVariant::Primary,
                                            move || modal.set(None),
                                        ))
                                        .into_element(),
                                ],
                                HistoryModal::Import {
                                    folder,
                                    images_only,
                                    skip_duplicates,
                                    status,
                                    importing,
                                } => {
                                    let can_import = !importing && !folder.trim().is_empty();
                                    let browse_title = tr(if image_history {
                                        s::ImageHistoryWindow_SelectFolderToImport
                                    } else {
                                        s::HistoryWindow_SelectFolderToImport
                                    });
                                    vec![
                                        section_heading(t, tr(s::HistoryWindows_Import_folder))
                                            .into_element(),
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                view().flex_1().child(modal_input(
                                                    t,
                                                    move || {
                                                        modal.with(|m| match m {
                                                            Some(HistoryModal::Import {
                                                                folder, ..
                                                            }) => folder.clone(),
                                                            _ => String::new(),
                                                        })
                                                    },
                                                    move |v| {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::Import {
                                                                folder,
                                                                ..
                                                            }) = m
                                                            {
                                                                *folder = v;
                                                            }
                                                        });
                                                    },
                                                    tr(s::HistoryWindows_Folder_path),
                                                )),
                                            )
                                            .child(action_button(
                                                t,
                                                tr(s::HistoryWindows_Browse),
                                                ActionVariant::Secondary,
                                                move || {
                                                    if std::env::var_os("SHAREX_NSH_HEADLESS").is_none() {
                                                        let picked = pick_paths(
                                                            OpenDialog::folders().title(browse_title),
                                                        );
                                                        spawn(async move {
                                                            if let Ok(Some(paths)) = picked.await
                                                                && let Some(p) = paths.into_iter().next()
                                                            {
                                                                modal.update(|m| {
                                                                    if let Some(HistoryModal::Import { folder, .. }) = m {
                                                                        *folder = p.to_string_lossy().into_owned();
                                                                    }
                                                                });
                                                            }
                                                        });
                                                    }
                                                },
                                            ))
                                            .into_element(),
                                        setting_toggle_row(
                                            t,
                                            tr(s::HistoryWindows_Only_import_image_files),
                                            move || images_only,
                                            move |v| {
                                                modal.update(|m| {
                                                    if let Some(HistoryModal::Import {
                                                        images_only, ..
                                                    }) = m
                                                    {
                                                        *images_only = v;
                                                    }
                                                });
                                            },
                                        )
                                        .into_element(),
                                        setting_toggle_row(
                                            t,
                                            tr(s::HistoryWindows_Skip_duplicate_files),
                                            move || skip_duplicates,
                                            move |v| {
                                                modal.update(|m| {
                                                    if let Some(HistoryModal::Import {
                                                        skip_duplicates,
                                                        ..
                                                    }) = m
                                                    {
                                                        *skip_duplicates = v;
                                                    }
                                                });
                                            },
                                        )
                                        .into_element(),
                                        text(if importing {
                                            tr(s::HistoryWindow_ImportingFiles).to_owned()
                                        } else {
                                            status
                                        })
                                        .text_size(px(12.0))
                                        .text_color(move || t.text_secondary())
                                        .into_element(),
                                        view()
                                            .flex_row()
                                            .justify_end()
                                            .gap_2()
                                            .child(action_button(
                                                t,
                                                tr(s::HistoryWindows_Cancel),
                                                ActionVariant::Secondary,
                                                move || modal.set(None),
                                            ))
                                            .child(
                                                view()
                                                    .opacity(move || if can_import { 1.0_f32 } else { 0.45_f32 })
                                                    .child(action_button(
                                                        t,
                                                        tr(s::HistoryWindows_Import),
                                                        ActionVariant::Primary,
                                                        move || {
                                                            if can_import {
                                                                on_import.with(|f| f(
                                                                    folder.clone(),
                                                                    images_only,
                                                                    skip_duplicates,
                                                                ));
                                                            }
                                                        },
                                                    )),
                                            )
                                            .into_element(),
                                    ]
                                }
                                HistoryModal::Settings {
                                    remember_search_text,
                                    remember_window_state,
                                    preview_below_list,
                                } => vec![
                                    section_heading(t, tr(s::HistoryWindows_History_settings))
                                        .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Remember_search_text),
                                        move || remember_search_text,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::Settings {
                                                    remember_search_text,
                                                    ..
                                                }) = m
                                                {
                                                    *remember_search_text = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Remember_window_size_and_position),
                                        move || remember_window_state,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::Settings {
                                                    remember_window_state,
                                                    ..
                                                }) = m
                                                {
                                                    *remember_window_state = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Show_preview_below_list),
                                        move || preview_below_list,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::Settings {
                                                    preview_below_list,
                                                    ..
                                                }) = m
                                                {
                                                    *preview_below_list = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .child(action_button(
                                            t,
                                            tr(s::HistoryWindows_Done),
                                            ActionVariant::Primary,
                                            move || {
                                                on_save_history_settings.with(|f| f(
                                                    remember_search_text,
                                                    remember_window_state,
                                                    preview_below_list,
                                                ));
                                                modal.set(None);
                                            },
                                        ))
                                        .into_element(),
                                ],
                                HistoryModal::ImageSettings {
                                    hide_missing_files,
                                    image_only,
                                    header,
                                    thumb_width,
                                    thumb_height,
                                    load_near_end,
                                    batch_size,
                                    remember_search_text,
                                    remember_window_state,
                                } => {
                                    let tw_init = thumb_width;
                                    let th_init = thumb_height;
                                    let bs_init = batch_size;
                                    vec![
                                    section_heading(t, tr(s::HistoryWindows_Image_history_settings))
                                        .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Hide_missing_files),
                                        move || hide_missing_files,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::ImageSettings {
                                                    hide_missing_files,
                                                    ..
                                                }) = m
                                                {
                                                    *hide_missing_files = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Show_image_files_only),
                                        move || image_only,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::ImageSettings {
                                                    image_only,
                                                    ..
                                                }) = m
                                                {
                                                    *image_only = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            text(tr(s::HistoryWindows_Thumbnail_header))
                                                .text_size(px(12.0))
                                                .text_color(move || t.text()),
                                        )
                                        .child(
                                            view()
                                                .flex_row()
                                                .gap_1()
                                                .child(choice_chip(
                                                    t,
                                                    header_label(HeaderPosition::None),
                                                    move || header == HeaderPosition::None,
                                                    move || {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { header, .. }) = m {
                                                                *header = HeaderPosition::None;
                                                            }
                                                        });
                                                    },
                                                ))
                                                .child(choice_chip(
                                                    t,
                                                    header_label(HeaderPosition::Top),
                                                    move || header == HeaderPosition::Top,
                                                    move || {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { header, .. }) = m {
                                                                *header = HeaderPosition::Top;
                                                            }
                                                        });
                                                    },
                                                ))
                                                .child(choice_chip(
                                                    t,
                                                    header_label(HeaderPosition::Bottom),
                                                    move || header == HeaderPosition::Bottom,
                                                    move || {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { header, .. }) = m {
                                                                *header = HeaderPosition::Bottom;
                                                            }
                                                        });
                                                    },
                                                )),
                                        )
                                        .into_element(),
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(
                                            view()
                                                .flex_1()
                                                .gap_1()
                                                .child(text(tr(s::HistoryWindows_Thumbnail_width)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                                .child(modal_input(
                                                    t,
                                                    move || modal.with(|m| match m {
                                                        Some(HistoryModal::ImageSettings { thumb_width, .. }) => thumb_width.clone(),
                                                        _ => tw_init.clone(),
                                                    }),
                                                    move |v| {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { thumb_width, .. }) = m {
                                                                *thumb_width = v;
                                                            }
                                                        });
                                                    },
                                                    "250",
                                                )),
                                        )
                                        .child(
                                            view()
                                                .flex_1()
                                                .gap_1()
                                                .child(text(tr(s::HistoryWindows_Thumbnail_height)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                                .child(modal_input(
                                                    t,
                                                    move || modal.with(|m| match m {
                                                        Some(HistoryModal::ImageSettings { thumb_height, .. }) => thumb_height.clone(),
                                                        _ => th_init.clone(),
                                                    }),
                                                    move |v| {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { thumb_height, .. }) = m {
                                                                *thumb_height = v;
                                                            }
                                                        });
                                                    },
                                                    "150",
                                                )),
                                        )
                                        .child(
                                            view()
                                                .flex_1()
                                                .gap_1()
                                                .child(text(tr(s::HistoryWindows_Items_per_batch)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                                .child(modal_input(
                                                    t,
                                                    move || modal.with(|m| match m {
                                                        Some(HistoryModal::ImageSettings { batch_size, .. }) => batch_size.clone(),
                                                        _ => bs_init.clone(),
                                                    }),
                                                    move |v| {
                                                        modal.update(|m| {
                                                            if let Some(HistoryModal::ImageSettings { batch_size, .. }) = m {
                                                                *batch_size = v;
                                                            }
                                                        });
                                                    },
                                                    "100",
                                                )),
                                        )
                                        .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Load_the_next_batch_near_the_end),
                                        move || load_near_end,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::ImageSettings {
                                                    load_near_end,
                                                    ..
                                                }) = m
                                                {
                                                    *load_near_end = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Remember_search_text),
                                        move || remember_search_text,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::ImageSettings {
                                                    remember_search_text,
                                                    ..
                                                }) = m
                                                {
                                                    *remember_search_text = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    setting_toggle_row(
                                        t,
                                        tr(s::HistoryWindows_Remember_window_size_and_position),
                                        move || remember_window_state,
                                        move |v| {
                                            modal.update(|m| {
                                                if let Some(HistoryModal::ImageSettings {
                                                    remember_window_state,
                                                    ..
                                                }) = m
                                                {
                                                    *remember_window_state = v;
                                                }
                                            });
                                        },
                                    )
                                    .into_element(),
                                    view()
                                        .flex_row()
                                        .justify_end()
                                        .child(action_button(
                                            t,
                                            tr(s::HistoryWindows_Done),
                                            ActionVariant::Primary,
                                            move || {
                                                let cur = modal.with(|m| m.clone());
                                                if let Some(HistoryModal::ImageSettings {
                                                    hide_missing_files,
                                                    image_only,
                                                    header,
                                                    thumb_width,
                                                    thumb_height,
                                                    load_near_end,
                                                    batch_size,
                                                    remember_search_text,
                                                    remember_window_state,
                                                }) = cur
                                                {
                                                    let mut next = ImageHistorySettings::default();
                                                    next.filter_missing_files = hide_missing_files;
                                                    next.image_only = image_only;
                                                    next.thumbnail_header_position = header;
                                                    next.thumbnail_size.width = thumb_width.trim().parse::<i32>().unwrap_or(250).clamp(50, 1000);
                                                    next.thumbnail_size.height = thumb_height.trim().parse::<i32>().unwrap_or(150).clamp(50, 1000);
                                                    next.auto_load_more_items = load_near_end;
                                                    next.max_item_count = batch_size.trim().parse::<i32>().unwrap_or(100).clamp(1, 5000);
                                                    next.remember_search_text = remember_search_text;
                                                    next.remember_window_state = remember_window_state;
                                                    on_save_image_settings.with(|f| f(next));
                                                }
                                                modal.set(None);
                                            },
                                        ))
                                        .into_element(),
                                    ]
                                }
                                HistoryModal::Edit {
                                    date,
                                    file_name: fn_val,
                                    file_path: fp_val,
                                    kind: kind_val,
                                    host: host_val,
                                    url: url_val,
                                    thumbnail_url: thumb_val,
                                    deletion_url: del_val,
                                    shortened_url: short_val,
                                    ..
                                } => {
                                    let field_row = |label: &'static str, cur_v: String, setter: fn(&mut HistoryModal, String)| {
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(text(label).w(px(120.0)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                            .child(view().flex_1().child(modal_input(
                                                t,
                                                move || cur_v.clone(),
                                                move |v| modal.update(|m| { if let Some(mm) = m { setter(mm, v); } }),
                                                "",
                                            )))
                                    };
                                    vec![
                                        section_heading(t, tr(s::HistoryWindows_Edit_history_item)).into_element(),
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(text(tr(s::HistoryWindows_Date)).w(px(120.0)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                            .child(text(date).text_size(px(12.0)).text_color(move || t.text()))
                                            .into_element(),
                                        field_row(tr(s::HistoryWindows_File_name), fn_val.clone(), |m, v| if let HistoryModal::Edit { file_name, .. } = m { *file_name = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_File_path), fp_val.clone(), |m, v| if let HistoryModal::Edit { file_path, .. } = m { *file_path = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_Type), kind_val.clone(), |m, v| if let HistoryModal::Edit { kind, .. } = m { *kind = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_Host), host_val.clone(), |m, v| if let HistoryModal::Edit { host, .. } = m { *host = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_URL), url_val.clone(), |m, v| if let HistoryModal::Edit { url, .. } = m { *url = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_Thumbnail_URL), thumb_val.clone(), |m, v| if let HistoryModal::Edit { thumbnail_url, .. } = m { *thumbnail_url = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_Deletion_URL), del_val.clone(), |m, v| if let HistoryModal::Edit { deletion_url, .. } = m { *deletion_url = v; }).into_element(),
                                        field_row(tr(s::HistoryWindows_Shortened_URL), short_val.clone(), |m, v| if let HistoryModal::Edit { shortened_url, .. } = m { *shortened_url = v; }).into_element(),
                                        view()
                                            .gap_1()
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .justify_between()
                                                    .child(text(tr(s::HistoryWindows_Tags)).text_size(px(12.0)).text_color(move || t.text_secondary()))
                                                    .child(text(tr(s::HistoryWindows_One_key_value_pair_per_line)).text_size(px(11.0)).text_color(move || t.text_secondary())),
                                            )
                                            .child(modal_input(
                                                t,
                                                move || modal.with(|m| match m {
                                                    Some(HistoryModal::Edit { tags_text, .. }) => tags_text.clone(),
                                                    _ => String::new(),
                                                }),
                                                move |v| modal.update(|m| { if let Some(HistoryModal::Edit { tags_text, .. }) = m { *tags_text = v; } }),
                                                tr(s::HistoryWindows_One_key_value_pair_per_line),
                                            ))
                                            .into_element(),
                                        view()
                                            .flex_row()
                                            .justify_end()
                                            .gap_2()
                                            .child(action_button(t, tr(s::HistoryWindows_Cancel), ActionVariant::Secondary, move || modal.set(None)))
                                            .child(action_button(t, tr(s::HistoryWindows_Save), ActionVariant::Primary, move || {
                                                let cur = modal.with(|m| m.clone());
                                                if let Some(HistoryModal::Edit {
                                                    id,
                                                    file_name,
                                                    file_path,
                                                    kind,
                                                    host,
                                                    url,
                                                    thumbnail_url,
                                                    deletion_url,
                                                    shortened_url,
                                                    tags_text,
                                                    ..
                                                }) = cur
                                                {
                                                    on_save_edit.with(|f| f(
                                                        id,
                                                        file_name,
                                                        file_path,
                                                        kind,
                                                        host,
                                                        url,
                                                        thumbnail_url,
                                                        deletion_url,
                                                        shortened_url,
                                                        tags_text,
                                                    ));
                                                }
                                                modal.set(None);
                                            }))
                                            .into_element(),
                                    ]
                                }
                                HistoryModal::Prompt {
                                    title,
                                    message,
                                    confirm_label,
                                    value,
                                    error,
                                    action,
                                } => {
                                    let mut out = vec![
                                        section_heading(t, title).into_element(),
                                        text(message)
                                            .text_size(px(13.0))
                                            .text_color(move || t.text())
                                            .into_element(),
                                    ];
                                    if let Some(cur_val) = value.clone() {
                                        out.push(
                                            modal_input(
                                                t,
                                                move || cur_val.clone(),
                                                move |v| {
                                                    modal.update(|m| {
                                                        if let Some(HistoryModal::Prompt {
                                                            value: Some(slot),
                                                            ..
                                                        }) = m
                                                        {
                                                            *slot = v;
                                                        }
                                                    });
                                                },
                                                "",
                                            )
                                            .into_element(),
                                        );
                                    }
                                    if let Some(err) = error {
                                        out.push(
                                            text(format!("{} {err}", tr(hl::FileHelpers_Rename_file_error)))
                                                .text_size(px(12.0))
                                                .text_color(sharex_theme::Rgba8::rgb(0xEF4444).to_hsla())
                                                .into_element(),
                                        );
                                    }
                                    out.push(
                                        view()
                                            .flex_row()
                                            .justify_end()
                                            .gap_2()
                                            .child(action_button(
                                                t,
                                                tr(s::HistoryWindows_Cancel),
                                                ActionVariant::Secondary,
                                                move || modal.set(None),
                                            ))
                                            .child(action_button(
                                                t,
                                                confirm_label,
                                                ActionVariant::Primary,
                                                move || {
                                                    let cur_v = modal.with(|m| match m {
                                                        Some(HistoryModal::Prompt { value, .. }) => value.clone(),
                                                        _ => None,
                                                    });
                                                    on_confirm_prompt.with(|f| f(action.clone(), cur_v));
                                                },
                                            ))
                                            .into_element(),
                                    );
                                    out
                                }
                            }
                        })),
                )
        },
    )
}

pub fn settings_from_history(h: &HistorySettings) -> HistoryModal {
    HistoryModal::Settings {
        remember_search_text: h.remember_search_text,
        remember_window_state: h.remember_window_state,
        preview_below_list: h.preview_below_list,
    }
}

pub fn settings_from_image_history(h: &ImageHistorySettings) -> HistoryModal {
    HistoryModal::ImageSettings {
        hide_missing_files: h.filter_missing_files,
        image_only: h.image_only,
        header: h.thumbnail_header_position,
        thumb_width: h.thumbnail_size.width.to_string(),
        thumb_height: h.thumbnail_size.height.to_string(),
        load_near_end: h.auto_load_more_items,
        batch_size: h.max_item_count.to_string(),
        remember_search_text: h.remember_search_text,
        remember_window_state: h.remember_window_state,
    }
}
