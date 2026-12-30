//! Slice 4 dedicated NSH Remote Storage Browser window (Package C, #2009):
//! - `remote_storage_browser.rs` (35 labels)
//! - `remote_storage_browser/model.rs` (3 labels)

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::sync::Arc;

use nsh_core::{file_dialog::FileFilter, geometry::px, prelude::*};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card};
use sharex_uploaders::{
    Job,
    remote::TransferOptions,
    remote_storage::{RemoteStorageItem, RemoteStorageProvider, ftp_provider, s3_provider},
};

use crate::{
    store::{AppStore, MainView},
    store_settings::{LocalSlot, job_proxy, known_hosts_path, load_uploaders},
    tool_windows::{
        body_text, caption, copy_text_to_clipboard, pick_save_file, tool_btn, tool_input,
        tool_window,
    },
    tools_views::ActiveTool,
};

type Provider = Arc<dyn RemoteStorageProvider>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Size,
    Modified,
}

#[derive(Clone, PartialEq, Eq)]
enum PromptMode {
    None,
    NewFolder,
    Rename,
    Delete { non_empty_folder: bool },
}

fn fmt_one(key: sharex_l10n::Key, a: &str) -> String {
    tr(key).replace("{0}", a)
}

fn fmt_two(key: sharex_l10n::Key, a: &str, b: &str) -> String {
    tr(key).replace("{0}", a).replace("{1}", b)
}

fn fmt_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn build_providers(allow_upload: bool) -> Vec<Provider> {
    let cfg = load_uploaders();
    let mut providers: Vec<Provider> = Vec::new();
    if sharex_uploaders::s3::is_valid_s3_remote_storage(&cfg.amazon_s3_settings) {
        providers.push(Arc::from(s3_provider(
            cfg.amazon_s3_settings.clone(),
            allow_upload,
        )));
    }
    let opts = TransferOptions {
        known_hosts: known_hosts_path(),
        ..Default::default()
    };
    for acc in &cfg.ftp_account_list {
        if acc.host.as_deref().is_some_and(|h| !h.trim().is_empty()) {
            providers.push(Arc::from(ftp_provider(
                acc.clone(),
                opts.clone(),
                allow_upload,
            )));
        }
    }
    providers
}

fn make_job() -> Job {
    Job {
        proxy: job_proxy(),
        ..Default::default()
    }
}

fn item_count_line(items: &[RemoteStorageItem]) -> String {
    let files = items.iter().filter(|i| !i.is_folder).count();
    let folders = items.len() - files;
    let total: u64 = items
        .iter()
        .filter(|i| !i.is_folder)
        .filter_map(|i| i.size)
        .sum();
    tr(tl::RemoteStorageBrowser_ItemCount)
        .replace("{0}", &files.to_string())
        .replace("{1}", &folders.to_string())
        .replace("{2}", &fmt_size(total))
}

pub(crate) fn remote_storage_browser_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let hub = store.tools;
    let providers: LocalSlot<Vec<Provider>> = LocalSlot::new(Vec::new());
    let prov_idx = signal(0usize);
    let current_path = signal(String::new());
    let location_display = signal(String::new());
    let folder_items: LocalSlot<Vec<RemoteStorageItem>> = LocalSlot::new(Vec::new());
    let search_text = signal(String::new());
    let sort_col = signal(SortCol::Name);
    let sort_desc = signal(false);
    let selected_path: Signal<Option<String>> = signal(None);
    let prompt_mode = signal(PromptMode::None);
    let prompt_input = signal(String::new());
    let busy = signal(false);
    let status = signal(String::new());
    let rev = signal(0u64);

    let current_provider = move || -> Option<Provider> {
        let idx = prov_idx.get_untracked();
        providers.with_untracked(|v| v.get(idx).cloned())
    };

    let load_dir = move |path: String| {
        let Some(prov) = current_provider() else {
            return;
        };
        busy.set(true);
        status.set(tr(tl::RemoteStorageBrowser_Loading).to_owned());
        let p_clone = path.clone();
        let job = blocking(move || prov.items(&make_job(), &p_clone));
        spawn(async move {
            busy.set(false);
            match job.await {
                Ok(Ok(items)) => {
                    status.set(item_count_line(&items));
                    if let Some(p) = current_provider() {
                        location_display.set(p.display_path(&path));
                    }
                    current_path.set(path);
                    folder_items.set(items);
                    selected_path.set(None);
                    rev.update(|n| *n += 1);
                }
                Ok(Err(e)) => status.set(format!(
                    "{} {e}",
                    tr(tl::RemoteStorageBrowser_OperationFailed)
                )),
                Err(e) => status.set(format!(
                    "{} {e}",
                    tr(tl::RemoteStorageBrowser_OperationFailed)
                )),
            }
        });
    };

    let refresh_providers = move || {
        let allow_upload = !store.disable_upload.get_untracked();
        let list = build_providers(allow_upload);
        let empty = list.is_empty();
        providers.set(list);
        prov_idx.set(0);
        if empty {
            folder_items.set(Vec::new());
            location_display.set(String::new());
            status.set(tr(m::TaskHelpers_RemoteStorageNotConfigured).to_owned());
            rev.update(|n| *n += 1);
        } else {
            let root = current_provider()
                .map(|p| p.root_path())
                .unwrap_or_default();
            load_dir(root);
        }
    };

    tool_window(
        "tool-remote-storage-browser",
        tr(tl::RemoteStorageBrowser_Title).to_owned(),
        980.0,
        660.0,
        740.0,
        520.0,
        hub.remote_storage_open,
        || {},
        move || {
            let _ = hub.remote_storage_rev.get();
            let _ = rev.get();

            let prov_names: Vec<String> =
                providers.with_untracked(|v| v.iter().map(|p| p.display_name()).collect());
            let has_providers = !prov_names.is_empty();
            let caps = current_provider()
                .map(|p| p.capabilities())
                .unwrap_or_default();

            // Filtered & sorted view of items.
            let q = search_text.get().trim().to_lowercase();
            let col = sort_col.get();
            let desc = sort_desc.get();
            let mut visible: Vec<RemoteStorageItem> = folder_items.with_untracked(|all| {
                all.iter()
                    .filter(|it| q.is_empty() || it.name.to_lowercase().contains(&q))
                    .cloned()
                    .collect()
            });
            visible.sort_by(|a, b| {
                let ord = b.is_folder.cmp(&a.is_folder).then_with(|| match col {
                    SortCol::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    SortCol::Size => a.size.unwrap_or(0).cmp(&b.size.unwrap_or(0)),
                    SortCol::Modified => a.modified.cmp(&b.modified),
                });
                if desc { ord.reverse() } else { ord }
            });

            let sel_item: Option<RemoteStorageItem> = selected_path
                .get()
                .and_then(|sp| visible.iter().find(|it| it.path == sp).cloned());
            let has_sel = sel_item.is_some();
            let sel_is_file = sel_item.as_ref().is_some_and(|i| !i.is_folder);
            let sel_url = sel_item
                .as_ref()
                .and_then(|it| current_provider().and_then(|p| p.url(it)));
            let has_url = sel_url.is_some();
            let can_up = current_provider()
                .and_then(|p| p.parent_path(&current_path.get()))
                .is_some();

            let mut prov_row = view().flex_row().flex_wrap().gap_1();
            for (idx, name) in prov_names.iter().enumerate() {
                let name_lbl = name.clone();
                prov_row = prov_row.child(tool_btn(
                    t,
                    None,
                    move || {
                        if prov_idx.get() == idx {
                            format!("\u{2713} {name_lbl}")
                        } else {
                            name_lbl.clone()
                        }
                    },
                    ActionVariant::Secondary,
                    || true,
                    move || {
                        prov_idx.set(idx);
                        let root = current_provider()
                            .map(|p| p.root_path())
                            .unwrap_or_default();
                        load_dir(root);
                    },
                ));
            }

            let mut rows = view().gap_1();
            if !has_providers {
                rows = rows.child(
                    view()
                        .gap_2()
                        .p_3()
                        .child(body_text(t, tr(m::TaskHelpers_RemoteStorageNotConfigured)))
                        .child(view().flex_row().child(tool_btn(
                            t,
                            Some(i::SETTINGS),
                            tr(m::MainMenuBuilder_DestinationSettings),
                            ActionVariant::Primary,
                            || true,
                            move || {
                                hub.remote_storage_open.set(false);
                                store.open_view(MainView::DestinationSettings);
                            },
                        ))),
                );
            } else if visible.is_empty() && !busy.get() {
                let empty_msg = if q.is_empty() {
                    tr(tl::RemoteStorageBrowser_EmptyFolder)
                } else {
                    tr(tl::RemoteStorageBrowser_NoMatchingItems)
                };
                rows = rows.child(caption(t, empty_msg));
            } else {
                for it in &visible {
                    let is_sel = selected_path.get().as_deref() == Some(it.path.as_str());
                    let it_path = it.path.clone();
                    let it_folder = it.is_folder;
                    let name_txt = if it.is_folder {
                        format!("[DIR] {}", it.name)
                    } else {
                        it.name.clone()
                    };
                    let size_txt = it.size.map(fmt_size).unwrap_or_default();
                    let mod_txt = it
                        .modified
                        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    rows = rows.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(view().flex_1().child(tool_btn(
                                t,
                                Some(if it_folder {
                                    i::FOLDER_OPEN
                                } else {
                                    i::FILE_TEXT
                                }),
                                move || {
                                    if is_sel {
                                        format!("\u{2713} {name_txt}")
                                    } else {
                                        name_txt.clone()
                                    }
                                },
                                ActionVariant::Ghost,
                                || true,
                                move || {
                                    if is_sel && it_folder {
                                        load_dir(it_path.clone());
                                    } else {
                                        selected_path.set(Some(it_path.clone()));
                                    }
                                },
                            )))
                            .child(view().w(px(100.0)).child(caption(t, size_txt)))
                            .child(view().w(px(150.0)).child(caption(t, mod_txt))),
                    );
                }
            }

            let sel_for_prompt = sel_item.clone();
            let prompt_bar = when(
                move || prompt_mode.get() != PromptMode::None,
                move || {
                    let mode = prompt_mode.get();
                    let sel_for_action = sel_for_prompt.clone();
                    match mode {
                        PromptMode::None => view(),
                        PromptMode::NewFolder => card(t)
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(caption(t, tr(tl::RemoteStorageBrowser_NewFolder)))
                            .child(view().flex_1().child(tool_input(
                                t,
                                prompt_input,
                                tr(tl::RemoteStorageBrowser_NewFolder),
                            )))
                            .child(tool_btn(
                                t,
                                None,
                                tr(tl::RemoteStorageBrowser_CreateFolder),
                                ActionVariant::Primary,
                                || true,
                                move || {
                                    let name = prompt_input.get_untracked().trim().to_owned();
                                    if name.is_empty() {
                                        return;
                                    }
                                    let exists = folder_items.with_untracked(|all| {
                                        all.iter().any(|it| it.name.eq_ignore_ascii_case(&name))
                                    });
                                    if exists {
                                        status.set(fmt_one(
                                            tl::RemoteStorageBrowser_NameAlreadyExists,
                                            &name,
                                        ));
                                        return;
                                    }
                                    let Some(prov) = current_provider() else {
                                        return;
                                    };
                                    let dir = current_path.get_untracked();
                                    prompt_mode.set(PromptMode::None);
                                    busy.set(true);
                                    let name_c = name.clone();
                                    let dir_c = dir.clone();
                                    let job = blocking(move || {
                                        prov.create_folder(&make_job(), &dir_c, &name_c)
                                    });
                                    spawn(async move {
                                        busy.set(false);
                                        match job.await {
                                            Ok(Ok(())) => {
                                                status.set(fmt_one(
                                                    tl::RemoteStorageBrowser_CreatedFolder,
                                                    &name,
                                                ));
                                                load_dir(dir);
                                            }
                                            Ok(Err(e)) => status.set(e.to_string()),
                                            Err(e) => status.set(e.to_string()),
                                        }
                                    });
                                },
                            ))
                            .child(tool_btn(
                                t,
                                None,
                                tr(tl::RemoteStorageBrowser_Cancel),
                                ActionVariant::Secondary,
                                || true,
                                move || prompt_mode.set(PromptMode::None),
                            )),
                        PromptMode::Rename => card(t)
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(caption(t, tr(tl::RemoteStorageBrowser_Rename)))
                            .child(view().flex_1().child(tool_input(
                                t,
                                prompt_input,
                                tr(tl::RemoteStorageBrowser_Name),
                            )))
                            .child(tool_btn(
                                t,
                                None,
                                tr(tl::RemoteStorageBrowser_Rename),
                                ActionVariant::Primary,
                                || true,
                                move || {
                                    let Some(item) = sel_for_action.clone() else {
                                        return;
                                    };
                                    let new_name = prompt_input.get_untracked().trim().to_owned();
                                    if new_name.is_empty() {
                                        return;
                                    }
                                    let Some(prov) = current_provider() else {
                                        return;
                                    };
                                    let dir = current_path.get_untracked();
                                    prompt_mode.set(PromptMode::None);
                                    busy.set(true);
                                    let old_name = item.name.clone();
                                    let new_c = new_name.clone();
                                    let job =
                                        blocking(move || prov.rename(&make_job(), &item, &new_c));
                                    spawn(async move {
                                        busy.set(false);
                                        match job.await {
                                            Ok(Ok(())) => {
                                                status.set(fmt_two(
                                                    tl::RemoteStorageBrowser_Renamed,
                                                    &old_name,
                                                    &new_name,
                                                ));
                                                load_dir(dir);
                                            }
                                            Ok(Err(e)) => status.set(e.to_string()),
                                            Err(e) => status.set(e.to_string()),
                                        }
                                    });
                                },
                            ))
                            .child(tool_btn(
                                t,
                                None,
                                tr(tl::RemoteStorageBrowser_Cancel),
                                ActionVariant::Secondary,
                                || true,
                                move || prompt_mode.set(PromptMode::None),
                            )),
                        PromptMode::Delete { non_empty_folder } => {
                            let msg = if let Some(ref it) = sel_for_action {
                                if it.is_folder && non_empty_folder {
                                    fmt_one(
                                        tl::RemoteStorageBrowser_DeleteNonEmptyFolderConfirmation,
                                        &it.name,
                                    )
                                } else if it.is_folder {
                                    fmt_one(
                                        tl::RemoteStorageBrowser_DeleteFolderConfirmation,
                                        &it.name,
                                    )
                                } else {
                                    fmt_one(
                                        tl::RemoteStorageBrowser_DeleteFileConfirmation,
                                        &it.name,
                                    )
                                }
                            } else {
                                String::new()
                            };
                            card(t)
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(body_text(t, msg))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap_2()
                                        .child(tool_btn(
                                            t,
                                            None,
                                            tr(tl::RemoteStorageBrowser_Delete),
                                            ActionVariant::Primary,
                                            || true,
                                            move || {
                                                let Some(item) = sel_for_action.clone() else {
                                                    return;
                                                };
                                                let Some(prov) = current_provider() else {
                                                    return;
                                                };
                                                let dir = current_path.get_untracked();
                                                prompt_mode.set(PromptMode::None);
                                                busy.set(true);
                                                let name = item.name.clone();
                                                let job = blocking(move || {
                                                    prov.delete(&make_job(), &item)
                                                });
                                                spawn(async move {
                                                    busy.set(false);
                                                    match job.await {
                                                        Ok(Ok(())) => {
                                                            status.set(fmt_one(
                                                                tl::RemoteStorageBrowser_Deleted,
                                                                &name,
                                                            ));
                                                            load_dir(dir);
                                                        }
                                                        Ok(Err(e)) => status.set(e.to_string()),
                                                        Err(e) => status.set(e.to_string()),
                                                    }
                                                });
                                            },
                                        ))
                                        .child(tool_btn(
                                            t,
                                            None,
                                            tr(tl::RemoteStorageBrowser_Cancel),
                                            ActionVariant::Secondary,
                                            || true,
                                            move || prompt_mode.set(PromptMode::None),
                                        )),
                                )
                        }
                    }
                },
            );

            let sel_for_dl = sel_item.clone();
            let sel_for_view = sel_item.clone();
            let sel_for_rename = sel_item.clone();
            let sel_for_del = sel_item.clone();
            let url_open = sel_url.clone();
            let url_copy = sel_url.clone();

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
                                .gap_2()
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(caption(t, tr(tl::RemoteStorageBrowser_Provider)))
                                        .child(prov_row),
                                )
                                .child(tool_btn(
                                    t,
                                    Some(i::REFRESH),
                                    tr(tl::RemoteStorageBrowser_Refresh),
                                    ActionVariant::Secondary,
                                    || true,
                                    refresh_providers,
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(caption(t, tr(tl::RemoteStorageBrowser_Location)))
                                .child(
                                    view()
                                        .flex_1()
                                        .child(body_text(t, move || location_display.get())),
                                )
                                .child(tool_btn(
                                    t,
                                    Some(i::CHEVRON_UP),
                                    tr(tl::RemoteStorageBrowser_Up),
                                    ActionVariant::Secondary,
                                    move || has_providers && can_up && !busy.get(),
                                    move || {
                                        if let Some(parent) = current_provider().and_then(|p| {
                                            p.parent_path(&current_path.get_untracked())
                                        }) {
                                            load_dir(parent);
                                        }
                                    },
                                ))
                                .child(view().w(px(220.0)).child(tool_input(
                                    t,
                                    search_text,
                                    tr(tl::RemoteStorageBrowser_SearchCurrentFolder),
                                ))),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::UPLOAD),
                            tr(tl::RemoteStorageBrowser_Upload),
                            ActionVariant::Primary,
                            move || has_providers && caps.upload && !busy.get(),
                            move || {
                                let picked = pick_paths(
                                    OpenDialog::files()
                                        .multiple(true)
                                        .title(tr(tl::RemoteStorageBrowser_SelectFilesToUpload)),
                                );
                                spawn(async move {
                                    if let Ok(Some(paths)) = picked.await
                                        && !paths.is_empty()
                                        && let Some(prov) = current_provider()
                                    {
                                        let dir = current_path.get_untracked();
                                        busy.set(true);
                                        let dir_c = dir.clone();
                                        let job = blocking(move || -> Result<usize, String> {
                                            let mut count = 0;
                                            for p in paths {
                                                let bytes =
                                                    std::fs::read(&p).map_err(|e| e.to_string())?;
                                                let name = p
                                                    .file_name()
                                                    .map(|n| n.to_string_lossy().into_owned())
                                                    .unwrap_or_else(|| "file".to_owned());
                                                prov.upload(&make_job(), &dir_c, &name, &bytes)
                                                    .map_err(|e| e.to_string())?;
                                                count += 1;
                                            }
                                            Ok(count)
                                        });
                                        busy.set(false);
                                        match job.await {
                                            Ok(Ok(n)) => {
                                                status.set(fmt_one(
                                                    tl::RemoteStorageBrowser_UploadedFiles,
                                                    &n.to_string(),
                                                ));
                                                load_dir(dir);
                                            }
                                            Ok(Err(e)) => status.set(e),
                                            Err(e) => status.set(e.to_string()),
                                        }
                                    }
                                });
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::SAVE),
                            tr(tl::RemoteStorageBrowser_Download),
                            ActionVariant::Secondary,
                            move || has_providers && caps.download && sel_is_file && !busy.get(),
                            move || {
                                let Some(item) = sel_for_dl.clone() else {
                                    return;
                                };
                                let Some(prov) = current_provider() else {
                                    return;
                                };
                                let name = item.name.clone();
                                pick_save_file(
                                    name.clone(),
                                    vec![FileFilter::new(
                                        tr(tl::RemoteStorageBrowser_SaveDownloadedFile),
                                        ["*"],
                                    )],
                                    move |dest| {
                                        busy.set(true);
                                        let dest_c = dest.clone();
                                        let job = blocking(move || -> Result<(), String> {
                                            let mut f = std::fs::File::create(&dest_c)
                                                .map_err(|e| e.to_string())?;
                                            prov.download(&make_job(), &item, &mut f)
                                                .map_err(|e| e.to_string())
                                        });
                                        spawn(async move {
                                            busy.set(false);
                                            match job.await {
                                                Ok(Ok(())) => status.set(fmt_one(
                                                    tl::RemoteStorageBrowser_Downloaded,
                                                    &name,
                                                )),
                                                Ok(Err(e)) => status.set(e),
                                                Err(e) => status.set(e.to_string()),
                                            }
                                        });
                                    },
                                );
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::PLUS),
                            tr(tl::RemoteStorageBrowser_CreateFolder),
                            ActionVariant::Secondary,
                            move || has_providers && caps.create_folder && !busy.get(),
                            move || {
                                prompt_input.set(String::new());
                                prompt_mode.set(PromptMode::NewFolder);
                            },
                        ))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::RemoteStorageBrowser_Rename),
                            ActionVariant::Secondary,
                            move || has_providers && caps.rename && has_sel && !busy.get(),
                            move || {
                                if let Some(ref it) = sel_for_rename {
                                    prompt_input.set(it.name.clone());
                                    prompt_mode.set(PromptMode::Rename);
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::TRASH),
                            tr(tl::RemoteStorageBrowser_Delete),
                            ActionVariant::Secondary,
                            move || has_providers && caps.delete && has_sel && !busy.get(),
                            move || {
                                if let Some(ref it) = sel_for_del {
                                    prompt_mode.set(PromptMode::Delete {
                                        non_empty_folder: it.is_folder,
                                    });
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::EYE),
                            tr(tl::RemoteStorageBrowser_View),
                            ActionVariant::Secondary,
                            move || has_providers && sel_is_file && !busy.get(),
                            move || {
                                let Some(item) = sel_for_view.clone() else {
                                    return;
                                };
                                let Some(prov) = current_provider() else {
                                    return;
                                };
                                let tmp = std::env::temp_dir().join(&item.name);
                                let tmp_c = tmp.clone();
                                let job = blocking(move || -> Result<(), String> {
                                    let mut f =
                                        std::fs::File::create(&tmp_c).map_err(|e| e.to_string())?;
                                    prov.download(&make_job(), &item, &mut f)
                                        .map_err(|e| e.to_string())
                                });
                                spawn(async move {
                                    if let Ok(Ok(())) = job.await {
                                        if sharex_core::files::is_image_file(&tmp) {
                                            store.tools.image_viewer_initial_file.set(Some(tmp));
                                            store.open_tool(ActiveTool::ImageViewer);
                                        } else {
                                            sharex_core::shell::open_path(&tmp);
                                        }
                                    }
                                });
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::EXTERNAL_LINK),
                            tr(tl::RemoteStorageBrowser_OpenUrl),
                            ActionVariant::Secondary,
                            move || has_url,
                            move || {
                                if let Some(ref u) = url_open {
                                    sharex_core::shell::open_url(u);
                                }
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::COPY),
                            tr(tl::RemoteStorageBrowser_CopyUrl),
                            ActionVariant::Secondary,
                            move || has_url,
                            move || {
                                if let Some(ref u) = url_copy {
                                    let _ = copy_text_to_clipboard(u.clone());
                                }
                            },
                        )),
                )
                .child(prompt_bar)
                .child(
                    card(t)
                        .flex_1()
                        .gap_2()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(view().flex_1().child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::RemoteStorageBrowser_Name),
                                    ActionVariant::Ghost,
                                    || true,
                                    move || {
                                        if sort_col.get_untracked() == SortCol::Name {
                                            sort_desc.update(|d| *d = !*d);
                                        } else {
                                            sort_col.set(SortCol::Name);
                                            sort_desc.set(false);
                                        }
                                    },
                                )))
                                .child(view().w(px(100.0)).child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::RemoteStorageBrowser_Size),
                                    ActionVariant::Ghost,
                                    || true,
                                    move || {
                                        if sort_col.get_untracked() == SortCol::Size {
                                            sort_desc.update(|d| *d = !*d);
                                        } else {
                                            sort_col.set(SortCol::Size);
                                            sort_desc.set(false);
                                        }
                                    },
                                )))
                                .child(view().w(px(150.0)).child(tool_btn(
                                    t,
                                    None,
                                    tr(tl::RemoteStorageBrowser_Modified),
                                    ActionVariant::Ghost,
                                    || true,
                                    move || {
                                        if sort_col.get_untracked() == SortCol::Modified {
                                            sort_desc.update(|d| *d = !*d);
                                        } else {
                                            sort_col.set(SortCol::Modified);
                                            sort_desc.set(false);
                                        }
                                    },
                                ))),
                        )
                        .child(scroll().flex_1().child(rows)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(caption(t, move || status.get()))
                        .child(caption(t, tr(tl::RemoteStorageBrowser_DropFilesToUpload))),
                )
                .into_element()
        },
    )
}
