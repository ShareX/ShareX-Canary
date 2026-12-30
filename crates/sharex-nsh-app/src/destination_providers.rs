//! Custom provider cards for NSH Destination settings (`destination_providers.rs`) (#2009):
//! Imgur albums picker, OneDrive & Box remote folder browsers, and MEGA lazy folder tree.

use std::collections::{HashMap, HashSet};

use nsh_base::button;
use nsh_core::{geometry::px, prelude::*};
use sharex_l10n::{tr, uploaders as s};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, section_heading,
};
use sharex_uploaders::{
    box_storage,
    config::{BoxFileEntry, ImgurAlbumData, MegaFolderInfo, OneDriveFileInfo},
    imgur, mega,
    oauth::OAuth2Info,
    onedrive,
};

use crate::{
    destination_accounts::{
        DestUi, MegaTreeState, RemoteFolderItem, RemoteFolderState, sanitize_status_error,
        sanitize_status_text,
    },
    settings_task::hint_text,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoteProvider {
    OneDrive,
    Box,
}

impl RemoteProvider {
    fn page_id(self) -> &'static str {
        match self {
            Self::OneDrive => "onedrive",
            Self::Box => "box",
        }
    }

    fn request_key(self) -> &'static str {
        match self {
            Self::OneDrive => "onedrive-folders",
            Self::Box => "box-folders",
        }
    }

    fn root_item(self) -> RemoteFolderItem {
        match self {
            Self::OneDrive => {
                let root = OneDriveFileInfo::default();
                RemoteFolderItem {
                    id: root.id,
                    name: root.name,
                }
            }
            Self::Box => {
                let root = BoxFileEntry::default();
                RemoteFolderItem {
                    id: root.id,
                    name: root.name,
                }
            }
        }
    }

    fn root_label(self) -> &'static str {
        match self {
            Self::OneDrive => tr(s::OneDrive_Root_folder),
            Self::Box => tr(s::OneDrive_Root_folder),
        }
    }
}

fn non_empty_folder_name(raw: &str, fallback: sharex_l10n::Key) -> String {
    if raw.trim().is_empty() {
        tr(fallback).into()
    } else {
        raw.to_string()
    }
}

pub(crate) fn folder_count_status(count: usize) -> String {
    match count {
        0 => tr(s::DestinationSettings_No_child_folders).into(),
        1 => tr(s::DestinationSettings_Folder_count_singular).replace("{0}", "1"),
        n => tr(s::DestinationSettings_Folder_count_plural).replace("{0}", &n.to_string()),
    }
}

fn album_label(a: &ImgurAlbumData) -> String {
    match a.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None => a.id.clone().unwrap_or_default(),
    }
}

fn album_status_text(count: usize) -> String {
    match count {
        0 => tr(s::DestinationSettings_No_albums_loaded).into(),
        1 => tr(s::DestinationSettings_Album_count_loaded_singular).replace("{0}", "1"),
        n => tr(s::DestinationSettings_Album_count_loaded_plural).replace("{0}", &n.to_string()),
    }
}

fn oauth_ready(info: Option<&OAuth2Info>) -> bool {
    info.is_some_and(OAuth2Info::is_authorized)
}

/// Renders the custom provider card for `page_id` (`imgur`, `onedrive`, `box`, or `mega`), if any.
pub(crate) fn provider_card(t: ShareXTheme, page_id: &'static str, ui: DestUi) -> Option<View> {
    Some(match page_id {
        "imgur" => imgur_albums_card(t, ui),
        "onedrive" => remote_folder_card(t, RemoteProvider::OneDrive, ui),
        "box" => remote_folder_card(t, RemoteProvider::Box, ui),
        "mega" => mega_folder_tree_card(t, ui),
        _ => return None,
    })
}

fn imgur_albums_card(t: ShareXTheme, ui: DestUi) -> View {
    let chips = each(
        move || {
            ui.config.with(|cfg| {
                cfg.imgur_album_list
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (i, a.id.clone().unwrap_or_default(), album_label(a)))
                    .collect::<Vec<_>>()
            })
        },
        |(i, id, title)| format!("{i}:{id}:{title}"),
        move |item, _| {
            let (idx, _, title) = item.get_untracked();
            choice_chip(
                t,
                title,
                move || {
                    item.with(|(_, id, _)| {
                        ui.config.with(|cfg| {
                            cfg.imgur_selected_album
                                .as_ref()
                                .is_some_and(|sel| sel.id.as_deref() == Some(id.as_str()))
                        })
                    })
                },
                move || {
                    ui.update_config(|cfg| {
                        cfg.imgur_selected_album = cfg
                            .imgur_album_list
                            .as_deref()
                            .and_then(|list| list.get(idx))
                            .cloned();
                    });
                },
            )
        },
    );

    let status_text = move || {
        ui.imgur_status.get().unwrap_or_else(|| {
            album_status_text(ui.config.with(|c| {
                c.imgur_album_list
                    .as_deref()
                    .map_or(0, <[ImgurAlbumData]>::len)
            }))
        })
    };

    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Albums)))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    view().w(px(210.0)).flex_shrink_0().child(
                        text(tr(s::DestinationSettings_Upload_to_album))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    ),
                )
                .child(view().flex_1().flex_row().flex_wrap().gap_1().child(chips)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    view().w(px(210.0)).flex_shrink_0().child(
                        text(tr(s::DestinationSettings_Status))
                            .text_size(px(13.0))
                            .text_color(move || t.text()),
                    ),
                )
                .child(view().flex_1().child(hint_text(t, status_text))),
        )
        .child(view().flex_row().gap_2().child(action_button(
            t,
            tr(s::DestinationSettings_Refresh_albums),
            ActionVariant::Secondary,
            move || {
                let Some(mut info) = ui
                    .config
                    .with_untracked(|c| c.imgur_oauth2_info.clone())
                    .filter(|i| oauth_ready(Some(i)))
                else {
                    ui.imgur_status.set(Some(
                        tr(s::DestinationSettings_Connect_Imgur_account_first).into(),
                    ));
                    return;
                };
                let gen_id = ui.restart("imgur-albums");
                let job = ui.job("imgur-albums");
                let initial_token = info.token.clone();
                let handle = blocking(move || {
                    let mut errors = Vec::new();
                    let albums = imgur::get_albums(&job, &mut errors, &mut info, 10, 50);
                    (albums, errors, info)
                });
                spawn(async move {
                    let Ok((albums, errors, info)) = handle.await else {
                        return;
                    };
                    ui.update_config(|cfg| {
                        let _ = sharex_uploaders::oauth::store_refreshed_token(
                            &mut cfg.imgur_oauth2_info,
                            &initial_token,
                            info.token.clone(),
                        );
                    });
                    if !ui.is_current("imgur-albums", gen_id) {
                        return;
                    }
                    if !errors.is_empty() {
                        let msg = errors
                            .iter()
                            .find_map(|e| sanitize_status_text(e))
                            .unwrap_or_else(|| {
                                sanitize_status_error("", s::DestinationSettings_No_albums_loaded)
                            });
                        ui.imgur_status.set(Some(msg));
                        return;
                    }
                    let count = albums.len();
                    ui.update_config(|cfg| {
                        let selected_id = cfg
                            .imgur_selected_album
                            .as_ref()
                            .and_then(|s| s.id.as_deref());
                        cfg.imgur_selected_album = selected_id.and_then(|id| {
                            albums.iter().find(|a| a.id.as_deref() == Some(id)).cloned()
                        });
                        cfg.imgur_album_list = Some(albums);
                    });
                    ui.imgur_status.set(Some(album_status_text(count)));
                });
            },
        )))
}

fn ensure_remote(ui: DestUi, provider: RemoteProvider) -> RemoteFolderState {
    ui.remote_folders.with(|m| {
        m.get(provider.page_id())
            .cloned()
            .unwrap_or_else(|| RemoteFolderState {
                stack: vec![provider.root_item()],
                children: Vec::new(),
                selected: None,
                status: tr(s::DestinationSettings_Select_Refresh_to_load_folders).into(),
                loading: false,
            })
    })
}

fn load_remote_folder(ui: DestUi, provider: RemoteProvider, folder_id: String) {
    let oauth_info = ui.config.with_untracked(|cfg| match provider {
        RemoteProvider::OneDrive => cfg.onedrive_v2_oauth2_info.clone(),
        RemoteProvider::Box => cfg.box_oauth2_info.clone(),
    });
    let Some(mut auth) = oauth_info.filter(|i| oauth_ready(Some(i))) else {
        ui.remote_folders.update(|m| {
            let mut st = m
                .get(provider.page_id())
                .cloned()
                .unwrap_or_else(|| RemoteFolderState {
                    stack: vec![provider.root_item()],
                    children: Vec::new(),
                    selected: None,
                    status: String::new(),
                    loading: false,
                });
            st.loading = false;
            st.status = tr(s::DestinationSettings_Not_connected).into();
            m.insert(provider.page_id(), st);
        });
        return;
    };
    ui.remote_folders.update(|m| {
        let mut st = m
            .get(provider.page_id())
            .cloned()
            .unwrap_or_else(|| RemoteFolderState {
                stack: vec![provider.root_item()],
                children: Vec::new(),
                selected: None,
                status: String::new(),
                loading: false,
            });
        st.loading = true;
        m.insert(provider.page_id(), st);
    });
    let gen_id = ui.restart(provider.request_key());
    let job = ui.job(provider.request_key());
    let initial_token = auth.token.clone();
    let coordinator = ui.config.with_untracked(|c| c.refresh_coordinator.clone());
    let handle = blocking(move || {
        let mut errors = Vec::new();
        let items = match provider {
            RemoteProvider::OneDrive => {
                onedrive::get_path_info(&job, &mut errors, &mut auth, &folder_id).map(|l| {
                    l.value
                        .into_iter()
                        .map(|item| RemoteFolderItem {
                            id: item.id,
                            name: non_empty_folder_name(
                                &item.name,
                                s::DestinationSettings_Unnamed_folder,
                            ),
                        })
                        .collect::<Vec<_>>()
                })
            }
            RemoteProvider::Box => box_storage::get_files_with_coordinator(
                &job,
                &mut errors,
                &mut auth,
                &folder_id,
                Some(&coordinator),
            )
            .map(|info| {
                info.entries
                    .into_iter()
                    .filter(|e| e.entry_type == "folder")
                    .map(|e| RemoteFolderItem {
                        id: e.id,
                        name: non_empty_folder_name(&e.name, s::DestinationSettings_Unnamed_folder),
                    })
                    .collect::<Vec<_>>()
            }),
        };
        (items, errors, auth)
    });
    spawn(async move {
        let Ok((items, errors, auth)) = handle.await else {
            return;
        };
        ui.update_config(|cfg| {
            let stored = match provider {
                RemoteProvider::OneDrive => &mut cfg.onedrive_v2_oauth2_info,
                RemoteProvider::Box => &mut cfg.box_oauth2_info,
            };
            let _ = sharex_uploaders::oauth::store_refreshed_token(
                stored,
                &initial_token,
                auth.token.clone(),
            );
        });
        if !ui.is_current(provider.request_key(), gen_id) {
            return;
        }
        ui.remote_folders.update(|m| {
            let mut st = m
                .get(provider.page_id())
                .cloned()
                .unwrap_or_else(|| RemoteFolderState {
                    stack: vec![provider.root_item()],
                    children: Vec::new(),
                    selected: None,
                    status: String::new(),
                    loading: false,
                });
            st.loading = false;
            if let Some(items) = items
                && errors.is_empty()
            {
                st.selected = None;
                st.status = folder_count_status(items.len());
                st.children = items;
            } else {
                st.status = errors
                    .iter()
                    .find_map(|e| sanitize_status_text(e))
                    .unwrap_or_else(|| {
                        sanitize_status_error(
                            "",
                            s::DestinationSettings_Select_Refresh_to_load_folders,
                        )
                    });
            }
            m.insert(provider.page_id(), st);
        });
    });
}

fn remote_folder_card(t: ShareXTheme, provider: RemoteProvider, ui: DestUi) -> View {
    let selected_text = move || {
        ui.config.with(|cfg| {
            let raw = match provider {
                RemoteProvider::OneDrive => &cfg.onedrive_v2_selected_folder.name,
                RemoteProvider::Box => &cfg.box_selected_folder.name,
            };
            if raw.trim().is_empty() {
                provider.root_label().into()
            } else {
                raw.clone()
            }
        })
    };

    let folder_list = each(
        move || {
            let st = ensure_remote(ui, provider);
            st.children.into_iter().enumerate().collect::<Vec<_>>()
        },
        |(i, item)| format!("{i}:{}", item.id),
        move |row, _| {
            let (idx, item) = row.get_untracked();
            let selected_item = item.clone();
            button()
                .on_press(move || {
                    let chosen = selected_item.clone();
                    ui.remote_folders.update(|m| {
                        let st = m
                            .entry(provider.page_id())
                            .or_insert_with(|| ensure_remote(ui, provider));
                        st.selected = Some(idx);
                    });
                    ui.update_config(|cfg| match provider {
                        RemoteProvider::OneDrive => {
                            cfg.onedrive_v2_selected_folder = OneDriveFileInfo {
                                id: chosen.id,
                                name: non_empty_folder_name(
                                    &chosen.name,
                                    s::DestinationSettings_Unnamed_folder,
                                ),
                                web_url: None,
                            };
                        }
                        RemoteProvider::Box => {
                            cfg.box_selected_folder = BoxFileEntry {
                                entry_type: "folder".into(),
                                id: chosen.id,
                                name: non_empty_folder_name(
                                    &chosen.name,
                                    s::DestinationSettings_Unnamed_folder,
                                ),
                                ..Default::default()
                            };
                        }
                    });
                })
                .w_full()
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .bg(move || {
                    if ensure_remote(ui, provider).selected == Some(idx) {
                        t.control_bg_hover()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .child(
                    text(item.name)
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
        },
    );

    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Upload_folder)))
        .child(hint_text(t, move || {
            format!(
                "{}: {}",
                tr(s::DestinationSettings_Selected_folder),
                selected_text()
            )
        }))
        .child(
            view()
                .p_2()
                .rounded(px(4.0))
                .bg(move || t.bg_main())
                .border_1()
                .border_color(move || t.control_border())
                .gap_1()
                .child(folder_list)
                .child(when(
                    move || ensure_remote(ui, provider).children.is_empty(),
                    move || hint_text(t, move || ensure_remote(ui, provider).status),
                )),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Refresh),
                    ActionVariant::Secondary,
                    move || {
                        let current_id = ensure_remote(ui, provider)
                            .stack
                            .last()
                            .map(|r| r.id.clone())
                            .unwrap_or_default();
                        load_remote_folder(ui, provider, current_id);
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Open_folder),
                    ActionVariant::Secondary,
                    move || {
                        let st = ensure_remote(ui, provider);
                        if let Some(child) = st.selected.and_then(|i| st.children.get(i)).cloned() {
                            let next_id = child.id.clone();
                            ui.remote_folders.update(|m| {
                                let mut next = m.get(provider.page_id()).cloned().unwrap_or(st);
                                next.stack.push(child);
                                next.children.clear();
                                next.selected = None;
                                m.insert(provider.page_id(), next);
                            });
                            load_remote_folder(ui, provider, next_id);
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Back),
                    ActionVariant::Secondary,
                    move || {
                        let mut st = ensure_remote(ui, provider);
                        if st.stack.len() > 1 {
                            st.stack.pop();
                            st.children.clear();
                            st.selected = None;
                            let target_id =
                                st.stack.last().map(|r| r.id.clone()).unwrap_or_default();
                            ui.remote_folders.update(|m| {
                                m.insert(provider.page_id(), st);
                            });
                            load_remote_folder(ui, provider, target_id);
                        }
                    },
                ))
                .child(action_button(
                    t,
                    tr(s::DestinationSettings_Root),
                    ActionVariant::Secondary,
                    move || {
                        let root = provider.root_item();
                        let target_id = root.id.clone();
                        ui.remote_folders.update(|m| {
                            m.insert(
                                provider.page_id(),
                                RemoteFolderState {
                                    stack: vec![root.clone()],
                                    children: Vec::new(),
                                    selected: None,
                                    status: String::new(),
                                    loading: false,
                                },
                            );
                        });
                        ui.update_config(|cfg| match provider {
                            RemoteProvider::OneDrive => {
                                cfg.onedrive_v2_selected_folder = OneDriveFileInfo {
                                    id: root.id,
                                    name: non_empty_folder_name(
                                        &root.name,
                                        s::DestinationSettings_Unnamed_folder,
                                    ),
                                    web_url: None,
                                };
                            }
                            RemoteProvider::Box => {
                                cfg.box_selected_folder = BoxFileEntry {
                                    entry_type: "folder".into(),
                                    id: root.id,
                                    name: non_empty_folder_name(
                                        &root.name,
                                        s::DestinationSettings_Unnamed_folder,
                                    ),
                                    ..Default::default()
                                };
                            }
                        });
                        load_remote_folder(ui, provider, target_id);
                    },
                )),
        )
        .child(hint_text(t, move || {
            format!(
                "{}: {}",
                tr(s::DestinationSettings_Browser_status),
                ensure_remote(ui, provider).status
            )
        }))
}

#[derive(Clone, PartialEq)]
struct FlatMegaNode {
    id: String,
    name: String,
    depth: usize,
    expanded: bool,
}

fn flatten_mega_tree(state: &MegaTreeState) -> Vec<FlatMegaNode> {
    let mut out = Vec::new();
    let mut visited = HashSet::new();
    fn walk(
        parent: &str,
        depth: usize,
        nodes: &HashMap<String, Vec<MegaFolderInfo>>,
        expanded: &HashMap<String, bool>,
        out: &mut Vec<FlatMegaNode>,
        visited: &mut HashSet<String>,
    ) {
        let Some(children) = nodes.get(parent) else {
            return;
        };
        for child in children {
            let h = child.id.clone();
            if h.is_empty() || !visited.insert(h.clone()) {
                continue;
            }
            let is_exp = expanded.get(&h).copied().unwrap_or(false);
            out.push(FlatMegaNode {
                id: h.clone(),
                name: child.name.clone(),
                depth,
                expanded: is_exp,
            });
            if is_exp {
                walk(&h, depth + 1, nodes, expanded, out, visited);
            }
        }
    }
    walk("", 0, &state.nodes, &state.expanded, &mut out, &mut visited);
    out
}

fn load_mega_nodes(ui: DestUi, parent_id: Option<String>) {
    let (session_id, master_key) = ui
        .config
        .with_untracked(|c| (c.mega_session_id.clone(), c.mega_master_key.clone()));
    if session_id.trim().is_empty() || master_key.trim().is_empty() {
        ui.mega_tree.update(|m| {
            m.loading = false;
            m.status = tr(s::DestinationSettings_Not_connected).into();
        });
        return;
    }
    ui.mega_tree.update(|m| {
        m.loading = true;
        m.status = tr(s::DestinationSettings_Refresh).into();
    });
    let gen_id = ui.restart("mega-folders");
    let job = ui.job("mega-folders");
    let parent_key = parent_id.clone().unwrap_or_default();
    let handle =
        blocking(move || mega::get_folders(&job, &session_id, &master_key, parent_id.as_deref()));
    spawn(async move {
        let Ok(result) = handle.await else { return };
        if !ui.is_current("mega-folders", gen_id) {
            return;
        }
        match result {
            Ok(children) => {
                let count = children.len();
                ui.mega_tree.update(|m| {
                    m.loading = false;
                    m.nodes.insert(parent_key, children);
                    m.status = folder_count_status(count);
                });
            }
            Err(e) => {
                ui.mega_tree.update(|m| {
                    m.loading = false;
                    m.status = sanitize_status_error(&e, s::Common_Unknown_error);
                });
            }
        }
    });
}

fn mega_folder_tree_card(t: ShareXTheme, ui: DestUi) -> View {
    let selected_label = move || {
        ui.config.with(|cfg| {
            let name = cfg.mega_selected_folder.name.trim();
            if name.is_empty() {
                tr(s::DestinationSettings_Root_folder).into()
            } else {
                name.to_string()
            }
        })
    };

    let tree_rows = each(
        move || ui.mega_tree.with(|m| flatten_mega_tree(m)),
        |n| format!("{}:{}", n.id, n.expanded),
        move |row, _| {
            let node = row.get_untracked();
            let h_toggle = node.id.clone();
            let h_pick = node.id.clone();
            let h_cmp = node.id.clone();
            let name_pick = node.name.clone();
            let prefix = if node.expanded { "▼ " } else { "▶ " };
            let indent = (node.depth as f32) * 16.0;
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .pl(px(indent))
                .child(
                    button()
                        .on_press(move || {
                            let expanding = !ui.mega_tree.with_untracked(|m| {
                                m.expanded.get(&h_toggle).copied().unwrap_or(false)
                            });
                            ui.mega_tree.update(|m| {
                                m.expanded.insert(h_toggle.clone(), expanding);
                            });
                            if expanding
                                && !ui
                                    .mega_tree
                                    .with_untracked(|m| m.nodes.contains_key(&h_toggle))
                            {
                                load_mega_nodes(ui, Some(h_toggle.clone()));
                            }
                        })
                        .px_1()
                        .child(
                            text(prefix)
                                .text_size(px(11.0))
                                .text_color(move || t.text_secondary()),
                        ),
                )
                .child(
                    button()
                        .on_press(move || {
                            ui.update_config(|cfg| {
                                cfg.mega_selected_folder = MegaFolderInfo {
                                    id: h_pick.clone(),
                                    name: name_pick.clone(),
                                };
                            });
                        })
                        .flex_1()
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(move || {
                            if ui.config.with(|cfg| cfg.mega_selected_folder.id == h_cmp) {
                                t.control_bg_hover()
                            } else {
                                Hsla::transparent_black()
                            }
                        })
                        .child(
                            text(node.name)
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        ),
                )
        },
    );

    card(t)
        .gap_2()
        .child(section_heading(t, tr(s::DestinationSettings_Upload_folder)))
        .child(hint_text(t, selected_label))
        .child(
            view()
                .p_2()
                .rounded(px(4.0))
                .bg(move || t.bg_main())
                .border_1()
                .border_color(move || t.control_border())
                .gap_1()
                .child(tree_rows)
                .child(when(
                    move || ui.mega_tree.with(|m| m.nodes.is_empty()),
                    move || {
                        hint_text(t, move || {
                            let st = ui.mega_tree.with(|m| m.status.clone());
                            if st.is_empty() {
                                tr(s::DestinationSettings_Select_Refresh_to_load_folders).into()
                            } else {
                                st
                            }
                        })
                    },
                )),
        )
        .child(view().flex_row().gap_2().child(action_button(
            t,
            tr(s::DestinationSettings_Refresh),
            ActionVariant::Secondary,
            move || {
                load_mega_nodes(ui, None);
            },
        )))
}
