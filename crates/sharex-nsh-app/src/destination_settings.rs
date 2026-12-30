//! NSH Destination settings workspace (`destination_settings.rs`):
//! catalog-first, multi-instance destination manager built on `FileTypeRoutes.json`
//! (`DestinationInstance` + `PlatformSecretStore`), with three tabs:
//! 1. **My destinations** — shows only configured instances and explicitly added URL shorteners.
//! 2. **Routing** — file type routes, custom file types, extension routes, and live test box.
//! 3. **Custom uploaders** — overview and quick link to the `.sxcu` custom uploader editor.

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;

use nsh_base::{button, input};
use nsh_core::{file_dialog::FileFilter, geometry::px, prelude::*};
use serde_json::Value;
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr, uploaders as s};
use sharex_nsh_ui::{
    ActionVariant, Rgba8Ext, ShareXTheme, action_button, card, choice_chip, nav_item,
    section_heading, setting_toggle_row,
};
use sharex_uploaders::{UploaderService, UploadersConfig};

use crate::{
    destination_accounts::{DestUi, account_card},
    destination_catalog::destination_catalog_window,
    destination_import::{default_sharex_uploaders_path, import_uploaders_config_file},
    destination_pages::{self as pages, Editor, Kind, PageDef, Section},
    destination_providers::provider_card,
    destination_routes::{
        RoutesUi, StatusKind, TAB_INSTANCES, destination_routes_window, extensions_tab_view,
        file_type_name, file_types_tab_view, fill, instance_detail_view,
    },
    oauth_listener_window::oauth_listener_window,
    settings_task::{format_number, hint_text, text_box},
    store::{AppStore, MainView},
    store_settings::{LocalSlot, headless, secret_store},
};

const WS_TAB_DESTINATIONS: usize = 0;
const WS_TAB_ROUTING: usize = 1;
const WS_TAB_CUSTOM: usize = 2;

/// Main Destination settings workspace (`MainView::DestinationSettings`).
pub(crate) fn destination_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let routes_ui = RoutesUi::new(store);
    let initial_uploaders = store.destination_uploaders();
    let initial_shorteners = configured_shorteners(&initial_uploaders);
    let initial_selected_shortener = if routes_ui.selected_id.get_untracked().is_none() {
        initial_shorteners.first().copied()
    } else {
        None
    };
    let legacy_ui = DestUi::new(store, initial_uploaders);

    let active_tab = signal(WS_TAB_DESTINATIONS);
    let catalog_open = signal(false);
    let routes_open = signal(false);
    let routes_tab = signal(TAB_INSTANCES);
    let added_shorteners: Signal<Vec<&'static str>> = signal(initial_shorteners);
    let selected_shortener: Signal<Option<&'static str>> = signal(initial_selected_shortener);

    effect(move || {
        store.routes_rev.get();
        routes_ui.refresh_table();
    });

    let was_routes_open = LocalSlot::new(false);
    effect(move || {
        let is_open = routes_open.get();
        let prev = was_routes_open.get_untracked();
        was_routes_open.set(is_open);
        if prev && !is_open {
            routes_ui.reload_from_store();
        }
    });

    let run_import = move || {
        if headless() {
            routes_ui.status.set((
                StatusKind::Info,
                tr(m::DestinationRoutesWindow_SandboxNoMigration).to_owned(),
            ));
            return;
        }
        if let Some(default_path) = default_sharex_uploaders_path() {
            perform_import_from_path(routes_ui, selected_shortener, active_tab, default_path);
            return;
        }
        let picked = pick_paths(OpenDialog::files().filter(FileFilter::new("JSON", ["json"])));
        spawn(async move {
            if let Ok(Some(files)) = picked.await
                && let Some(path) = files.into_iter().next()
            {
                perform_import_from_path(routes_ui, selected_shortener, active_tab, path);
            }
        });
    };

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap_3()
        .child(section_heading(
            t,
            tr(m::MainMenuBuilder_DestinationSettings)
                .trim_end_matches("...")
                .trim_end_matches('…')
                .to_owned(),
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(action_button(
                    t,
                    tr(m::DestinationWorkspace_AddDestination),
                    ActionVariant::Primary,
                    move || catalog_open.set(true),
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationWorkspace_ImportFromShareX),
                    ActionVariant::Secondary,
                    run_import,
                ))
                .child(action_button(
                    t,
                    tr(m::TaskSettingsWindow_EditRoutes),
                    ActionVariant::Secondary,
                    move || {
                        routes_tab.set(TAB_INSTANCES);
                        routes_open.set(true);
                    },
                )),
        );

    let tab_bar = view()
        .flex_row()
        .flex_wrap()
        .gap_2()
        .child(view().w(px(190.0)).child(nav_item(
            t,
            tr(m::DestinationWorkspace_MyDestinations),
            i::SERVER,
            false,
            move || active_tab.get() == WS_TAB_DESTINATIONS,
            move || active_tab.set(WS_TAB_DESTINATIONS),
        )))
        .child(view().w(px(170.0)).child(nav_item(
            t,
            tr(m::DestinationWorkspace_Routing),
            i::DESTINATIONS,
            false,
            move || active_tab.get() == WS_TAB_ROUTING,
            move || active_tab.set(WS_TAB_ROUTING),
        )))
        .child(
            view().w(px(210.0)).child(nav_item(
                t,
                tr(m::DestinationRoutesWindow_CustomUploaders)
                    .trim_end_matches("...")
                    .trim_end_matches('…')
                    .to_owned(),
                i::UPLOAD,
                false,
                move || active_tab.get() == WS_TAB_CUSTOM,
                move || active_tab.set(WS_TAB_CUSTOM),
            )),
        );

    let status_banner = card(t).child(
        text(move || routes_ui.status.with(|(_, msg)| msg.clone()))
            .text_size(px(12.0))
            .text_color(move || match routes_ui.status.with(|(k, _)| *k) {
                StatusKind::Success => t.palette().task_continue_border.to_hsla(),
                StatusKind::Error => t.palette().task_cancel_border.to_hsla(),
                StatusKind::Info => t.text_secondary(),
            }),
    );

    let on_instance_added = move || {
        selected_shortener.set(None);
        active_tab.set(WS_TAB_DESTINATIONS);
    };

    let on_add_shortener = move |page_id: &'static str, title: String| {
        added_shorteners.update(|list| {
            if !list.contains(&page_id) {
                list.push(page_id);
            }
        });
        selected_shortener.set(Some(page_id));
        active_tab.set(WS_TAB_DESTINATIONS);
        routes_ui.status.set((
            StatusKind::Success,
            fill(m::DestinationCatalog_AddedShortener, &[&title]),
        ));
    };

    view()
        .flex_1()
        .gap_3()
        .child(header)
        .child(tab_bar)
        .child(status_banner)
        .child(
            scroll()
                .flex_1()
                .child(when(
                    move || active_tab.get() == WS_TAB_DESTINATIONS,
                    move || {
                        my_destinations_tab(
                            t,
                            store,
                            routes_ui,
                            legacy_ui,
                            catalog_open,
                            added_shorteners,
                            selected_shortener,
                            run_import,
                        )
                    },
                ))
                .child(when(
                    move || active_tab.get() == WS_TAB_ROUTING,
                    move || {
                        view()
                            .gap_4()
                            .child(file_types_tab_view(t, routes_ui))
                            .child(extensions_tab_view(t, store, routes_ui))
                    },
                ))
                .child(when(
                    move || active_tab.get() == WS_TAB_CUSTOM,
                    move || custom_uploaders_tab(t, store, legacy_ui),
                )),
        )
        .child(destination_catalog_window(
            t,
            catalog_open,
            routes_ui,
            on_instance_added,
            on_add_shortener,
        ))
        .child(oauth_listener_window(t, routes_ui.oauth_listener))
        .child(oauth_listener_window(t, legacy_ui.oauth_listener))
        .child(destination_routes_window(
            t,
            store,
            routes_open,
            routes_tab,
            routes_ui,
        ))
}

fn perform_import_from_path(
    routes_ui: RoutesUi,
    selected_shortener: Signal<Option<&'static str>>,
    active_tab: Signal<usize>,
    path: PathBuf,
) {
    let Some(sec) = secret_store() else {
        routes_ui.status.set((
            StatusKind::Error,
            tr(s::DestinationInstance_No_secure_store).to_owned(),
        ));
        return;
    };
    let display_path = path.display().to_string();
    let res = routes_ui.update_routes(|tb| import_uploaders_config_file(&path, tb, sec.as_ref()));
    match res {
        Ok(summary) if !summary.imported_names.is_empty() => {
            selected_shortener.set(None);
            active_tab.set(WS_TAB_DESTINATIONS);
            routes_ui.load_instance(summary.first_instance_id);
            routes_ui.status.set((
                StatusKind::Success,
                fill(
                    m::DestinationWorkspace_ImportedSummary,
                    &[&summary.imported_names.len().to_string(), &display_path],
                ),
            ));
        }
        Ok(_) => {
            routes_ui.status.set((
                StatusKind::Info,
                fill(m::DestinationWorkspace_ImportNoneFound, &[&display_path]),
            ));
        }
        Err(err) => {
            routes_ui.status.set((
                StatusKind::Error,
                fill(m::DestinationWorkspace_ImportFailed, &[&err]),
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn my_destinations_tab(
    t: ShareXTheme,
    store: AppStore,
    routes_ui: RoutesUi,
    legacy_ui: DestUi,
    catalog_open: Signal<bool>,
    added_shorteners: Signal<Vec<&'static str>>,
    selected_shortener: Signal<Option<&'static str>>,
    run_import: impl Fn() + Copy + 'static,
) -> View {
    let is_empty = move || {
        routes_ui.table.with(|tb| tb.instances.is_empty())
            && added_shorteners.with(|list| list.is_empty())
    };

    let empty_state = when(is_empty, move || {
        card(t)
            .p_6()
            .gap_3()
            .items_center()
            .child(section_heading(t, tr(m::DestinationWorkspace_EmptyTitle)))
            .child(hint_text(t, || {
                tr(m::DestinationWorkspace_EmptyHint).to_owned()
            }))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .child(action_button(
                        t,
                        tr(m::DestinationWorkspace_AddFromCatalog),
                        ActionVariant::Primary,
                        move || catalog_open.set(true),
                    ))
                    .child(action_button(
                        t,
                        tr(m::DestinationWorkspace_ImportFromShareX),
                        ActionVariant::Secondary,
                        run_import,
                    )),
            )
    });

    let populated = when(
        move || !is_empty(),
        move || {
            let instances_list = card(t)
                .gap_2()
                .child(section_heading(
                    t,
                    tr(m::DestinationWorkspace_MyDestinations),
                ))
                .child(each(
                    move || {
                        routes_ui.table.with(|tb| {
                            tb.instances
                                .iter()
                                .map(|inst| {
                                    let provider = UploaderService::from_identifier(&inst.uploader)
                                        .map(|svc| svc.service_name().to_string())
                                        .unwrap_or_else(|| inst.uploader.clone());
                                    let route_pills: Vec<String> = tb
                                        .routes
                                        .iter()
                                        .filter(|r| r.instance_id == inst.id)
                                        .map(|r| file_type_name(tb, &r.file_type))
                                        .collect();
                                    (inst.id.clone(), inst.name.clone(), provider, route_pills)
                                })
                                .collect::<Vec<_>>()
                        })
                    },
                    |(id, name, provider, pills)| {
                        format!("{id}:{name}:{provider}:{}", pills.join(","))
                    },
                    move |item, _| {
                        let (id, name, provider, pills) = item.get_untracked();
                        let id_click = id.clone();
                        let id_cmp = id.clone();

                        let mut pills_row = view().flex_row().flex_wrap().gap_1();
                        for pill in pills {
                            pills_row = pills_row.child(
                                view()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(4.0))
                                    .bg(move || t.accent())
                                    .child(
                                        text(pill)
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || t.text()),
                                    ),
                            );
                        }

                        button()
                            .on_press(move || {
                                selected_shortener.set(None);
                                routes_ui.load_instance(Some(id_click.clone()));
                            })
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .bg(move || {
                                if selected_shortener.get().is_none()
                                    && routes_ui.selected_id.get().as_deref()
                                        == Some(id_cmp.as_str())
                                {
                                    t.control_bg_hover()
                                } else {
                                    Hsla::transparent_black()
                                }
                            })
                            .border_1()
                            .border_color(move || {
                                if selected_shortener.get().is_none()
                                    && routes_ui.selected_id.get().as_deref() == Some(id.as_str())
                                {
                                    t.accent_border()
                                } else {
                                    t.border()
                                }
                            })
                            .child(
                                view()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        text(name)
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || t.text()),
                                    )
                                    .child(
                                        text(provider)
                                            .text_size(px(11.0))
                                            .text_color(move || t.text_secondary()),
                                    )
                                    .child(pills_row),
                            )
                    },
                ))
                .child(each(
                    move || added_shorteners.get(),
                    |pid| (*pid).to_string(),
                    move |item, _| {
                        let page_id = item.get_untracked();
                        let title = shortener_page_def(page_id)
                            .map(|p| p.title.text().to_string())
                            .unwrap_or_else(|| page_id.to_string());
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                button()
                                    .on_press(move || selected_shortener.set(Some(page_id)))
                                    .flex_1()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.0))
                                    .bg(move || {
                                        if selected_shortener.get() == Some(page_id) {
                                            t.control_bg_hover()
                                        } else {
                                            Hsla::transparent_black()
                                        }
                                    })
                                    .border_1()
                                    .border_color(move || t.border())
                                    .child(
                                        view()
                                            .gap_1()
                                            .child(
                                                text(title)
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || t.text()),
                                            )
                                            .child(
                                                text(tr(
                                                    s::DestinationSettings_Category_URL_shorteners,
                                                ))
                                                .text_size(px(11.0))
                                                .text_color(move || t.text_secondary()),
                                            ),
                                    ),
                            )
                            .child(action_button(
                                t,
                                tr(m::AccessibleName_Remove),
                                ActionVariant::Ghost,
                                move || {
                                    added_shorteners.update(|list| list.retain(|p| *p != page_id));
                                    if selected_shortener.get_untracked() == Some(page_id) {
                                        selected_shortener.set(None);
                                    }
                                },
                            ))
                    },
                ));

            let detail = each(
                move || {
                    if let Some(pid) = selected_shortener.get() {
                        return vec![DetailSelection::Shortener(pid)];
                    }
                    vec![match routes_ui.selected_id.get() {
                        Some(id) => {
                            let name = routes_ui.table.with(|tb| {
                                tb.instance_by_id(&id)
                                    .map(|i| i.name.clone())
                                    .unwrap_or_default()
                            });
                            DetailSelection::Instance(id, name)
                        }
                        None => DetailSelection::None,
                    }]
                },
                |sel| match sel {
                    DetailSelection::Shortener(pid) => format!("sh:{pid}"),
                    DetailSelection::Instance(id, name) => format!("inst:{id}:{name}"),
                    DetailSelection::None => "none".to_string(),
                },
                move |item, _| match item.get_untracked() {
                    DetailSelection::Shortener(pid) => {
                        if let Some(def) = shortener_page_def(pid) {
                            render_shortener_page(t, legacy_ui, def)
                        } else {
                            card(t).child(hint_text(t, || {
                                tr(s::DestinationSettings_No_additional_configuration_required)
                                    .to_owned()
                            }))
                        }
                    }
                    DetailSelection::Instance(id, _) => {
                        instance_detail_view(t, Some(store), routes_ui, id)
                    }
                    DetailSelection::None => card(t).child(hint_text(t, || {
                        tr(m::DestinationRoutesWindow_SelectInstanceHint).to_owned()
                    })),
                },
            );

            view()
                .flex_row()
                .gap_4()
                .items_start()
                .child(view().w(px(280.0)).flex_shrink_0().child(instances_list))
                .child(view().flex_1().min_w_0().child(detail))
        },
    );

    view().gap_3().child(empty_state).child(populated)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DetailSelection {
    Shortener(&'static str),
    Instance(String, String),
    None,
}

fn shortener_page_def(page_id: &str) -> Option<&'static PageDef> {
    pages::CATEGORIES
        .iter()
        .find(|c| c.id == "url-shorteners")?
        .pages
        .iter()
        .find(|p| p.id == page_id)
}

/// Returns the page IDs of URL shorteners that already have non-default configuration
/// (or an OAuth account) in `cfg`, so they stay visible in `My destinations` on reopen.
pub(crate) fn configured_shorteners(cfg: &UploadersConfig) -> Vec<&'static str> {
    let Some(cat) = pages::CATEGORIES.iter().find(|c| c.id == "url-shorteners") else {
        return Vec::new();
    };
    let defaults = UploadersConfig::default();
    let mut out = Vec::new();
    for page in cat.pages {
        let has_oauth = page.id == "bitly"
            && cfg.bitly_oauth2_info.as_ref().is_some_and(|info| {
                info.is_authorized() || !info.client_id.is_empty() || !info.client_secret.is_empty()
            });
        let has_field_diff = pages::sections(page)
            .into_iter()
            .any(|section| match section {
                Section::Card { editors, .. } => editors
                    .into_iter()
                    .any(|ed| pages::get(cfg, &ed.path) != pages::get(&defaults, &ed.path)),
                _ => false,
            });
        if has_oauth || has_field_diff {
            out.push(page.id);
        }
    }
    out
}

fn custom_uploaders_tab(t: ShareXTheme, store: AppStore, legacy_ui: DestUi) -> View {
    card(t)
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(section_heading(
                    t,
                    tr(m::DestinationRoutesWindow_CustomUploaders)
                        .trim_end_matches("...")
                        .trim_end_matches('…')
                        .to_owned(),
                ))
                .child(action_button(
                    t,
                    tr(m::DestinationRoutesWindow_CustomUploaders),
                    ActionVariant::Primary,
                    move || store.open_view(MainView::CustomUploaderSettings),
                )),
        )
        .child(each(
            move || {
                legacy_ui.config.with(|cfg| {
                    cfg.custom_uploaders_list
                        .iter()
                        .enumerate()
                        .map(|(idx, cu)| (idx, cu.name.clone(), cu.request_url.clone()))
                        .collect::<Vec<_>>()
                })
            },
            |(idx, name, url)| format!("{idx}:{name}:{url}"),
            move |item, _| {
                let (_, name, url) = item.get_untracked();
                view()
                    .px_3()
                    .py_2()
                    .rounded(px(6.0))
                    .bg(move || t.bg_main())
                    .border_1()
                    .border_color(move || t.border())
                    .gap_1()
                    .child(
                        text(name)
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.text()),
                    )
                    .child(
                        text(url)
                            .text_size(px(11.0))
                            .text_color(move || t.text_secondary()),
                    )
            },
        ))
        .child(when(
            move || {
                legacy_ui
                    .config
                    .with(|cfg| cfg.custom_uploaders_list.is_empty())
            },
            move || {
                hint_text(t, || {
                    tr(s::DestinationSettings_No_additional_configuration_required).to_owned()
                })
            },
        ))
}

fn render_shortener_page(t: ShareXTheme, ui: DestUi, def: &'static PageDef) -> View {
    let mut page = view().gap_4().child(section_heading(t, def.title.text()));
    let mut has_cards = false;

    if let Some(acc_card) = account_card(t, def.id, ui) {
        page = page.child(acc_card);
        has_cards = true;
    }
    if let Some(prov_card) = provider_card(t, def.id, ui) {
        page = page.child(prov_card);
        has_cards = true;
    }
    for section in pages::sections(def) {
        if let Section::Card { title, editors } = section {
            has_cards = true;
            let mut c = card(t).gap_2().child(section_heading(t, title));
            for editor in editors {
                if let Some(row) = render_editor_row(t, ui, editor) {
                    c = c.child(row);
                }
            }
            page = page.child(c);
        }
    }

    if !has_cards {
        page = page.child(
            card(t)
                .child(section_heading(t, tr(s::DestinationSettings_Settings)))
                .child(hint_text(t, || {
                    tr(s::DestinationSettings_No_additional_configuration_required).to_owned()
                })),
        );
    }

    page
}

fn editor_row_frame(
    t: ShareXTheme,
    label: impl Into<SharedString>,
    right: impl IntoElement,
) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .min_w_0()
        .child(
            view().w(px(210.0)).flex_shrink_0().child(
                text(label.into())
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            ),
        )
        .child(
            view()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex_row()
                .justify_end()
                .child(right),
        )
}

fn render_editor_row(t: ShareXTheme, ui: DestUi, editor: Editor) -> Option<View> {
    let path = LocalSlot::new(editor.path);
    let label = format!("{}:", editor.label);
    let secret = pages::is_secret(editor.member);

    Some(match editor.member.kind {
        Kind::Bool => view().child(setting_toggle_row(
            t,
            editor.label,
            move || {
                ui.config
                    .with(|cfg| path.with_untracked(|p| pages::get_bool(cfg, p)))
            },
            move |v| {
                ui.update_config(move |cfg| {
                    path.with_untracked(|p| {
                        let _ = pages::set(cfg, p, Value::Bool(v));
                    });
                });
            },
        )),
        Kind::Text => {
            let control = if secret {
                input()
                    .masked(true)
                    .value(move || {
                        ui.config
                            .with(|cfg| path.with_untracked(|p| pages::get_text(cfg, p)))
                    })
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
                    move || {
                        ui.config
                            .with(|cfg| path.with_untracked(|p| pages::get_text(cfg, p)))
                    },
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
            let initial = ui.config.with_untracked(|cfg| {
                path.with_untracked(|p| format_number(pages::get_number(cfg, p)))
            });
            let draft = signal(initial);
            editor_row_frame(
                t,
                label,
                text_box(
                    t,
                    Some(140.0),
                    move || draft.get(),
                    move |v| {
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
                    },
                ),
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
            editor_row_frame(
                t,
                label,
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .justify_end()
                    .child(chips),
            )
        }
        Kind::Selection(list) => {
            let chips = each(
                move || {
                    ui.config
                        .with(|cfg| list.titles(cfg).into_iter().enumerate().collect::<Vec<_>>())
                },
                |(i, lbl)| format!("{i}:{lbl}"),
                move |row, _| {
                    let (idx, title) = row.get_untracked();
                    choice_chip(
                        t,
                        title,
                        move || {
                            ui.config.with(|cfg| {
                                path.with_untracked(|p| {
                                    pages::selected_index(cfg, list, p) == Some(idx)
                                })
                            })
                        },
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
            editor_row_frame(
                t,
                label,
                view()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .justify_end()
                    .child(chips),
            )
        }
        Kind::Object(_) | Kind::List(_) | Kind::UserInfo | Kind::Hidden => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_uploaders::oauth::OAuth2Info;

    #[test]
    fn configured_shorteners_is_empty_for_default_config() {
        let cfg = UploadersConfig::default();
        assert!(configured_shorteners(&cfg).is_empty());
    }

    #[test]
    fn configured_shorteners_hydrates_configured_fields_and_bitly_oauth() {
        let mut cfg = UploadersConfig::default();
        cfg.yourls_api_url = "https://sho.rt/yourls-api.php".to_owned();
        cfg.bitly_oauth2_info = Some(OAuth2Info::new("client-id", "client-secret"));

        let hydrated = configured_shorteners(&cfg);
        assert!(hydrated.contains(&"bitly"));
        assert!(hydrated.contains(&"yourls"));
        assert!(!hydrated.contains(&"polr"));
        assert!(!hydrated.contains(&"firebase"));
        assert!(!hydrated.contains(&"kutt"));
        assert!(!hydrated.contains(&"zero-width"));
    }
}
