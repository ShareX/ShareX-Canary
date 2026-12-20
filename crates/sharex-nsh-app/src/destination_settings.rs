//! NSH Destination settings view (`destination_settings.rs`) (#2009):
//! ports the GPUI Destination settings window (category navigation, per-uploader account cards,
//! custom provider browsers, FTP & Amazon S3 cards, account list editors, and all `UploadersConfig`
//! field rows, plus a button to open `Destination instances and routes...`).

use nsh_base::{button, input};
use nsh_core::{
    file_dialog::OpenDialog,
    geometry::px,
    prelude::*,
};
use serde_json::{Map, Value};
use sharex_l10n::{main as m, tr, uploaders as s};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, nav_item, section_heading, setting_toggle_row,
};

use crate::{
    destination_accounts::{DestUi, account_card},
    destination_ftp_view as ftp_view,
    destination_pages::{self as pages, Accounts, Editor, Kind, PageDef, Section, Step},
    destination_providers::provider_card,
    destination_routes::{TAB_INSTANCES, destination_routes_window},
    destination_s3_view as s3_view,
    oauth_listener_window::oauth_listener_window,
    settings_task::{format_number, hint_text, text_box},
    store::{AppStore, MainView},
    store_settings::{LocalSlot, headless, load_uploaders},
};

const DEFAULT_PAGE: &str = "imgur";

/// Main Destination settings view (`MainView::DestinationSettings`).
pub(crate) fn destination_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let ui = DestUi::new(load_uploaders());
    let current_page = signal(DEFAULT_PAGE);
    let routes_open = signal(false);
    let routes_tab = signal(TAB_INSTANCES);

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(section_heading(t, tr(m::MainMenuBuilder_DestinationSettings).trim_end_matches("...").trim_end_matches('…').to_owned()))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(t, tr(m::TaskSettingsWindow_EditRoutes), ActionVariant::Secondary, move || {
                    routes_tab.set(TAB_INSTANCES);
                    routes_open.set(true);
                }))
                .child(action_button(t, tr(m::DestinationRoutesWindow_CustomUploaders), ActionVariant::Secondary, move || {
                    store.open_view(MainView::CustomUploaderSettings);
                })),
        );

    let mut nav = view().gap_1().w(px(230.0)).flex_shrink_0();
    for category in pages::CATEGORIES {
        let first_id = category.pages.first().map_or(category.id, |p| p.id);
        nav = nav.child(nav_item(
            t,
            tr(category.title),
            category.icon,
            false,
            move || category.pages.iter().any(|p| p.id == current_page.get()),
            move || current_page.set(first_id),
        ));
        for def in category.pages {
            let pid = def.id;
            nav = nav.child(
                view()
                    .flex_row()
                    .child(view().w(px(16.0)).flex_shrink_0())
                    .child(view().flex_1().child(nav_item(
                        t,
                        def.title.text(),
                        category.icon,
                        false,
                        move || current_page.get() == pid,
                        move || current_page.set(pid),
                    ))),
            );
        }
    }

    let body = view().flex_1().min_w_0().overflow_hidden().child(each(
        move || vec![current_page.get()],
        |pid| *pid,
        move |item, _| {
            let pid = item.get_untracked();
            if let Some(def) = pages::CATEGORIES.iter().flat_map(|c| c.pages.iter()).find(|p| p.id == pid) {
                render_page(t, store, ui, def)
            } else {
                card(t).child(hint_text(t, || tr(s::DestinationSettings_No_additional_configuration_required).to_owned()))
            }
        },
    ));

    view()
        .flex_1()
        .gap_3()
        .child(header)
        .child(
            scroll().flex_1().child(
                view()
                    .flex_row()
                    .gap_4()
                    .items_start()
                    .child(nav)
                    .child(body),
            ),
        )
        .child(oauth_listener_window(t, ui.oauth_listener))
        .child(destination_routes_window(t, store, routes_open, routes_tab))
}

fn render_page(t: ShareXTheme, store: AppStore, ui: DestUi, def: &'static PageDef) -> View {
    let mut page = view().gap_4().child(section_heading(t, def.title.text()));
    let mut has_cards = false;

    if let Some(acc_card) = account_card(t, def.id, ui) {
        page = page.child(acc_card);
        has_cards = true;
    }

    if def.id == "amazon-s3" {
        let initial_s3 = ui.config.with_untracked(|cfg| {
            serde_json::to_value(&cfg.amazon_s3_settings).unwrap_or_else(|_| Value::Object(Map::new()))
        });
        let s3_sig = LocalSlot::new(initial_s3);
        page = page.child(s3_view::s3_cards(t, s3_sig, ui.s3_endpoint_choice, move |updated| {
            if let Ok(parsed) = serde_json::from_value(updated.clone()) {
                ui.update_config(|cfg| cfg.amazon_s3_settings = parsed);
            }
        }));
        has_cards = true;
    } else {
        if let Some(prov_card) = provider_card(t, def.id, ui) {
            page = page.child(prov_card);
            has_cards = true;
        }
        for section in pages::sections(def) {
            has_cards = true;
            match section {
                Section::List { title, accounts } => {
                    page = page.child(render_account_list_section(t, ui, title, accounts));
                }
                Section::Card { title, editors } => {
                    let mut c = card(t).gap_2().child(section_heading(t, title));
                    for editor in editors {
                        if let Some(row) = render_editor_row(t, ui, editor, None) {
                            c = c.child(row);
                        }
                    }
                    page = page.child(c);
                }
            }
        }
    }

    if matches!(def.id, "ftp" | "amazon-s3") {
        has_cards = true;
        page = page.child(
            view().flex_row().child(action_button(
                t,
                tr(s::DestinationSettings_Remote_storage_browser),
                ActionVariant::Secondary,
                move || store.open_tool(crate::tools_views::ActiveTool::RemoteStorageBrowser),
            )),
        );
    }

    if !has_cards {
        page = page.child(
            card(t)
                .child(section_heading(t, tr(s::DestinationSettings_Settings)))
                .child(hint_text(t, || tr(s::DestinationSettings_No_additional_configuration_required).to_owned())),
        );
    }

    page
}

fn render_account_list_section(t: ShareXTheme, ui: DestUi, title: String, accounts: Accounts) -> View {
    let prop = accounts.property();
    let get_selected = move || {
        ui.config.with(|cfg| {
            let len = accounts.len(cfg);
            if len == 0 {
                return None;
            }
            let stored = ui.list_selected.with(|m| m.get(prop).copied().flatten());
            stored.filter(|i| *i < len).or(Some(0))
        })
    };

    let list_card = card(t)
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, title))
                .child(
                    view()
                        .flex_row()
                        .gap_2()
                        .child(action_button(t, tr(s::DestinationSettings_Add), ActionVariant::Primary, move || {
                            ui.update_config(|cfg| accounts.add(cfg));
                            let new_len = ui.config.with_untracked(|cfg| accounts.len(cfg));
                            ui.list_selected.update(|m| {
                                m.insert(prop, new_len.checked_sub(1));
                            });
                        }))
                        .child(action_button(t, tr(s::DestinationSettings_Duplicate), ActionVariant::Secondary, move || {
                            if let Some(idx) = get_selected() {
                                ui.update_config(|cfg| accounts.duplicate(cfg, idx));
                                let new_len = ui.config.with_untracked(|cfg| accounts.len(cfg));
                                ui.list_selected.update(|m| {
                                    m.insert(prop, new_len.checked_sub(1));
                                });
                            }
                        }))
                        .child(action_button(t, tr(s::DestinationSettings_Remove), ActionVariant::Ghost, move || {
                            if let Some(idx) = get_selected() {
                                ui.update_config(|cfg| accounts.remove(cfg, idx));
                                let new_len = ui.config.with_untracked(|cfg| accounts.len(cfg));
                                ui.list_selected.update(|m| {
                                    m.insert(prop, (new_len > 0).then(|| idx.min(new_len - 1)));
                                });
                            }
                        })),
                ),
        )
        .child(each(
            move || {
                ui.config.with(|cfg| accounts.titles(cfg).into_iter().enumerate().collect::<Vec<_>>())
            },
            |(i, lbl)| format!("{i}:{lbl}"),
            move |item, _| {
                let (idx, label) = item.get_untracked();
                button()
                    .on_press(move || {
                        ui.list_selected.update(|m| {
                            m.insert(prop, Some(idx));
                        });
                    })
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(4.0))
                    .bg(move || {
                        if get_selected() == Some(idx) {
                            t.control_bg_hover()
                        } else {
                            Hsla::transparent_black()
                        }
                    })
                    .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
            },
        ));

    let editor_area = each(
        move || get_selected().into_iter().collect::<Vec<usize>>(),
        |idx| *idx,
        move |item, _| {
            let idx = item.get_untracked();
            match accounts {
                Accounts::Ftp => {
                    let initial = ui.config.with_untracked(|cfg| {
                        cfg.ftp_account_list
                            .get(idx)
                            .and_then(|a| serde_json::to_value(a).ok())
                            .unwrap_or_else(|| Value::Object(Map::new()))
                    });
                    let acc_sig = LocalSlot::new(initial);
                    ftp_view::ftp_account_cards(
                        t,
                        acc_sig,
                        move |updated| {
                            if let Ok(parsed) = serde_json::from_value(updated.clone()) {
                                ui.update_config(|cfg| {
                                    if let Some(slot) = cfg.ftp_account_list.get_mut(idx) {
                                        *slot = parsed;
                                    }
                                });
                            }
                        },
                        None,
                    )
                }
                Accounts::SharedFolder => {
                    let mut c = card(t).gap_2().child(section_heading(t, tr(s::DestinationSettings_Settings)));
                    for ed in pages::account_editors(Accounts::SharedFolder, idx) {
                        if let Some(row) = render_editor_row(t, ui, ed, Some(Accounts::SharedFolder)) {
                            c = c.child(row);
                        }
                    }
                    c = c.child(
                        view()
                            .flex_row()
                            .justify_end()
                            .child(action_button(t, "...", ActionVariant::Secondary, move || {
                                if headless() {
                                    return;
                                }
                                let picked = pick_paths(OpenDialog::folders());
                                spawn(async move {
                                    if let Ok(Some(dirs)) = picked.await
                                        && let Some(dir) = dirs.into_iter().next()
                                    {
                                        let val = dir.to_string_lossy().into_owned();
                                        let path = [Step::Key(Accounts::SharedFolder.property()), Step::Index(idx), Step::Key("LocalhostRoot")];
                                        ui.update_config(|cfg| {
                                            let _ = pages::set(cfg, &path, Value::String(val));
                                        });
                                    }
                                });
                            })),
                    );
                    c
                }
            }
        },
    );

    view().gap_3().child(list_card).child(editor_area)
}

fn editor_row_frame(t: ShareXTheme, label: impl Into<SharedString>, right: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .min_w_0()
        .child(view().w(px(210.0)).flex_shrink_0().child(text(label.into()).text_size(px(13.0)).text_color(move || t.text())))
        .child(view().flex_1().min_w_0().overflow_hidden().flex_row().justify_end().child(right))
}

fn render_editor_row(t: ShareXTheme, ui: DestUi, editor: Editor, _account: Option<Accounts>) -> Option<View> {
    let path = LocalSlot::new(editor.path);
    let label = format!("{}:", editor.label);
    let secret = pages::is_secret(editor.member);

    Some(match editor.member.kind {
        Kind::Bool => {
            view().child(setting_toggle_row(
                t,
                editor.label,
                move || ui.config.with(|cfg| path.with_untracked(|p| pages::get_bool(cfg, p))),
                move |v| {
                    ui.update_config(move |cfg| {
                        path.with_untracked(|p| {
                            let _ = pages::set(cfg, p, Value::Bool(v));
                        });
                    });
                },
            ))
        }
        Kind::Text => {
            let control = if secret {
                input()
                    .masked(true)
                    .value(move || ui.config.with(|cfg| path.with_untracked(|p| pages::get_text(cfg, p))))
                    .on_change(move |v: &str| {
                        let val = v.to_owned();
                        ui.update_config(move |cfg| {
                            path.with_untracked(|p| {
                                let _ = pages::set(cfg, p, Value::String(val));
                            });
                        });
                    })
                    .w(px(300.0))
                    .h(px(32.0))
                    .px_2()
                    .rounded(px(4.0))
                    .bg(move || t.control_bg())
                    .border_1()
                    .border_color(move || t.control_border())
                    .text_color(move || t.text())
                    .into_element()
            } else {
                text_box(
                    t,
                    Some(300.0),
                    move || ui.config.with(|cfg| path.with_untracked(|p| pages::get_text(cfg, p))),
                    move |v| {
                        ui.update_config(move |cfg| {
                            path.with_untracked(|p| {
                                let _ = pages::set(cfg, p, Value::String(v));
                            });
                        });
                    },
                )
                .into_element()
            };
            editor_row_frame(t, label, control)
        }
        kind @ (Kind::Int { .. } | Kind::Float) => {
            let (min_f, max_f) = match kind {
                Kind::Int { min, max } => (min as f64, max as f64),
                _ => (-1_000_000_000.0, 1_000_000_000.0),
            };
            let initial = ui.config.with_untracked(|cfg| path.with_untracked(|p| format_number(pages::get_number(cfg, p))));
            let draft = signal(initial);
            editor_row_frame(
                t,
                label,
                text_box(t, Some(140.0), move || draft.get(), move |v| {
                    draft.set(v.clone());
                    if let Ok(n) = v.trim().parse::<f64>()
                        && n.is_finite()
                        && n >= min_f
                        && n <= max_f
                    {
                        ui.update_config(move |cfg| {
                            path.with_untracked(|p| {
                                let _ = pages::set_number(cfg, kind, p, n);
                            });
                        });
                    }
                }),
            )
        }
        Kind::Choice(choices) => {
            let items: Vec<(String, String)> = choices
                .values
                .iter()
                .zip(choices.labels())
                .map(|((v, _), lbl)| ((*v).to_owned(), lbl))
                .collect();
            let chips = each(
                move || items.clone(),
                |(val, _)| val.clone(),
                move |row, _| {
                    let (_, text_lbl) = row.get_untracked();
                    choice_chip(
                        t,
                        text_lbl,
                        move || {
                            row.with(|(val, _)| {
                                ui.config.with(|cfg| {
                                    path.with_untracked(|p| {
                                        let cur = pages::get(cfg, p);
                                        cur.as_str().unwrap_or("http").eq_ignore_ascii_case(val)
                                    })
                                })
                            })
                        },
                        move || {
                            let val = row.with(|(v, _)| v.clone());
                            ui.update_config(move |cfg| {
                                path.with_untracked(|p| {
                                    let _ = pages::set(cfg, p, Value::String(val));
                                });
                            });
                        },
                    )
                },
            );
            editor_row_frame(t, label, view().flex_1().min_w_0().flex_row().flex_wrap().gap_1().justify_end().child(chips))
        }
        Kind::Selection(list) => {
            let chips = each(
                move || ui.config.with(|cfg| list.titles(cfg).into_iter().enumerate().collect::<Vec<_>>()),
                |(i, lbl)| format!("{i}:{lbl}"),
                move |row, _| {
                    let (idx, title) = row.get_untracked();
                    choice_chip(
                        t,
                        title,
                        move || ui.config.with(|cfg| path.with_untracked(|p| pages::selected_index(cfg, list, p) == Some(idx))),
                        move || {
                            ui.update_config(move |cfg| {
                                path.with_untracked(|p| {
                                    let _ = pages::set(cfg, p, Value::from(idx));
                                });
                            });
                        },
                    )
                },
            );
            editor_row_frame(t, label, view().flex_1().min_w_0().flex_row().flex_wrap().gap_1().justify_end().child(chips))
        }
        Kind::Object(_) | Kind::List(_) | Kind::UserInfo | Kind::Hidden => return None,
    })
}
