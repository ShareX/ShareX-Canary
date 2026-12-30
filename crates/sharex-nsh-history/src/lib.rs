//! Native Shell (NSH) History, Image History, and Stats views backed by `sharex-history`.

use chrono::{Local, NaiveDate};
use image::RgbaImage;
use nsh_base::{button, input};
use nsh_core::element::{
    ContextMenuEvent, ImageSrc, KeyEvent, Position,
    desktop::{MenuItem, popup_menu},
    dynamic, image as nsh_image, when,
};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_core::locale;
use sharex_core::settings::{HistorySettings, ImageHistorySettings};
use sharex_history::{HistoryFilter, HistoryItem, Wildcard};
use sharex_icons::app as ia;
use sharex_l10n::{history as s, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, header_button, icon,
    section_heading, setting_toggle_row,
};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::rc::Rc;
use widgets::empty_state;

pub mod columns;
pub mod preview;

pub mod dialogs;
pub mod image_grid;
pub mod menu;
pub mod stats_window;
pub mod thumbs;
mod widgets;

use columns::{ColumnLayout, HistoryColumn};
use dialogs::{
    HistoryModal, PromptAction, delete_prompt_modal, format_tags, history_modal_overlay,
    import_folder, open_file_prompt_modal, parse_tags, settings_from_history,
    settings_from_image_history, stats_summary_text,
};
use image_grid::{ThumbCache, filter_image_history_items, image_grid_panel};
use menu::{Handoff, MenuCommand, build_context_menu_items, execute_clipboard_or_shell};
use std::sync::atomic::{AtomicBool, Ordering};

static HEADLESS_OVERRIDE: AtomicBool = AtomicBool::new(false);

/// Enables or disables headless mode for tests without mutating process environment variables.
pub fn set_headless_for_tests(enabled: bool) {
    HEADLESS_OVERRIDE.store(enabled, Ordering::Relaxed);
}

pub(crate) fn is_headless() -> bool {
    HEADLESS_OVERRIDE.load(Ordering::Relaxed) || std::env::var_os("SHAREX_NSH_HEADLESS").is_some()
}

pub type FileAction = Rc<dyn Fn(&str, &str)>;
pub type HistoryItemsAction = Rc<dyn Fn(Vec<HistoryItem>)>;
pub type HistoryItemUpdate = Rc<dyn Fn(HistoryItem)>;
pub type HistoryDeleteAction = Rc<dyn Fn(Vec<i64>, bool)>;
/// Opens the file at a path, saying so when it is gone (the host's `FileHelpers.OpenFile`).
pub type OpenFileAction = Rc<dyn Fn(&str)>;
pub type ShowImagesAction = Rc<dyn Fn(Vec<HistoryItem>, i64)>;

/// Host application callbacks given to the History / Image History view.
#[derive(Clone, Default)]
pub struct HistoryServices {
    pub upload_file: Option<FileAction>,
    pub edit_image: Option<FileAction>,
    pub edit_image_in_photo_editor: Option<FileAction>,
    pub edit_video: Option<FileAction>,
    pub edit_audio: Option<FileAction>,
    pub trim_video: Option<FileAction>,
    pub trim_animated_gif: Option<FileAction>,
    pub pin_to_screen: Option<FileAction>,
    pub analyze_image: Option<FileAction>,
    pub show_images: Option<ShowImagesAction>,
    /// Every "open this file" in History goes through it, so a file that was deleted since the list was made gets
    /// the host's "File does not exist" message. Without it the file is opened when it is there.
    pub open_file: Option<OpenFileAction>,
    pub share_stats_snapshot: Option<Rc<dyn Fn(RgbaImage)>>,
    pub on_import: Option<HistoryItemsAction>,
    pub on_update_item: Option<HistoryItemUpdate>,
    pub on_delete_items: Option<HistoryDeleteAction>,
    pub on_save_history_settings: Option<Rc<dyn Fn(HistorySettings)>>,
    pub on_save_image_settings: Option<Rc<dyn Fn(ImageHistorySettings)>>,
    pub on_open_stats_tab: Option<Rc<dyn Fn()>>,
    /// Optional localized `(title, body)` read error surfaced when opening/reading `History.db` fails.
    pub load_error: Option<Signal<Option<(String, String)>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancedFilters {
    pub filename: String,
    pub url: String,
    pub filter_type: bool,
    pub item_type: String,
    pub filter_host: bool,
    pub host: String,
    pub filter_date: bool,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Default for AdvancedFilters {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            filename: String::new(),
            url: String::new(),
            filter_type: false,
            item_type: String::new(),
            filter_host: false,
            host: String::new(),
            filter_date: false,
            from: today,
            to: today,
        }
    }
}

pub fn format_count(pattern: &str, count: usize) -> String {
    let formatted = locale::number(count as i64);
    pattern
        .replace("{0:N0}", &formatted)
        .replace("{0}", &formatted)
}

/// Opens `path` from History. With the host's `open_file` a missing file is reported; without it a missing
/// file is skipped. An item with no file path (URL only) is never a file to open.
pub fn open_history_file(svc: &HistoryServices, path: &str, headless: bool) {
    if path.is_empty() {
        return;
    }
    if let Some(open) = &svc.open_file {
        open(path);
    } else if !headless && file_exists(path) {
        sharex_core::shell::open_path(Path::new(path));
    }
}

pub fn file_exists(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_file()
}

pub fn is_image(path: &str) -> bool {
    sharex_core::files::is_image_file(Path::new(path))
}

pub fn is_video(path: &str) -> bool {
    sharex_core::files::is_video_file(Path::new(path))
}

pub fn is_audio(path: &str) -> bool {
    sharex_core::files::is_audio_file(Path::new(path))
}

pub fn is_text(path: &str) -> bool {
    sharex_core::files::is_text_file(Path::new(path))
}

/// Filters `items` using `HistoryFilter` plus optional favorites toggle and `AdvancedFilters`.
pub fn filter_items_advanced(
    items: &[HistoryItem],
    query: &str,
    favorites_only: bool,
    adv: &AdvancedFilters,
    adv_open: bool,
) -> Vec<HistoryItem> {
    let mut filter = HistoryFilter::new();
    if !query.trim().is_empty() {
        filter.filename = query.trim().to_owned();
    } else if adv_open && !adv.filename.trim().is_empty() {
        filter.filename = adv.filename.trim().to_owned();
    }
    if adv_open {
        if !adv.url.trim().is_empty() {
            filter.url = adv.url.trim().to_owned();
        }
        if adv.filter_type && !adv.item_type.trim().is_empty() {
            filter.filter_type = true;
            filter.kind = adv.item_type.clone();
        }
        if adv.filter_host && !adv.host.trim().is_empty() {
            filter.filter_host = true;
            filter.host = adv.host.clone();
        }
        if adv.filter_date {
            filter.filter_date = true;
            filter.from_date = Some(adv.from);
            filter.to_date = Some(adv.to);
        }
    }
    let _ = Wildcard::new("");
    filter
        .apply(items)
        .into_iter()
        .map(|idx| &items[idx])
        .filter(|item| !favorites_only || item.favorite())
        .cloned()
        .collect()
}

/// Simple search + favorites filter preserved for callers and quick filtering.
pub fn filter_items(items: &[HistoryItem], query: &str, favorites_only: bool) -> Vec<HistoryItem> {
    filter_items_advanced(
        items,
        query,
        favorites_only,
        &AdvancedFilters::default(),
        false,
    )
}

fn item_icon(item: &HistoryItem) -> &'static str {
    if is_image(&item.file_path)
        || (item.file_path.trim().is_empty()
            && (is_image(&item.file_name) || item.kind.eq_ignore_ascii_case("Image")))
    {
        ia::IMAGE
    } else if is_video(&item.file_path) {
        ia::VIDEO
    } else if is_text(&item.file_path) {
        ia::FILE_TEXT
    } else if item.kind == "URL" {
        ia::LINK
    } else {
        ia::FILE
    }
}

fn short_date(item: &HistoryItem) -> String {
    item.date_time
        .map(|d| locale::date_time(&d.with_timezone(&Local).naive_local()))
        .unwrap_or_default()
}

fn cell_text(item: &HistoryItem, col: HistoryColumn) -> String {
    match col {
        HistoryColumn::Icon => String::new(),
        HistoryColumn::Date => short_date(item),
        HistoryColumn::FileName => item.file_name.clone(),
        HistoryColumn::FilePath => item.file_path.clone(),
        HistoryColumn::Type => item.kind.clone(),
        HistoryColumn::Host => item.host.clone(),
        HistoryColumn::URL => item.url.clone(),
        HistoryColumn::ShortenedURL => item.shortened_url.clone(),
        HistoryColumn::ProcessName => item.process_name().unwrap_or_default().to_owned(),
        HistoryColumn::WindowTitle => item.window_title().unwrap_or_default().to_owned(),
        HistoryColumn::Tag => item.tag().unwrap_or_default().to_owned(),
    }
}

fn search_suggestions(items: &[HistoryItem], term: &str) -> Vec<String> {
    let q = term.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for it in items {
        for cand in [
            it.file_name.as_str(),
            it.tag().unwrap_or_default(),
            it.process_name().unwrap_or_default(),
            it.host.as_str(),
        ] {
            if !cand.is_empty() && cand.to_lowercase().contains(&q) && seen.insert(cand.to_owned())
            {
                out.push(cand.to_owned());
                if out.len() >= 12 {
                    return out;
                }
            }
        }
    }
    out
}

/// Preview image for the selected item, decoded and resized once per file and then served from `thumbs`, so moving the
/// selection between items already seen does no image work on the UI thread.
fn preview_source(thumbs: &ThumbCache, item: &HistoryItem) -> Option<ImageSrc> {
    thumbs.get_or_load(&item.file_path, 420, 320)
}

fn text_excerpt(path: &str) -> Option<String> {
    if !file_exists(path) || !is_text(path) {
        return None;
    }
    let raw = std::fs::read_to_string(Path::new(path)).ok()?;
    Some(raw.chars().take(1200).collect())
}

/// Full ShareX History & Image History workspace panel.
#[allow(clippy::too_many_arguments)]
pub fn history_panel_with_services(
    theme: ShareXTheme,
    items: Signal<Vec<HistoryItem>>,
    image_mode: Signal<bool>,
    history_settings: Signal<HistorySettings>,
    image_settings: Signal<ImageHistorySettings>,
    services: HistoryServices,
    on_toggle_favorite: impl Fn(i64) + Copy + 'static,
    on_delete_simple: impl Fn(i64) + Copy + 'static,
) -> impl IntoElement {
    let init_h = history_settings.get_untracked();
    let init_i = image_settings.get_untracked();
    let query = signal(if image_mode.get_untracked() {
        if init_i.remember_search_text {
            init_i.search_text.clone()
        } else {
            String::new()
        }
    } else if init_h.remember_search_text {
        init_h.search_text.clone()
    } else {
        String::new()
    });
    let suggestions_open = signal(false);
    let favorites_only = signal(if image_mode.get_untracked() {
        init_i.favorites
    } else {
        init_h.favorites
    });
    let advanced_visible = signal(false);
    let adv = signal(AdvancedFilters::default());
    let layout = signal(ColumnLayout::load(init_h.columns.as_deref()));
    let selection = signal(BTreeSet::<i64>::new());
    let anchor = signal(Option::<usize>::None);
    let modal = signal(Option::<HistoryModal>::None);
    let batch_limit = signal(init_i.max_item_count.max(50) as usize);
    let loaded = signal(true);
    let preview_below = signal(init_h.preview_below_list);
    let thumbs = Rc::new(ThumbCache::default());
    let load_error_sig = services.load_error;
    let svc_rc = Rc::new(services);
    let headless = is_headless();

    let distinct_types = computed(move || {
        let mut set = BTreeSet::new();
        items.with(|all| {
            for it in all {
                if !it.kind.trim().is_empty() {
                    set.insert(it.kind.clone());
                }
            }
        });
        set.into_iter().collect::<Vec<_>>()
    });
    let distinct_hosts = computed(move || {
        let mut set = BTreeSet::new();
        items.with(|all| {
            for it in all {
                if !it.host.trim().is_empty() {
                    set.insert(it.host.clone());
                }
            }
        });
        set.into_iter().collect::<Vec<_>>()
    });

    let filtered = computed(move || {
        let q = query.get();
        let fav = favorites_only.get();
        let a = adv.get();
        let a_open = advanced_visible.get();
        let is_img = image_mode.get();
        let img_cfg = image_settings.get();
        items.with(|all| {
            if is_img {
                filter_image_history_items(all, &q, fav, &img_cfg)
                    .into_iter()
                    .cloned()
                    .collect()
            } else {
                filter_items_advanced(all, &q, fav, &a, a_open)
            }
        })
    });

    let run_command = {
        let svc = svc_rc.clone();
        move |cmd: MenuCommand| {
            let selected_items: Vec<HistoryItem> = selection.with(|sel| {
                items.with(|all| {
                    all.iter()
                        .filter(|it| sel.contains(&it.id))
                        .cloned()
                        .collect()
                })
            });
            if selected_items.is_empty() {
                return;
            }
            let refs: Vec<&HistoryItem> = selected_items.iter().collect();
            let primary = selected_items[0].clone();
            match cmd {
                MenuCommand::OpenImagePreview => {
                    if let Some(show) = &svc.show_images {
                        let imgs: Vec<HistoryItem> = filtered.with(|v| {
                            v.iter()
                                .filter(|i| is_image(&i.file_path))
                                .cloned()
                                .collect::<Vec<_>>()
                        });
                        show(imgs, primary.id);
                    } else if file_exists(&primary.file_path) || svc.open_file.is_some() {
                        if headless {
                            modal.set(Some(open_file_prompt_modal(&primary.file_path)));
                        } else {
                            open_history_file(&svc, &primary.file_path, headless);
                        }
                    }
                }
                MenuCommand::OpenFile => {
                    open_history_file(&svc, &primary.file_path, headless);
                }
                MenuCommand::ToggleFavorite => {
                    for it in &selected_items {
                        on_toggle_favorite(it.id);
                    }
                }
                MenuCommand::EditTag => {
                    modal.set(Some(HistoryModal::Prompt {
                        title: tr(s::HistoryWindow_EditTag).to_owned(),
                        message: tr(s::HistoryWindow_EnterTagForHistoryItem).to_owned(),
                        confirm_label: tr(s::HistoryWindows_Save).to_owned(),
                        value: Some(primary.tag().unwrap_or_default().to_owned()),
                        error: None,
                        action: PromptAction::EditTag(primary.id),
                    }));
                }
                MenuCommand::EditItem => {
                    modal.set(Some(HistoryModal::Edit {
                        id: primary.id,
                        date: short_date(&primary),
                        file_name: primary.file_name.clone(),
                        file_path: primary.file_path.clone(),
                        kind: primary.kind.clone(),
                        host: primary.host.clone(),
                        url: primary.url.clone(),
                        thumbnail_url: primary.thumbnail_url.clone(),
                        deletion_url: primary.deletion_url.clone(),
                        shortened_url: primary.shortened_url.clone(),
                        tags_text: format_tags(&primary.tags),
                    }));
                }
                MenuCommand::RenameFile => {
                    modal.set(Some(HistoryModal::Prompt {
                        title: tr(s::HistoryWindow_RenameFile).to_owned(),
                        message: tr(s::HistoryWindow_EnterNewFileName).to_owned(),
                        confirm_label: tr(s::HistoryWindow_Rename).to_owned(),
                        value: Some(sharex_core::files::file_stem(&primary.file_path)),
                        error: None,
                        action: PromptAction::Rename(primary.id),
                    }));
                }
                MenuCommand::DeleteHistoryOnly => {
                    let ids: Vec<i64> = selected_items.iter().map(|i| i.id).collect();
                    modal.set(Some(delete_prompt_modal(ids, false)));
                }
                MenuCommand::DeleteFilesAndHistory => {
                    let ids: Vec<i64> = selected_items.iter().map(|i| i.id).collect();
                    modal.set(Some(delete_prompt_modal(ids, true)));
                }
                MenuCommand::Handoff(h) => {
                    if h == Handoff::ShowImagePreview {
                        if let Some(show) = &svc.show_images {
                            let imgs: Vec<HistoryItem> = filtered.with(|v| {
                                v.iter()
                                    .filter(|i| is_image(&i.file_path))
                                    .cloned()
                                    .collect::<Vec<_>>()
                            });
                            show(imgs, primary.id);
                        }
                    } else if h.accepts(&primary.file_path)
                        && let Some(act) = h.action(&svc)
                    {
                        act(&primary.file_path, &primary.file_name);
                    }
                }
                other => {
                    execute_clipboard_or_shell(&other, &refs);
                }
            }
        }
    };

    let select_row = move |id: i64, shift: bool, ctrl: bool| {
        let idx_of = |id_val: i64| filtered.with(|v| v.iter().position(|it| it.id == id_val));
        if shift && let (Some(a), Some(b)) = (anchor.get_untracked(), idx_of(id)) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            let range_ids: BTreeSet<i64> = filtered.with(|v| {
                v[lo..=hi.min(v.len().saturating_sub(1))]
                    .iter()
                    .map(|it| it.id)
                    .collect()
            });
            selection.set(range_ids);
        } else if ctrl {
            selection.update(|sel| {
                if !sel.remove(&id) {
                    sel.insert(id);
                }
            });
            anchor.set(idx_of(id));
        } else {
            let mut single = BTreeSet::new();
            single.insert(id);
            selection.set(single);
            anchor.set(idx_of(id));
        }
    };

    let open_primary = {
        let cmd_run = run_command.clone();
        // With the host's open callback a missing file is still sent on, so the host can say it is gone.
        let reports_missing = svc_rc.open_file.is_some();
        stored(move |it: HistoryItem| {
            if !it.url.trim().is_empty() && !image_mode.get_untracked() {
                cmd_run(MenuCommand::OpenUrl);
            } else if reports_missing || file_exists(&it.file_path) {
                if image_mode.get_untracked() {
                    cmd_run(MenuCommand::OpenImagePreview);
                } else {
                    cmd_run(MenuCommand::OpenFile);
                }
            }
        })
    };

    let show_context_menu = {
        let svc = svc_rc.clone();
        let cmd_stored = stored(run_command.clone());
        stored(move |_id: i64| {
            if headless {
                return;
            }
            let selected_items: Vec<HistoryItem> = selection.with(|sel| {
                items.with(|all| {
                    all.iter()
                        .filter(|it| sel.contains(&it.id))
                        .cloned()
                        .collect()
                })
            });
            let refs: Vec<&HistoryItem> = selected_items.iter().collect();
            let menu_items =
                build_context_menu_items(&refs, image_mode.get_untracked(), &svc, move |c| {
                    cmd_stored.with(|f| f(c))
                });
            if !menu_items.is_empty() {
                let _ = popup_menu(menu_items);
            }
        })
    };

    let show_columns_menu = {
        let svc = svc_rc.clone();
        move || {
            if headless {
                return;
            }
            let mut menu_items = Vec::new();
            let cur_layout = layout.get_untracked();
            for col in HistoryColumn::configurable() {
                let vis = cur_layout.is_visible(col);
                let svc_c = svc.clone();
                menu_items.push(
                    MenuItem::new(col.title())
                        .checked(vis)
                        .disabled(vis && cur_layout.visible_count() <= 1)
                        .on_select(move || {
                            layout.update(|l| {
                                let v = l.is_visible(col);
                                l.set_visible(col, !v);
                            });
                            if let Some(save) = &svc_c.on_save_history_settings {
                                let mut h = history_settings.get_untracked();
                                h.columns = Some(layout.with(ColumnLayout::to_settings));
                                history_settings.set(h.clone());
                                save(h);
                            }
                        }),
                );
            }
            menu_items.push(MenuItem::separator());
            let svc_r = svc.clone();
            menu_items.push(MenuItem::new(tr(s::HistoryWindow_ResetColumns)).on_select(
                move || {
                    layout.update(ColumnLayout::reset);
                    if let Some(save) = &svc_r.on_save_history_settings {
                        let mut h = history_settings.get_untracked();
                        h.columns = Some(layout.with(ColumnLayout::to_settings));
                        history_settings.set(h.clone());
                        save(h);
                    }
                },
            ));
            let _ = popup_menu(menu_items);
        }
    };

    let persist_search = {
        let svc = svc_rc.clone();
        move |val: &str| {
            if image_mode.get_untracked() {
                let mut cfg = image_settings.get_untracked();
                if cfg.remember_search_text {
                    cfg.search_text = val.to_owned();
                    image_settings.set(cfg.clone());
                    if let Some(save) = &svc.on_save_image_settings {
                        save(cfg);
                    }
                }
            } else {
                let mut cfg = history_settings.get_untracked();
                if cfg.remember_search_text {
                    cfg.search_text = val.to_owned();
                    history_settings.set(cfg.clone());
                    if let Some(save) = &svc.on_save_history_settings {
                        save(cfg);
                    }
                }
            }
        }
    };

    let header_title = move || {
        let title_key = if image_mode.get() {
            s::HistoryWindows_ShareX_Image_History
        } else {
            s::HistoryWindows_ShareX_History
        };
        let count_key = if image_mode.get() {
            s::ImageHistoryWindow_ItemsFormat
        } else {
            s::HistoryWindow_ItemsFormat
        };
        let count_str = format_count(tr(count_key), filtered.with(Vec::len));
        format!("{} · {count_str}", tr(title_key))
    };

    let make_list_area = move || {
        let show_cols = show_columns_menu.clone();
        let sel_row = select_row;
        card(theme)
            .flex_1()
            .gap_0()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(move || theme.separator())
                    .on_context_menu(move |_: &ContextMenuEvent| show_cols())
                    .child(
                        view()
                            .flex_1()
                            .min_w_0()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .child(dynamic(move || {
                                let l = layout.get();
                                let cells = l.arrange(520.0);
                                let last = cells.len().saturating_sub(1);
                                cells
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, (col, _, width))| {
                                        let width = if col == HistoryColumn::Date {
                                            width.max(158.0)
                                        } else {
                                            width
                                        };
                                        let el = text(col.title())
                                            .truncate()
                                            .text_size(px(12.0))
                                            .text_color(move || theme.text_secondary());
                                        if idx == last {
                                            el.flex_1().min_w_0().into_element()
                                        } else {
                                            el.w(px(width)).into_element()
                                        }
                                    })
                                    .collect::<Vec<_>>()
                            })),
                    )
                    .child(action_button(
                        theme,
                        tr(s::HistoryWindow_ResetColumns),
                        ActionVariant::Secondary,
                        move || layout.update(ColumnLayout::reset),
                    )),
            )
            .child(when(
                move || !loaded.get() || filtered.with(Vec::is_empty),
                move || {
                    let msg = if !loaded.get() {
                        tr(s::HistoryWindows_Loading)
                    } else if items.with(Vec::is_empty) {
                        tr(s::HistoryWindows_No_history_items)
                    } else {
                        tr(s::HistoryWindow_NoItemsMatchCurrentFilters)
                    };
                    let (key, accent) = if !loaded.get() {
                        (ia::LOADING, true)
                    } else {
                        (ia::HISTORY, false)
                    };
                    empty_state(theme, key, 44.0, accent, msg)
                },
            ))
            .child(when(
                move || loaded.get() && !filtered.with(Vec::is_empty),
                move || {
                    list(
                        move || filtered.with(Vec::len),
                        move |at: Position| {
                            let row =
                                computed(move || filtered.with(|v| v.get(at.index()).cloned()));
                            view().child(dynamic(move || {
                                let Some(it) = row.get() else {
                                    return Vec::new();
                                };
                                let id = it.id;
                                let is_selected = selection.with(|sel| sel.contains(&id));
                                let cells = layout.with(|l| l.arrange(520.0));
                                let last = cells.len().saturating_sub(1);
                                let it_press = it.clone();

                                let mut row_cells = view()
                                    .flex_1()
                                    .min_w_0()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .overflow_hidden();
                                for (idx, (col, _, width)) in cells.into_iter().enumerate() {
                                    let width = if col == HistoryColumn::Date {
                                        width.max(158.0)
                                    } else {
                                        width
                                    };
                                    if col == HistoryColumn::Icon {
                                        row_cells = row_cells.child(
                                            view()
                                                .w(px(width))
                                                .items_center()
                                                .child(icon(item_icon(&it), 14.0)),
                                        );
                                    } else {
                                        let el = text(cell_text(&it, col))
                                            .truncate()
                                            .text_size(px(12.0))
                                            .text_color(move || theme.text());
                                        row_cells = row_cells.child(if idx == last {
                                            el.flex_1().min_w_0()
                                        } else {
                                            el.w(px(width))
                                        });
                                    }
                                }

                                let btn = button()
                                    .on_press(move || {
                                        let already = selection
                                            .with(|sel| sel.contains(&id) && sel.len() == 1);
                                        sel_row(id, false, false);
                                        if already {
                                            open_primary.with(|f| f(it_press.clone()));
                                        }
                                    })
                                    .w_full()
                                    .px_3()
                                    .py_2()
                                    .bg(move || {
                                        if is_selected {
                                            theme.control_bg_hover()
                                        } else {
                                            Hsla::transparent_black()
                                        }
                                    })
                                    .border_b_1()
                                    .border_color(move || theme.separator())
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(row_cells)
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap_1()
                                            .child(action_button(
                                                theme,
                                                if it.favorite() { "★" } else { "☆" },
                                                ActionVariant::Secondary,
                                                move || on_toggle_favorite(id),
                                            ))
                                            .child(action_button(
                                                theme,
                                                tr(s::HistoryWindow_Delete),
                                                ActionVariant::Secondary,
                                                move || {
                                                    if headless {
                                                        on_delete_simple(id);
                                                    } else {
                                                        modal.set(Some(delete_prompt_modal(
                                                            vec![id],
                                                            false,
                                                        )));
                                                    }
                                                },
                                            )),
                                    );

                                vec![
                                    view()
                                        .on_context_menu(move |_: &ContextMenuEvent| {
                                            sel_row(id, false, false);
                                            show_context_menu.with(|f| f(id));
                                        })
                                        .child(btn)
                                        .into_element(),
                                ]
                            }))
                        },
                    )
                    .flex_1()
                },
            ))
    };

    let make_preview_pane = {
        let run_command = run_command.clone();
        let thumbs = thumbs.clone();
        move || {
            let run_command = run_command.clone();
            let thumbs = thumbs.clone();
            view().flex_1().child(dynamic(move || {
                let selected_id = selection.with(|sel| sel.iter().next().copied());
                let selected_item = selected_id
                    .and_then(|id| filtered.with(|v| v.iter().find(|it| it.id == id).cloned()));
                let Some(it) = selected_item else {
                    return vec![
                        empty_state(
                            theme,
                            ia::POINTER_CLICK,
                            40.0,
                            false,
                            tr(s::HistoryWindows_Select_an_item_to_preview),
                        )
                        .into_element(),
                    ];
                };

                let mut out: Vec<AnyElement> = vec![
                    text(it.file_name.clone())
                        .w_full()
                        .truncate()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.text())
                        .into_element(),
                    text(format!("{} · {} · {}", it.kind, it.host, short_date(&it)))
                        .w_full()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary())
                        .into_element(),
                ];
                if let Some(src) = preview_source(&thumbs, &it) {
                    out.push(
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .child(nsh_image(src).w_full().h(px(220.0)))
                            .into_element(),
                    );
                } else if let Some(txt) = text_excerpt(&it.file_path) {
                    out.push(
                        scroll()
                            .flex_1()
                            .child(
                                text(txt)
                                    .text_size(px(12.0))
                                    .text_color(move || theme.text()),
                            )
                            .into_element(),
                    );
                } else {
                    out.push(
                        empty_state(
                            theme,
                            ia::FILE,
                            38.0,
                            false,
                            tr(s::HistoryWindows_No_image_preview),
                        )
                        .into_element(),
                    );
                }

                let cmd_c = run_command.clone();
                let cmd_e = run_command.clone();
                out.push(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(action_button(
                            theme,
                            tr(s::HistoryWindows_Edit_item),
                            ActionVariant::Secondary,
                            move || cmd_c(MenuCommand::EditItem),
                        ))
                        .child(action_button(
                            theme,
                            tr(s::HistoryWindows_Edit_tag),
                            ActionVariant::Secondary,
                            move || cmd_e(MenuCommand::EditTag),
                        ))
                        .into_element(),
                );
                let mut pane = card(theme).flex_1().gap_2();
                for el in out {
                    pane = pane.child(el);
                }
                vec![pane.into_element()]
            }))
        }
    };

    let svc_stats = svc_rc.clone();
    let svc_import = svc_rc.clone();
    let svc_modal_h = svc_rc.clone();
    let svc_modal_i = svc_rc.clone();
    let svc_modal_edit = svc_rc.clone();
    let svc_modal_prompt = svc_rc.clone();
    let svc_fav = svc_rc.clone();

    let key_handler = {
        let cmd_run = run_command.clone();
        move |e: &KeyEvent| {
            let k = e.key.to_ascii_lowercase();
            let m = e.modifiers;
            let ctrl = m.ctrl || m.cmd;
            match k.as_str() {
                "f5" => {
                    loaded.set(true);
                }
                "enter" => {
                    if ctrl {
                        cmd_run(MenuCommand::OpenFile);
                    } else if m.shift {
                        cmd_run(MenuCommand::OpenFolder);
                    } else if image_mode.get_untracked() {
                        cmd_run(MenuCommand::OpenImagePreview);
                    } else {
                        cmd_run(MenuCommand::OpenUrl);
                    }
                }
                "delete" => {
                    if m.shift {
                        cmd_run(MenuCommand::DeleteFilesAndHistory);
                    } else {
                        cmd_run(MenuCommand::DeleteHistoryOnly);
                    }
                }
                "c" => {
                    if ctrl && m.shift {
                        cmd_run(MenuCommand::CopyFilePath);
                    } else if ctrl {
                        cmd_run(MenuCommand::CopyUrl);
                    } else if m.shift {
                        cmd_run(MenuCommand::CopyFile);
                    } else if m.alt {
                        cmd_run(MenuCommand::CopyImage);
                    }
                }
                other if ctrl => {
                    if let Some(h) = Handoff::for_ctrl_key(other) {
                        cmd_run(MenuCommand::Handoff(h));
                    }
                }
                _ => {}
            }
        }
    };

    view()
        .flex_1()
        .relative()
        .gap_3()
        .on_key_down(key_handler)
        .child(
            view()
                .w_full()
                .gap_2()
                .child(section_heading(theme, header_title))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(choice_chip(
                            theme,
                            tr(s::HistoryWindows_ShareX_History),
                            move || !image_mode.get(),
                            move || image_mode.set(false),
                        ))
                        .child(choice_chip(
                            theme,
                            tr(s::HistoryWindows_ShareX_Image_History),
                            move || image_mode.get(),
                            move || {
                                image_mode.set(true);
                                advanced_visible.set(false);
                            },
                        ))
                        .child(
                            view()
                                .relative()
                                .child(
                                    input()
                                        .value(move || query.get())
                                        .on_change(move |val: &str| {
                                            query.set(val.to_owned());
                                            suggestions_open.set(!val.trim().is_empty());
                                            persist_search(val);
                                        })
                                        .placeholder(tr(
                                            s::HistoryWindows_Search_file_names_and_tags,
                                        ))
                                        .w(px(240.0))
                                        .h(px(30.0))
                                        .pl_2()
                                        .pr(px(28.0))
                                        .rounded(px(4.0))
                                        .bg(move || theme.control_bg())
                                        .border_1()
                                        .border_color(move || theme.control_border())
                                        .text_color(move || theme.text()),
                                )
                                .child(
                                    view()
                                        .absolute()
                                        .top(px(8.0))
                                        .right(px(8.0))
                                        .text_color(move || theme.text_secondary())
                                        .child(icon(ia::SEARCH, 14.0)),
                                )
                                .child(when(
                                    move || {
                                        suggestions_open.get()
                                            && items.with(|all| {
                                                !search_suggestions(all, &query.get()).is_empty()
                                            })
                                    },
                                    move || {
                                        let list_items =
                                            items.with(|all| search_suggestions(all, &query.get()));
                                        let mut col = view()
                                            .absolute()
                                            .top(px(34.0))
                                            .left_0()
                                            .w(px(240.0))
                                            .p_1()
                                            .rounded(px(4.0))
                                            .bg(move || theme.bg_popup())
                                            .border_1()
                                            .border_color(move || theme.border())
                                            .gap_1();
                                        for s_item in list_items {
                                            let pick = s_item.clone();
                                            col = col.child(
                                                button()
                                                    .on_press(move || {
                                                        query.set(pick.clone());
                                                        suggestions_open.set(false);
                                                    })
                                                    .px_2()
                                                    .py_1()
                                                    .child(
                                                        text(s_item)
                                                            .text_size(px(12.0))
                                                            .text_color(move || theme.text()),
                                                    ),
                                            );
                                        }
                                        col
                                    },
                                )),
                        )
                        .child(when(
                            move || !image_mode.get(),
                            move || {
                                header_button(
                                    theme,
                                    ia::FILTER,
                                    tr(s::HistoryWindows_Advanced),
                                    move || advanced_visible.get(),
                                    move || advanced_visible.update(|v| *v = !*v),
                                )
                            },
                        ))
                        .child(header_button(
                            theme,
                            ia::STAR,
                            tr(s::HistoryWindows_Favorites),
                            move || favorites_only.get(),
                            move || {
                                let next = !favorites_only.get_untracked();
                                favorites_only.set(next);
                                if image_mode.get_untracked() {
                                    let mut cfg = image_settings.get_untracked();
                                    cfg.favorites = next;
                                    image_settings.set(cfg.clone());
                                    if let Some(save) = &svc_fav.on_save_image_settings {
                                        save(cfg);
                                    }
                                } else {
                                    let mut cfg = history_settings.get_untracked();
                                    cfg.favorites = next;
                                    history_settings.set(cfg.clone());
                                    if let Some(save) = &svc_fav.on_save_history_settings {
                                        save(cfg);
                                    }
                                }
                            },
                        ))
                        .child(header_button(
                            theme,
                            ia::BAR_CHART,
                            tr(s::HistoryWindows_Stats),
                            || false,
                            move || {
                                if let Some(open_stats) = &svc_stats.on_open_stats_tab {
                                    open_stats();
                                } else {
                                    let sum = items.with(|all| stats_summary_text(all));
                                    modal.set(Some(HistoryModal::StatsText {
                                        summary: sum,
                                        calculating: false,
                                    }));
                                }
                            },
                        ))
                        .child(header_button(
                            theme,
                            ia::FOLDER_SEARCH,
                            tr(s::HistoryWindows_Import),
                            || false,
                            move || {
                                modal.set(Some(HistoryModal::Import {
                                    folder: String::new(),
                                    images_only: image_mode.get_untracked(),
                                    skip_duplicates: true,
                                    status: String::new(),
                                    importing: false,
                                }));
                            },
                        ))
                        .child(header_button(
                            theme,
                            ia::SETTINGS,
                            tr(s::HistoryWindows_Settings),
                            || false,
                            move || {
                                if image_mode.get_untracked() {
                                    image_settings.with(|cfg| {
                                        modal.set(Some(settings_from_image_history(cfg)));
                                    });
                                } else {
                                    history_settings.with(|cfg| {
                                        modal.set(Some(settings_from_history(cfg)));
                                    });
                                }
                            },
                        )),
                ),
        )
        .child(when(
            move || advanced_visible.get() && !image_mode.get(),
            move || {
                card(theme)
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(section_heading(
                                theme,
                                tr(s::HistoryWindows_Advanced_filters),
                            ))
                            .child(action_button(
                                theme,
                                tr(s::HistoryWindows_Reset_filters),
                                ActionVariant::Secondary,
                                move || adv.set(AdvancedFilters::default()),
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                input()
                                    .value(move || adv.with(|a| a.filename.clone()))
                                    .on_change(move |v: &str| {
                                        adv.update(|a| a.filename = v.to_owned());
                                    })
                                    .placeholder(tr(s::HistoryWindows_File_name))
                                    .w(px(180.0))
                                    .h(px(28.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || theme.control_bg())
                                    .border_1()
                                    .border_color(move || theme.control_border())
                                    .text_color(move || theme.text()),
                            )
                            .child(
                                input()
                                    .value(move || adv.with(|a| a.url.clone()))
                                    .on_change(move |v: &str| adv.update(|a| a.url = v.to_owned()))
                                    .placeholder(tr(s::HistoryWindows_URL))
                                    .w(px(180.0))
                                    .h(px(28.0))
                                    .px_2()
                                    .rounded(px(4.0))
                                    .bg(move || theme.control_bg())
                                    .border_1()
                                    .border_color(move || theme.control_border())
                                    .text_color(move || theme.text()),
                            )
                            .child(setting_toggle_row(
                                theme,
                                tr(s::HistoryWindows_Type),
                                move || adv.with(|a| a.filter_type),
                                move |v| adv.update(|a| a.filter_type = v),
                            ))
                            .child(dynamic(move || {
                                let types = distinct_types.get();
                                let mut row = view().flex_row().gap_1().child(choice_chip(
                                    theme,
                                    tr(s::HistoryWindows_All_types),
                                    move || adv.with(|a| !a.filter_type || a.item_type.is_empty()),
                                    move || {
                                        adv.update(|a| {
                                            a.filter_type = false;
                                            a.item_type.clear();
                                        });
                                    },
                                ));
                                for tp in types {
                                    let tp_cmp = stored(tp.clone());
                                    row = row.child(choice_chip(
                                        theme,
                                        tp,
                                        move || {
                                            adv.with(|a| {
                                                a.filter_type && tp_cmp.with(|s| a.item_type == *s)
                                            })
                                        },
                                        move || {
                                            adv.update(|a| {
                                                a.filter_type = true;
                                                a.item_type = tp_cmp.with(|s| s.clone());
                                            });
                                        },
                                    ));
                                }
                                vec![row.into_element()]
                            }))
                            .child(setting_toggle_row(
                                theme,
                                tr(s::HistoryWindows_Host),
                                move || adv.with(|a| a.filter_host),
                                move |v| adv.update(|a| a.filter_host = v),
                            ))
                            .child(dynamic(move || {
                                let hosts = distinct_hosts.get();
                                let mut row = view().flex_row().gap_1().child(choice_chip(
                                    theme,
                                    tr(s::HistoryWindows_All_hosts),
                                    move || adv.with(|a| !a.filter_host || a.host.is_empty()),
                                    move || {
                                        adv.update(|a| {
                                            a.filter_host = false;
                                            a.host.clear();
                                        });
                                    },
                                ));
                                for h in hosts {
                                    let h_cmp = stored(h.clone());
                                    row = row.child(choice_chip(
                                        theme,
                                        h,
                                        move || {
                                            adv.with(|a| {
                                                a.filter_host && h_cmp.with(|s| a.host == *s)
                                            })
                                        },
                                        move || {
                                            adv.update(|a| {
                                                a.filter_host = true;
                                                a.host = h_cmp.with(|s| s.clone());
                                            });
                                        },
                                    ));
                                }
                                vec![row.into_element()]
                            }))
                            .child(setting_toggle_row(
                                theme,
                                tr(s::HistoryWindows_Date_range),
                                move || adv.with(|a| a.filter_date),
                                move |v| adv.update(|a| a.filter_date = v),
                            ))
                            .child(when(
                                move || adv.with(|a| a.filter_date),
                                move || {
                                    // The calendar of GPUI's date range filter: the picks wait for Accept, Dismiss drops them.
                                    sharex_nsh_ui::date_range_picker(
                                        theme,
                                        move || adv.with(|a| a.from),
                                        move || adv.with(|a| a.to),
                                        move |from, to| {
                                            adv.update(|a| {
                                                a.from = from.min(to);
                                                a.to = from.max(to);
                                            });
                                        },
                                    )
                                },
                            )),
                    )
            },
        ))
        .child(when(
            move || load_error_sig.is_some_and(|sig| sig.with(Option::is_some)),
            move || {
                let (title, body) = load_error_sig
                    .and_then(|sig| sig.get_untracked())
                    .unwrap_or_default();
                card(theme)
                    .p_3()
                    .gap_2()
                    .border_1()
                    .border_color(move || theme.status_error())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                text(title)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.status_error()),
                            )
                            .child(action_button(
                                theme,
                                tr(sharex_l10n::helpers::ErrorWindow_OK),
                                ActionVariant::Secondary,
                                move || {
                                    if let Some(sig) = load_error_sig {
                                        sig.set(None);
                                    }
                                },
                            )),
                    )
                    .child(
                        text(body)
                            .text_size(px(12.0))
                            .text_color(move || theme.text()),
                    )
            },
        ))
        .child(when(
            move || image_mode.get(),
            move || {
                image_grid_panel(
                    theme,
                    loaded,
                    computed(move || items.with(Vec::len)),
                    filtered,
                    image_settings,
                    selection,
                    batch_limit,
                    thumbs.clone(),
                    select_row,
                    move |it| open_primary.with(|f| f(it)),
                    move |id| show_context_menu.with(|f| f(id)),
                )
            },
        ))
        .child(when(
            move || !image_mode.get(),
            move || {
                let make_list_area = make_list_area.clone();
                let make_preview_pane = make_preview_pane.clone();
                view().flex_1().child(dynamic(move || {
                    if preview_below.get() {
                        vec![
                            view()
                                .flex_1()
                                .gap_3()
                                .child(view().flex_1().child(make_list_area()))
                                .child(view().h(px(260.0)).child(make_preview_pane()))
                                .into_element(),
                        ]
                    } else {
                        vec![
                            view()
                                .flex_1()
                                .flex_row()
                                .gap_3()
                                .child(view().flex_1().child(make_list_area()))
                                .child(view().w(px(320.0)).child(make_preview_pane()))
                                .into_element(),
                        ]
                    }
                }))
            },
        ))
        .child(history_modal_overlay(
            theme,
            modal,
            image_mode.get_untracked(),
            move |folder, images_only, skip_dups| {
                let res = items.with(|all| import_folder(&folder, images_only, skip_dups, all));
                match res {
                    Ok(imported) => {
                        let n = imported.len();
                        if n > 0
                            && let Some(on_imp) = &svc_import.on_import
                        {
                            on_imp(imported);
                        }
                        modal.update(|m| {
                            if let Some(HistoryModal::Import { status, .. }) = m {
                                *status = format_count(
                                    tr(s::HistoryWindow_SuccessfullyImportedFilesFormat),
                                    n,
                                );
                            }
                        });
                    }
                    Err(e) => {
                        modal.update(|m| {
                            if let Some(HistoryModal::Import { status, .. }) = m {
                                *status = e;
                            }
                        });
                    }
                }
            },
            move |rem_search, rem_win, below| {
                preview_below.set(below);
                let mut h = history_settings.get_untracked();
                h.remember_search_text = rem_search;
                h.remember_window_state = rem_win;
                h.preview_below_list = below;
                h.search_text = if rem_search {
                    query.get_untracked()
                } else {
                    String::new()
                };
                h.columns = Some(layout.with(ColumnLayout::to_settings));
                history_settings.set(h.clone());
                if let Some(save) = &svc_modal_h.on_save_history_settings {
                    save(h);
                }
            },
            move |mut next_img| {
                next_img.favorites = favorites_only.get_untracked();
                next_img.search_text = if next_img.remember_search_text {
                    query.get_untracked()
                } else {
                    String::new()
                };
                image_settings.set(next_img.clone());
                if let Some(save) = &svc_modal_i.on_save_image_settings {
                    save(next_img);
                }
            },
            move |id, fn_v, fp_v, kind_v, host_v, url_v, thumb_v, del_v, short_v, tags_v| {
                let existing = items.with(|all| all.iter().find(|it| it.id == id).cloned());
                if let Some(mut it) = existing {
                    it.file_name = fn_v;
                    it.file_path = fp_v;
                    it.kind = kind_v;
                    it.host = host_v;
                    it.url = url_v;
                    it.thumbnail_url = thumb_v;
                    it.deletion_url = del_v;
                    it.shortened_url = short_v;
                    it.tags = parse_tags(&tags_v);
                    if let Some(upd) = &svc_modal_edit.on_update_item {
                        upd(it);
                    }
                }
            },
            move |action, val| match action {
                PromptAction::EditTag(id) => {
                    let existing = items.with(|all| all.iter().find(|it| it.id == id).cloned());
                    if let Some(mut it) = existing {
                        it.set_tag(val.as_deref().unwrap_or_default());
                        if let Some(upd) = &svc_modal_prompt.on_update_item {
                            upd(it);
                        }
                    }
                    modal.set(None);
                }
                PromptAction::Rename(id) => {
                    let existing = items.with(|all| all.iter().find(|it| it.id == id).cloned());
                    if let Some(mut it) = existing {
                        let old = sharex_core::files::file_stem(&it.file_path);
                        let mut name = val.unwrap_or_default().trim().to_owned();
                        if !name.is_empty() && !name.eq_ignore_ascii_case(&old) {
                            if let Some(ext) = Path::new(&it.file_path).extension() {
                                name = format!("{name}.{}", ext.to_string_lossy());
                            }
                            let new_path = Path::new(&it.file_path).with_file_name(&name);
                            match sharex_core::sys::rename_no_replace(
                                Path::new(&it.file_path),
                                &new_path,
                            ) {
                                Ok(()) => {
                                    it.file_name = name;
                                    it.file_path = new_path.to_string_lossy().into_owned();
                                    if let Some(upd) = &svc_modal_prompt.on_update_item {
                                        upd(it);
                                    }
                                    modal.set(None);
                                }
                                Err(e) => {
                                    modal.update(|m| {
                                        if let Some(HistoryModal::Prompt { error, .. }) = m {
                                            *error = Some(e.to_string());
                                        }
                                    });
                                }
                            }
                            return;
                        }
                    }
                    modal.set(None);
                }
                PromptAction::Delete { ids, files } => {
                    if let Some(del) = &svc_modal_prompt.on_delete_items {
                        del(ids, files);
                    } else {
                        for id in ids {
                            on_delete_simple(id);
                        }
                    }
                    modal.set(None);
                }
                PromptAction::OpenFile(path) => {
                    open_history_file(&svc_modal_prompt, &path, headless);
                    modal.set(None);
                }
            },
        ))
}

/// Backward-compatible wrapper preserving simple History panel call signature.
pub fn history_panel(
    theme: ShareXTheme,
    items: Signal<Vec<HistoryItem>>,
    on_toggle_favorite: impl Fn(i64) + Copy + 'static,
    on_delete: impl Fn(i64) + Copy + 'static,
) -> impl IntoElement {
    let image_mode = signal(false);
    let hs = signal(HistorySettings::default());
    let is = signal(ImageHistorySettings::default());
    history_panel_with_services(
        theme,
        items,
        image_mode,
        hs,
        is,
        HistoryServices::default(),
        on_toggle_favorite,
        on_delete,
    )
}

pub use stats_window::{stats_panel, stats_panel_with_services};

/// Formats the localized title and body for a history file read failure, matching GPUI
/// `history_window::read_error_box`.
pub fn history_read_error_notice(
    path: &std::path::Path,
    err: &dyn std::fmt::Display,
) -> (String, String) {
    let title = format!("ShareX - {}", tr(s::HistoryManager_Error));
    let body = format!(
        "{} {}\n\n{err}",
        tr(s::HistoryManager_ErrorOccurredWhileReadingHistoryFile),
        path.display()
    );
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_item(
        id: i64,
        name: &str,
        host: &str,
        kind: &str,
        fav: bool,
        tag: Option<&str>,
    ) -> HistoryItem {
        let mut it = HistoryItem {
            id,
            file_name: name.to_owned(),
            file_path: format!("/tmp/{name}"),
            kind: kind.to_owned(),
            host: host.to_owned(),
            url: format!("https://example.com/{name}"),
            date_time: Some(sharex_history::now()),
            ..Default::default()
        };
        it.set_favorite(fav);
        if let Some(t) = tag {
            it.set_tag(t);
        }
        it
    }

    #[test]
    fn filter_items_matches_query_favorites_and_advanced_fields() {
        let items = vec![
            sample_item(1, "shot.png", "Imgur", "Image", true, Some("work")),
            sample_item(2, "notes.txt", "Pastebin", "Text", false, Some("todo")),
            sample_item(3, "clip.mp4", "S3", "File", true, None),
        ];
        assert_eq!(filter_items(&items, "", true).len(), 2);
        assert_eq!(filter_items(&items, "shot", false).len(), 1);
        assert_eq!(filter_items(&items, "work", false).len(), 1);

        let mut adv = AdvancedFilters::default();
        adv.filter_host = true;
        adv.host = "S3".to_owned();
        let res = filter_items_advanced(&items, "", false, &adv, true);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].id, 3);
    }

    #[test]
    fn history_read_error_notice_uses_localized_title_and_body() {
        let (title, body) =
            history_read_error_notice(std::path::Path::new("History.db"), &"corrupt header");
        assert_eq!(title, format!("ShareX - {}", tr(s::HistoryManager_Error)));
        assert!(
            body.starts_with(&format!(
                "{} History.db\n\n",
                tr(s::HistoryManager_ErrorOccurredWhileReadingHistoryFile)
            )),
            "{body}"
        );
        assert!(body.contains("corrupt header"), "{body}");
    }

    #[test]
    fn history_panel_surfaces_read_error_notice_for_corrupted_db() {
        let dir = std::env::temp_dir().join(format!(
            "sharex-nsh-history-panel-corrupt-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("History.db");
        std::fs::write(&db, b"corrupted sqlite payload").unwrap();

        let err_msg = match sharex_history::History::open(&db).and_then(|h| h.load()) {
            Ok(_) => panic!("expected corrupted sqlite db to fail"),
            Err(e) => e.to_string(),
        };
        let (expected_title, expected_body) = history_read_error_notice(&db, &err_msg);

        static NOTICE: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);
        *NOTICE.lock().unwrap() = Some((expected_title.clone(), expected_body.clone()));

        #[component]
        fn HistoryErrorProbe() -> impl IntoElement {
            let notice = NOTICE.lock().unwrap().clone();
            let theme = ShareXTheme::new(true);
            let items = signal(Vec::new());
            let image_mode = signal(false);
            let hs = signal(HistorySettings::default());
            let is = signal(ImageHistorySettings::default());
            let load_error = signal(notice);
            let services = HistoryServices {
                load_error: Some(load_error),
                ..Default::default()
            };
            history_panel_with_services(theme, items, image_mode, hs, is, services, |_| {}, |_| {})
        }

        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                HistoryErrorProbe,
            >()))
            .unwrap();
        app.wait_for(&expected_title).unwrap();
        app.wait_for(&expected_body).unwrap();
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn optional_metadata_columns_use_localized_titles_and_real_tag_values() {
        let mut item = HistoryItem::default();
        item.tags =
            parse_tags("ProcessName=example-app\nWindowTitle=Example document\nTag=release");
        let mut layout = ColumnLayout::default();
        for (col, key, value) in [
            (
                HistoryColumn::ProcessName,
                s::HistoryWindow_ProcessName,
                "example-app",
            ),
            (
                HistoryColumn::WindowTitle,
                s::HistoryWindow_WindowTitle,
                "Example document",
            ),
            (HistoryColumn::Tag, s::HistoryWindow_Tag, "release"),
        ] {
            assert_eq!(col.title(), tr(key));
            assert_eq!(cell_text(&item, col), value);
            assert!(!layout.is_visible(col));
            layout.set_visible(col, true);
            assert!(layout.is_visible(col));
        }
        let persisted = layout.to_settings();
        assert_eq!(ColumnLayout::load(Some(&persisted)), layout);
    }

    #[test]
    fn tags_parse_and_format_roundtrip_and_import_skips_duplicates() {
        let text = "WindowTitle=Editor\nFavorite\nTag=release";
        let tags = parse_tags(text);
        assert_eq!(tags.get("WindowTitle"), Some(&Some("Editor".to_owned())));
        assert_eq!(tags.get("Favorite"), Some(&None));
        assert_eq!(tags.get("Tag"), Some(&Some("release".to_owned())));
        let formatted = format_tags(&tags);
        assert!(formatted.contains("Tag=release"));

        let dir: PathBuf =
            std::env::temp_dir().join(format!("sharex-hist-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img_p = dir.join("a.png");
        let txt_p = dir.join("b.txt");
        std::fs::write(&img_p, b"png").unwrap();
        std::fs::write(&txt_p, b"txt").unwrap();

        let existing = vec![HistoryItem {
            id: 1,
            file_name: "a.png".to_owned(),
            file_path: img_p.to_string_lossy().into_owned(),
            ..Default::default()
        }];
        let imported = import_folder(&dir.to_string_lossy(), true, true, &existing).unwrap();
        assert!(imported.is_empty());
        let imported_all = import_folder(&dir.to_string_lossy(), false, true, &existing).unwrap();
        assert_eq!(imported_all.len(), 1);
        assert_eq!(imported_all[0].file_name, "b.txt");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
