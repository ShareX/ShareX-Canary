//! Slice 2 dedicated NSH System tool windows (Package C, #2009):
//! - Directory Indexer (`directory_indexer_window.rs`)
//! - Inspect Window (`inspect_window.rs`)
//! - Monitor Test (`monitor_test_window.rs`)
//! - Display Diagnostics (`display_diagnostics_window.rs`)
//! - Borderless Window (`borderless_window_window.rs`)

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nsh_core::{
    element::ImageSrc,
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_core::settings::BorderlessWindowSettings;
use sharex_icons::app as i;
use sharex_l10n::{main as m, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, setting_slider};
use sharex_theme::Rgba8;
use sharex_tools::{
    borderless_window as bw,
    directory_indexer::{self as di, IndexerOutput, IndexerSettings},
    inspect_window as iw,
    monitor_test::{
        self as mt, GradientDirection, Mode as MonitorMode, MonitorTest, MotionDirection, Pattern,
    },
};

use crate::{
    store::AppStore,
    store_settings::{headless, load_app_config, update_app_config},
    tool_windows::{
        all_files_filter, body_text, caption, copy_text_to_clipboard, css_file_filter,
        panel_heading, pick_folder, pick_save_file, rgba_array_hsla, rgba_to_src, tool_btn,
        tool_checkbox, tool_input, tool_input_fn, tool_window,
    },
};

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

fn format_rect_localized(r: iw::Rect) -> String {
    tr(tl::InspectWindowViewModel_Rectangle_format)
        .replace("{0}", &r.x.to_string())
        .replace("{1}", &r.y.to_string())
        .replace("{2}", &r.width.to_string())
        .replace("{3}", &r.height.to_string())
}

fn parse_hex_rgba(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    let full = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => h.to_owned(),
        _ => return None,
    };
    let r = u8::from_str_radix(&full[0..2], 16).ok()?;
    let g = u8::from_str_radix(&full[2..4], 16).ok()?;
    let b = u8::from_str_radix(&full[4..6], 16).ok()?;
    Some([r, g, b, 255])
}

// =============================================================================
// 1. Directory Indexer (`directory_indexer_window.rs`, 36 labels)
// =============================================================================

pub(crate) fn directory_indexer_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let folder = signal(String::new());
    let output = signal(IndexerOutput::Html);
    let skip_hidden_folders = signal(true);
    let skip_hidden_files = signal(true);
    let folders_only = signal(false);
    let show_sizes = signal(true);
    let add_footer = signal(true);
    let max_depth = signal("0".to_owned());
    let indentation = signal("|___".to_owned());
    let empty_line_after_folders = signal(false);
    let display_paths = signal(false);
    let limit_paths_to_root = signal(false);
    let use_custom_css = signal(false);
    let custom_css_path = signal(String::new());
    let write_attributes = signal(true);
    let parseable_json = signal(true);

    let generated = signal(String::new());
    let generated_kind = signal(IndexerOutput::Html);
    let status = signal(
        tr(tl::DirectoryIndexerWindow_Choose_a_folder_and_generate_output_Nothing_is_saved_until_you_use_Save_as_or_Upload)
            .to_owned(),
    );
    let title_text = computed(move || {
        let f = folder.get();
        if f.trim().is_empty() {
            tr(tl::DirectoryIndexerWindow_ShareX_Directory_Indexer).to_owned()
        } else {
            let name = PathBuf::from(f.trim())
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.trim().to_owned());
            format!(
                "{} - {}",
                tr(tl::DirectoryIndexerWindow_ShareX_Directory_Indexer),
                fmt_one(tl::DirectoryIndexerViewModel_Index_for, &name)
            )
        }
    });

    let build_settings = move || IndexerSettings {
        output: output.get_untracked(),
        skip_hidden_folders: skip_hidden_folders.get_untracked(),
        skip_hidden_files: skip_hidden_files.get_untracked(),
        skip_files: folders_only.get_untracked(),
        max_depth_level: max_depth
            .get_untracked()
            .trim()
            .parse::<i32>()
            .unwrap_or(0)
            .max(0),
        show_size_info: show_sizes.get_untracked(),
        add_footer: add_footer.get_untracked(),
        indentation_text: indentation.get_untracked(),
        add_empty_line_after_folders: empty_line_after_folders.get_untracked(),
        use_custom_css_file: use_custom_css.get_untracked(),
        display_path: display_paths.get_untracked(),
        display_path_limited: limit_paths_to_root.get_untracked(),
        custom_css_file_path: custom_css_path.get_untracked(),
        use_attribute: write_attributes.get_untracked(),
        create_parseable_json: parseable_json.get_untracked(),
        binary_units: false,
    };

    let run_index = move || {
        let dir = folder.get_untracked();
        if dir.trim().is_empty() {
            status.set(
                tr(tl::DirectoryIndexerWindow_Choose_a_folder_and_generate_output_Nothing_is_saved_until_you_use_Save_as_or_Upload)
                    .to_owned(),
            );
            return;
        }
        let settings = build_settings();
        let kind = settings.output;
        let job = blocking(move || di::index(dir.trim(), &settings));
        spawn(async move {
            match job.await {
                Ok(Ok(content)) => {
                    generated.set(content);
                    generated_kind.set(kind);
                    status.set(tr(tl::DirectoryIndexerWindow_Ready_to_save_or_upload).to_owned());
                }
                Ok(Err(e)) => status.set(e.to_string()),
                Err(e) => status.set(e.to_string()),
            }
        });
    };

    tool_window(
        "tool-directory-indexer",
        move || title_text.get(),
        960.0,
        680.0,
        740.0,
        540.0,
        hub.directory_indexer_open,
        || {},
        move || {
            let _ = hub.directory_indexer_rev.get();
            let choices = di::output_choices();
            let mut format_row = view().flex_row().flex_wrap().gap_2();
            for ch in choices {
                let label = if ch.value == IndexerOutput::Txt {
                    tr(tl::DirectoryIndexerViewModel_Text)
                } else {
                    ch.name
                };
                format_row = format_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        if output.get() == ch.value {
                            format!("\u{2713} {label}")
                        } else {
                            label.to_owned()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || output.set(ch.value),
                ));
            }

            let left_col = scroll().w(px(360.0)).child(
                view()
                    .gap_3()
                    .child(
                        card(t)
                            .gap_2()
                            .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_Folder)))
                            .child(
                                view()
                                    .flex_row()
                                    .gap_2()
                                    .child(view().flex_1().child(tool_input(
                                        t,
                                        folder,
                                        tr(tl::DirectoryIndexerWindow_Select_folder_to_index_dialog),
                                    )))
                                    .child(tool_btn(
                                        t,
                                        Some(i::FOLDER_OPEN),
                                        tr(tl::DirectoryIndexerWindow_Browse),
                                        ActionVariant::Secondary,
                                        || true,
                                        move || {
                                            pick_folder(
                                                tr(tl::DirectoryIndexerWindow_Select_folder_to_index_dialog).to_owned(),
                                                move |p| folder.set(p.display().to_string()),
                                            );
                                        },
                                    )),
                            ),
                    )
                    .child(
                        card(t)
                            .gap_2()
                            .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_Output_format)))
                            .child(format_row),
                    )
                    .child(
                        card(t)
                            .gap_2()
                            .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_Index_options)))
                            .child(tool_checkbox(
                                t,
                                tr(tl::DirectoryIndexerWindow_Skip_hidden_folders),
                                move || skip_hidden_folders.get(),
                                move |v| skip_hidden_folders.set(v),
                            ))
                            .child(tool_checkbox(
                                t,
                                tr(tl::DirectoryIndexerWindow_Skip_hidden_files),
                                move || skip_hidden_files.get(),
                                move |v| skip_hidden_files.set(v),
                            ))
                            .child(tool_checkbox(
                                t,
                                tr(tl::DirectoryIndexerWindow_Folders_only),
                                move || folders_only.get(),
                                move |v| folders_only.set(v),
                            ))
                            .child(tool_checkbox(
                                t,
                                tr(tl::DirectoryIndexerWindow_Show_sizes),
                                move || show_sizes.get(),
                                move |v| show_sizes.set(v),
                            ))
                            .child(tool_checkbox(
                                t,
                                tr(tl::DirectoryIndexerWindow_Add_generated_by_footer),
                                move || add_footer.get(),
                                move |v| add_footer.set(v),
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(caption(t, tr(tl::DirectoryIndexerWindow_Maximum_depth)))
                                    .child(view().w(px(72.0)).child(tool_input(t, max_depth, "0")))
                                    .child(caption(t, tr(tl::DirectoryIndexerWindow_0_is_unlimited))),
                            ),
                    )
                    .child(when(
                        move || output.get() == IndexerOutput::Txt,
                        move || {
                            card(t)
                                .gap_2()
                                .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_Text_output)))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(caption(t, tr(tl::DirectoryIndexerWindow_Indentation)))
                                        .child(view().flex_1().child(tool_input(t, indentation, "|___"))),
                                )
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Empty_line_after_folders),
                                    move || empty_line_after_folders.get(),
                                    move |v| empty_line_after_folders.set(v),
                                ))
                        },
                    ))
                    .child(when(
                        move || output.get() == IndexerOutput::Html,
                        move || {
                            card(t)
                                .gap_2()
                                .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_HTML_output)))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Display_folder_paths),
                                    move || display_paths.get(),
                                    move |v| display_paths.set(v),
                                ))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Limit_paths_to_root_folder),
                                    move || limit_paths_to_root.get(),
                                    move |v| limit_paths_to_root.set(v),
                                ))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Use_custom_CSS_file),
                                    move || use_custom_css.get(),
                                    move |v| use_custom_css.set(v),
                                ))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(view().flex_1().child(tool_input_fn(
                                            t,
                                            move || custom_css_path.get(),
                                            move |v| custom_css_path.set(v.to_owned()),
                                            tr(tl::DirectoryIndexerWindow_Select_a_CSS_file),
                                            move || !use_custom_css.get(),
                                        )))
                                        .child(tool_btn(
                                            t,
                                            None,
                                            tr(tl::DirectoryIndexerWindow_Browse),
                                            ActionVariant::Secondary,
                                            move || use_custom_css.get(),
                                            move || {
                                                let picked = pick_paths(
                                                    OpenDialog::files()
                                                        .filter(css_file_filter())
                                                        .filter(all_files_filter())
                                                        .title(tr(tl::DirectoryIndexerWindow_Select_CSS_file_dialog)),
                                                );
                                                spawn(async move {
                                                    if let Ok(Some(paths)) = picked.await
                                                        && let Some(p) = paths.into_iter().next()
                                                    {
                                                        custom_css_path.set(p.display().to_string());
                                                    }
                                                });
                                            },
                                        )),
                                )
                        },
                    ))
                    .child(when(
                        move || output.get() == IndexerOutput::Xml,
                        move || {
                            card(t)
                                .gap_2()
                                .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_XML_output)))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Write_information_as_attributes),
                                    move || write_attributes.get(),
                                    move |v| write_attributes.set(v),
                                ))
                        },
                    ))
                    .child(when(
                        move || output.get() == IndexerOutput::Json,
                        move || {
                            card(t)
                                .gap_2()
                                .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_JSON_output)))
                                .child(tool_checkbox(
                                    t,
                                    tr(tl::DirectoryIndexerWindow_Create_parseable_structured_JSON),
                                    move || parseable_json.get(),
                                    move |v| parseable_json.set(v),
                                ))
                        },
                    )),
            );

            let right_col = card(t)
                .flex_1()
                .gap_2()
                .child(panel_heading(t, tr(tl::DirectoryIndexerWindow_Generated_output)))
                .child(when(
                    move || !generated.with(|g| g.is_empty()) && generated_kind.get() == IndexerOutput::Html,
                    move || {
                        caption(
                            t,
                            tr(tl::DirectoryIndexerWindow_The_HTML_index_was_generated_successfully_HTML_preview_is_unavailable_but_the_output_is_ready_to_save_or_upload),
                        )
                    },
                ))
                .child(
                    scroll()
                        .flex_1()
                        .p_2()
                        .rounded(px(4.0))
                        .bg(move || t.bg_panel())
                        .child(body_text(t, move || {
                            let g = generated.get();
                            if g.is_empty() {
                                tr(tl::DirectoryIndexerWindow_Choose_a_folder_and_generate_output_Nothing_is_saved_until_you_use_Save_as_or_Upload).to_owned()
                            } else {
                                g
                            }
                        })),
                )
                .child(caption(t, move || status.get()));

            let footer = view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::FOLDER_TREE),
                    tr(tl::DirectoryIndexerWindow_Generate_output),
                    ActionVariant::Primary,
                    move || !folder.with(|f| f.trim().is_empty()),
                    run_index,
                ))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::SAVE),
                            tr(tl::DirectoryIndexerWindow_Save_as),
                            ActionVariant::Secondary,
                            move || !generated.with(|g| g.is_empty()),
                            move || {
                                let content = generated.get_untracked();
                                let kind = generated_kind.get_untracked();
                                let ext = di::output_choices()
                                    .into_iter()
                                    .find(|c| c.value == kind)
                                    .map(|c| c.extension)
                                    .unwrap_or("html");
                                let label = fmt_one(
                                    tl::DirectoryIndexerWindow_File_type,
                                    &ext.to_uppercase(),
                                );
                                let name = format!(
                                    "{}.{}",
                                    di::suggested_file_name(&folder.get_untracked()),
                                    ext
                                );
                                pick_save_file(
                                    name,
                                    vec![FileFilter::new(label, [ext])],
                                    move |p| match std::fs::write(&p, &content) {
                                        Ok(()) => status.set(p.display().to_string()),
                                        Err(e) => status.set(e.to_string()),
                                    },
                                );
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::UPLOAD),
                            tr(tl::DirectoryIndexerWindow_Upload),
                            ActionVariant::Secondary,
                            move || !generated.with(|g| g.is_empty()),
                            move || {
                                let content = generated.get_untracked();
                                store.upload_text_value(content, store.default_task_settings());
                            },
                        )),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap_3()
                        .child(left_col)
                        .child(right_col),
                )
                .child(footer)
                .into_element()
        },
    )
}

// =============================================================================
// 2. Inspect Window (`inspect_window.rs`, 32 labels)
// =============================================================================

#[derive(Clone, PartialEq)]
struct InspectRow {
    label: &'static str,
    value: String,
}

#[derive(Clone, PartialEq)]
struct InspectSnapshot {
    handle: iw::Handle,
    title: String,
    is_control: bool,
    top_most: bool,
    opacity_pct: f64,
    rows: Vec<InspectRow>,
}

fn build_inspect_snapshot(handle: iw::Handle, is_control: bool) -> InspectSnapshot {
    let d = iw::details(handle);
    let display_title = if d.title.trim().is_empty() {
        tr(tl::InspectWindowViewModel_Untitled_window).to_owned()
    } else {
        d.title.clone()
    };
    let mut rows = vec![
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Window_handle),
            value: iw::format_handle(d.handle),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Window_title),
            value: display_title.clone(),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Class_name),
            value: d.class_name.clone(),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Process_name),
            value: d.process_name.clone(),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Process_file_name),
            value: d.process_file_name.clone(),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Process_identifier),
            value: d.process_id.map(|id| id.to_string()).unwrap_or_default(),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Window_rectangle),
            value: format_rect_localized(d.rectangle),
        },
        InspectRow {
            label: tr(tl::InspectWindowViewModel_Client_rectangle),
            value: format_rect_localized(d.client_rectangle),
        },
    ];
    match iw::style_rows() {
        iw::StyleRows::Win32 => {
            rows.push(InspectRow {
                label: tr(tl::InspectWindowViewModel_Window_styles),
                value: iw::format_window_styles(d.style),
            });
            rows.push(InspectRow {
                label: tr(tl::InspectWindowViewModel_Extended_window_styles),
                value: iw::format_window_styles(d.ex_style),
            });
        }
        iw::StyleRows::X11 => {
            rows.push(InspectRow {
                label: tr(tl::InspectWindowViewModel_Instance_name),
                value: d.instance_name,
            });
            rows.push(InspectRow {
                label: tr(tl::InspectWindowViewModel_Window_type),
                value: d.window_types.join(", "),
            });
            rows.push(InspectRow {
                label: tr(tl::InspectWindowViewModel_Window_state),
                value: d.window_states.join(", "),
            });
        }
        iw::StyleRows::None => {
            // Still reference keys for cross-platform display consistency if data is present.
            let _ = (
                tl::InspectWindowViewModel_Instance_name,
                tl::InspectWindowViewModel_Window_styles,
                tl::InspectWindowViewModel_Extended_window_styles,
                tl::InspectWindowViewModel_Window_type,
                tl::InspectWindowViewModel_Window_state,
            );
        }
    }
    InspectSnapshot {
        handle: d.handle,
        title: display_title,
        is_control,
        top_most: d.top_most,
        opacity_pct: f64::from(iw::opacity_percent(d.opacity)),
        rows,
    }
}

#[derive(Clone, PartialEq)]
struct ListedEntry {
    handle: iw::Handle,
    label: String,
}

pub(crate) fn inspect_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let entries: Signal<Vec<ListedEntry>> = signal(Vec::new());
    let selected: Signal<Option<InspectSnapshot>> = signal(None);
    let picking_mode: Signal<Option<bool>> = signal(None); // Some(true) = window, Some(false) = control
    let status = signal(String::new());

    let refresh_list = move || {
        let list = if headless() {
            Vec::new()
        } else {
            iw::visible_windows(0)
                .into_iter()
                .map(|w| ListedEntry {
                    handle: w.handle,
                    label: w.display_name(),
                })
                .collect()
        };
        entries.set(list);
        if let Some(cur) = selected.get_untracked() {
            selected.set(Some(build_inspect_snapshot(cur.handle, cur.is_control)));
        }
    };

    tool_window(
        "tool-inspect-window",
        tr(tl::InspectWindowWindow_ShareX_Inspect_Window).to_owned(),
        820.0,
        620.0,
        640.0,
        480.0,
        hub.inspect_window_open,
        move || picking_mode.set(None),
        move || {
            let _ = hub.inspect_window_rev.get();
            let list_now = entries.get();
            let mut win_list = view().gap_1();
            for item in list_now {
                let h = item.handle;
                let lbl = item.label.clone();
                let is_sel = selected.with(|s| s.as_ref().is_some_and(|x| x.handle == h));
                win_list = win_list.child(tool_btn(
                    t,
                    None,
                    move || {
                        if is_sel {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.clone()
                        }
                    },
                    ActionVariant::Ghost,
                    || true,
                    move || {
                        let is_ctrl = picking_mode.get_untracked() == Some(false);
                        picking_mode.set(None);
                        selected.set(Some(build_inspect_snapshot(h, is_ctrl)));
                    },
                ));
            }

            let can_modify = iw::can_change_windows();
            let can_ctrl = iw::can_pick_controls();

            let header = card(t)
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            view()
                                .gap_1()
                                .child(panel_heading(t, move || {
                                    selected
                                        .get()
                                        .map(|s| {
                                            let kind = if s.is_control {
                                                tr(tl::InspectWindowViewModel_Control)
                                            } else {
                                                tr(tl::InspectWindowViewModel_Window)
                                            };
                                            format!("{kind}: {}", s.title)
                                        })
                                        .unwrap_or_else(|| {
                                            tr(tl::InspectWindowViewModel_No_target_selected)
                                                .to_owned()
                                        })
                                }))
                                .child(caption(t, tr(tl::InspectWindowViewModel_Pick_target))),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap_2()
                                .child(tool_btn(
                                    t,
                                    Some(i::INSPECT_WINDOW),
                                    tr(tl::InspectWindowWindow_Pick_window),
                                    ActionVariant::Primary,
                                    || true,
                                    move || {
                                        refresh_list();
                                        picking_mode.set(Some(true));
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::TARGET),
                                    tr(tl::InspectWindowWindow_Pick_control),
                                    ActionVariant::Secondary,
                                    move || can_ctrl,
                                    move || {
                                        refresh_list();
                                        picking_mode.set(Some(false));
                                    },
                                ))
                                .child(tool_btn(
                                    t,
                                    Some(i::REFRESH),
                                    tr(tl::InspectWindowWindow_Refresh),
                                    ActionVariant::Secondary,
                                    || true,
                                    refresh_list,
                                )),
                        ),
                )
                .child(when(
                    move || picking_mode.get().is_some(),
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .p_2()
                            .rounded(px(4.0))
                            .bg(move || t.bg_panel())
                            .child(body_text(t, move || match picking_mode.get() {
                                Some(false) => tr(tl::InspectWindowPickerOverlay_Click_control),
                                _ => tr(tl::InspectWindowPickerOverlay_Click_window),
                            }))
                            .child(tool_btn(
                                t,
                                Some(i::STOP),
                                tr(tl::MonitorTestWindow_Close),
                                ActionVariant::Ghost,
                                || true,
                                move || picking_mode.set(None),
                            ))
                    },
                ));

            let settings_card = card(t)
                .gap_2()
                .child(panel_heading(
                    t,
                    tr(tl::InspectWindowWindow_Window_settings),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_4()
                        .child(tool_checkbox(
                            t,
                            tr(tl::InspectWindowWindow_Always_on_top),
                            move || selected.with(|s| s.as_ref().is_some_and(|x| x.top_most)),
                            move |v| {
                                if can_modify && let Some(mut cur) = selected.get_untracked() {
                                    match iw::set_top_most(cur.handle, v) {
                                        Ok(()) => {
                                            cur.top_most = v;
                                            selected.set(Some(cur));
                                        }
                                        Err(e) => status.set(e.to_string()),
                                    }
                                }
                            },
                        ))
                        .child(view().flex_1().child(setting_slider(
                            t,
                            tr(tl::InspectWindowWindow_Opacity),
                            10.0,
                            100.0,
                            1.0,
                            move || selected.with(|s| s.as_ref().map_or(100.0, |x| x.opacity_pct)),
                            move |pct| {
                                if can_modify && let Some(mut cur) = selected.get_untracked() {
                                    let alpha = iw::opacity_alpha(pct as f32);
                                    match iw::set_opacity(cur.handle, alpha) {
                                        Ok(()) => {
                                            cur.opacity_pct = pct;
                                            selected.set(Some(cur));
                                        }
                                        Err(e) => status.set(e.to_string()),
                                    }
                                }
                            },
                        ))),
                );

            let info_card = card(t)
                .flex_1()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(panel_heading(t, tr(tl::InspectWindowWindow_Window_information)))
                        .child(tool_btn(
                            t,
                            Some(i::COPY),
                            tr(tl::InspectWindowWindow_Copy_all),
                            ActionVariant::Secondary,
                            move || selected.with(|s| s.is_some()),
                            move || {
                                if let Some(cur) = selected.get_untracked() {
                                    let all = cur
                                        .rows
                                        .iter()
                                        .map(|r| format!("{}: {}", r.label, r.value))
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let _ = copy_text_to_clipboard(all);
                                }
                            },
                        )),
                )
                .child(scroll().flex_1().child({
                    let mut list = view().gap_1();
                    if let Some(cur) = selected.get() {
                        for r in cur.rows {
                            list = list.child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .py_1()
                                    .child(view().w(px(190.0)).child(caption(t, r.label)))
                                    .child(view().flex_1().child(body_text(t, r.value))),
                            );
                        }
                    } else {
                        list = list.child(caption(
                            t,
                            tr(tl::InspectWindowWindow_Pick_a_target_to_inspect_its_window_properties),
                        ));
                    }
                    list
                }));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(header)
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap_3()
                        .child(
                            card(t)
                                .w(px(250.0))
                                .gap_2()
                                .child(panel_heading(t, tr(tl::InspectWindowWindow_Select_window)))
                                .child(scroll().flex_1().child(win_list)),
                        )
                        .child(
                            view()
                                .flex_1()
                                .gap_3()
                                .child(settings_card)
                                .child(info_card),
                        ),
                )
                .child(caption(t, move || status.get()))
                .into_element()
        },
    )
}

// =============================================================================
// 3. Monitor Test (`monitor_test_window.rs`, 27 labels)
// =============================================================================

fn gradient_dir_label(d: GradientDirection) -> &'static str {
    match d {
        GradientDirection::Horizontal => tr(tl::LocalizedDisplayConverter_Horizontal),
        GradientDirection::Vertical => tr(tl::LocalizedDisplayConverter_Vertical),
        GradientDirection::ForwardDiagonal => tr(tl::LocalizedDisplayConverter_Forward_diagonal),
        GradientDirection::BackwardDiagonal => tr(tl::LocalizedDisplayConverter_Backward_diagonal),
    }
}

fn pattern_label(p: Pattern) -> &'static str {
    match p {
        Pattern::HorizontalLines => tr(tl::LocalizedDisplayConverter_Horizontal_lines),
        Pattern::VerticalLines => tr(tl::LocalizedDisplayConverter_Vertical_lines),
        Pattern::Checkerboard => tr(tl::LocalizedDisplayConverter_Checkerboard),
    }
}

fn motion_dir_label(d: MotionDirection) -> &'static str {
    match d {
        MotionDirection::VerticalBars => tr(tl::LocalizedDisplayConverter_Vertical_bars),
        MotionDirection::HorizontalBars => tr(tl::LocalizedDisplayConverter_Horizontal_bars),
    }
}

fn mode_label(mode: MonitorMode) -> &'static str {
    match mode {
        MonitorMode::Grayscale => tr(tl::MonitorTestWindow_Grayscale),
        MonitorMode::Rgb => tr(tl::MonitorTestWindow_RGB),
        MonitorMode::Gradient => tr(tl::MonitorTestWindow_Gradient),
        MonitorMode::Pattern => tr(tl::MonitorTestWindow_Pattern),
        MonitorMode::Motion => tr(tl::MonitorTestWindow_Motion),
    }
}

pub(crate) fn monitor_test_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let state = signal(MonitorTest::default());
    let grad_start_hex = signal(mt::hex(mt::WHITE));
    let grad_end_hex = signal(mt::hex(mt::BLACK));
    let motion_offset = signal(0.0_f64);
    let anim_running = signal(false);

    let start_motion_loop = move || {
        if headless() || anim_running.get_untracked() {
            return;
        }
        anim_running.set(true);
        spawn(async move {
            let mut last = Instant::now();
            loop {
                if !hub.monitor_test_open.get_untracked()
                    || state.with_untracked(|s| s.mode != MonitorMode::Motion)
                {
                    anim_running.set(false);
                    break;
                }
                let tick = blocking(|| std::thread::sleep(Duration::from_millis(33)));
                let _ = tick.await;
                let dt = last.elapsed().as_secs_f64();
                last = Instant::now();
                let spd = state.with_untracked(|s| s.motion_speed);
                motion_offset.update(|o| *o = mt::advance_motion(*o, dt, spd));
            }
        });
    };

    let preview_src: Memo<Option<ImageSrc>> = computed(move || {
        let s = state.get();
        s.image_key(1.0).map(|key| {
            let img = key.render(640, 360);
            rgba_to_src(&img)
        })
    });

    tool_window(
        "tool-monitor-test",
        tr(tl::MonitorTestWindow_ShareX_Monitor_Test).to_owned(),
        960.0,
        660.0,
        700.0,
        500.0,
        hub.monitor_test_open,
        || {},
        move || {
            let _ = hub.monitor_test_rev.get();
            let mut mode_bar = view().flex_row().flex_wrap().gap_2();
            for m_item in MonitorMode::ALL {
                mode_bar = mode_bar.child(tool_btn(
                    t,
                    None,
                    move || {
                        let lbl = mode_label(m_item);
                        if state.with(|s| s.mode == m_item) {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.to_owned()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        state.update(|s| s.mode = m_item);
                        if m_item == MonitorMode::Motion {
                            start_motion_loop();
                        }
                    },
                ));
            }

            let surface = canvas(move || {
                let s = state.get();
                let mut p = Painter::new();
                let w = 640.0_f32;
                let h = 360.0_f32;
                if let Some(solid) = s.solid_color() {
                    p = p
                        .fill_color(rgba_array_hsla(solid))
                        .fill_rect(0.0, 0.0, w, h);
                } else if let Some(ref src) = preview_src.get() {
                    p = p.draw_image_src(src, bounds(point(px(0.0), px(0.0)), size(px(w), px(h))));
                } else if s.mode == MonitorMode::Motion {
                    let white = rgba_array_hsla(mt::WHITE);
                    let black = rgba_array_hsla(mt::BLACK);
                    p = p.fill_color(white).fill_rect(0.0, 0.0, w, h);
                    let off = motion_offset.get();
                    match s.motion_direction {
                        MotionDirection::VerticalBars => {
                            for x in mt::motion_bar_starts(off, f64::from(w)) {
                                p = p.fill_color(black).fill_rect(
                                    x as f32,
                                    0.0,
                                    mt::MOTION_BAR_SIZE as f32,
                                    h,
                                );
                            }
                        }
                        MotionDirection::HorizontalBars => {
                            for y in mt::motion_bar_starts(off, f64::from(h)) {
                                p = p.fill_color(black).fill_rect(
                                    0.0,
                                    y as f32,
                                    w,
                                    mt::MOTION_BAR_SIZE as f32,
                                );
                            }
                        }
                    }
                }
                p
            })
            .w(px(640.0))
            .h(px(360.0));

            let controls = card(t)
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            view()
                                .gap_1()
                                .child(panel_heading(t, tr(tl::MonitorTestWindow_Monitor_test)))
                                .child(caption(t, tr(tl::MonitorTestWindow_Choose_a_test_pattern_and_adjust_its_properties))),
                        )
                        .child(tool_btn(
                            t,
                            Some(i::STOP),
                            tr(tl::MonitorTestWindow_Close),
                            ActionVariant::Secondary,
                            || true,
                            move || hub.monitor_test_open.set(false),
                        )),
                )
                .child(mode_bar)
                .child(when(
                    move || state.with(|s| s.mode == MonitorMode::Grayscale),
                    move || {
                        setting_slider(
                            t,
                            tr(tl::MonitorTestWindow_Brightness),
                            0.0,
                            mt::CHANNEL_MAX,
                            1.0,
                            move || state.with(|s| s.gray),
                            move |v| state.update(|s| s.gray = v),
                        )
                    },
                ))
                .child(when(
                    move || state.with(|s| s.mode == MonitorMode::Rgb),
                    move || {
                        view()
                            .gap_2()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(caption(t, tr(tl::MonitorTestWindow_Color)))
                                    .child(
                                        view()
                                            .size(px(24.0))
                                            .rounded(px(4.0))
                                            .bg(move || rgba_array_hsla(state.with(|s| s.rgb_color()))),
                                    )
                                    .child(body_text(t, move || mt::hex(state.with(|s| s.rgb_color())))),
                            )
                            .child(setting_slider(
                                t,
                                tr(tl::MonitorTestWindow_Red),
                                0.0,
                                mt::CHANNEL_MAX,
                                1.0,
                                move || state.with(|s| s.red),
                                move |v| state.update(|s| s.red = v),
                            ))
                            .child(setting_slider(
                                t,
                                tr(tl::MonitorTestWindow_Green),
                                0.0,
                                mt::CHANNEL_MAX,
                                1.0,
                                move || state.with(|s| s.green),
                                move |v| state.update(|s| s.green = v),
                            ))
                            .child(setting_slider(
                                t,
                                tr(tl::MonitorTestWindow_Blue),
                                0.0,
                                mt::CHANNEL_MAX,
                                1.0,
                                move || state.with(|s| s.blue),
                                move |v| state.update(|s| s.blue = v),
                            ))
                    },
                ))
                .child(when(
                    move || state.with(|s| s.mode == MonitorMode::Gradient),
                    move || {
                        let mut dirs = view().flex_row().flex_wrap().gap_2();
                        for d in GradientDirection::ALL {
                            dirs = dirs.child(tool_btn(
                                t,
                                None,
                                move || {
                                    let lbl = gradient_dir_label(d);
                                    if state.with(|s| s.gradient_direction == d) {
                                        format!("\u{2713} {lbl}")
                                    } else {
                                        lbl.to_owned()
                                    }
                                },
                                ActionVariant::Secondary,
                                || true,
                                move || state.update(|s| s.gradient_direction = d),
                            ));
                        }
                        view()
                            .gap_2()
                            .child(caption(t, tr(tl::MonitorTestWindow_Colors)))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(view().w(px(120.0)).child(tool_input_fn(
                                        t,
                                        move || grad_start_hex.get(),
                                        move |v| {
                                            grad_start_hex.set(v.to_owned());
                                            if let Some(c) = parse_hex_rgba(v) {
                                                state.update(|s| s.gradient_start = c);
                                            }
                                        },
                                        "#FFFFFF",
                                        || false,
                                    )))
                                    .child(view().w(px(120.0)).child(tool_input_fn(
                                        t,
                                        move || grad_end_hex.get(),
                                        move |v| {
                                            grad_end_hex.set(v.to_owned());
                                            if let Some(c) = parse_hex_rgba(v) {
                                                state.update(|s| s.gradient_end = c);
                                            }
                                        },
                                        "#000000",
                                        || false,
                                    ))),
                            )
                            .child(caption(t, tr(tl::MonitorTestWindow_Direction)))
                            .child(dirs)
                    },
                ))
                .child(when(
                    move || state.with(|s| s.mode == MonitorMode::Pattern),
                    move || {
                        let mut pats = view().flex_row().flex_wrap().gap_2();
                        for pat in Pattern::ALL {
                            pats = pats.child(tool_btn(
                                t,
                                None,
                                move || {
                                    let lbl = pattern_label(pat);
                                    if state.with(|s| s.pattern == pat) {
                                        format!("\u{2713} {lbl}")
                                    } else {
                                        lbl.to_owned()
                                    }
                                },
                                ActionVariant::Secondary,
                                || true,
                                move || state.update(|s| s.pattern = pat),
                            ));
                        }
                        view()
                            .gap_2()
                            .child(caption(t, tr(tl::MonitorTestWindow_Pattern)))
                            .child(pats)
                            .child(setting_slider(
                                t,
                                tr(tl::MonitorTestWindow_Cell_size),
                                mt::PATTERN_SIZE_MIN,
                                mt::PATTERN_SIZE_MAX,
                                1.0,
                                move || state.with(|s| s.pattern_size),
                                move |v| state.update(|s| s.pattern_size = v),
                            ))
                    },
                ))
                .child(when(
                    move || state.with(|s| s.mode == MonitorMode::Motion),
                    move || {
                        let mut dirs = view().flex_row().gap_2();
                        for d in MotionDirection::ALL {
                            dirs = dirs.child(tool_btn(
                                t,
                                None,
                                move || {
                                    let lbl = motion_dir_label(d);
                                    if state.with(|s| s.motion_direction == d) {
                                        format!("\u{2713} {lbl}")
                                    } else {
                                        lbl.to_owned()
                                    }
                                },
                                ActionVariant::Secondary,
                                || true,
                                move || state.update(|s| s.motion_direction = d),
                            ));
                        }
                        view()
                            .gap_2()
                            .child(caption(t, tr(tl::MonitorTestWindow_Direction)))
                            .child(dirs)
                            .child(setting_slider(
                                t,
                                tr(tl::MonitorTestWindow_Speed),
                                mt::MOTION_SPEED_MIN,
                                mt::MOTION_SPEED_MAX,
                                10.0,
                                move || state.with(|s| s.motion_speed),
                                move |v| state.update(|s| s.motion_speed = v),
                            ))
                            .child(caption(t, move || format!("{} px/s", mt::format_value(state.with(|s| s.motion_speed)))))
                    },
                ));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    view()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .bg(move || t.bg_panel())
                        .p_2()
                        .child(surface),
                )
                .child(scroll().flex_1().child(controls))
                .into_element()
        },
    )
}

// =============================================================================
// 4. Display Diagnostics (`display_diagnostics_window.rs`, 12 labels)
// =============================================================================

pub(crate) fn display_diagnostics_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let report = signal(crate::debug_menu::collect_display_diagnostics(headless()));
    let status = signal(String::new());

    effect(move || {
        let message = status.get();
        if !message.is_empty() {
            spawn(async move {
                timer(Duration::from_secs(4)).await;
                if status.get_untracked() == message {
                    status.set(String::new());
                }
            });
        }
    });

    tool_window(
        "tool-display-diagnostics",
        tr(m::DisplayDiagnosticsWindow_Title).to_owned(),
        900.0,
        740.0,
        640.0,
        540.0,
        hub.display_diagnostics_open,
        || {},
        move || {
            let _ = hub.display_diagnostics_rev.get();
            report.set(crate::debug_menu::collect_display_diagnostics(headless()));
            status.set(String::new());

            nsh_core::element::on_key("escape", move |_| {
                hub.display_diagnostics_open.set(false);
            });

            let toolbar = view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::CLIPBOARD_COPY),
                    tr(m::DisplayDiagnosticsWindow_CopyToClipboard),
                    ActionVariant::Primary,
                    || true,
                    move || {
                        let txt = report.with_untracked(|r| r.text.clone());
                        if txt.is_empty() {
                            return;
                        }
                        match copy_text_to_clipboard(txt) {
                            Ok(()) => status.set(tr(m::DisplayDiagnosticsWindow_Copied).to_owned()),
                            Err(e) => status.set(e),
                        }
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SAVE_AS),
                    tr(m::DisplayDiagnosticsWindow_SaveAs),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        let txt = report.with_untracked(|r| r.text.clone());
                        if txt.is_empty() {
                            return;
                        }
                        let name = format!(
                            "ShareX-display-diagnostics-{}.txt",
                            chrono::Local::now().format("%Y-%m-%d-%H%M%S")
                        );
                        pick_save_file(
                            name,
                            vec![FileFilter::new(
                                tr(m::DisplayDiagnosticsWindow_TextFile),
                                ["txt"],
                            )],
                            move |p| match crate::debug_menu::write_diagnostics_report(p, &txt) {
                                Ok(saved) => status.set(fmt_one(
                                    m::DisplayDiagnosticsWindow_Saved0,
                                    &saved.display().to_string(),
                                )),
                                Err(e) => status.set(e.to_string()),
                            },
                        );
                    },
                ))
                .child(view().flex_1())
                .child(caption(t, move || status.get()))
                .child(tool_btn(
                    t,
                    Some(i::REFRESH),
                    tr(m::DisplayDiagnosticsWindow_Refresh),
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        report.set(crate::debug_menu::collect_display_diagnostics(headless()));
                        status.set(String::new());
                    },
                ));

            let reserved_color = Rgba8 {
                r: 234,
                g: 179,
                b: 8,
                a: 220,
            }
            .to_hsla();
            let layout_canvas = {
                let cw = 760.0_f32;
                let ch = 170.0_f32;
                let pad = 16.0_f32;
                let canvas_el = canvas(move || {
                    let rep = report.get();
                    let mut p = Painter::new();
                    p = p.fill_color(t.bg_panel()).fill_rect(0.0, 0.0, cw, ch);
                    if !rep.monitors.is_empty() {
                        let min_x = rep.monitors.iter().map(|m| m.bounds.x).min().unwrap_or(0);
                        let min_y = rep.monitors.iter().map(|m| m.bounds.y).min().unwrap_or(0);
                        let max_x = rep
                            .monitors
                            .iter()
                            .map(|m| m.bounds.right())
                            .max()
                            .unwrap_or(1920);
                        let max_y = rep
                            .monitors
                            .iter()
                            .map(|m| m.bounds.bottom())
                            .max()
                            .unwrap_or(1080);
                        let span_w = (max_x - min_x).max(1) as f32;
                        let span_h = (max_y - min_y).max(1) as f32;
                        let scale = ((cw - pad * 2.0) / span_w).min((ch - pad * 2.0) / span_h);
                        let ox = (cw - span_w * scale) * 0.5;
                        let oy = (ch - span_h * scale) * 0.5;
                        for mon in &rep.monitors {
                            let rx = ox + (mon.bounds.x - min_x) as f32 * scale;
                            let ry = oy + (mon.bounds.y - min_y) as f32 * scale;
                            let rw = (mon.bounds.width as f32 * scale).max(20.0);
                            let rh = (mon.bounds.height as f32 * scale).max(16.0);
                            let fill = if mon.primary {
                                t.accent()
                            } else {
                                t.control_bg()
                            };
                            p = p
                                .fill_color(fill)
                                .fill_rect(rx, ry, rw, rh)
                                .stroke_color(t.border())
                                .line_width(1.5)
                                .stroke_rect(bounds(point(px(rx), px(ry)), size(px(rw), px(rh))));
                            // Draw reserved strips only where working_area differs from bounds.
                            let top_res = (mon.working_area.y - mon.bounds.y).max(0) as f32 * scale;
                            if top_res >= 1.0 {
                                let h = top_res.max(4.0).min(rh);
                                p = p.fill_color(reserved_color).fill_rect(
                                    rx + 1.0,
                                    ry + 1.0,
                                    (rw - 2.0).max(0.0),
                                    h,
                                );
                            }
                            let bot_res = (mon.bounds.bottom() - mon.working_area.bottom()).max(0)
                                as f32
                                * scale;
                            if bot_res >= 1.0 {
                                let h = bot_res.max(4.0).min(rh);
                                p = p.fill_color(reserved_color).fill_rect(
                                    rx + 1.0,
                                    ry + rh - h - 1.0,
                                    (rw - 2.0).max(0.0),
                                    h,
                                );
                            }
                            let left_res =
                                (mon.working_area.x - mon.bounds.x).max(0) as f32 * scale;
                            if left_res >= 1.0 {
                                let w = left_res.max(4.0).min(rw);
                                p = p.fill_color(reserved_color).fill_rect(
                                    rx + 1.0,
                                    ry + 1.0,
                                    w,
                                    (rh - 2.0).max(0.0),
                                );
                            }
                            let right_res = (mon.bounds.right() - mon.working_area.right()).max(0)
                                as f32
                                * scale;
                            if right_res >= 1.0 {
                                let w = right_res.max(4.0).min(rw);
                                p = p.fill_color(reserved_color).fill_rect(
                                    rx + rw - w - 1.0,
                                    ry + 1.0,
                                    w,
                                    (rh - 2.0).max(0.0),
                                );
                            }
                        }
                        if let Some((mx, my)) = rep.cursor {
                            let cx = ox + (mx - min_x) as f32 * scale;
                            let cy = oy + (my - min_y) as f32 * scale;
                            p = p
                                .fill_color(
                                    Rgba8 {
                                        r: 231,
                                        g: 72,
                                        b: 86,
                                        a: 255,
                                    }
                                    .to_hsla(),
                                )
                                .fill_rect(cx - 3.0, cy - 3.0, 6.0, 6.0);
                        }
                    }
                    p
                })
                .w(px(cw))
                .h(px(ch));

                let labels_overlay = dynamic(move || {
                    let rep = report.get();
                    let mut layer = view().absolute().inset_0();
                    if !rep.monitors.is_empty() {
                        let min_x = rep.monitors.iter().map(|m| m.bounds.x).min().unwrap_or(0);
                        let min_y = rep.monitors.iter().map(|m| m.bounds.y).min().unwrap_or(0);
                        let max_x = rep
                            .monitors
                            .iter()
                            .map(|m| m.bounds.right())
                            .max()
                            .unwrap_or(1920);
                        let max_y = rep
                            .monitors
                            .iter()
                            .map(|m| m.bounds.bottom())
                            .max()
                            .unwrap_or(1080);
                        let span_w = (max_x - min_x).max(1) as f32;
                        let span_h = (max_y - min_y).max(1) as f32;
                        let scale = ((cw - pad * 2.0) / span_w).min((ch - pad * 2.0) / span_h);
                        let ox = (cw - span_w * scale) * 0.5;
                        let oy = (ch - span_h * scale) * 0.5;
                        for (idx, mon) in rep.monitors.iter().enumerate() {
                            let rx = ox + (mon.bounds.x - min_x) as f32 * scale;
                            let ry = oy + (mon.bounds.y - min_y) as f32 * scale;
                            let rw = (mon.bounds.width as f32 * scale).max(20.0);
                            let rh = (mon.bounds.height as f32 * scale).max(16.0);
                            let primary = mon.primary;
                            let id_label = format!("#{}", idx + 1);
                            let res_label = format!("{}×{}", mon.bounds.width, mon.bounds.height);
                            layer = layer.child(
                                view()
                                    .absolute()
                                    .left(px(rx))
                                    .top(px(ry))
                                    .w(px(rw))
                                    .h(px(rh))
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        text(id_label)
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || {
                                                if primary { t.accent_fg() } else { t.text() }
                                            }),
                                    )
                                    .child(text(res_label).text_size(px(11.0)).text_color(
                                        move || {
                                            if primary {
                                                t.accent_fg()
                                            } else {
                                                t.text_secondary()
                                            }
                                        },
                                    )),
                            );
                        }
                    }
                    layer
                });

                view()
                    .relative()
                    .w(px(cw))
                    .h(px(ch))
                    .child(canvas_el)
                    .child(labels_overlay)
            };

            let legend = view()
                .flex_row()
                .items_center()
                .gap_4()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            view()
                                .size(px(10.0))
                                .rounded(px(2.0))
                                .bg(move || t.accent()),
                        )
                        .child(caption(t, tr(m::DisplayDiagnosticsWindow_PrimaryMonitor))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            view()
                                .size(px(10.0))
                                .rounded(px(2.0))
                                .bg(reserved_color)
                                .border_1()
                                .border_color(move || t.border()),
                        )
                        .child(caption(t, tr(m::DisplayDiagnosticsWindow_ReservedArea))),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(view().size(px(10.0)).rounded(px(5.0)).bg(move || {
                            Rgba8 {
                                r: 231,
                                g: 72,
                                b: 86,
                                a: 255,
                            }
                            .to_hsla()
                        }))
                        .child(caption(t, tr(m::DisplayDiagnosticsWindow_MouseCursor))),
                );

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(toolbar)
                .child(
                    card(t)
                        .gap_2()
                        .child(panel_heading(
                            t,
                            tr(m::DisplayDiagnosticsWindow_DisplayLayout),
                        ))
                        .child(caption(t, tr(m::DisplayDiagnosticsWindow_Description)))
                        .child(layout_canvas)
                        .child(legend),
                )
                .child(
                    card(t).flex_1().min_h(px(0.0)).child(
                        scroll()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .p_3()
                            .rounded(px(4.0))
                            .bg(move || t.control_bg())
                            .border_1()
                            .border_color(move || t.control_border())
                            .child(
                                text(move || report.with(|r| r.text.clone()))
                                    .app_class("font-mono")
                                    .text_size(px(12.0))
                                    .text_color(move || t.text()),
                            ),
                    ),
                )
                .into_element()
        },
    )
}

// =============================================================================
// 5. Borderless Window (`borderless_window_window.rs`, 14 labels)
// =============================================================================

fn load_bw_settings() -> BorderlessWindowSettings {
    load_app_config()
        .default_task_settings
        .tools_settings
        .map(|t| t.borderless_window_settings)
        .unwrap_or_default()
}

fn save_bw_settings(bw_set: BorderlessWindowSettings) {
    update_app_config(move |cfg| {
        let mut tools = cfg
            .default_task_settings
            .tools_settings
            .clone()
            .unwrap_or_default();
        tools.borderless_window_settings = bw_set;
        cfg.default_task_settings.tools_settings = Some(tools);
    });
}

pub(crate) fn borderless_window_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let initial = load_bw_settings();
    let window_title = signal(if initial.remember_window_title {
        initial.window_title.clone()
    } else {
        String::new()
    });
    let remember_title = signal(initial.remember_window_title);
    let close_after = signal(initial.auto_close_window);
    let keep_taskbar = signal(initial.exclude_taskbar_area);
    let listed: Signal<Vec<(iw::Handle, String)>> = signal(Vec::new());
    let selected_handle: Signal<Option<iw::Handle>> = signal(None);
    let status = signal(String::new());

    let persist = move || {
        let rem = remember_title.get_untracked();
        save_bw_settings(BorderlessWindowSettings {
            remember_window_title: rem,
            window_title: if rem {
                window_title.get_untracked()
            } else {
                String::new()
            },
            auto_close_window: close_after.get_untracked(),
            exclude_taskbar_area: keep_taskbar.get_untracked(),
            other: Default::default(),
        });
    };

    let refresh_windows = move || {
        let items = if headless() {
            Vec::new()
        } else {
            iw::visible_windows(0)
                .into_iter()
                .map(|w| (w.handle, w.title))
                .collect()
        };
        listed.set(items);
    };

    tool_window(
        "tool-borderless-window",
        tr(tl::BorderlessWindowWindow_ShareX_Borderless_Window).to_owned(),
        580.0,
        520.0,
        480.0,
        440.0,
        hub.borderless_window_open,
        || {},
        move || {
            let _ = hub.borderless_window_rev.get();
            let mut list_view = view().gap_1();
            for (h, title) in listed.get() {
                let lbl = title.clone();
                let is_sel = selected_handle.get() == Some(h);
                list_view = list_view.child(tool_btn(
                    t,
                    None,
                    move || {
                        if is_sel {
                            format!("\u{2713} {lbl}")
                        } else {
                            lbl.clone()
                        }
                    },
                    ActionVariant::Ghost,
                    || true,
                    move || {
                        selected_handle.set(Some(h));
                        window_title.set(title.clone());
                        persist();
                    },
                ));
            }

            let can_toggle = move || {
                selected_handle.get().is_some() || !window_title.with(|s| s.trim().is_empty())
            };

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(panel_heading(t, tr(tl::BorderlessWindowWindow_Window)))
                                .child(tool_btn(
                                    t,
                                    Some(i::REFRESH),
                                    tr(tl::BorderlessWindowWindow_Select_window),
                                    ActionVariant::Secondary,
                                    || true,
                                    refresh_windows,
                                )),
                        )
                        .child(caption(t, tr(tl::BorderlessWindowWindow_Window_list)))
                        .child(scroll().h(px(140.0)).rounded(px(4.0)).bg(move || t.bg_panel()).child(list_view))
                        .child(caption(t, tr(tl::BorderlessWindowWindow_Window_title)))
                        .child(tool_input_fn(
                            t,
                            move || window_title.get(),
                            move |v| {
                                window_title.set(v.to_owned());
                                selected_handle.set(None);
                                persist();
                            },
                            tr(tl::BorderlessWindowWindow_Enter_a_window_title_manually),
                            || false,
                        )),
                )
                .child(
                    card(t)
                        .gap_2()
                        .child(panel_heading(t, tr(tl::BorderlessWindowWindow_Options)))
                        .child(tool_checkbox(
                            t,
                            tr(tl::BorderlessWindowWindow_Remember_window_title),
                            move || remember_title.get(),
                            move |v| {
                                remember_title.set(v);
                                persist();
                            },
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(tl::BorderlessWindowWindow_Close_after_toggling),
                            move || close_after.get(),
                            move |v| {
                                close_after.set(v);
                                persist();
                            },
                        ))
                        .child(tool_checkbox(
                            t,
                            tr(tl::BorderlessWindowWindow_Keep_taskbar_visible),
                            move || keep_taskbar.get(),
                            move |v| {
                                keep_taskbar.set(v);
                                persist();
                            },
                        )),
                )
                .child(caption(
                    t,
                    tr(tl::BorderlessWindowWindow_Toggle_again_to_restore_the_original_border_and_window_size),
                ))
                .child(caption(t, move || status.get()))
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .child(tool_btn(
                            t,
                            Some(i::BORDERLESS_WINDOW),
                            tr(tl::BorderlessWindowWindow_Toggle_borderless),
                            ActionVariant::Primary,
                            can_toggle,
                            move || {
                                let Some(backend) = bw::backend() else {
                                    status.set(fmt_one(
                                        tl::BorderlessWindowViewModel_Unable_to_toggle,
                                        "Unsupported on this platform.",
                                    ));
                                    return;
                                };
                                let working_area = keep_taskbar.get_untracked();
                                let res = if let Some(h) = selected_handle.get_untracked() {
                                    bw::manager().toggle(backend, h, working_area).map(|()| true)
                                } else {
                                    bw::manager().toggle_title(backend, window_title.get_untracked().trim(), working_area)
                                };
                                match res {
                                    Ok(true) => {
                                        status.set(String::new());
                                        if close_after.get_untracked() {
                                            hub.borderless_window_open.set(false);
                                        }
                                    }
                                    Ok(false) => {
                                        status.set(tr(tl::BorderlessWindowViewModel_Window_not_found).to_owned());
                                    }
                                    Err(e) => {
                                        status.set(fmt_one(tl::BorderlessWindowViewModel_Unable_to_toggle, &e.to_string()));
                                    }
                                }
                            },
                        )),
                )
                .into_element()
        },
    )
}
